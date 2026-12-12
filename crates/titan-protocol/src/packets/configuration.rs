use crate::error::{ProtocolError, Result};
use crate::packet::{Decode, Encode, Packet};
use crate::reader::Reader;
use crate::text;
use crate::writer::WriteExt;

/// Packets the client may send during configuration that Titan acknowledges
/// by ignoring: Client Information, Cookie Response, Plugin Message,
/// Keep Alive, Pong and Resource Pack Response.
pub const IGNORABLE_SERVERBOUND: [i32; 6] = [0x00, 0x01, 0x02, 0x04, 0x05, 0x06];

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

/// Clientbound, Configuration state, ID 0x01: a plugin message.
///
/// Vanilla servers use the `minecraft:brand` channel to report their name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginMessage {
    pub channel: String,
    pub data: Vec<u8>,
}

impl PluginMessage {
    pub fn brand(name: &str) -> Self {
        let mut data = Vec::new();
        data.write_string(name);
        Self { channel: "minecraft:brand".to_owned(), data }
    }
}

impl Packet for PluginMessage {
    const ID: i32 = 0x01;
}

impl Encode for PluginMessage {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_string(&self.channel);
        out.write_bytes(&self.data);
    }
}

/// Clientbound, Configuration state, ID 0x03. Moves the client to play once
/// acknowledged.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FinishConfiguration;

impl Packet for FinishConfiguration {
    const ID: i32 = 0x03;
}

impl Encode for FinishConfiguration {
    fn encode(&self, _: &mut Vec<u8>) {}
}

/// Serverbound, Configuration state, ID 0x03.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FinishConfigurationAck;

impl Packet for FinishConfigurationAck {
    const ID: i32 = 0x03;
}

impl Encode for FinishConfigurationAck {
    fn encode(&self, _: &mut Vec<u8>) {}
}

impl Decode for FinishConfigurationAck {
    fn decode(_: &mut Reader<'_>) -> Result<Self> {
        Ok(Self)
    }
}

/// Clientbound, Configuration state, ID 0x0D: enabled feature flags.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FeatureFlags {
    pub flags: Vec<String>,
}

impl Packet for FeatureFlags {
    const ID: i32 = 0x0D;
}

impl Encode for FeatureFlags {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_varint(self.flags.len() as i32);
        for flag in &self.flags {
            out.write_string(flag);
        }
    }
}

/// A data pack both sides can refer to by name instead of by contents.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KnownPack {
    pub namespace: String,
    pub id: String,
    pub version: String,
}

impl KnownPack {
    /// The vanilla data pack for a given game version.
    pub fn core(version: &str) -> Self {
        Self { namespace: "minecraft".into(), id: "core".into(), version: version.into() }
    }
}

fn encode_packs(packs: &[KnownPack], out: &mut Vec<u8>) {
    out.write_varint(packs.len() as i32);
    for p in packs {
        out.write_string(&p.namespace);
        out.write_string(&p.id);
        out.write_string(&p.version);
    }
}

fn decode_packs(r: &mut Reader<'_>) -> Result<Vec<KnownPack>> {
    // The vanilla client lists at most a handful; cap to bound allocation.
    const MAX_PACKS: i32 = 64;
    let count = r.read_varint()?;
    if !(0..=MAX_PACKS).contains(&count) {
        return Err(ProtocolError::InvalidValue { what: "known pack count", value: count });
    }
    (0..count)
        .map(|_| {
            Ok(KnownPack {
                namespace: r.read_string(32767)?,
                id: r.read_string(32767)?,
                version: r.read_string(32767)?,
            })
        })
        .collect()
}

/// Clientbound, Configuration state, ID 0x0F: packs the server knows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KnownPacksRequest {
    pub packs: Vec<KnownPack>,
}

impl Packet for KnownPacksRequest {
    const ID: i32 = 0x0F;
}

impl Encode for KnownPacksRequest {
    fn encode(&self, out: &mut Vec<u8>) {
        encode_packs(&self.packs, out);
    }
}

impl Decode for KnownPacksRequest {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        Ok(Self { packs: decode_packs(r)? })
    }
}

/// Serverbound, Configuration state, ID 0x07: the subset the client also has.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KnownPacksResponse {
    pub packs: Vec<KnownPack>,
}

impl Packet for KnownPacksResponse {
    const ID: i32 = 0x07;
}

impl Encode for KnownPacksResponse {
    fn encode(&self, out: &mut Vec<u8>) {
        encode_packs(&self.packs, out);
    }
}

impl Decode for KnownPacksResponse {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        Ok(Self { packs: decode_packs(r)? })
    }
}

/// Clientbound, Configuration state, ID 0x07: contents of one registry.
pub const REGISTRY_DATA_ID: i32 = 0x07;
/// Clientbound, Configuration state, ID 0x0E: tags for all registries.
pub const UPDATE_TAGS_ID: i32 = 0x0E;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::RawPacket;

    #[test]
    fn known_packs_round_trip() {
        let resp = KnownPacksResponse { packs: vec![KnownPack::core("26.3")] };
        let mut body = Vec::new();
        resp.encode(&mut body);
        let raw = RawPacket { id: KnownPacksResponse::ID, body };
        assert_eq!(raw.decode::<KnownPacksResponse>().unwrap(), resp);
    }

    #[test]
    fn absurd_pack_counts_are_rejected() {
        let mut body = Vec::new();
        body.write_varint(1_000_000);
        let raw = RawPacket { id: KnownPacksResponse::ID, body };
        assert!(raw.decode::<KnownPacksResponse>().is_err());
    }
}
