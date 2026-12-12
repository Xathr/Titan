use crate::error::Result;
use crate::reader::Reader;

/// A packet with a fixed ID within its state and direction.
pub trait Packet {
    const ID: i32;
}

/// Serialises a packet body (without the ID).
pub trait Encode {
    fn encode(&self, out: &mut Vec<u8>);
}

/// Parses a packet body (without the ID).
pub trait Decode: Sized {
    fn decode(r: &mut Reader<'_>) -> Result<Self>;
}
