# teltonika-parser

Teltonika GPS trackerlari uchun Rust server: Codec 8 / 8E paketlarni qabul qiladi,
Codec 12 orqali masofadan buyruq yuboradi, hammasini web panelda ko'rsatadi.

![Web panel](docs/panel.png)

## Ishga tushirish

```bash
# 1-terminal: server (5027 - qurilmalar uchun TCP, 8080 - web panel)
cargo run -- 5027 8080

# 2-terminal: simulyator (3 ta qurilma, har 2 sekundda paket)
cargo run --bin send -- 127.0.0.1:5027 3 2
```

Panel: http://localhost:8080

## Panel

- Qurilmalar: IMEI, IP, so'nggi faollik, paketlar soni, tezlik, koordinata
- Xarita: qurilmalarning oxirgi joylashuvi (OpenStreetMap, internet kerak)
- Buyruqlar: tez tugmalar (getinfo, getver, getstatus, getgps, getio, cpureset),
  istalgan buyruq, bir nechta buyruqni ketma-ket yuborish
- Hodisalar: ulanish/uzilish, paketlar (JSON), buyruq javoblari, xatolar - jonli

## HTTP API

| Metod | Yo'l | Tavsif |
|---|---|---|
| GET | `/api/devices` | Ulangan qurilmalar |
| GET | `/api/events/recent` | Oxirgi 200 ta hodisa |
| GET | `/api/events` | Jonli hodisalar (SSE) |
| POST | `/api/devices/{imei}/command` | Buyruq: `{"command": "getinfo"}` |

```bash
curl -X POST localhost:8080/api/devices/356307042441013/command \
  -H 'content-type: application/json' -d '{"command":"getgps"}'
```

## Haqiqiy qurilmani ulash

1. Server internetdan ko'rinishi kerak: routerda port forward, VPS yoki TCP tunnel
2. Qurilmada server manzili va portini shu serverga sozlash (Configurator, SMS yoki
   `setparam`). Asosiy iQuariX serverini buzmaslik uchun backup server sozlamasidan foydalaning
3. Parametr ID'lari modelga qarab farq qiladi - Teltonika wiki'dan tekshiring

## Tuzilma

| Fayl | Vazifasi |
|---|---|
| `src/imei.rs` | IMEI handshake |
| `src/frame.rs` | Umumiy freym: preamble, uzunlik, CRC |
| `src/avl.rs` | AVL paket, Codec 8 / 8E, ACK, encoder |
| `src/codec12.rs` | Codec 12 buyruq va javoblar |
| `src/crc.rs` | CRC-16/IBM |
| `src/reader.rs` | Big-endian bayt o'quvchi |
| `src/error.rs` | Xato turlari |
| `src/server/state.rs` | Qurilmalar ro'yxati, hodisalar |
| `src/server/device.rs` | Bitta qurilma bilan TCP sessiya, buyruq navbati |
| `src/server/web.rs` | HTTP API va SSE |
| `web/index.html` | Web panel |
| `src/main.rs` | Server |
| `src/bin/send.rs` | Qurilma simulyatori |
