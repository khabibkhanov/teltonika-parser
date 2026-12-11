// Server holati: ulangan qurilmalar, hodisalar oqimi (web panel uchun).

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::Serialize;
use tokio::sync::{broadcast, mpsc, oneshot};

use crate::avl::AvlPacket;

/// Web panel ochilganda ko'rsatiladigan oxirgi hodisalar soni.
const RECENT_LIMIT: usize = 200;

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// HTTP'dan qurilmaga yuboriladigan buyruq va javob kanali.
pub struct CommandRequest {
    pub command: String,
    pub reply: oneshot::Sender<Result<String, String>>,
}

#[derive(Clone, Serialize)]
pub struct Position {
    pub latitude: f64,
    pub longitude: f64,
    pub speed: u16,
    pub angle: u16,
    pub satellites: u8,
    pub timestamp_ms: u64,
}

struct Device {
    conn_id: u64,
    addr: String,
    connected_at: u64,
    last_seen: u64,
    packets: u64,
    records: u64,
    position: Option<Position>,
    commands: mpsc::Sender<CommandRequest>,
}

#[derive(Serialize)]
pub struct DeviceView {
    pub imei: String,
    pub addr: String,
    pub connected_at: u64,
    pub last_seen: u64,
    pub packets: u64,
    pub records: u64,
    pub position: Option<Position>,
}

#[derive(Clone, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Event {
    Connected {
        at: u64,
        imei: String,
        addr: String,
    },
    Disconnected {
        at: u64,
        imei: String,
        reason: String,
    },
    Packet {
        at: u64,
        imei: String,
        packet: AvlPacket,
    },
    Command {
        at: u64,
        imei: String,
        command: String,
        response: Option<String>,
        error: Option<String>,
    },
    Log {
        at: u64,
        message: String,
    },
}

pub struct AppState {
    devices: Mutex<HashMap<String, Device>>,
    recent: Mutex<VecDeque<Event>>,
    events: broadcast::Sender<Event>,
    next_conn_id: AtomicU64,
}

impl AppState {
    pub fn new() -> Self {
        let (events, _) = broadcast::channel(1024);
        Self {
            devices: Mutex::new(HashMap::new()),
            recent: Mutex::new(VecDeque::with_capacity(RECENT_LIMIT)),
            events,
            next_conn_id: AtomicU64::new(1),
        }
    }

    pub fn emit(&self, event: Event) {
        {
            let mut recent = self.recent.lock().unwrap();
            if recent.len() == RECENT_LIMIT {
                recent.pop_front();
            }
            recent.push_back(event.clone());
        }
        // Hech kim tinglamasa xato qaytadi - bu normal holat.
        let _ = self.events.send(event);
    }

    pub fn log(&self, message: impl Into<String>) {
        let message = message.into();
        eprintln!("{message}");
        self.emit(Event::Log {
            at: now_ms(),
            message,
        });
    }

    pub fn subscribe(&self) -> broadcast::Receiver<Event> {
        self.events.subscribe()
    }

    pub fn recent(&self) -> Vec<Event> {
        self.recent.lock().unwrap().iter().cloned().collect()
    }

    /// Qurilmani ro'yxatga oladi va ulanish ID'sini qaytaradi.
    /// Shu IMEI bilan eski ulanish bo'lsa, yangisi uning o'rnini egallaydi.
    pub fn register(
        &self,
        imei: &str,
        addr: String,
        commands: mpsc::Sender<CommandRequest>,
    ) -> u64 {
        let conn_id = self.next_conn_id.fetch_add(1, Ordering::Relaxed);
        let now = now_ms();
        self.devices.lock().unwrap().insert(
            imei.to_string(),
            Device {
                conn_id,
                addr,
                connected_at: now,
                last_seen: now,
                packets: 0,
                records: 0,
                position: None,
                commands,
            },
        );
        conn_id
    }

    /// Faqat shu ulanish hali ham aktiv bo'lsa o'chiradi.
    pub fn unregister(&self, imei: &str, conn_id: u64) {
        let mut devices = self.devices.lock().unwrap();
        if devices.get(imei).is_some_and(|d| d.conn_id == conn_id) {
            devices.remove(imei);
        }
    }

    pub fn record_packet(&self, imei: &str, packet: &AvlPacket) {
        let mut devices = self.devices.lock().unwrap();
        if let Some(d) = devices.get_mut(imei) {
            d.last_seen = now_ms();
            d.packets += 1;
            d.records += packet.records.len() as u64;
            if let Some(rec) = packet.records.iter().max_by_key(|r| r.timestamp_ms) {
                d.position = Some(Position {
                    latitude: rec.gps.latitude,
                    longitude: rec.gps.longitude,
                    speed: rec.gps.speed,
                    angle: rec.gps.angle,
                    satellites: rec.gps.satellites,
                    timestamp_ms: rec.timestamp_ms,
                });
            }
        }
    }

    pub fn touch(&self, imei: &str) {
        if let Some(d) = self.devices.lock().unwrap().get_mut(imei) {
            d.last_seen = now_ms();
        }
    }

    pub fn command_sender(&self, imei: &str) -> Option<mpsc::Sender<CommandRequest>> {
        self.devices
            .lock()
            .unwrap()
            .get(imei)
            .map(|d| d.commands.clone())
    }

    pub fn devices(&self) -> Vec<DeviceView> {
        let mut list: Vec<DeviceView> = self
            .devices
            .lock()
            .unwrap()
            .iter()
            .map(|(imei, d)| DeviceView {
                imei: imei.clone(),
                addr: d.addr.clone(),
                connected_at: d.connected_at,
                last_seen: d.last_seen,
                packets: d.packets,
                records: d.records,
                position: d.position.clone(),
            })
            .collect();
        list.sort_by(|a, b| a.imei.cmp(&b.imei));
        list
    }
}

impl Default for AppState {
    fn default() -> Self {
        Self::new()
    }
}
