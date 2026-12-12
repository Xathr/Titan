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
/// A profile property: in practice the signed skin textures.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Property {
    pub name: String,
    pub value: String,
    pub signature: Option<String>,
}

/// Writes a property list as the game's profile codec does.
pub fn write_properties(out: &mut Vec<u8>, properties: &[Property]) {
    out.write_varint(properties.len() as i32);
    for p in properties {
        out.write_string(&p.name);
        out.write_string(&p.value);
        out.write_bool(p.signature.is_some());
        if let Some(signature) = &p.signature {
            out.write_string(signature);
        }
    }
}

/// Carries the game profile (with skin properties when the player was
/// verified online) followed by the session ID.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoginSuccess {
    pub uuid: Uuid,
    pub name: String,
    pub properties: Vec<Property>,
    pub session_id: Uuid,
}

impl Packet for LoginSuccess {
    const ID: i32 = 0x02;
}

impl Encode for LoginSuccess {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_uuid(self.uuid);
        out.write_string(&self.name);
        write_properties(out, &self.properties);
        out.write_uuid(self.session_id);
    }
}

/// Clientbound, Login state, ID 0x01 (Hello): asks the client to encrypt the
/// connection with the server's RSA public key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EncryptionRequest {
    pub server_id: String,
    /// The public key in X.509 DER form.
    pub public_key: Vec<u8>,
    /// Random bytes the client must send back, encrypted, to prove it holds the key.
    pub challenge: Vec<u8>,
    /// Whether the client should vouch for itself with Mojang's session server.
    pub should_authenticate: bool,
}

impl Packet for EncryptionRequest {
    const ID: i32 = 0x01;
}

impl Encode for EncryptionRequest {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_string(&self.server_id);
        out.write_varint(self.public_key.len() as i32);
        out.write_bytes(&self.public_key);
        out.write_varint(self.challenge.len() as i32);
        out.write_bytes(&self.challenge);
        out.write_bool(self.should_authenticate);
    }
}

/// Serverbound, Login state, ID 0x01 (Key): the shared secret and the
/// challenge, both encrypted with the server's public key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EncryptionResponse {
    pub shared_secret: Vec<u8>,
    pub challenge: Vec<u8>,
}

impl Packet for EncryptionResponse {
    const ID: i32 = 0x01;
}

impl Decode for EncryptionResponse {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        let mut bytes = |max: usize| -> Result<Vec<u8>> {
            let len = r.read_varint()?;
            let len = usize::try_from(len).map_err(|_| crate::ProtocolError::NegativeLength(len))?;
            if len > max {
                return Err(crate::ProtocolError::PacketTooLarge { len, max });
            }
            Ok(r.read_bytes(len)?.to_vec())
        };
        Ok(Self { shared_secret: bytes(512)?, challenge: bytes(512)? })
    }
}

impl Encode for EncryptionResponse {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_varint(self.shared_secret.len() as i32);
        out.write_bytes(&self.shared_secret);
        out.write_varint(self.challenge.len() as i32);
        out.write_bytes(&self.challenge);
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
