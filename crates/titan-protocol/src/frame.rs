//! Packet framing: `length (VarInt) | id (VarInt) | body`.
//!
//! This is the uncompressed format. Titan does not enable compression yet.

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

use crate::error::{ProtocolError, Result};
use crate::packet::{Decode, Encode, Packet};
use crate::reader::Reader;
use crate::varint;

/// The length prefix is at most three bytes, capping a frame at 2^21 - 1.
const MAX_LENGTH_PREFIX_BYTES: usize = 3;
pub const MAX_FRAME_LEN: usize = (1 << 21) - 1;

/// One framed packet: its ID and the still-undecoded body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawPacket {
    pub id: i32,
    pub body: Vec<u8>,
}

impl RawPacket {
    /// Decodes the body as `P`, rejecting leftover bytes.
    pub fn decode<P: Decode>(&self) -> Result<P> {
        let mut r = Reader::new(&self.body);
        let packet = P::decode(&mut r)?;
        r.finish()?;
        Ok(packet)
    }
}

impl RawPacket {
    /// Decodes the start of the body as `P` and ignores anything after it.
    ///
    /// For packets whose trailing data the server deliberately does not
    /// interpret, such as the data components of an item stack.
    pub fn decode_prefix<P: Decode>(&self) -> Result<P> {
        P::decode(&mut Reader::new(&self.body))
    }
}

/// Reads one frame from `r`.
pub async fn read_packet<R: AsyncRead + Unpin>(r: &mut R) -> Result<RawPacket> {
    let len = varint::read_async(r, MAX_LENGTH_PREFIX_BYTES).await?;
    let len = usize::try_from(len)
        .ok()
        .filter(|&l| l > 0)
        .ok_or(ProtocolError::InvalidPacketLength(len))?;
    if len > MAX_FRAME_LEN {
        return Err(ProtocolError::PacketTooLarge { len, max: MAX_FRAME_LEN });
    }

    // Bounded by MAX_FRAME_LEN, so this allocation cannot be abused.
    let mut frame = vec![0u8; len];
    r.read_exact(&mut frame).await?;

    let mut slice = frame.as_slice();
    let id = varint::read(&mut slice)?;
    let body = slice.to_vec();
    Ok(RawPacket { id, body })
}

/// Appends a complete frame (length, ID, body) to `out`.
///
/// Building several frames into one buffer lets a burst of packets go out in a
/// single write.
pub fn encode_frame(out: &mut Vec<u8>, id: i32, body: &[u8]) -> Result<()> {
    let len = varint::encoded_len(id) + body.len();
    if len > MAX_FRAME_LEN {
        return Err(ProtocolError::PacketTooLarge { len, max: MAX_FRAME_LEN });
    }
    out.reserve(varint::MAX_LEN * 2 + body.len());
    varint::write(out, len as i32);
    varint::write(out, id);
    out.extend_from_slice(body);
    Ok(())
}

/// Appends a typed packet's frame to `out`.
pub fn encode_typed<P: Packet + Encode>(out: &mut Vec<u8>, packet: &P) -> Result<()> {
    let mut body = Vec::new();
    packet.encode(&mut body);
    encode_frame(out, P::ID, &body)
}

/// Writes a frame with the given ID and pre-encoded body.
pub async fn write_packet<W: AsyncWrite + Unpin>(w: &mut W, id: i32, body: &[u8]) -> Result<()> {
    let mut out = Vec::new();
    encode_frame(&mut out, id, body)?;
    w.write_all(&out).await?;
    Ok(())
}

/// Encodes and writes a typed packet.
pub async fn write_typed<W, P>(w: &mut W, packet: &P) -> Result<()>
where
    W: AsyncWrite + Unpin,
    P: Packet + Encode,
{
    let mut body = Vec::new();
    packet.encode(&mut body);
    write_packet(w, P::ID, &body).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn frame_round_trip() {
        let mut wire = Vec::new();
        write_packet(&mut wire, 0x21, b"hello").await.unwrap();
        // length = 1 (id) + 5 (body)
        assert_eq!(&wire[..2], &[6, 0x21]);

        let packet = read_packet(&mut wire.as_slice()).await.unwrap();
        assert_eq!(packet, RawPacket { id: 0x21, body: b"hello".to_vec() });
    }

    #[tokio::test]
    async fn empty_body_is_valid() {
        let mut wire = Vec::new();
        write_packet(&mut wire, 0, &[]).await.unwrap();
        assert_eq!(wire, [1, 0]);
        let packet = read_packet(&mut wire.as_slice()).await.unwrap();
        assert!(packet.body.is_empty());
    }

    #[tokio::test]
    async fn rejects_zero_and_oversized_lengths() {
        assert!(matches!(
            read_packet(&mut &[0u8][..]).await,
            Err(ProtocolError::InvalidPacketLength(0))
        ));
        // Four-byte length prefix is never valid.
        assert!(matches!(
            read_packet(&mut &[0x80, 0x80, 0x80, 0x01][..]).await,
            Err(ProtocolError::VarIntTooLong)
        ));
    }

    #[tokio::test]
    async fn truncated_frame_is_a_disconnect() {
        // Promises 10 bytes, delivers 2.
        let err = read_packet(&mut &[10u8, 1, 2][..]).await.unwrap_err();
        assert!(err.is_disconnect());
    }

    #[tokio::test]
    async fn typed_decode_rejects_trailing_bytes() {
        struct Byte(u8);
        impl Decode for Byte {
            fn decode(r: &mut Reader<'_>) -> Result<Self> {
                Ok(Byte(r.read_u8()?))
            }
        }
        let ok = RawPacket { id: 0, body: vec![9] };
        assert_eq!(ok.decode::<Byte>().unwrap().0, 9);
        let extra = RawPacket { id: 0, body: vec![9, 9] };
        assert!(matches!(extra.decode::<Byte>(), Err(ProtocolError::TrailingBytes(1))));
    }
}
