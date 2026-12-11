// Teltonika TCP freymi (AVL va Codec 12 uchun umumiy):
//   [4 bayt preamble = 0][4 bayt data uzunligi][data][4 bayt CRC-16]
// CRC faqat data qismi bo'yicha hisoblanadi.

use crate::crc::crc16_ibm;
use crate::error::ParseError;

/// Preamble (4) + data uzunligi (4).
pub const HEADER_LEN: usize = 8;
/// Oxiridagi CRC maydoni.
pub const CRC_LEN: usize = 4;

/// Freym boshidagi 8 baytdan data uzunligini o'qiydi.
/// TCP stream'dan qancha bayt kutishni bilish uchun kerak.
pub fn read_data_length(header: &[u8; HEADER_LEN]) -> Result<usize, ParseError> {
    if header[..4] != [0, 0, 0, 0] {
        return Err(ParseError::InvalidPreamble);
    }
    Ok(u32::from_be_bytes([header[4], header[5], header[6], header[7]]) as usize)
}

/// To'liq freymni tekshiradi (preamble, uzunlik, CRC) va data qismini qaytaradi.
pub fn unwrap(bytes: &[u8]) -> Result<&[u8], ParseError> {
    if bytes.len() < HEADER_LEN + CRC_LEN {
        return Err(ParseError::TooShort);
    }

    let header: &[u8; HEADER_LEN] = bytes[..HEADER_LEN]
        .try_into()
        .expect("uzunlik tekshirilgan");
    let data_len = read_data_length(header)?;

    let expected_total = HEADER_LEN + data_len + CRC_LEN;
    if bytes.len() != expected_total {
        return Err(ParseError::LengthMismatch {
            expected: expected_total,
            actual: bytes.len(),
        });
    }

    let data = &bytes[HEADER_LEN..HEADER_LEN + data_len];
    let crc_field = &bytes[HEADER_LEN + data_len..];
    let expected_crc =
        u32::from_be_bytes([crc_field[0], crc_field[1], crc_field[2], crc_field[3]]) as u16;
    let actual_crc = crc16_ibm(data);
    if expected_crc != actual_crc {
        return Err(ParseError::CrcMismatch {
            expected: expected_crc,
            actual: actual_crc,
        });
    }

    Ok(data)
}

/// Data qismini to'liq freymga o'raydi (preamble, uzunlik, CRC).
pub fn wrap(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(HEADER_LEN + data.len() + CRC_LEN);
    out.extend_from_slice(&[0, 0, 0, 0]);
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(data);
    out.extend_from_slice(&(crc16_ibm(data) as u32).to_be_bytes());
    out
}

/// Freymdagi codec ID (data'ning birinchi bayti).
pub fn codec_id(bytes: &[u8]) -> Option<u8> {
    bytes.get(HEADER_LEN).copied()
}
