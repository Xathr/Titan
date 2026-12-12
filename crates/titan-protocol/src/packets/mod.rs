//! Packet definitions, grouped by connection state.
//!
//! Packet IDs follow protocol version [`crate::PROTOCOL_VERSION`].

pub mod handshake;
pub mod status;
