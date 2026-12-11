use thiserror::Error;

#[derive(Debug, PartialEq, Error)]
pub enum ParseError {
    #[error("paket juda qisqa")]
    TooShort,
    #[error("uzunlik mos emas: kutilgan {expected}, haqiqiy {actual}")]
    LengthMismatch { expected: usize, actual: usize },
    #[error("IMEI noto'g'ri")]
    InvalidImei,
    #[error("ma'lumot kutilmaganda tugadi")]
    UnexpectedEof,
    #[error("preamble 0 emas")]
    InvalidPreamble,
    #[error("CRC xato: paketda {expected:#06x}, hisoblangan {actual:#06x}")]
    CrcMismatch { expected: u16, actual: u16 },
    #[error("qo'llab-quvvatlanmaydigan codec: {0:#04x}")]
    UnsupportedCodec(u8),
    #[error("yozuvlar soni mos emas: boshida {first}, oxirida {last}")]
    RecordCountMismatch { first: u8, last: u8 },
}
