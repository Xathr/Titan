use crate::packet::{Encode, Packet};
use crate::text;

/// Clientbound, Configuration state, ID 0x02.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigDisconnect {
    pub reason: String,
}

impl Packet for ConfigDisconnect {
    const ID: i32 = 0x02;
}

impl Encode for ConfigDisconnect {
    fn encode(&self, out: &mut Vec<u8>) {
        text::write_plain_nbt(out, &self.reason);
    }
}

/// Serverbound, Configuration state, ID 0x00 (Client Information).
///
/// Titan does not need its contents yet, so only the ID is exposed.
pub const CLIENT_INFORMATION_ID: i32 = 0x00;
