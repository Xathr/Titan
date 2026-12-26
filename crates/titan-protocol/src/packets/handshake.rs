use crate::error::{ProtocolError, Result};
use crate::packet::{Decode, Encode, Packet};
use crate::reader::Reader;
use crate::writer::WriteExt;

/// What the client wants to do after the handshake.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Intent {
    Status,
    Login,
    /// Login after being transferred from another server.
    Transfer,
}

/// Serverbound, Handshake state, ID 0x00.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Handshake {
    pub protocol_version: i32,
    pub server_address: String,
    pub server_port: u16,
    pub intent: Intent,
}

impl Packet for Handshake {
    const ID: i32 = 0x00;
}

impl Decode for Handshake {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        let protocol_version = r.read_varint()?;
        // (A BungeeCord-style proxy sends the player's address, id and skin along in it.)
        let server_address = r.read_string(32767)?;
        let server_port = r.read_u16()?;
        let intent = match r.read_varint()? {
            1 => Intent::Status,
            2 => Intent::Login,
            3 => Intent::Transfer,
            value => return Err(ProtocolError::InvalidValue { what: "handshake intent", value }),
        };
        Ok(Self { protocol_version, server_address, server_port, intent })
    }
}

impl Encode for Handshake {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_varint(self.protocol_version);
        out.write_string(&self.server_address);
        out.write_u16(self.server_port);
        out.write_varint(match self.intent {
            Intent::Status => 1,
            Intent::Login => 2,
            Intent::Transfer => 3,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::RawPacket;

    #[test]
    fn round_trip() {
        let hs = Handshake {
            protocol_version: 778,
            server_address: "play.example.com".into(),
            server_port: 25565,
            intent: Intent::Login,
        };
        let mut body = Vec::new();
        hs.encode(&mut body);
        let raw = RawPacket { id: Handshake::ID, body };
        assert_eq!(raw.decode::<Handshake>().unwrap(), hs);
    }

    #[test]
    fn unknown_intent_is_rejected() {
        let mut body = Vec::new();
        body.write_varint(778);
        body.write_string("localhost");
        body.write_u16(25565);
        body.write_varint(9);
        let raw = RawPacket { id: 0, body };
        assert!(raw.decode::<Handshake>().is_err());
    }
}
