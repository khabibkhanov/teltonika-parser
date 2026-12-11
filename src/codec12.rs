// Codec 12: server va qurilma o'rtasida matnli buyruqlar (GPRS orqali).
//
// Data qismi:
//   [codec id = 0x0C][buyruqlar soni = 1][turi: 0x05 buyruq / 0x06 javob]
//   [4 bayt matn uzunligi][matn, ASCII][buyruqlar soni = 1]
// Data frame::wrap bilan o'raladi (preamble, uzunlik, CRC).

use crate::error::ParseError;
use crate::frame;
use crate::reader::Reader;

pub const CODEC_12: u8 = 0x0C;
pub const TYPE_COMMAND: u8 = 0x05;
pub const TYPE_RESPONSE: u8 = 0x06;

#[derive(Debug, PartialEq)]
pub struct Message {
    pub kind: u8,
    pub text: String,
}

/// Server -> qurilma buyruq paketi.
pub fn encode_command(command: &str) -> Vec<u8> {
    encode(TYPE_COMMAND, command)
}

/// Qurilma -> server javob paketi (simulyator uchun).
pub fn encode_response(text: &str) -> Vec<u8> {
    encode(TYPE_RESPONSE, text)
}

fn encode(kind: u8, text: &str) -> Vec<u8> {
    let mut data = Vec::with_capacity(8 + text.len());
    data.extend_from_slice(&[CODEC_12, 0x01, kind]);
    data.extend_from_slice(&(text.len() as u32).to_be_bytes());
    data.extend_from_slice(text.as_bytes());
    data.push(0x01);
    frame::wrap(&data)
}

pub fn parse(bytes: &[u8]) -> Result<Message, ParseError> {
    let data = frame::unwrap(bytes)?;
    let mut r = Reader::new(data);

    let codec = r.u8()?;
    if codec != CODEC_12 {
        return Err(ParseError::UnsupportedCodec(codec));
    }

    let first = r.u8()?;
    let kind = r.u8()?;
    let len = r.u32()? as usize;
    let text = String::from_utf8_lossy(r.bytes(len)?).into_owned();
    let last = r.u8()?;

    if first != last {
        return Err(ParseError::RecordCountMismatch { first, last });
    }
    if r.remaining() != 0 {
        return Err(ParseError::LengthMismatch {
            expected: data.len() - r.remaining(),
            actual: data.len(),
        });
    }

    Ok(Message { kind, text })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::avl::{from_hex, to_hex};

    // Teltonika hujjatidagi "getinfo" buyrug'i misoli.
    const GETINFO_HEX: &str = "000000000000000F0C010500000007676574696E666F0100004312";

    #[test]
    fn encodes_getinfo_like_docs() {
        assert_eq!(to_hex(&encode_command("getinfo")), GETINFO_HEX);
    }

    #[test]
    fn parses_command() {
        let msg = parse(&from_hex(GETINFO_HEX).unwrap()).unwrap();
        assert_eq!(
            msg,
            Message {
                kind: TYPE_COMMAND,
                text: "getinfo".into()
            }
        );
    }

    #[test]
    fn response_round_trip() {
        let text = "INI:2019/7/22 7:22 RTC:2019/7/22 7:53";
        let msg = parse(&encode_response(text)).unwrap();
        assert_eq!(
            msg,
            Message {
                kind: TYPE_RESPONSE,
                text: text.into()
            }
        );
    }

    #[test]
    fn rejects_avl_codec() {
        let avl = frame::wrap(&[0x08, 0x00, 0x00]);
        assert_eq!(parse(&avl), Err(ParseError::UnsupportedCodec(0x08)));
    }
}
