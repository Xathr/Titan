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
        // Colour codes and line breaks in the message show on the disconnect screen.
        Self { reason_json: text::styled_json(message) }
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

/// Clientbound, Login state, ID 0x02: the player is let in. Carries the game
/// profile (with skin properties when the player was verified online), the
/// session ID and the connection options to switch on once the player confirms.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoginSuccess {
    pub uuid: Uuid,
    pub name: String,
    pub properties: Vec<Property>,
    pub session_id: Uuid,
    /// [`OPTION_ENCRYPTION`] and [`OPTION_COMPRESSION`] bits.
    pub options: u8,
}

/// Connection option: the stream is encrypted.
pub const OPTION_ENCRYPTION: u8 = 1;
/// Connection option: frames over the threshold are compressed.
pub const OPTION_COMPRESSION: u8 = 2;

impl Packet for LoginSuccess {
    const ID: i32 = 0x02;
}

impl Encode for LoginSuccess {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_uuid(self.uuid);
        out.write_string(&self.name);
        write_properties(out, &self.properties);
        out.write_uuid(self.session_id);
        out.write_u8(self.options);
    }
}

/// Clientbound, Login state, ID 0x01 (Key): starts the key exchange that
/// encrypts the connection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EncryptionRequest {
    pub salt: i64,
    pub server_id: String,
    /// The server's X25519 public key in X.509 form.
    pub public_key: Vec<u8>,
    /// Whether the client should vouch for itself with Mojang's session server.
    pub should_authenticate: bool,
}

impl Packet for EncryptionRequest {
    const ID: i32 = 0x01;
}

impl Encode for EncryptionRequest {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_i64(self.salt);
        out.write_string(&self.server_id);
        out.write_varint(self.public_key.len() as i32);
        out.write_bytes(&self.public_key);
        out.write_bool(self.should_authenticate);
    }
}

/// Serverbound, Login state, ID 0x01 (Key): the player's public key and the
/// signature that proves the exchange was not tampered with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EncryptionResponse {
    pub public_key: Vec<u8>,
    pub signature: [u8; 32],
}

impl Packet for EncryptionResponse {
    const ID: i32 = 0x01;
}

impl Decode for EncryptionResponse {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        let len = r.read_varint()?;
        let len = usize::try_from(len).map_err(|_| crate::ProtocolError::NegativeLength(len))?;
        if len > 128 {
            return Err(crate::ProtocolError::PacketTooLarge { len, max: 128 });
        }
        let public_key = r.read_bytes(len)?.to_vec();
        let signature = <[u8; 32]>::try_from(r.read_bytes(32)?).expect("32 bytes were read");
        Ok(Self { public_key, signature })
    }
}

impl Encode for EncryptionResponse {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_varint(self.public_key.len() as i32);
        out.write_bytes(&self.public_key);
        out.write_bytes(&self.signature);
    }
}

/// Clientbound, Login state, ID 0x06: switch on the connection options now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ApplyOptions {
    pub options: u8,
}

impl Packet for ApplyOptions {
    const ID: i32 = 0x06;
}

impl Encode for ApplyOptions {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_u8(self.options);
    }
}

/// Serverbound, Login state, ID 0x05: the options are switched on (sent just
/// before the client's own encryption starts).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OptionsApplied;

impl Packet for OptionsApplied {
    const ID: i32 = 0x05;
}

impl Decode for OptionsApplied {
    fn decode(_: &mut Reader<'_>) -> Result<Self> {
        Ok(Self)
    }
}

impl Encode for OptionsApplied {
    fn encode(&self, _: &mut Vec<u8>) {}
}

/// Clientbound, Login state, ID 0x03: tells the client the compression threshold.
/// Compression starts once the client has acknowledged the login (the login
/// success packet carries [`OPTION_COMPRESSION`]).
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
