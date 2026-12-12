//! Packet definitions, grouped by connection state.
//!
//! Packet IDs follow protocol version [`crate::PROTOCOL_VERSION`].

pub mod configuration;
pub mod handshake;
pub mod login;
pub mod play;
pub mod status;
