//! Variable-length integers as used throughout the protocol.
//!
//! Seven bits of payload per byte, least significant group first; the high
//! bit of each byte says whether another byte follows. Negative numbers use
//! their two's-complement `u32` form, so they always take five bytes.

use tokio::io::{AsyncRead, AsyncReadExt};

use crate::error::{ProtocolError, Result};

pub const MAX_LEN: usize = 5;

const SEGMENT: u32 = 0x7F;
const CONTINUE: u8 = 0x80;

/// Appends `value` to `out`.
pub fn write(out: &mut Vec<u8>, value: i32) {
    let mut v = value as u32;
    loop {
        if v & !SEGMENT == 0 {
            out.push(v as u8);
            return;
        }
        out.push((v & SEGMENT) as u8 | CONTINUE);
        v >>= 7;
    }
}

/// Appends a 64-bit VarLong (up to ten bytes), used for large counters.
pub fn write_long(out: &mut Vec<u8>, value: i64) {
    let mut v = value as u64;
    loop {
        if v & !0x7F == 0 {
            out.push(v as u8);
            return;
        }
        out.push((v & 0x7F) as u8 | CONTINUE);
        v >>= 7;
    }
}

/// Number of bytes `value` occupies when encoded.
pub fn encoded_len(value: i32) -> usize {
    let v = value as u32;
    match v {
        0..=0x7F => 1,
        0x80..=0x3FFF => 2,
        0x4000..=0x1F_FFFF => 3,
        0x20_0000..=0x0FFF_FFFF => 4,
        _ => 5,
    }
}

/// Reads a VarInt from the front of `buf`, advancing it.
pub fn read(buf: &mut &[u8]) -> Result<i32> {
    let mut value: u32 = 0;
    for i in 0..MAX_LEN {
        let (&byte, rest) = buf.split_first().ok_or(ProtocolError::UnexpectedEof)?;
        *buf = rest;
        value |= u32::from(byte & 0x7F) << (7 * i);
        if byte & CONTINUE == 0 {
            return Ok(value as i32);
        }
    }
    Err(ProtocolError::VarIntTooLong)
}

/// Reads a VarInt of at most `max_bytes` bytes from an async stream.
pub async fn read_async<R: AsyncRead + Unpin>(r: &mut R, max_bytes: usize) -> Result<i32> {
    debug_assert!((1..=MAX_LEN).contains(&max_bytes));
    let mut value: u32 = 0;
    for i in 0..max_bytes {
        let byte = r.read_u8().await?;
        value |= u32::from(byte & 0x7F) << (7 * i);
        if byte & CONTINUE == 0 {
            return Ok(value as i32);
        }
    }
    Err(ProtocolError::VarIntTooLong)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLES: &[(i32, &[u8])] = &[
        (0, &[0x00]),
        (1, &[0x01]),
        (2, &[0x02]),
        (127, &[0x7f]),
        (128, &[0x80, 0x01]),
        (255, &[0xff, 0x01]),
        (25565, &[0xdd, 0xc7, 0x01]),
        (2097151, &[0xff, 0xff, 0x7f]),
        (2147483647, &[0xff, 0xff, 0xff, 0xff, 0x07]),
        (-1, &[0xff, 0xff, 0xff, 0xff, 0x0f]),
        (-2147483648, &[0x80, 0x80, 0x80, 0x80, 0x08]),
    ];

    #[test]
    fn encodes_known_vectors() {
        for &(value, bytes) in SAMPLES {
            let mut out = Vec::new();
            write(&mut out, value);
            assert_eq!(out, bytes, "encoding {value}");
            assert_eq!(encoded_len(value), bytes.len(), "length of {value}");
        }
    }

    #[test]
    fn decodes_known_vectors() {
        for &(value, bytes) in SAMPLES {
            let mut slice = bytes;
            assert_eq!(read(&mut slice).unwrap(), value);
            assert!(slice.is_empty());
        }
    }

    #[test]
    fn varlong_known_vectors() {
        let enc = |v| {
            let mut out = Vec::new();
            write_long(&mut out, v);
            out
        };
        assert_eq!(enc(0), [0x00]);
        assert_eq!(enc(127), [0x7f]);
        assert_eq!(enc(128), [0x80, 0x01]);
        assert_eq!(enc(2147483647), [0xff, 0xff, 0xff, 0xff, 0x07]);
        assert_eq!(enc(-1), [0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x01]);
    }

    #[test]
    fn rejects_overlong_and_truncated() {
        assert!(matches!(
            read(&mut &[0x80, 0x80, 0x80, 0x80, 0x80, 0x01][..]),
            Err(ProtocolError::VarIntTooLong)
        ));
        assert!(matches!(read(&mut &[0x80][..]), Err(ProtocolError::UnexpectedEof)));
    }

    #[tokio::test]
    async fn async_read_respects_byte_limit() {
        let mut ok: &[u8] = &[0xff, 0xff, 0x7f];
        assert_eq!(read_async(&mut ok, 3).await.unwrap(), 2097151);
        let mut too_long: &[u8] = &[0x80, 0x80, 0x80, 0x01];
        assert!(matches!(
            read_async(&mut too_long, 3).await,
            Err(ProtocolError::VarIntTooLong)
        ));
    }
}
