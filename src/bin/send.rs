// Qurilma simulyatori: o'zini Teltonika trackerdek tutadi.
//
// - Serverga ulanadi, IMEI yuboradi
// - Har N sekundda Toshkent atrofida harakatlanayotgan nuqta bilan Codec 8 paket yuboradi
// - Serverdan kelgan Codec 12 buyruqlarga javob beradi (getinfo, getgps, setparam, ...)
//
// Ishga tushirish (server boshqa terminalda ishlab turgan bo'lsin):
//   cargo run --bin send                          # 1 ta qurilma, 127.0.0.1:5027
//   cargo run --bin send -- 127.0.0.1:5027 3 2    # 3 ta qurilma, har 2 sekundda paket

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::tcp::OwnedWriteHalf;
use tokio::net::TcpStream;
use tokio::sync::Mutex;

use teltonika_parser::avl::{encode_codec8, AvlRecord, Gps, Io, IoElement, IoValue};
use teltonika_parser::codec12;
use teltonika_parser::frame::{read_data_length, CRC_LEN, HEADER_LEN};

const BASE_IMEI: u64 = 356307042441013;
const CENTER: (f64, f64) = (41.3111, 69.2797);

type BoxError = Box<dyn std::error::Error + Send + Sync>;
type Writer = Arc<Mutex<OwnedWriteHalf>>;

#[tokio::main]
async fn main() -> Result<(), BoxError> {
    let mut args = std::env::args().skip(1);
    let addr = args.next().unwrap_or_else(|| "127.0.0.1:5027".into());
    let count: u64 = args.next().map(|s| s.parse()).transpose()?.unwrap_or(1);
    let every: u64 = args.next().map(|s| s.parse()).transpose()?.unwrap_or(5);

    let tasks: Vec<_> = (0..count)
        .map(|i| {
            let addr = addr.clone();
            tokio::spawn(async move {
                let imei = (BASE_IMEI + i).to_string();
                if let Err(e) = run(&addr, &imei, i, Duration::from_secs(every)).await {
                    eprintln!("[{imei}] xato: {e}");
                }
            })
        })
        .collect();

    for t in tasks {
        t.await?;
    }
    Ok(())
}

async fn run(addr: &str, imei: &str, index: u64, every: Duration) -> Result<(), BoxError> {
    let stream = TcpStream::connect(addr).await?;
    let (mut rd, mut wr) = stream.into_split();

    let mut handshake = (imei.len() as u16).to_be_bytes().to_vec();
    handshake.extend_from_slice(imei.as_bytes());
    wr.write_all(&handshake).await?;

    let mut reply = [0u8; 1];
    rd.read_exact(&mut reply).await?;
    if reply[0] != 1 {
        return Err("server IMEI'ni rad etdi".into());
    }
    println!("[{imei}] ulandi: {addr}");

    let wr: Writer = Arc::new(Mutex::new(wr));
    let sim = Arc::new(Mutex::new(Sim::new(index)));

    // Serverdan keladiganlarni o'qish: ACK (4 bayt, > 0) yoki Codec 12 buyruq (preamble 0 bilan boshlanadi).
    let reader_wr = wr.clone();
    let reader_sim = sim.clone();
    let reader_imei = imei.to_string();
    let reader = tokio::spawn(async move {
        loop {
            let mut first = [0u8; 4];
            if rd.read_exact(&mut first).await.is_err() {
                println!("[{reader_imei}] server ulanishni yopdi");
                return;
            }
            if first != [0, 0, 0, 0] {
                println!(
                    "[{reader_imei}] ACK: {} ta yozuv",
                    u32::from_be_bytes(first)
                );
                continue;
            }

            let mut rest = [0u8; 4];
            if rd.read_exact(&mut rest).await.is_err() {
                return;
            }
            let mut header = [0u8; HEADER_LEN];
            header[4..].copy_from_slice(&rest);
            let Ok(len) = read_data_length(&header) else {
                return;
            };
            let mut frame = header.to_vec();
            frame.resize(HEADER_LEN + len + CRC_LEN, 0);
            if rd.read_exact(&mut frame[HEADER_LEN..]).await.is_err() {
                return;
            }

            match codec12::parse(&frame) {
                Ok(msg) => {
                    let answer = reader_sim.lock().await.answer(&msg.text);
                    println!("[{reader_imei}] buyruq: {} -> {answer}", msg.text);
                    let packet = codec12::encode_response(&answer);
                    if reader_wr.lock().await.write_all(&packet).await.is_err() {
                        return;
                    }
                }
                Err(e) => println!("[{reader_imei}] noto'g'ri paket: {e}"),
            }
        }
    });

    let mut tick = tokio::time::interval(every);
    loop {
        tick.tick().await;
        if reader.is_finished() {
            return Ok(());
        }
        let record = sim.lock().await.step();
        wr.lock().await.write_all(&encode_codec8(&[record])).await?;
    }
}

/// Simulyatsiya qilingan qurilma holati.
struct Sim {
    phase: f64,
    radius: f64,
    odometer: u64,
    params: HashMap<String, String>,
}

impl Sim {
    fn new(index: u64) -> Self {
        let params = [("2004", "127.0.0.1"), ("2005", "5027"), ("10000", "60")]
            .into_iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        Self {
            phase: index as f64 * 1.3,
            radius: 0.02 + index as f64 * 0.01,
            odometer: 1_000_000 + index * 50_000,
            params,
        }
    }

    fn position(&self) -> (f64, f64) {
        (
            CENTER.0 + self.radius * self.phase.sin(),
            CENTER.1 + self.radius * 1.3 * self.phase.cos(),
        )
    }

    /// Keyingi nuqta: aylana bo'ylab harakat.
    fn step(&mut self) -> AvlRecord {
        self.phase += 0.05;
        self.odometer += 150;
        let (lat, lon) = self.position();
        let angle = ((self.phase.to_degrees() + 90.0).rem_euclid(360.0)) as u16;
        let speed = 40 + ((self.phase * 7.0).sin().abs() * 20.0) as u16;

        let io = |id: u16, v: u64| IoElement {
            id,
            value: IoValue::Int(v),
        };
        AvlRecord {
            timestamp_ms: now_ms(),
            priority: 0,
            gps: Gps {
                longitude: lon,
                latitude: lat,
                altitude: 450,
                angle,
                satellites: 12,
                speed,
            },
            io: Io {
                event_id: 0,
                total: 5,
                elements: vec![
                    io(239, 1),            // ignition
                    io(240, 1),            // movement
                    io(21, 4),             // GSM signal
                    io(66, 12_800),        // tashqi kuchlanish, mV
                    io(16, self.odometer), // umumiy odometr, m
                ],
            },
        }
    }

    fn answer(&mut self, command: &str) -> String {
        let mut parts = command.trim().splitn(2, ' ');
        let name = parts.next().unwrap_or("");
        let arg = parts.next().unwrap_or("").trim();
        let (lat, lon) = self.position();

        match name {
            "getinfo" => "RTC:simulyator INI:simulyator ERR:0 SR:0 GPS:1 SAT:12 RS:3 MD:1".into(),
            "getver" => "Ver:simulyator Hw:SIM Mod:FMB-SIM IMEI:simulyator".into(),
            "getstatus" => "Data Link: 1 GPRS: 1 Phone: 0 SIM: 0 OP: 43405 Signal: 4".into(),
            "getgps" => format!("GPS:1 Sat:12 Lat:{lat:.6} Long:{lon:.6} Alt:450 Speed:45"),
            "getio" => "DI1:0 DI2:0 DI3:0 AIN1:0 DO1:0 DO2:0".into(),
            "cpureset" => "Qayta ishga tushirilmoqda (simulyator)".into(),
            "getparam" => match self.params.get(arg) {
                Some(v) => format!("Param ID:{arg} Value:{v}"),
                None => format!("Param ID:{arg} topilmadi"),
            },
            "setparam" => match arg.split_once(':') {
                Some((id, value)) => {
                    self.params.insert(id.to_string(), value.to_string());
                    format!("New value {id}:{value}")
                }
                None => "Format: setparam <id>:<qiymat>".into(),
            },
            _ => format!("Noma'lum buyruq: {name}"),
        }
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}
