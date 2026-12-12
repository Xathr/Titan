//! Wire-level building blocks for the Minecraft: Java Edition protocol.
//!
//! This crate knows how bytes are laid out on the wire (VarInts, strings,
//! framing) but nothing about how a server behaves. It performs no logging and
//! owns no sockets, which keeps it easy to test and reuse.

pub mod error;
pub mod frame;
pub mod packet;
pub mod reader;
pub mod state;
pub mod varint;
pub mod writer;

pub use error::{ProtocolError, Result};
pub use frame::{RawPacket, read_packet, write_packet, write_typed};
pub use packet::{Decode, Encode, Packet};
pub use reader::Reader;
pub use state::State;
pub use writer::WriteExt;
