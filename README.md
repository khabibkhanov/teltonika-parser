# teltonika-parser

[![CI](https://github.com/khabibkhanov/teltonika-parser/actions/workflows/ci.yml/badge.svg)](https://github.com/khabibkhanov/teltonika-parser/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

A Rust server for Teltonika GPS trackers. It accepts Codec 8 / Codec 8 Extended
telemetry over TCP, sends remote commands to devices via Codec 12, and shows
everything live in a small web panel.

Built from scratch on top of the public Teltonika protocol docs: no protocol
libraries, just `tokio` for networking and `axum` for HTTP.

[O'zbekcha](README.uz.md)

![Web panel: 3 simulated trackers on the map, live packet log and command panel](docs/panel.png)

## Features

- **Protocol parsing**: IMEI handshake, Codec 8, Codec 8 Extended (including
  variable-length NX IO elements), Codec 12 commands and responses
- **Frame validation**: preamble, declared length, CRC-16/IBM. A packet with a bad
  CRC gets no ACK, so the device resends it
- **Device sessions**: one async task per connection, idle timeout, per-device
  command queue (devices execute commands one at a time), command timeouts,
  reconnect with the same IMEI replaces the old session
- **Safe input handling**: bounded frame size, no panics on malformed or
  truncated data
- **Web panel + HTTP API**: connected devices, last position on a map, live event
  stream over SSE, sending commands from the browser
- **Device simulator**: N fake trackers moving around a city, answering commands

## Quick start

```bash
# terminal 1: server (5027 - device TCP port, 8080 - web panel)
cargo run -- 5027 8080

# terminal 2: simulator (3 devices, a packet every 2 seconds)
cargo run --bin send -- 127.0.0.1:5027 3 2
```

Open http://localhost:8080

## HTTP API

| Method | Path | Description |
|---|---|---|
| GET | `/api/devices` | Connected devices with last position |
| GET | `/api/events/recent` | Last 200 events |
| GET | `/api/events` | Live events (Server-Sent Events) |
| POST | `/api/devices/{imei}/command` | Send a command: `{"command": "getinfo"}` |

```bash
curl -X POST localhost:8080/api/devices/356307042441013/command \
  -H 'content-type: application/json' -d '{"command":"getgps"}'
# {"response":"GPS:1 Sat:12 Lat:41.316048 Long:69.304892 Alt:450 Speed:45"}
```

## Protocol flow

```
device                                server
  | -- IMEI (2-byte length + ASCII) --> |
  | <------------- 0x01 accept -------- |
  | -- AVL packet (Codec 8/8E) -------> |  validate preamble, length, CRC
  | <---- ACK: record count (4 bytes) - |  no ACK on bad CRC -> device resends
  | <------ Codec 12 command ---------- |  queued, one in flight per device
  | -- Codec 12 response -------------> |
```

## Tests

```bash
cargo test
```

- Unit tests use the sample packets from the official Teltonika documentation
  (Codec 8, Codec 8E, Codec 12 `getinfo`) and check CRC, malformed input and
  encoder round-trips
- Integration tests in `tests/server.rs` open real TCP connections: handshake,
  ACK, command round-trip, disconnect cleanup, invalid IMEI, bad CRC

## Connecting a real device

1. The server must be reachable from the internet: port forwarding, a VPS or a
   TCP tunnel
2. Point the device's server address and port to it (Configurator, SMS or
   `setparam`). Use the backup server setting so the production server keeps
   receiving data
3. Parameter IDs differ between models - check the Teltonika wiki

## Project layout

| File | Purpose |
|---|---|
| `src/imei.rs` | IMEI handshake |
| `src/frame.rs` | Shared frame: preamble, length, CRC |
| `src/avl.rs` | AVL packet, Codec 8 / 8E, ACK, encoder |
| `src/codec12.rs` | Codec 12 commands and responses |
| `src/crc.rs` | CRC-16/IBM |
| `src/reader.rs` | Big-endian byte reader |
| `src/error.rs` | Error types |
| `src/server/state.rs` | Device registry, event stream |
| `src/server/device.rs` | TCP session with one device, command queue |
| `src/server/web.rs` | HTTP API and SSE |
| `web/index.html` | Web panel |
| `src/main.rs` | Server entry point |
| `src/bin/send.rs` | Device simulator |
| `tests/server.rs` | End-to-end TCP tests |
| `docs/panel.png` | Web panel screenshot |

## License

MIT
