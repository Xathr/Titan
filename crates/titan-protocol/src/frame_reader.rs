//! A buffered, cancellation-safe packet reader.
//!
//! [`read_packet`](crate::read_packet) reads straight from the stream, so
//! dropping its future part-way through a frame loses the bytes already
//! consumed. That makes it unusable inside `select!`. `FrameReader` keeps
//! partially received data in its own buffer instead, so
//! [`FrameReader::next_packet`] can be cancelled at any await point without
//! corrupting the stream. It also serves several small packets from a single
//! `read` call.

use tokio::io::{AsyncRead, AsyncReadExt};

use crate::error::{ProtocolError, Result};
use crate::frame::{MAX_FRAME_LEN, RawPacket};
use crate::varint;

const INITIAL_CAPACITY: usize = 512;
/// Buffers that grew beyond this are shrunk again once drained, so one large
/// packet does not pin memory for the rest of the connection.
const SHRINK_ABOVE: usize = 16 * 1024;

pub struct FrameReader<R> {
    reader: R,
    buf: Vec<u8>,
    /// Start of the unconsumed bytes in `buf`.
    pos: usize,
    /// Compression threshold once enabled; frames then carry a data length.
    compression: Option<i32>,
    decrypt: Option<crate::crypto::Decrypt>,
    /// Who faces the player, where that is not this reader.
    terms: Option<std::sync::Arc<crate::terms::Terms>>,
}

impl<R: AsyncRead + Unpin> FrameReader<R> {
    pub fn new(reader: R) -> Self {
        Self { reader, buf: Vec::with_capacity(INITIAL_CAPACITY), pos: 0, compression: None, decrypt: None, terms: None }
    }

    /// A reader on the server's side of a connection in two halves: what comes is plain, and
    /// the other half is told what is agreed on with the player.
    pub fn facing(reader: R, terms: std::sync::Arc<crate::terms::Terms>) -> Self {
        Self { terms: Some(terms), ..Self::new(reader) }
    }

    /// Whether compression is not to be agreed on.
    pub fn stays_plain(&self) -> bool {
        self.terms.as_ref().is_some_and(|t| t.plain.load(std::sync::atomic::Ordering::Relaxed))
    }

    /// Decrypts everything received from now on, including bytes that have
    /// already arrived but not been used yet.
    pub fn enable_encryption(&mut self, mut cipher: crate::crypto::Decrypt) {
        if let Some(terms) = &self.terms {
            return terms.decrypt(cipher);
        }
        cipher.apply(&mut self.buf[self.pos..]);
        self.decrypt = Some(cipher);
    }

    /// Expects the compressed frame layout from the next packet on.
    pub fn enable_compression(&mut self, threshold: i32) {
        if let Some(terms) = &self.terms {
            return terms.expect_compressed(threshold);
        }
        self.compression = Some(threshold);
    }

    /// Reads the next packet. Cancel-safe.
    pub async fn next_packet(&mut self) -> Result<RawPacket> {
        loop {
            if let Some(packet) = self.try_parse()? {
                return Ok(packet);
            }
            if let Some(terms) = &self.terms {
                terms.want();
            }
            self.make_room();
            let n = self.reader.read_buf(&mut self.buf).await?;
            if n == 0 {
                return Err(ProtocolError::Io(std::io::ErrorKind::UnexpectedEof.into()));
            }
            if let Some(cipher) = self.decrypt.as_mut() {
                let start = self.buf.len() - n;
                cipher.apply(&mut self.buf[start..]);
            }
        }
    }

    fn make_room(&mut self) {
        if self.pos == self.buf.len() {
            self.buf.clear();
            self.pos = 0;
            if self.buf.capacity() > SHRINK_ABOVE {
                self.buf.shrink_to(INITIAL_CAPACITY);
            }
        } else if self.pos > INITIAL_CAPACITY {
            self.buf.drain(..self.pos);
            self.pos = 0;
        }
        self.buf.reserve(INITIAL_CAPACITY);
    }

    /// Extracts one complete frame from the buffer, if there is one.
    fn try_parse(&mut self) -> Result<Option<RawPacket>> {
        let mut avail = &self.buf[self.pos..];
        let before = avail.len();

        // Length prefix: at most three bytes.
        let len = match peek_length(&mut avail)? {
            Some(len) => len,
            None => return Ok(None),
        };
        let prefix = before - avail.len();
        let len = usize::try_from(len)
            .ok()
            .filter(|&l| l > 0)
            .ok_or(ProtocolError::InvalidPacketLength(len))?;
        if len > MAX_FRAME_LEN {
            return Err(ProtocolError::PacketTooLarge { len, max: MAX_FRAME_LEN });
        }
        if avail.len() < len {
            // Make sure the next read has room for the rest of this frame.
            self.buf.reserve(prefix + len - before);
            return Ok(None);
        }

        let mut frame = &avail[..len];
        let packet = if self.compression.is_some() {
            let size = varint::read(&mut frame)?;
            if size == 0 {
                let id = varint::read(&mut frame)?;
                RawPacket { id, body: frame.to_vec() }
            } else {
                let inflated = crate::compress::inflate(frame, size)?;
                let mut slice = inflated.as_slice();
                let id = varint::read(&mut slice)?;
                RawPacket { id, body: slice.to_vec() }
            }
        } else {
            let id = varint::read(&mut frame)?;
            RawPacket { id, body: frame.to_vec() }
        };
        self.pos += prefix + len;
        Ok(Some(packet))
    }
}

/// Reads a length prefix of up to three bytes; `None` if more bytes are needed.
fn peek_length(buf: &mut &[u8]) -> Result<Option<i32>> {
    let mut value: u32 = 0;
    for i in 0..3 {
        let Some((&byte, rest)) = buf.split_first() else { return Ok(None) };
        *buf = rest;
        value |= u32::from(byte & 0x7F) << (7 * i);
        if byte & 0x80 == 0 {
            return Ok(Some(value as i32));
        }
    }
    Err(ProtocolError::VarIntTooLong)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::write_packet;
    use tokio::io::{AsyncWriteExt, duplex};

    #[tokio::test]
    async fn several_packets_from_one_chunk() {
        let mut wire = Vec::new();
        write_packet(&mut wire, 1, b"abc").await.unwrap();
        write_packet(&mut wire, 2, b"").await.unwrap();
        write_packet(&mut wire, 3, &[7; 300]).await.unwrap();
        let mut r = FrameReader::new(wire.as_slice());
        assert_eq!(r.next_packet().await.unwrap(), RawPacket { id: 1, body: b"abc".to_vec() });
        assert_eq!(r.next_packet().await.unwrap(), RawPacket { id: 2, body: vec![] });
        assert_eq!(r.next_packet().await.unwrap().body.len(), 300);
        assert!(r.next_packet().await.unwrap_err().is_disconnect());
    }

    #[tokio::test]
    async fn survives_byte_by_byte_delivery_and_cancellation() {
        let mut wire = Vec::new();
        write_packet(&mut wire, 9, &[1, 2, 3, 4, 5]).await.unwrap();
        let (mut tx, rx) = duplex(64);
        let mut r = FrameReader::new(rx);

        for &byte in &wire[..wire.len() - 1] {
            tx.write_all(&[byte]).await.unwrap();
            // Poll and abandon the read after each byte, as `select!` would.
            let cancelled =
                tokio::time::timeout(std::time::Duration::from_millis(5), r.next_packet()).await;
            assert!(cancelled.is_err());
        }
        tx.write_all(&wire[wire.len() - 1..]).await.unwrap();
        let packet = r.next_packet().await.unwrap();
        assert_eq!(packet, RawPacket { id: 9, body: vec![1, 2, 3, 4, 5] });
    }

    #[tokio::test]
    async fn rejects_bad_prefixes() {
        let mut r = FrameReader::new(&[0u8][..]);
        assert!(matches!(r.next_packet().await, Err(ProtocolError::InvalidPacketLength(0))));
        let mut r = FrameReader::new(&[0x80u8, 0x80, 0x80, 0x01][..]);
        assert!(matches!(r.next_packet().await, Err(ProtocolError::VarIntTooLong)));
    }
}
