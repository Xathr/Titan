use uuid::Uuid;

use crate::error::Result;
use crate::packet::{Decode, Encode, Packet};
use crate::reader::Reader;
use crate::text;
use crate::writer::WriteExt;

/// Serverbound, Login state, ID 0x00.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoginStart {
    pub name: String,
    pub uuid: Uuid,
}

impl Packet for LoginStart {
    const ID: i32 = 0x00;
}

impl Decode for LoginStart {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        Ok(Self { name: r.read_string(16)?, uuid: r.read_uuid()? })
    }
}

impl Encode for LoginStart {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_string(&self.name);
        out.write_uuid(self.uuid);
    }
}

/// Clientbound, Login state, ID 0x00. The reason is a JSON text component.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoginDisconnect {
    pub reason_json: String,
}

impl LoginDisconnect {
    pub fn plain(message: &str) -> Self {
        Self { reason_json: text::plain_json(message) }
    }
}

impl Packet for LoginDisconnect {
    const ID: i32 = 0x00;
}

impl Encode for LoginDisconnect {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_string(&self.reason_json);
    }
}

/// Clientbound, Login state, ID 0x02.
///
/// Carries the game profile (without skin properties, as in offline mode)
/// followed by the session ID.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoginSuccess {
    pub uuid: Uuid,
    pub name: String,
    pub session_id: Uuid,
}

impl Packet for LoginSuccess {
    const ID: i32 = 0x02;
}

impl Encode for LoginSuccess {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_uuid(self.uuid);
        out.write_string(&self.name);
        out.write_varint(0); // no profile properties
        out.write_uuid(self.session_id);
    }
}

/// Clientbound, Login state, ID 0x03: from the next packet on, frames use the
/// compressed layout when they are at least `threshold` bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SetCompression {
    pub threshold: i32,
}

impl Packet for SetCompression {
    const ID: i32 = 0x03;
}

impl Encode for SetCompression {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_varint(self.threshold);
    }
}

/// Serverbound, Login state, ID 0x03. Has no fields; moves to Configuration.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LoginAcknowledged;

impl Packet for LoginAcknowledged {
    const ID: i32 = 0x03;
}

impl Decode for LoginAcknowledged {
    fn decode(_: &mut Reader<'_>) -> Result<Self> {
        Ok(Self)
    }
}

impl Encode for LoginAcknowledged {
    fn encode(&self, _: &mut Vec<u8>) {}
}
