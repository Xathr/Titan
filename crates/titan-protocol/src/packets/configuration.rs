use crate::error::{ProtocolError, Result};
use crate::packet::{Decode, Encode, Packet};
use crate::reader::Reader;
use crate::text;
use crate::writer::WriteExt;

/// Packets the client may send during configuration that Titan acknowledges
/// by ignoring: Client Information, Cookie Response, Plugin Message,
/// Keep Alive, Pong and Resource Pack Response.
pub const IGNORABLE_SERVERBOUND: [i32; 6] = [0x00, 0x01, 0x02, 0x04, 0x05, 0x06];

/// Client Information: Serverbound, ID 0x00 in the Configuration state and
/// 0x0E in Play (sent again whenever the player changes a setting).
pub const CLIENT_INFORMATION_PLAY_ID: i32 = 0x0E;

/// The client's settings. Only the ones that affect what other players see
/// are acted on; the rest are read so the packet is validated.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClientInformation {
    pub language: String,
    pub view_distance: u8,
    pub chat_visibility: i32,
    pub chat_colors: bool,
    /// Which parts of the skin to show: cape 0x01, jacket 0x02, left sleeve
    /// 0x04, right sleeve 0x08, left leg 0x10, right leg 0x20, hat 0x40.
    pub skin_parts: u8,
    /// 0 for the left hand, 1 for the right.
    pub main_hand: i32,
    pub text_filtering: bool,
    pub allow_listing: bool,
    pub particles: i32,
}

impl Packet for ClientInformation {
    const ID: i32 = 0x00;
}

impl Decode for ClientInformation {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        Ok(Self {
            language: r.read_string(16)?,
            view_distance: r.read_u8()?,
            chat_visibility: r.read_varint()?,
            chat_colors: r.read_bool()?,
            skin_parts: r.read_u8()?,
            main_hand: r.read_varint()?,
            text_filtering: r.read_bool()?,
            allow_listing: r.read_bool()?,
            particles: r.read_varint()?,
        })
    }
}

impl Encode for ClientInformation {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_string(&self.language);
        out.write_u8(self.view_distance);
        out.write_varint(self.chat_visibility);
        out.write_bool(self.chat_colors);
        out.write_u8(self.skin_parts);
        out.write_varint(self.main_hand);
        out.write_bool(self.text_filtering);
        out.write_bool(self.allow_listing);
        out.write_varint(self.particles);
    }
}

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
        text::write_styled_nbt(out, &self.reason);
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

/// Clientbound, Configuration state, ID 0x11: links the game offers for this
/// server. A bug report link gets its own button in the pause menu and on
/// the screen shown when the connection ends.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerLinks {
    /// Links of a kind the game knows, by its number (0 is "Report Bug"), with their address.
    pub known: Vec<(i32, String)>,
}

/// The game's own kinds of link.
pub mod link_kind {
    pub const REPORT_BUG: i32 = 0;
    pub const COMMUNITY_GUIDELINES: i32 = 1;
    pub const SUPPORT: i32 = 2;
    pub const STATUS: i32 = 3;
    pub const FEEDBACK: i32 = 4;
    pub const COMMUNITY: i32 = 5;
    pub const WEBSITE: i32 = 6;
    pub const FORUMS: i32 = 7;
    pub const NEWS: i32 = 8;
    pub const ANNOUNCEMENTS: i32 = 9;
}

impl Packet for ServerLinks {
    const ID: i32 = 0x11;
}

impl Encode for ServerLinks {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_varint(self.known.len() as i32);
        for (kind, url) in &self.known {
            out.write_bool(true); // a known kind, not a name of the server's own
            out.write_varint(*kind);
            out.write_string(url);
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

/// Clientbound, Configuration state, ID 0x09 (Resource Pack Push): offers a resource pack.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResourcePackPush {
    pub id: u128,
    pub url: String,
    /// The SHA-1 of the file as 40 letters and digits, or nothing.
    pub hash: String,
    pub required: bool,
    /// What the offer says, as text with colour codes; the game's own words if none.
    pub prompt: Option<String>,
}

impl Packet for ResourcePackPush {
    const ID: i32 = 0x09;
}

impl Encode for ResourcePackPush {
    fn encode(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(&self.id.to_be_bytes());
        out.write_string(&self.url);
        out.write_string(&self.hash);
        out.write_bool(self.required);
        out.write_bool(self.prompt.is_some());
        if let Some(prompt) = &self.prompt {
            crate::text::write_styled_nbt(out, prompt);
        }
    }
}

/// Serverbound, Configuration state, ID 0x06 (Resource Pack Response): how the offer went.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResourcePackResponse {
    pub id: u128,
    /// 0 loaded, 1 declined, 2 the download failed, 3 accepted, 4 downloaded, 5 a bad
    /// link, 6 the pack would not load, 7 discarded.
    pub action: i32,
}

impl ResourcePackResponse {
    /// Whether more is still to come about this pack.
    pub fn under_way(self) -> bool {
        matches!(self.action, 3 | 4)
    }
}

impl Packet for ResourcePackResponse {
    const ID: i32 = 0x06;
}

impl Decode for ResourcePackResponse {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        let mut id = [0u8; 16];
        for byte in &mut id {
            *byte = r.read_u8()?;
        }
        Ok(Self { id: u128::from_be_bytes(id), action: r.read_varint()? })
    }
}

/// Clientbound, Configuration state, ID 0x04 (Keep Alive).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ConfigKeepAlive {
    pub id: i64,
}

impl Packet for ConfigKeepAlive {
    const ID: i32 = 0x04;
}

impl Encode for ConfigKeepAlive {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_i64(self.id);
    }
}

/// Clientbound, Configuration state, ID 0x00: ask the client for a cookie by key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CookieRequest {
    pub key: String,
}

impl Packet for CookieRequest {
    const ID: i32 = 0x00;
}

impl Encode for CookieRequest {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_string(&self.key);
    }
}

impl Decode for CookieRequest {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        Ok(Self { key: r.read_string(32767)? })
    }
}

/// Serverbound, Configuration state, ID 0x01: the cookie the client holds, if any.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CookieResponse {
    pub key: String,
    pub data: Option<Vec<u8>>,
}

impl Packet for CookieResponse {
    const ID: i32 = 0x01;
}

impl Encode for CookieResponse {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_string(&self.key);
        out.write_bool(self.data.is_some());
        if let Some(data) = &self.data {
            out.write_varint(data.len() as i32);
            out.write_bytes(data);
        }
    }
}

impl Decode for CookieResponse {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        let key = r.read_string(32767)?;
        let data = if r.read_bool()? {
            let len = r.read_varint()?;
            if !(0..=MAX_COOKIE).contains(&len) {
                return Err(ProtocolError::InvalidValue { what: "cookie length", value: len });
            }
            Some(r.read_bytes(len as usize)?.to_vec())
        } else {
            None
        };
        Ok(Self { key, data })
    }
}

/// Clientbound, Configuration state, ID 0x0B: store a cookie on the client.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoreCookie {
    pub key: String,
    pub data: Vec<u8>,
}

impl Packet for StoreCookie {
    const ID: i32 = 0x0B;
}

impl Encode for StoreCookie {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_string(&self.key);
        out.write_varint(self.data.len() as i32);
        out.write_bytes(&self.data);
    }
}

impl Decode for StoreCookie {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        let key = r.read_string(32767)?;
        let len = r.read_varint()?;
        if !(0..=MAX_COOKIE).contains(&len) {
            return Err(ProtocolError::InvalidValue { what: "cookie length", value: len });
        }
        Ok(Self { key, data: r.read_bytes(len as usize)?.to_vec() })
    }
}

/// Most a cookie may hold (as vanilla).
const MAX_COOKIE: i32 = 5120;

/// Clientbound, Configuration state, ID 0x14 (Code of Conduct): text the player has to accept
/// before they go on. Their game remembers that they did, until the text changes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodeOfConduct {
    pub text: String,
}

impl CodeOfConduct {
    /// Serverbound, Configuration state (Accept Code of Conduct): their answer.
    pub const ACCEPTED: i32 = 0x09;
}

impl Packet for CodeOfConduct {
    const ID: i32 = 0x14;
}

impl Encode for CodeOfConduct {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_string(&self.text);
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
        let resp = KnownPacksResponse { packs: vec![KnownPack::core("26.4")] };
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

#[cfg(test)]
mod client_information_tests {
    use super::*;
    use crate::RawPacket;

    fn unhex(s: &str) -> Vec<u8> {
        (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect()
    }

    // Produced by the vanilla `ClientInformation.write` of 26.3.
    #[test]
    fn decodes_vanilla_client_information() {
        let default = RawPacket { id: 0, body: unhex("05656e5f75730200010001000000") }
            .decode::<ClientInformation>()
            .unwrap();
        assert_eq!(default.language, "en_us");
        assert_eq!((default.view_distance, default.skin_parts, default.main_hand), (2, 0, 1));
        assert!(default.chat_colors);

        let custom = RawPacket { id: 0, body: unhex("0564655f64650c02005500010002") }
            .decode::<ClientInformation>()
            .unwrap();
        assert_eq!(custom.language, "de_de");
        assert_eq!(custom.view_distance, 12);
        assert_eq!(custom.chat_visibility, 2);
        assert!(!custom.chat_colors);
        assert_eq!(custom.skin_parts, 0x55);
        assert_eq!(custom.main_hand, 0, "left-handed");
        assert!(custom.text_filtering && !custom.allow_listing);
        assert_eq!(custom.particles, 2);
    }

    #[test]
    fn encoding_round_trips_and_truncation_is_refused() {
        let bytes = unhex("0564655f64650c02005500010002");
        let info = RawPacket { id: 0, body: bytes.clone() }.decode::<ClientInformation>().unwrap();
        let mut again = Vec::new();
        info.encode(&mut again);
        assert_eq!(again, bytes);
        assert!(RawPacket { id: 0, body: bytes[..bytes.len() - 1].to_vec() }.decode::<ClientInformation>().is_err());
    }
}
