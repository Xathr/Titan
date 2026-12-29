//! Packet compression.
//!
//! Once compression is on, every frame is `length | data length | data`. The
//! data length is 0 when the packet is below the threshold and sent as is;
//! otherwise it is the size of the packet (ID and body) before it was
//! compressed with zlib.
//!
//! [`FrameWriter`] sits between the connection and the socket. Code that
//! writes frames does not need to know about compression: it writes ordinary
//! frames, and the writer re-frames them.

use std::io::{self, Read, Write};
use std::pin::Pin;
use std::task::{Context, Poll, ready};

use flate2::Compression;
use flate2::read::ZlibDecoder;
use flate2::write::ZlibEncoder;
use tokio::io::AsyncWrite;

use crate::crypto::Encrypt;
use crate::error::{ProtocolError, Result};
use crate::varint;

/// The most a compressed packet may expand to, as in vanilla.
pub const MAX_UNCOMPRESSED: usize = 8 * 1024 * 1024;

/// Decompresses `data`, which must expand to exactly `size` bytes.
pub fn inflate(data: &[u8], size: i32) -> Result<Vec<u8>> {
    let size = usize::try_from(size).map_err(|_| ProtocolError::NegativeLength(size))?;
    if size > MAX_UNCOMPRESSED {
        return Err(ProtocolError::PacketTooLarge { len: size, max: MAX_UNCOMPRESSED });
    }
    let mut out = Vec::with_capacity(size);
    // Reading one byte past the claimed size catches a lying length without
    // letting a bomb allocate more than that.
    ZlibDecoder::new(data).take(size as u64 + 1).read_to_end(&mut out)?;
    if out.len() != size {
        return Err(ProtocolError::InvalidValue { what: "uncompressed size", value: size as i32 });
    }
    Ok(out)
}

/// Rewrites one plain frame (`id + body`) in the compressed layout.
fn compress_frame(out: &mut Vec<u8>, packet: &[u8], threshold: i32) {
    if packet.len() < threshold as usize {
        varint::write(out, (packet.len() + 1) as i32);
        out.push(0);
        out.extend_from_slice(packet);
        return;
    }
    let data = deflated(packet);
    let size = packet.len() as i32;
    varint::write(out, (varint::encoded_len(size) + data.len()) as i32);
    varint::write(out, size);
    out.extend_from_slice(&data);
}

/// Packets this long or longer (chunks, mostly) are kept compressed for a
/// while, so players near one another cost one compression, not one each.
const SHARED_FROM: usize = 2048;
const SHARED_KEPT: usize = 256;

/// `packet` compressed, from the shared store when it was compressed lately.
fn deflated(packet: &[u8]) -> std::sync::Arc<[u8]> {
    use std::collections::HashMap;
    use std::hash::{Hash, Hasher};
    use std::sync::{Arc, Mutex, OnceLock};
    let compress = || -> Arc<[u8]> {
        let mut encoder = ZlibEncoder::new(Vec::new(), Compression::fast());
        encoder.write_all(packet).expect("writing to a Vec cannot fail");
        encoder.finish().expect("writing to a Vec cannot fail").into()
    };
    if packet.len() < SHARED_FROM {
        return compress();
    }
    // Two independent 64-bit hashes and the length: a mix-up is out of the question.
    let hash = |salt: u64| {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        salt.hash(&mut h);
        packet.hash(&mut h);
        h.finish()
    };
    let key = (hash(0x5157_4e41_5449_5431), hash(0x7469_7461_6e21_2121), packet.len());
    type Store = Mutex<HashMap<(u64, u64, usize), Arc<[u8]>>>;
    static KEPT: OnceLock<Store> = OnceLock::new();
    let kept = KEPT.get_or_init(Default::default);
    if let Some(found) = kept.lock().unwrap_or_else(|e| e.into_inner()).get(&key) {
        return found.clone();
    }
    let made = compress();
    let mut kept = kept.lock().unwrap_or_else(|e| e.into_inner());
    if kept.len() >= SHARED_KEPT {
        kept.clear();
    }
    kept.insert(key, made.clone());
    made
}

/// An [`AsyncWrite`] that turns plain frames into compressed ones once
/// [`enable`](Self::enable) has been called, and encrypts the stream once
/// [`enable_encryption`](Self::enable_encryption) has. Until then it passes
/// bytes through.
pub struct FrameWriter<W> {
    inner: W,
    threshold: Option<i32>,
    encrypt: Option<Encrypt>,
    /// Plain bytes that do not yet make a whole frame.
    input: Vec<u8>,
    /// Compressed bytes waiting for the socket.
    out: Vec<u8>,
    out_pos: usize,
    /// Bytes of the current write already taken but not yet fully sent.
    owed: Option<usize>,
    /// Who faces the player, where that is not this writer.
    terms: Option<std::sync::Arc<crate::terms::Terms>>,
}

impl<W> FrameWriter<W> {
    pub fn new(inner: W) -> Self {
        Self { inner, threshold: None, encrypt: None, input: Vec::new(), out: Vec::new(), out_pos: 0, owed: None, terms: None }
    }

    /// A writer on the server's side of a connection in two halves: what goes is plain, and the
    /// other half is told what is agreed on with the player.
    pub fn facing(inner: W, terms: std::sync::Arc<crate::terms::Terms>) -> Self {
        Self { terms: Some(terms), ..Self::new(inner) }
    }

    /// Compresses everything written from now on.
    pub fn enable(&mut self, threshold: i32) {
        if let Some(terms) = &self.terms {
            return terms.compress(threshold);
        }
        self.threshold = Some(threshold);
    }

    /// Encrypts everything written from now on. Anything already written
    /// should have been flushed first.
    pub fn enable_encryption(&mut self, cipher: Encrypt) {
        if let Some(terms) = &self.terms {
            return terms.encrypt(cipher);
        }
        self.encrypt = Some(cipher);
    }

    /// Moves every complete frame from `input` to `out`.
    fn convert(&mut self, threshold: i32) -> io::Result<()> {
        let mut start = 0;
        loop {
            let mut rest = &self.input[start..];
            let before = rest.len();
            let Ok(len) = varint::read(&mut rest) else { break };
            let len = usize::try_from(len)
                .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "negative frame length"))?;
            if rest.len() < len {
                break;
            }
            let prefix = before - rest.len();
            compress_frame(&mut self.out, &rest[..len], threshold);
            start += prefix + len;
        }
        self.input.drain(..start);
        Ok(())
    }
}

impl<W: AsyncWrite + Unpin> FrameWriter<W> {
    fn drain(&mut self, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        while self.out_pos < self.out.len() {
            let n = ready!(Pin::new(&mut self.inner).poll_write(cx, &self.out[self.out_pos..]))?;
            if n == 0 {
                return Poll::Ready(Err(io::ErrorKind::WriteZero.into()));
            }
            self.out_pos += n;
        }
        self.out.clear();
        self.out_pos = 0;
        Poll::Ready(Ok(()))
    }
}

impl<W: AsyncWrite + Unpin> AsyncWrite for FrameWriter<W> {
    fn poll_write(self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &[u8]) -> Poll<io::Result<usize>> {
        let this = self.get_mut();
        if this.threshold.is_none() && this.encrypt.is_none() {
            return Pin::new(&mut this.inner).poll_write(cx, buf);
        }
        if let Some(n) = this.owed {
            // Called again for a write already taken: finish sending it.
            ready!(this.drain(cx))?;
            this.owed = None;
            return Poll::Ready(Ok(n));
        }
        let from = this.out.len();
        match this.threshold {
            Some(threshold) => {
                this.input.extend_from_slice(buf);
                this.convert(threshold)?;
            }
            None => this.out.extend_from_slice(buf),
        }
        if let Some(cipher) = this.encrypt.as_mut() {
            cipher.apply(&mut this.out[from..]);
        }
        this.owed = Some(buf.len());
        match this.drain(cx) {
            Poll::Ready(result) => {
                this.owed = None;
                Poll::Ready(result.map(|()| buf.len()))
            }
            Poll::Pending => Poll::Pending,
        }
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        ready!(this.drain(cx))?;
        Pin::new(&mut this.inner).poll_flush(cx)
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        ready!(this.drain(cx))?;
        Pin::new(&mut this.inner).poll_shutdown(cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{FrameReader, RawPacket, write_packet};
    use tokio::io::AsyncWriteExt;

    async fn round_trip(threshold: i32, packets: &[(i32, Vec<u8>)], chunk: usize) -> Vec<RawPacket> {
        let mut plain = Vec::new();
        for (id, body) in packets {
            write_packet(&mut plain, *id, body).await.unwrap();
        }
        let mut writer = FrameWriter::new(Vec::new());
        writer.enable(threshold);
        // Deliver in awkward pieces: frames split across writes.
        for piece in plain.chunks(chunk) {
            writer.write_all(piece).await.unwrap();
        }
        writer.flush().await.unwrap();
        let wire = writer.inner;
        let mut reader = FrameReader::new(wire.as_slice());
        reader.enable_compression(threshold);
        let mut got = Vec::new();
        for _ in packets {
            got.push(reader.next_packet().await.unwrap());
        }
        got
    }

    #[tokio::test]
    async fn small_and_large_packets_survive() {
        let packets = vec![(1, b"hi".to_vec()), (2, vec![7; 5000]), (3, vec![]), (4, (0..=255u8).cycle().take(3000).collect())];
        for chunk in [1, 7, 4096, 100_000] {
            let got = round_trip(64, &packets, chunk).await;
            let want: Vec<RawPacket> = packets.iter().map(|(id, body)| RawPacket { id: *id, body: body.clone() }).collect();
            assert_eq!(got, want, "chunk size {chunk}");
        }
    }

    #[tokio::test]
    async fn only_packets_over_the_threshold_are_compressed() {
        let mut writer = FrameWriter::new(Vec::new());
        writer.enable(100);
        let mut plain = Vec::new();
        write_packet(&mut plain, 1, &[0; 10]).await.unwrap();
        write_packet(&mut plain, 2, &[0; 1000]).await.unwrap();
        writer.write_all(&plain).await.unwrap();
        let wire = writer.inner;
        // First frame: length 12, data length 0, then id and 10 bytes.
        assert_eq!(&wire[..3], &[12, 0, 1]);
        assert!(wire.len() < 100, "a thousand zeros compress to almost nothing: {}", wire.len());
    }

    #[tokio::test]
    async fn encryption_and_compression_stack() {
        let (enc, _) = crate::crypto::ciphers(&[3; 16], &[3; 16], &[3; 16], &[3; 16]);
        let (_, dec) = crate::crypto::ciphers(&[3; 16], &[3; 16], &[3; 16], &[3; 16]);
        let mut writer = FrameWriter::new(Vec::new());
        writer.enable(32);
        writer.enable_encryption(enc);
        let mut plain = Vec::new();
        write_packet(&mut plain, 5, &[9; 400]).await.unwrap();
        write_packet(&mut plain, 6, b"tiny").await.unwrap();
        for piece in plain.chunks(13) {
            writer.write_all(piece).await.unwrap();
        }
        let wire = writer.inner;
        assert!(!wire.windows(4).any(|w| w == b"tiny"), "nothing readable on the wire");
        let mut reader = FrameReader::new(wire.as_slice());
        reader.enable_compression(32);
        reader.enable_encryption(dec);
        assert_eq!(reader.next_packet().await.unwrap(), RawPacket { id: 5, body: vec![9; 400] });
        assert_eq!(reader.next_packet().await.unwrap(), RawPacket { id: 6, body: b"tiny".to_vec() });
    }

    #[tokio::test]
    async fn encryption_alone_covers_plain_frames() {
        let (enc, _) = crate::crypto::ciphers(&[4; 16], &[4; 16], &[4; 16], &[4; 16]);
        let (_, dec) = crate::crypto::ciphers(&[4; 16], &[4; 16], &[4; 16], &[4; 16]);
        let mut writer = FrameWriter::new(Vec::new());
        writer.enable_encryption(enc);
        let mut plain = Vec::new();
        write_packet(&mut plain, 1, b"secret").await.unwrap();
        writer.write_all(&plain).await.unwrap();
        let wire = writer.inner;
        assert!(!wire.windows(6).any(|w| w == b"secret"));
        let mut reader = FrameReader::new(wire.as_slice());
        reader.enable_encryption(dec);
        assert_eq!(reader.next_packet().await.unwrap().body, b"secret");
    }

    #[tokio::test]
    async fn passes_bytes_through_until_enabled() {
        let mut writer = FrameWriter::new(Vec::new());
        writer.write_all(&[3, 1, 2, 3]).await.unwrap();
        assert_eq!(writer.inner, vec![3, 1, 2, 3]);
    }

    #[test]
    fn inflate_rejects_a_lying_size_and_a_bomb() {
        let mut e = ZlibEncoder::new(Vec::new(), Compression::fast());
        e.write_all(&[9; 100]).unwrap();
        let data = e.finish().unwrap();
        assert_eq!(inflate(&data, 100).unwrap(), vec![9; 100]);
        assert!(inflate(&data, 50).is_err(), "claims less than it holds");
        assert!(inflate(&data, 200).is_err(), "claims more than it holds");
        assert!(inflate(&data, (MAX_UNCOMPRESSED + 1) as i32).is_err());
        assert!(inflate(&data, -1).is_err());
    }
}
