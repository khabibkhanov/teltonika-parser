// Bitta qurilma bilan TCP ulanish.
//
// Oqim:
//   1. Qurilma IMEI yuboradi -> server 0x01 (qabul) yoki 0x00 (rad) javob beradi
//   2. Qurilma AVL paket yuboradi -> server parse qiladi, hodisa chiqaradi,
//      qabul qilingan yozuvlar sonini 4 bayt qilib qaytaradi (ACK)
//   3. CRC xato bo'lsa ACK yuborilmaydi - qurilma paketni qayta yuboradi
//   4. Web paneldan buyruq kelsa Codec 12 bilan yuboriladi, javob kutiladi.
//      Qurilma buyruqlarni birma-bir bajaradi, shuning uchun navbat bor.

use std::collections::VecDeque;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::{Duration, Instant};

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::tcp::{OwnedReadHalf, OwnedWriteHalf};
use tokio::net::TcpStream;
use tokio::sync::{mpsc, oneshot};
use tokio::time::{interval, timeout};

use super::state::{now_ms, AppState, CommandRequest, Event};
use crate::avl::{self, CODEC_8, CODEC_8E};
use crate::codec12::{self, CODEC_12};
use crate::frame::{self, CRC_LEN, HEADER_LEN};
use crate::parse_imei;

/// Qurilma shuncha vaqt jim tursa ulanish yopiladi.
const IDLE_TIMEOUT: Duration = Duration::from_secs(300);
/// Buyruqqa javob shuncha vaqtda kelmasa, xato deb hisoblanadi.
pub const COMMAND_TIMEOUT: Duration = Duration::from_secs(30);
/// Noto'g'ri uzunlik bilan katta xotira ajratib yubormaslik uchun.
const MAX_DATA_LEN: usize = 64 * 1024;

type BoxError = Box<dyn std::error::Error + Send + Sync>;

struct Pending {
    command: String,
    sent_at: Instant,
    reply: oneshot::Sender<Result<String, String>>,
}

pub async fn handle(stream: TcpStream, addr: SocketAddr, state: Arc<AppState>) {
    let (mut rd, mut wr) = stream.into_split();

    let imei = match read_imei(&mut rd).await {
        Ok(imei) => imei,
        Err(e) => {
            let _ = wr.write_all(&[0x00]).await;
            state.log(format!("[{addr}] IMEI rad etildi: {e}"));
            return;
        }
    };
    if let Err(e) = wr.write_all(&[0x01]).await {
        state.log(format!("[{addr}] yozib bo'lmadi: {e}"));
        return;
    }

    let (cmd_tx, cmd_rx) = mpsc::channel(32);
    let conn_id = state.register(&imei, addr.to_string(), cmd_tx);
    state.emit(Event::Connected {
        at: now_ms(),
        imei: imei.clone(),
        addr: addr.to_string(),
    });
    eprintln!("[{addr}] ulandi, IMEI {imei}");

    let reason = session(&imei, rd, &mut wr, cmd_rx, &state).await;

    state.unregister(&imei, conn_id);
    eprintln!("[{addr}] uzildi: {reason}");
    state.emit(Event::Disconnected {
        at: now_ms(),
        imei,
        reason,
    });
}

/// Ulanish davomidagi asosiy sikl. Uzilish sababini qaytaradi.
async fn session(
    imei: &str,
    rd: OwnedReadHalf,
    wr: &mut OwnedWriteHalf,
    mut cmd_rx: mpsc::Receiver<CommandRequest>,
    state: &AppState,
) -> String {
    // O'qish alohida task'da: read_exact select! ichida bekor qilinsa baytlar yo'qolardi.
    let (frame_tx, mut frame_rx) = mpsc::channel(16);
    let reader = tokio::spawn(read_frames(rd, frame_tx));

    let mut queue: VecDeque<CommandRequest> = VecDeque::new();
    let mut pending: Option<Pending> = None;
    let mut tick = interval(Duration::from_secs(1));

    let reason = loop {
        tokio::select! {
            frame = frame_rx.recv() => match frame {
                Some(Ok(bytes)) => {
                    if let Err(e) = on_frame(imei, &bytes, wr, &mut pending, state).await {
                        break format!("yozish xatosi: {e}");
                    }
                }
                Some(Err(e)) => break e,
                None => break "ulanish yopildi".into(),
            },
            Some(req) = cmd_rx.recv() => queue.push_back(req),
            _ = tick.tick() => {
                if pending.as_ref().is_some_and(|p| p.sent_at.elapsed() > COMMAND_TIMEOUT) {
                    let p = pending.take().expect("tekshirilgan");
                    fail(imei, p.command, "javob kelmadi (timeout)".into(), p.reply, state);
                }
            }
        }

        if pending.is_none() {
            if let Some(req) = queue.pop_front() {
                if let Err(e) = wr.write_all(&codec12::encode_command(&req.command)).await {
                    fail(imei, req.command, e.to_string(), req.reply, state);
                    break format!("yozish xatosi: {e}");
                }
                pending = Some(Pending {
                    command: req.command,
                    sent_at: Instant::now(),
                    reply: req.reply,
                });
            }
        }
    };

    reader.abort();
    let left = pending
        .map(|p| (p.command, p.reply))
        .into_iter()
        .chain(queue.into_iter().map(|r| (r.command, r.reply)));
    for (command, reply) in left {
        fail(imei, command, "qurilma uzildi".into(), reply, state);
    }
    reason
}

async fn on_frame(
    imei: &str,
    bytes: &[u8],
    wr: &mut OwnedWriteHalf,
    pending: &mut Option<Pending>,
    state: &AppState,
) -> std::io::Result<()> {
    state.touch(imei);

    match frame::codec_id(bytes) {
        Some(CODEC_8) | Some(CODEC_8E) => match avl::parse_packet(bytes) {
            Ok(packet) => {
                wr.write_all(&avl::ack(&packet)).await?;
                state.record_packet(imei, &packet);
                state.emit(Event::Packet {
                    at: now_ms(),
                    imei: imei.to_string(),
                    packet,
                });
            }
            Err(e) => state.log(format!("[{imei}] AVL paket rad etildi: {e}")),
        },
        Some(CODEC_12) => match codec12::parse(bytes) {
            Ok(msg) => match pending.take() {
                Some(p) => {
                    state.emit(Event::Command {
                        at: now_ms(),
                        imei: imei.to_string(),
                        command: p.command,
                        response: Some(msg.text.clone()),
                        error: None,
                    });
                    let _ = p.reply.send(Ok(msg.text));
                }
                None => state.log(format!("[{imei}] kutilmagan javob: {}", msg.text)),
            },
            Err(e) => state.log(format!("[{imei}] Codec 12 paket rad etildi: {e}")),
        },
        other => state.log(format!("[{imei}] noma'lum codec: {other:?}")),
    }
    Ok(())
}

fn fail(
    imei: &str,
    command: String,
    error: String,
    reply: oneshot::Sender<Result<String, String>>,
    state: &AppState,
) {
    state.emit(Event::Command {
        at: now_ms(),
        imei: imei.to_string(),
        command,
        response: None,
        error: Some(error.clone()),
    });
    let _ = reply.send(Err(error));
}

async fn read_frames(mut rd: OwnedReadHalf, tx: mpsc::Sender<Result<Vec<u8>, String>>) {
    loop {
        let result = read_frame(&mut rd).await;
        let stop = result.is_err();
        if tx.send(result).await.is_err() || stop {
            return;
        }
    }
}

async fn read_frame(rd: &mut OwnedReadHalf) -> Result<Vec<u8>, String> {
    let mut header = [0u8; HEADER_LEN];
    match timeout(IDLE_TIMEOUT, rd.read_exact(&mut header)).await {
        Err(_) => return Err("timeout: qurilma jim".into()),
        Ok(Err(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => {
            return Err("qurilma ulanishni yopdi".into())
        }
        Ok(Err(e)) => return Err(e.to_string()),
        Ok(Ok(_)) => {}
    }

    let data_len = frame::read_data_length(&header).map_err(|e| e.to_string())?;
    if data_len > MAX_DATA_LEN {
        return Err(format!("data uzunligi juda katta: {data_len}"));
    }

    let mut bytes = vec![0u8; HEADER_LEN + data_len + CRC_LEN];
    bytes[..HEADER_LEN].copy_from_slice(&header);
    match timeout(IDLE_TIMEOUT, rd.read_exact(&mut bytes[HEADER_LEN..])).await {
        Err(_) => Err("timeout: paket to'liq kelmadi".into()),
        Ok(Err(e)) => Err(e.to_string()),
        Ok(Ok(_)) => Ok(bytes),
    }
}

async fn read_imei(rd: &mut OwnedReadHalf) -> Result<String, BoxError> {
    let mut len_buf = [0u8; 2];
    timeout(IDLE_TIMEOUT, rd.read_exact(&mut len_buf)).await??;
    let len = u16::from_be_bytes(len_buf) as usize;

    let mut buf = vec![0u8; 2 + len];
    buf[..2].copy_from_slice(&len_buf);
    timeout(IDLE_TIMEOUT, rd.read_exact(&mut buf[2..])).await??;

    Ok(parse_imei(&buf)?)
}
