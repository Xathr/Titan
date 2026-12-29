//! Wire-level building blocks for the Minecraft: Java Edition protocol.
//!
//! This crate knows how bytes are laid out on the wire (VarInts, strings,
//! framing) but nothing about how a server behaves. It performs no logging and
//! owns no sockets, which keeps it easy to test and reuse.

pub mod banner;
pub mod compress;
pub mod crypto;
pub mod error;
pub mod forwarding;
pub mod frame;
pub mod frame_reader;
pub mod legacy;
pub mod packet;
pub mod packets;
pub mod reader;
pub mod session;
pub mod state;
pub mod terms;
pub mod text;
pub mod varint;
pub mod writer;

/// Protocol version spoken by this build (Minecraft 26.4.1).
pub const PROTOCOL_VERSION: i32 = 779;
/// Human-readable game version matching [`PROTOCOL_VERSION`].
pub const GAME_VERSION: &str = "26.4.1";

pub use error::{ProtocolError, Result};
pub use frame::{
    RawPacket, encode_frame, encode_typed, read_packet, write_packet, write_typed,
};
pub use compress::FrameWriter;
pub use frame_reader::FrameReader;
pub use packet::{Decode, Encode, Packet};
pub use reader::Reader;
pub use state::State;
pub use writer::WriteExt;
