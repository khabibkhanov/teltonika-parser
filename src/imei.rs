// 1-vazifa: IMEI handshake paketini parse qilish.
//
// Teltonika qurilma TCP ulanishdan keyin birinchi bo'lib IMEI yuboradi:
//   [2 bayt: IMEI uzunligi, big-endian][N bayt: IMEI, ASCII]
//
// Misol (hex): 000F333536333037303432343431303133
//   000F            -> uzunlik = 15
//   3335...3133     -> "356307042441013"

use crate::error::ParseError;

pub fn parse_imei(bytes: &[u8]) -> Result<String, ParseError> {
    if bytes.len() < 2 {
        return Err(ParseError::TooShort);
    }

    let expected = u16::from_be_bytes([bytes[0], bytes[1]]) as usize;
    let imei = &bytes[2..];

    if imei.len() != expected {
        return Err(ParseError::LengthMismatch {
            expected,
            actual: imei.len(),
        });
    }

    if !imei.iter().all(u8::is_ascii_digit) {
        return Err(ParseError::InvalidImei);
    }

    String::from_utf8(imei.to_vec()).map_err(|_| ParseError::InvalidImei)
}

#[cfg(test)]
mod tests {
    use super::*;

    const HANDSHAKE: [u8; 17] = [
        0x00, 0x0F, 0x33, 0x35, 0x36, 0x33, 0x30, 0x37, 0x30, 0x34, 0x32, 0x34, 0x34, 0x31, 0x30,
        0x31, 0x33,
    ];

    #[test]
    fn parses_valid_imei() {
        assert_eq!(parse_imei(&HANDSHAKE), Ok("356307042441013".to_string()));
    }

    #[test]
    fn rejects_too_short() {
        assert_eq!(parse_imei(&[0x00]), Err(ParseError::TooShort));
    }

    #[test]
    fn rejects_length_mismatch() {
        assert_eq!(
            parse_imei(&HANDSHAKE[..10]),
            Err(ParseError::LengthMismatch {
                expected: 15,
                actual: 8
            })
        );
    }

    #[test]
    fn rejects_non_digit_imei() {
        let mut bad = HANDSHAKE;
        bad[5] = b'X';
        assert_eq!(parse_imei(&bad), Err(ParseError::InvalidImei));
    }
}
