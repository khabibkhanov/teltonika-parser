// 2-3-vazifa: AVL data paketi (Codec 8 va Codec 8 Extended).
//
// Paket tuzilishi:
//   [4 bayt preamble = 0][4 bayt data uzunligi]
//   [codec id][yozuvlar soni][yozuvlar...][yozuvlar soni]
//   [4 bayt CRC-16 (codec id dan oxirgi yozuvlar sonigacha)]

use serde::Serialize;

use crate::error::ParseError;
use crate::frame;
use crate::reader::Reader;

pub use crate::frame::{read_data_length, CRC_LEN, HEADER_LEN};

pub const CODEC_8: u8 = 0x08;
pub const CODEC_8E: u8 = 0x8E;

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct AvlPacket {
    pub codec: u8,
    pub records: Vec<AvlRecord>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct AvlRecord {
    /// UTC, millisekund (Unix epoch).
    pub timestamp_ms: u64,
    pub priority: u8,
    pub gps: Gps,
    pub io: Io,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Gps {
    pub longitude: f64,
    pub latitude: f64,
    pub altitude: i16,
    pub angle: u16,
    pub satellites: u8,
    /// km/soat. 0 bo'lsa va satellites 0 bo'lsa - GPS fix yo'q.
    pub speed: u16,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Io {
    /// Yozuvni keltirib chiqargan IO element ID (0 - davriy yozuv).
    pub event_id: u16,
    pub total: u16,
    pub elements: Vec<IoElement>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct IoElement {
    pub id: u16,
    pub value: IoValue,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(untagged)]
pub enum IoValue {
    Int(u64),
    /// Codec 8E dagi o'zgaruvchan uzunlikdagi (NX) qiymatlar, hex ko'rinishida.
    Bytes(String),
}

/// To'liq paketni (preamble'dan CRC'gacha) parse qiladi.
pub fn parse_packet(bytes: &[u8]) -> Result<AvlPacket, ParseError> {
    parse_data(frame::unwrap(bytes)?)
}

fn parse_data(data: &[u8]) -> Result<AvlPacket, ParseError> {
    let mut r = Reader::new(data);

    let codec = r.u8()?;
    if codec != CODEC_8 && codec != CODEC_8E {
        return Err(ParseError::UnsupportedCodec(codec));
    }

    let count = r.u8()?;
    let records = (0..count)
        .map(|_| parse_record(&mut r, codec))
        .collect::<Result<Vec<_>, _>>()?;

    let count_end = r.u8()?;
    if count != count_end {
        return Err(ParseError::RecordCountMismatch {
            first: count,
            last: count_end,
        });
    }

    if r.remaining() != 0 {
        return Err(ParseError::LengthMismatch {
            expected: data.len() - r.remaining(),
            actual: data.len(),
        });
    }

    Ok(AvlPacket { codec, records })
}

fn parse_record(r: &mut Reader, codec: u8) -> Result<AvlRecord, ParseError> {
    let timestamp_ms = r.u64()?;
    let priority = r.u8()?;

    let gps = Gps {
        longitude: r.i32()? as f64 / 10_000_000.0,
        latitude: r.i32()? as f64 / 10_000_000.0,
        altitude: r.i16()?,
        angle: r.u16()?,
        satellites: r.u8()?,
        speed: r.u16()?,
    };

    let io = if codec == CODEC_8E {
        parse_io_8e(r)?
    } else {
        parse_io_8(r)?
    };

    Ok(AvlRecord {
        timestamp_ms,
        priority,
        gps,
        io,
    })
}

/// Codec 8: ID va sonlar 1 baytli.
fn parse_io_8(r: &mut Reader) -> Result<Io, ParseError> {
    let event_id = r.u8()? as u16;
    let total = r.u8()? as u16;
    let mut elements = Vec::with_capacity(total as usize);

    for size in [1usize, 2, 4, 8] {
        let n = r.u8()?;
        for _ in 0..n {
            let id = r.u8()? as u16;
            let value = IoValue::Int(read_uint(r, size)?);
            elements.push(IoElement { id, value });
        }
    }

    Ok(Io {
        event_id,
        total,
        elements,
    })
}

/// Codec 8 Extended: ID va sonlar 2 baytli, qo'shimcha NX bo'limi bor.
fn parse_io_8e(r: &mut Reader) -> Result<Io, ParseError> {
    let event_id = r.u16()?;
    let total = r.u16()?;
    let mut elements = Vec::with_capacity(total as usize);

    for size in [1usize, 2, 4, 8] {
        let n = r.u16()?;
        for _ in 0..n {
            let id = r.u16()?;
            let value = IoValue::Int(read_uint(r, size)?);
            elements.push(IoElement { id, value });
        }
    }

    let nx = r.u16()?;
    for _ in 0..nx {
        let id = r.u16()?;
        let len = r.u16()? as usize;
        let value = IoValue::Bytes(to_hex(r.bytes(len)?));
        elements.push(IoElement { id, value });
    }

    Ok(Io {
        event_id,
        total,
        elements,
    })
}

fn read_uint(r: &mut Reader, size: usize) -> Result<u64, ParseError> {
    Ok(match size {
        1 => r.u8()? as u64,
        2 => r.u16()? as u64,
        4 => r.u32()? as u64,
        8 => r.u64()?,
        _ => unreachable!("faqat 1, 2, 4, 8"),
    })
}

/// Server qurilmaga yuboradigan tasdiq: qabul qilingan yozuvlar soni, 4 bayt.
pub fn ack(packet: &AvlPacket) -> [u8; 4] {
    (packet.records.len() as u32).to_be_bytes()
}

/// Codec 8 paket yasash (simulyator uchun). NX (Bytes) qiymatlar Codec 8 da yo'q, o'tkazib yuboriladi.
pub fn encode_codec8(records: &[AvlRecord]) -> Vec<u8> {
    let mut data = vec![CODEC_8, records.len() as u8];
    for rec in records {
        data.extend_from_slice(&rec.timestamp_ms.to_be_bytes());
        data.push(rec.priority);
        data.extend_from_slice(&((rec.gps.longitude * 10_000_000.0).round() as i32).to_be_bytes());
        data.extend_from_slice(&((rec.gps.latitude * 10_000_000.0).round() as i32).to_be_bytes());
        data.extend_from_slice(&rec.gps.altitude.to_be_bytes());
        data.extend_from_slice(&rec.gps.angle.to_be_bytes());
        data.push(rec.gps.satellites);
        data.extend_from_slice(&rec.gps.speed.to_be_bytes());

        let ints: Vec<(u8, u64)> = rec
            .io
            .elements
            .iter()
            .filter_map(|e| match e.value {
                IoValue::Int(v) => Some((e.id as u8, v)),
                IoValue::Bytes(_) => None,
            })
            .collect();

        data.push(rec.io.event_id as u8);
        data.push(ints.len() as u8);
        for size in [1usize, 2, 4, 8] {
            let group: Vec<_> = ints.iter().filter(|(_, v)| int_size(*v) == size).collect();
            data.push(group.len() as u8);
            for (id, v) in group {
                data.push(*id);
                data.extend_from_slice(&v.to_be_bytes()[8 - size..]);
            }
        }
    }
    data.push(records.len() as u8);
    frame::wrap(&data)
}

fn int_size(v: u64) -> usize {
    match v {
        0..=0xFF => 1,
        0x100..=0xFFFF => 2,
        0x1_0000..=0xFFFF_FFFF => 4,
        _ => 8,
    }
}

pub fn to_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02X}")).collect()
}

pub fn from_hex(s: &str) -> Option<Vec<u8>> {
    let s: String = s.chars().filter(|c| !c.is_whitespace()).collect();
    if !s.len().is_multiple_of(2) {
        return None;
    }
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).ok())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crc::crc16_ibm;

    // Teltonika hujjatidagi Codec 8 misoli.
    const CODEC8_HEX: &str = "000000000000003608010000016B40D8EA30010000000000000000000000000000000105021503010101425E0F01F10000601A014E0000000000000000010000C7CF";

    // Teltonika hujjatidagi Codec 8 Extended misoli.
    const CODEC8E_HEX: &str = "000000000000004A8E010000016B412CEE000100000000000000000000000000000000010005000100010100010011001D00010010015E2C880002000B000000003544C87A000E000000001DD7E06A00000100002994";

    #[test]
    fn encode_round_trip() {
        // Encoder qiymatlarni o'lchami bo'yicha qayta guruhlaydi, shuning uchun
        // elementlar tartibi o'zgarishi mumkin - ID bo'yicha saralab solishtiramiz.
        let sorted = |mut p: AvlPacket| {
            for rec in &mut p.records {
                rec.io.elements.sort_by_key(|e| e.id);
            }
            p
        };
        let original = parse_packet(&from_hex(CODEC8_HEX).unwrap()).unwrap();
        let encoded = encode_codec8(&original.records);
        assert_eq!(sorted(parse_packet(&encoded).unwrap()), sorted(original));
    }

    #[test]
    fn crc_matches_codec8_sample() {
        let bytes = from_hex(CODEC8_HEX).unwrap();
        let data = &bytes[HEADER_LEN..bytes.len() - CRC_LEN];
        assert_eq!(crc16_ibm(data), 0xC7CF);
    }

    #[test]
    fn parses_codec8() {
        let packet = parse_packet(&from_hex(CODEC8_HEX).unwrap()).unwrap();
        assert_eq!(packet.codec, CODEC_8);
        assert_eq!(packet.records.len(), 1);

        let rec = &packet.records[0];
        assert_eq!(rec.timestamp_ms, 0x0000016B40D8EA30);
        assert_eq!(rec.priority, 1);
        assert_eq!(rec.io.event_id, 1);
        assert_eq!(rec.io.total, 5);
        assert_eq!(rec.io.elements.len(), 5);
        assert_eq!(
            rec.io.elements[0],
            IoElement {
                id: 0x15,
                value: IoValue::Int(3)
            }
        );
        assert_eq!(
            rec.io.elements[2],
            IoElement {
                id: 0x42,
                value: IoValue::Int(0x5E0F)
            }
        );
        assert_eq!(
            rec.io.elements[4],
            IoElement {
                id: 0x4E,
                value: IoValue::Int(0)
            }
        );

        assert_eq!(ack(&packet), [0, 0, 0, 1]);
    }

    #[test]
    fn parses_codec8e() {
        let packet = parse_packet(&from_hex(CODEC8E_HEX).unwrap()).unwrap();
        assert_eq!(packet.codec, CODEC_8E);
        assert_eq!(packet.records.len(), 1);

        let io = &packet.records[0].io;
        assert_eq!(io.total, 5);
        assert_eq!(io.elements.len(), 5);
        assert_eq!(
            io.elements[0],
            IoElement {
                id: 1,
                value: IoValue::Int(1)
            }
        );
        assert_eq!(
            io.elements[1],
            IoElement {
                id: 0x11,
                value: IoValue::Int(0x1D)
            }
        );
        assert_eq!(
            io.elements[2],
            IoElement {
                id: 0x10,
                value: IoValue::Int(0x015E2C88)
            }
        );
        assert_eq!(
            io.elements[3],
            IoElement {
                id: 0x0B,
                value: IoValue::Int(0x3544C87A)
            }
        );
        assert_eq!(
            io.elements[4],
            IoElement {
                id: 0x0E,
                value: IoValue::Int(0x1DD7E06A)
            }
        );
    }

    #[test]
    fn rejects_bad_crc() {
        let mut bytes = from_hex(CODEC8_HEX).unwrap();
        let last = bytes.len() - 1;
        bytes[last] ^= 0xFF;
        assert!(matches!(
            parse_packet(&bytes),
            Err(ParseError::CrcMismatch { .. })
        ));
    }

    #[test]
    fn rejects_bad_preamble() {
        let mut bytes = from_hex(CODEC8_HEX).unwrap();
        bytes[0] = 1;
        assert_eq!(parse_packet(&bytes), Err(ParseError::InvalidPreamble));
    }

    #[test]
    fn rejects_truncated_packet() {
        let bytes = from_hex(CODEC8_HEX).unwrap();
        assert!(matches!(
            parse_packet(&bytes[..bytes.len() - 5]),
            Err(ParseError::LengthMismatch { .. })
        ));
    }
}
