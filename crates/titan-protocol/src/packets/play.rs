use crate::packet::{Decode, Encode, Packet};
use crate::reader::Reader;
use crate::text;
use crate::writer::WriteExt;
use crate::error::Result;

/// Packs a block position into the protocol's 64-bit form.
pub fn pack_position(x: i32, y: i32, z: i32) -> i64 {
    ((i64::from(x) & 0x3FF_FFFF) << 38) | ((i64::from(z) & 0x3FF_FFFF) << 12) | (i64::from(y) & 0xFFF)
}

/// Serverbound packet IDs the server reacts to, or deliberately ignores.
pub mod serverbound {
    pub const ACCEPT_TELEPORTATION: i32 = 0x00;
    pub const KEEP_ALIVE: i32 = 0x1C;
    pub const MOVE_PLAYER_POS: i32 = 0x1E;
    pub const MOVE_PLAYER_POS_ROT: i32 = 0x1F;
}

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

/// Clientbound, Play state, ID 0x32 (Login). Puts the client in a world.
#[derive(Debug, Clone, PartialEq)]
pub struct LoginPlay {
    pub entity_id: i32,
    pub hardcore: bool,
    pub dimension_names: Vec<String>,
    pub max_players: i32,
    pub view_distance: i32,
    pub simulation_distance: i32,
    pub reduced_debug_info: bool,
    pub show_death_screen: bool,
    pub limited_crafting: bool,
    /// Index of the dimension type in the `minecraft:dimension_type` registry.
    pub dimension_type: i32,
    pub dimension: String,
    pub hashed_seed: i64,
    pub game_mode: i32,
    pub is_flat: bool,
    pub sea_level: i32,
}

impl Packet for LoginPlay {
    const ID: i32 = 0x32;
}

impl Encode for LoginPlay {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_i32(self.entity_id);
        out.write_bool(self.hardcore);
        out.write_varint(self.dimension_names.len() as i32);
        for name in &self.dimension_names {
            out.write_string(name);
        }
        out.write_varint(self.max_players);
        out.write_varint(self.view_distance);
        out.write_varint(self.simulation_distance);
        out.write_bool(self.reduced_debug_info);
        out.write_bool(self.show_death_screen);
        out.write_bool(self.limited_crafting);
        // Common player spawn info.
        out.write_varint(self.dimension_type);
        out.write_string(&self.dimension);
        out.write_i64(self.hashed_seed);
        out.write_varint(self.game_mode);
        out.write_varint(0); // previous game mode: none
        out.write_bool(false); // is debug world
        out.write_bool(self.is_flat);
        out.write_bool(false); // no last death location
        out.write_varint(0); // portal cooldown
        out.write_varint(self.sea_level);
        out.write_bool(false); // online mode
        out.write_bool(false); // enforces secure chat
    }
}

/// Clientbound, Play state, ID 0x27 (Game Event).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GameEvent {
    pub event: u8,
    pub value: f32,
}

impl GameEvent {
    /// Tells the client to show the loading screen until chunks arrive.
    pub const LEVEL_CHUNKS_LOAD_START: u8 = 13;
}

impl Packet for GameEvent {
    const ID: i32 = 0x27;
}

impl Encode for GameEvent {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_u8(self.event);
        out.write_f32(self.value);
    }
}

/// Clientbound, Play state, ID 0x60 (Set Center Chunk).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SetCenterChunk {
    pub x: i32,
    pub z: i32,
}

impl Packet for SetCenterChunk {
    const ID: i32 = 0x60;
}

impl Encode for SetCenterChunk {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_varint(self.x);
        out.write_varint(self.z);
    }
}

/// Clientbound, Play state, ID 0x63 (Set Default Spawn Position).
#[derive(Debug, Clone, PartialEq)]
pub struct SetDefaultSpawnPosition {
    pub dimension: String,
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub yaw: f32,
    pub pitch: f32,
}

impl Packet for SetDefaultSpawnPosition {
    const ID: i32 = 0x63;
}

impl Encode for SetDefaultSpawnPosition {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_string(&self.dimension);
        out.write_i64(pack_position(self.x, self.y, self.z));
        out.write_f32(self.yaw);
        out.write_f32(self.pitch);
    }
}

/// Clientbound, Play state, ID 0x49 (Synchronize Player Position).
#[derive(Debug, Clone, PartialEq)]
pub struct SyncPlayerPosition {
    pub teleport_id: i32,
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub yaw: f32,
    pub pitch: f32,
}

impl Packet for SyncPlayerPosition {
    const ID: i32 = 0x49;
}

impl Encode for SyncPlayerPosition {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_varint(self.teleport_id);
        out.write_f64(self.x);
        out.write_f64(self.y);
        out.write_f64(self.z);
        out.write_f64(0.0); // velocity
        out.write_f64(0.0);
        out.write_f64(0.0);
        out.write_f32(self.yaw);
        out.write_f32(self.pitch);
        out.write_i32(0); // all values absolute
    }
}

/// Clientbound, Play state, ID 0x0C (Chunk Batch Start). No fields.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChunkBatchStart;

impl Packet for ChunkBatchStart {
    const ID: i32 = 0x0C;
}

impl Encode for ChunkBatchStart {
    fn encode(&self, _: &mut Vec<u8>) {}
}

/// Clientbound, Play state, ID 0x0B (Chunk Batch Finished).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChunkBatchFinished {
    pub batch_size: i32,
}

impl Packet for ChunkBatchFinished {
    const ID: i32 = 0x0B;
}

impl Encode for ChunkBatchFinished {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_varint(self.batch_size);
    }
}

/// Clientbound, Play state, ID 0x2E (Chunk Data and Update Light).
pub const LEVEL_CHUNK_WITH_LIGHT_ID: i32 = 0x2E;

/// Clientbound, Play state, ID 0x41 (Player Abilities).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlayerAbilities {
    pub invulnerable: bool,
    pub flying: bool,
    pub may_fly: bool,
    pub instant_build: bool,
    pub flying_speed: f32,
    pub walking_speed: f32,
}

impl Packet for PlayerAbilities {
    const ID: i32 = 0x41;
}

impl Encode for PlayerAbilities {
    fn encode(&self, out: &mut Vec<u8>) {
        let flags = u8::from(self.invulnerable)
            | u8::from(self.flying) << 1
            | u8::from(self.may_fly) << 2
            | u8::from(self.instant_build) << 3;
        out.write_u8(flags);
        out.write_f32(self.flying_speed);
        out.write_f32(self.walking_speed);
    }
}

/// Clientbound, Play state, ID 0x2D (Keep Alive).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeepAlive {
    pub id: i64,
}

impl Packet for KeepAlive {
    const ID: i32 = 0x2D;
}

impl Encode for KeepAlive {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_i64(self.id);
    }
}

/// Serverbound Keep Alive (ID 0x1C), the client's echo of [`KeepAlive`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeepAliveResponse {
    pub id: i64,
}

impl Packet for KeepAliveResponse {
    const ID: i32 = serverbound::KEEP_ALIVE;
}

impl Decode for KeepAliveResponse {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        Ok(Self { id: r.read_i64()? })
    }
}

impl Encode for KeepAliveResponse {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_i64(self.id);
    }
}

/// Reads the X and Z of a Set Player Position (and Rotation) packet.
///
/// Both movement packets start with three doubles; the rest is ignored.
pub fn read_move_xz(body: &[u8]) -> Result<(f64, f64)> {
    let mut r = Reader::new(body);
    let x = r.read_f64()?;
    let _y = r.read_f64()?;
    let z = r.read_f64()?;
    Ok((x, z))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn positions_pack_like_vanilla() {
        // x=1, y=2, z=3
        assert_eq!(pack_position(1, 2, 3), (1 << 38) | (3 << 12) | 2);
        // negative y keeps only its low 12 bits
        assert_eq!(pack_position(0, -64, 0), 0xFC0);
        assert_eq!(pack_position(-1, 0, 0), 0x3FF_FFFF << 38);
    }

    #[test]
    fn ids_match_the_26_3_protocol() {
        // Cross-checked against `reports/packets.json` from the server jar.
        assert_eq!(LoginPlay::ID, 50);
        assert_eq!(KeepAlive::ID, 45);
        assert_eq!(LEVEL_CHUNK_WITH_LIGHT_ID, 46);
        assert_eq!(GameEvent::ID, 39);
        assert_eq!(SetCenterChunk::ID, 96);
        assert_eq!(SetDefaultSpawnPosition::ID, 99);
        assert_eq!(SyncPlayerPosition::ID, 73);
        assert_eq!(ChunkBatchStart::ID, 12);
        assert_eq!(ChunkBatchFinished::ID, 11);
        assert_eq!(PlayerAbilities::ID, 65);
        assert_eq!(PlayDisconnect::ID, 32);
        assert_eq!(KeepAliveResponse::ID, 28);
    }

    #[test]
    fn move_packet_xz() {
        let mut body = Vec::new();
        body.write_f64(10.5);
        body.write_f64(64.0);
        body.write_f64(-3.25);
        body.write_u8(1);
        assert_eq!(read_move_xz(&body).unwrap(), (10.5, -3.25));
    }
}
