use crate::packet::{Encode, Packet};
use crate::text;

/// Clientbound, Play state, ID 0x20.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlayDisconnect {
    pub reason: String,
}

impl Packet for PlayDisconnect {
    const ID: i32 = 0x20;
}

impl Encode for PlayDisconnect {
    fn encode(&self, out: &mut Vec<u8>) {
        text::write_plain_nbt(out, &self.reason);
    }
}
