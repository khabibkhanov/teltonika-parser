// End-to-end: haqiqiy TCP ulanish orqali qurilma oqimini tekshiradi.
//   IMEI handshake -> AVL paket -> ACK -> Codec 12 buyruq -> javob -> uzilish

use std::sync::Arc;
use std::time::Duration;

use teltonika_parser::avl::from_hex;
use teltonika_parser::codec12::{self, TYPE_COMMAND};
use teltonika_parser::frame::{read_data_length, CRC_LEN, HEADER_LEN};
use teltonika_parser::server::device;
use teltonika_parser::server::state::{AppState, CommandRequest};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::oneshot;
use tokio::time::{sleep, timeout};

const IMEI: &str = "356307042441013";
const HANDSHAKE_HEX: &str = "000F333536333037303432343431303133";
// Teltonika hujjatidagi Codec 8 misoli (1 ta yozuv).
const CODEC8_HEX: &str = "000000000000003608010000016B40D8EA30010000000000000000000000000000000105021503010101425E0F01F10000601A014E0000000000000000010000C7CF";

async fn start_server() -> (Arc<AppState>, String) {
    let state = Arc::new(AppState::new());
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    let server_state = state.clone();
    tokio::spawn(async move {
        loop {
            let (stream, peer) = listener.accept().await.unwrap();
            tokio::spawn(device::handle(stream, peer, server_state.clone()));
        }
    });
    (state, addr)
}

async fn read_frame(stream: &mut TcpStream) -> Vec<u8> {
    let mut header = [0u8; HEADER_LEN];
    stream.read_exact(&mut header).await.unwrap();
    let len = read_data_length(&header).unwrap();
    let mut bytes = vec![0u8; HEADER_LEN + len + CRC_LEN];
    bytes[..HEADER_LEN].copy_from_slice(&header);
    stream.read_exact(&mut bytes[HEADER_LEN..]).await.unwrap();
    bytes
}

/// Shart bajarilguncha kutadi (server task'lari asinxron ishlaydi).
async fn wait_until(f: impl Fn() -> bool) {
    timeout(Duration::from_secs(5), async {
        while !f() {
            sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("shart 5 sekundda bajarilmadi");
}

#[tokio::test]
async fn device_session_flow() {
    let (state, addr) = start_server().await;
    let mut dev = TcpStream::connect(&addr).await.unwrap();

    // 1. IMEI qabul qilinadi
    dev.write_all(&from_hex(HANDSHAKE_HEX).unwrap())
        .await
        .unwrap();
    let mut accepted = [0u8; 1];
    dev.read_exact(&mut accepted).await.unwrap();
    assert_eq!(accepted, [0x01]);

    // 2. AVL paketga yozuvlar soni bilan ACK qaytadi
    dev.write_all(&from_hex(CODEC8_HEX).unwrap()).await.unwrap();
    let mut ack = [0u8; 4];
    dev.read_exact(&mut ack).await.unwrap();
    assert_eq!(ack, [0, 0, 0, 1]);

    wait_until(|| state.devices().first().is_some_and(|d| d.packets == 1)).await;
    let view = &state.devices()[0];
    assert_eq!(view.imei, IMEI);
    assert_eq!(view.records, 1);

    // 3. Buyruq qurilmaga Codec 12 bilan yetib boradi, javob qaytariladi
    let (reply, rx) = oneshot::channel();
    state
        .command_sender(IMEI)
        .expect("qurilma ro'yxatda")
        .send(CommandRequest {
            command: "getinfo".into(),
            reply,
        })
        .await
        .unwrap();

    let msg = codec12::parse(&read_frame(&mut dev).await).unwrap();
    assert_eq!(msg.kind, TYPE_COMMAND);
    assert_eq!(msg.text, "getinfo");

    dev.write_all(&codec12::encode_response("RTC:ok"))
        .await
        .unwrap();
    assert_eq!(rx.await.unwrap(), Ok("RTC:ok".to_string()));

    // 4. Uzilgandan keyin qurilma ro'yxatdan o'chadi
    drop(dev);
    wait_until(|| state.devices().is_empty()).await;
}

#[tokio::test]
async fn rejects_invalid_imei() {
    let (state, addr) = start_server().await;
    let mut dev = TcpStream::connect(&addr).await.unwrap();

    let mut bad = from_hex(HANDSHAKE_HEX).unwrap();
    bad[5] = b'X';
    dev.write_all(&bad).await.unwrap();

    let mut answer = [0u8; 1];
    dev.read_exact(&mut answer).await.unwrap();
    assert_eq!(answer, [0x00]);
    assert!(state.devices().is_empty());
}

#[tokio::test]
async fn bad_crc_gets_no_ack() {
    let (state, addr) = start_server().await;
    let mut dev = TcpStream::connect(&addr).await.unwrap();

    dev.write_all(&from_hex(HANDSHAKE_HEX).unwrap())
        .await
        .unwrap();
    let mut accepted = [0u8; 1];
    dev.read_exact(&mut accepted).await.unwrap();

    let mut packet = from_hex(CODEC8_HEX).unwrap();
    let last = packet.len() - 1;
    packet[last] ^= 0xFF;
    dev.write_all(&packet).await.unwrap();

    // ACK kelmasligi kerak - qurilma paketni qayta yuboradi
    let mut ack = [0u8; 4];
    let got = timeout(Duration::from_millis(300), dev.read_exact(&mut ack)).await;
    assert!(got.is_err(), "CRC xato paketga ACK yuborilmasligi kerak");
    assert_eq!(state.devices()[0].packets, 0);
}
