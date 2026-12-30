use uuid::Uuid;

use crate::error::ProtocolError;
use crate::packet::{Decode, Encode, Packet};
use crate::reader::Reader;
use crate::text;
use crate::writer::WriteExt;
use crate::error::Result;

/// Packs a block position into the protocol's 64-bit form.
pub fn pack_position(x: i32, y: i32, z: i32) -> i64 {
    ((i64::from(x) & 0x3FF_FFFF) << 38) | ((i64::from(z) & 0x3FF_FFFF) << 12) | (i64::from(y) & 0xFFF)
}

/// Splits a packed block position into `(x, y, z)`.
pub fn unpack_position(packed: i64) -> (i32, i32, i32) {
    // The x field sits at the top, so the shift sign-extends it. y and z are
    // low fields: shift them down and mask, or the bits above them leak in.
    let mut x = (packed >> 38) as i32;
    if x >= 0x200_0000 {
        x -= 0x400_0000;
    }
    let mut y = (packed & 0xFFF) as i32;
    if y >= 0x800 {
        y -= 0x1000;
    }
    let mut z = ((packed >> 12) & 0x3FF_FFFF) as i32;
    if z >= 0x200_0000 {
        z -= 0x400_0000;
    }
    (x, y, z)
}

/// Converts degrees to the protocol's one-byte angle (256 steps per turn).
pub fn pack_angle(degrees: f32) -> u8 {
    ((degrees * 256.0 / 360.0).floor() as i32 & 0xFF) as u8
}

/// Serverbound packet IDs the server reacts to, or deliberately ignores.
pub mod serverbound {
    pub const ACCEPT_TELEPORTATION: i32 = 0x00;
    pub const BLOCK_ENTITY_TAG_QUERY: i32 = 0x02;
    pub const ENTITY_TAG_QUERY: i32 = 0x19;
    pub const TELEPORT_TO_ENTITY: i32 = 0x40;
    pub const CHAT_COMMAND: i32 = 0x07;
    pub const COMMAND_SUGGESTION: i32 = 0x0F;
    /// A command sent with signed arguments; Titan reads only the command.
    pub const CHAT_COMMAND_SIGNED: i32 = 0x08;
    pub const CHAT: i32 = 0x09;
    /// A plugin message to the server.
    pub const PLUGIN_MESSAGE: i32 = 0x16;
    /// The game mode switcher (F3+F4): the mode asked for.
    pub const CHANGE_GAME_MODE: i32 = 0x05;
    /// The game has seen more signed messages (and has sent none of its own since).
    pub const CHAT_ACK: i32 = 0x06;
    /// The key the game signs its chat with.
    pub const CHAT_SESSION_UPDATE: i32 = 0x0A;
    /// Writing in a book, or signing it.
    pub const EDIT_BOOK: i32 = 0x18;
    pub const KEEP_ALIVE: i32 = 0x1C;
    /// The debug screen's ping graph asks how long an answer takes: a number to send back.
    pub const PING_REQUEST: i32 = 0x26;
    /// What the debug screen wants to be told of (the server's tick times, for its graph).
    pub const DEBUG_SUBSCRIPTION_REQUEST: i32 = 0x17;
    /// The advancements screen was opened at a tab, or shut.
    pub const SEEN_ADVANCEMENTS: i32 = 0x33;
    pub const MOVE_PLAYER_POS: i32 = 0x1E;
    pub const MOVE_PLAYER_POS_ROT: i32 = 0x1F;
    pub const MOVE_PLAYER_ROT: i32 = 0x20;
    pub const MOVE_PLAYER_STATUS_ONLY: i32 = 0x21;
    pub const SET_CARRIED_ITEM: i32 = 0x36;
    pub const CLIENT_INFORMATION: i32 = 0x0E;
    pub const PLAYER_ABILITIES: i32 = 0x28;
    pub const PLAYER_COMMAND: i32 = 0x2A;
    pub const PLAYER_INPUT: i32 = 0x2B;
    pub const MOVE_VEHICLE: i32 = 0x22;
    pub const PADDLE_BOAT: i32 = 0x23;
    /// The difficulty chosen on the options screen, and locking it there.
    pub const CHANGE_DIFFICULTY: i32 = 0x04;
    pub const LOCK_DIFFICULTY: i32 = 0x1D;
    pub const PUNCH: i32 = 0x2E;
    pub const SET_CREATIVE_MODE_SLOT: i32 = 0x39;
    pub const PLAYER_ACTION: i32 = 0x29;
    pub const USE_ITEM_ON: i32 = 0x42;
    pub const USE_ITEM: i32 = 0x43;
    pub const SIGN_UPDATE: i32 = 0x3E;
    pub const SET_COMMAND_BLOCK: i32 = 0x37;
    pub const SET_COMMAND_MINECART: i32 = 0x38;
    pub const SET_BEACON: i32 = 0x35;
    /// What operators set on the blocks of map makers.
    pub const JIGSAW_GENERATE: i32 = 0x1B;
    pub const SET_JIGSAW_BLOCK: i32 = 0x3B;
    pub const SET_STRUCTURE_BLOCK: i32 = 0x3C;
    pub const SET_TEST_BLOCK: i32 = 0x3D;
    pub const TEST_INSTANCE_BLOCK_ACTION: i32 = 0x41;
    /// The game rules changed on the client's own screen.
    pub const SET_GAME_RULE: i32 = 0x3A;
    /// A spectator clicked, on something or on nothing.
    pub const SPECTATOR_ACTION: i32 = 0x3F;
    pub const ATTACK: i32 = 0x01;
    pub const PICK_ITEM_FROM_BLOCK: i32 = 0x24;
    pub const PICK_ITEM_FROM_ENTITY: i32 = 0x25;
    pub const CLIENT_COMMAND: i32 = 0x0C;
    pub const INTERACT: i32 = 0x1A;
    /// What a player chose in a bundle.
    pub const BUNDLE_ITEM_SELECTED: i32 = 0x03;
    /// A slot of a crafter switched on or off.
    pub const CONTAINER_SLOT_STATE_CHANGED: i32 = 0x14;
    pub const CONTAINER_BUTTON_CLICK: i32 = 0x11;
    pub const RENAME_ITEM: i32 = 0x31;
    pub const CONTAINER_CLICK: i32 = 0x12;
    pub const CONTAINER_CLOSE: i32 = 0x13;
    /// A batch of chunks was taken in, and how many a tick the game would like from now on.
    pub const CHUNK_BATCH_RECEIVED: i32 = 0x0B;
    /// The world has come up on the player's screen.
    pub const PLAYER_LOADED: i32 = 0x2C;
    pub const SELECT_TRADE: i32 = 0x34;
    pub const PLACE_RECIPE: i32 = 0x27;
    pub const RECIPE_BOOK_CHANGE_SETTINGS: i32 = 0x2F;
    pub const RECIPE_BOOK_SEEN_RECIPE: i32 = 0x30;
}

/// Clientbound, Play state, ID 0x26 (Add Transient Block): a falling block came down as this
/// block, which the game draws at once, before it has made the ground there anew.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AddTransientBlock {
    pub pos: (i32, i32, i32),
    pub state: i32,
}

impl Packet for AddTransientBlock {
    const ID: i32 = 0x26;
}

impl Encode for AddTransientBlock {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_i64(pack_position(self.pos.0, self.pos.1, self.pos.2));
        out.write_varint(self.state);
    }
}

/// Clientbound, Play state, ID 0x3B (Move Vehicle): puts what the player rides back where the
/// server has it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MoveVehicle {
    pub pos: (f64, f64, f64),
    pub yaw: f32,
    pub pitch: f32,
}

impl Packet for MoveVehicle {
    const ID: i32 = 0x3B;
}

impl Encode for MoveVehicle {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_f64(self.pos.0);
        out.write_f64(self.pos.1);
        out.write_f64(self.pos.2);
        out.write_f32(self.yaw);
        out.write_f32(self.pitch);
    }
}

/// Clientbound, Play state, ID 0x45 (Enter Combat): a creature or player has hurt them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EnterCombat;

impl Packet for EnterCombat {
    const ID: i32 = 0x45;
}

impl Encode for EnterCombat {
    fn encode(&self, _: &mut Vec<u8>) {}
}

/// Clientbound, Play state, ID 0x44 (End Combat), with how long it went on, in ticks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EndCombat {
    pub ticks: i32,
}

impl Packet for EndCombat {
    const ID: i32 = 0x44;
}

impl Encode for EndCombat {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_varint(self.ticks);
    }
}

/// Clientbound, Play state, ID 0x49 (Look At): turns the player to face a spot.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LookAt {
    /// Whether from their eyes; from their feet otherwise.
    pub eyes: bool,
    pub at: (f64, f64, f64),
    /// The entity faced, if it is one, and whether its eyes are.
    pub entity: Option<(i32, bool)>,
}

impl Packet for LookAt {
    const ID: i32 = 0x49;
}

impl Encode for LookAt {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_varint(i32::from(self.eyes));
        out.write_f64(self.at.0);
        out.write_f64(self.at.1);
        out.write_f64(self.at.2);
        out.write_bool(self.entity.is_some());
        if let Some((id, eyes)) = self.entity {
            out.write_varint(id);
            out.write_varint(i32::from(eyes));
        }
    }
}

/// Clientbound, Play state, ID 0x4B (Player Rotation): turns the player where they stand.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TurnPlayer {
    pub yaw: f32,
    pub pitch: f32,
}

impl Packet for TurnPlayer {
    const ID: i32 = 0x4B;
}

impl Encode for TurnPlayer {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_f32(self.yaw);
        out.write_bool(false);
        out.write_f32(self.pitch);
        out.write_bool(false);
    }
}

/// Clientbound, Play state, ID 0x8B (Projectile Power): how much a fireball speeds up by.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ProjectilePower {
    pub entity_id: i32,
    pub power: f64,
}

impl Packet for ProjectilePower {
    const ID: i32 = 0x8B;
}

impl Encode for ProjectilePower {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_varint(self.entity_id);
        out.write_f64(self.power);
    }
}

/// Clientbound, Play state, ID 0x34 (Low Disk Space Warning), for operators.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LowDiskSpace;

impl Packet for LowDiskSpace {
    const ID: i32 = 0x34;
}

impl Encode for LowDiskSpace {
    fn encode(&self, _: &mut Vec<u8>) {}
}

/// Clientbound, Play state, ID 0x2A (Game Test Highlight Position): marks a block with where it
/// is within its test (`/test pos`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HighlightTestPos {
    pub at: (i32, i32, i32),
    pub within: (i32, i32, i32),
}

impl Packet for HighlightTestPos {
    const ID: i32 = 0x2A;
}

impl Encode for HighlightTestPos {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_i64(pack_position(self.at.0, self.at.1, self.at.2));
        out.write_i64(pack_position(self.within.0, self.within.1, self.within.2));
    }
}

/// What one of the game's debug overlays shows: a value belonging to a block, chunk or entity,
/// or something that just happened (Debug Block Value 0x1B, Debug Chunk Value 0x1C, Debug
/// Entity Value 0x1D and Debug Event 0x1E, all Clientbound in the Play state).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OverlayAt {
    Block((i32, i32, i32)),
    Chunk((i32, i32)),
    Entity(i32),
    Event,
}

/// A whole packet for a debug overlay, id and all: `overlay` is its number in the game's list,
/// and `value` what it shows as that overlay has it, or `None` where there is nothing now.
pub fn overlay_packet(at: OverlayAt, overlay: i32, value: Option<&[u8]>) -> Vec<u8> {
    let mut out = Vec::with_capacity(16 + value.map_or(0, <[u8]>::len));
    let id = match at {
        OverlayAt::Block((x, y, z)) => {
            out.write_i64(pack_position(x, y, z));
            0x1B
        }
        OverlayAt::Chunk((x, z)) => {
            // (One long: x in the low half, z in the high one.)
            out.write_i64((i64::from(x) & 0xFFFF_FFFF) | (i64::from(z) << 32));
            0x1C
        }
        OverlayAt::Entity(id) => {
            out.write_varint(id);
            0x1D
        }
        OverlayAt::Event => 0x1E,
    };
    out.write_varint(overlay);
    if at != OverlayAt::Event {
        out.write_bool(value.is_some());
    }
    out.write_bytes(value.unwrap_or_default());
    let mut framed = Vec::with_capacity(out.len() + 4);
    crate::encode_frame(&mut framed, id, &out).expect("a small packet");
    framed
}

/// The Play state's Update Tags, ID 0x8A, whose body is that of the Configuration state's.
pub const UPDATE_TAGS_ID: i32 = 0x8A;

/// A plugin message the server sends: a channel and its bytes, as a plugin of
/// the game's server would send. Clientbound ID 0x19; the serverbound one is
/// [`serverbound::PLUGIN_MESSAGE`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginMessage {
    pub channel: String,
    pub data: Vec<u8>,
}

impl Packet for PluginMessage {
    const ID: i32 = 0x19;
}

impl Encode for PluginMessage {
    fn encode(&self, out: &mut Vec<u8>) {
        // (The bytes run to the end of the packet: there is no length before them.)
        out.write_string(&self.channel);
        out.write_bytes(&self.data);
    }
}

impl Decode for PluginMessage {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        let channel = r.read_string(32767)?;
        let data = r.read_bytes(r.remaining())?.to_vec();
        Ok(Self { channel, data })
    }
}

/// The serverbound kind of [`PluginMessage`], as it arrives from a client.
/// The wire form is the same; the id differs.
pub struct ServerboundPluginMessage(pub PluginMessage);

impl Packet for ServerboundPluginMessage {
    const ID: i32 = serverbound::PLUGIN_MESSAGE;
}

impl Encode for ServerboundPluginMessage {
    fn encode(&self, out: &mut Vec<u8>) {
        self.0.encode(out)
    }
}

impl Decode for ServerboundPluginMessage {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        Ok(Self(PluginMessage::decode(r)?))
    }
}

/// Clientbound, Play state, ID 0x20.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlayDisconnect {
    pub reason: String,
}

impl Packet for PlayDisconnect {
    const ID: i32 = 0x21;
}

impl Encode for PlayDisconnect {
    fn encode(&self, out: &mut Vec<u8>) {
        // The reason is the server's own text: colours and several lines are shown.
        text::write_styled_nbt(out, &self.reason);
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
    pub game_mode: i32,
    pub is_flat: bool,
    pub sea_level: i32,
    /// Where the player last died: the dimension and the block (a recovery compass points there).
    pub last_death: Option<(String, (i32, i32, i32))>,
    /// Whether players' accounts are checked.
    pub online_mode: bool,
    /// Whether chat that is not signed is refused.
    pub enforces_secure_chat: bool,
}

impl Packet for LoginPlay {
    const ID: i32 = 0x33;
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
        out.write_varint(self.game_mode);
        out.write_varint(0); // previous game mode: none
        out.write_bool(self.is_flat);
        write_last_death(out, self.last_death.as_ref());
        out.write_varint(0); // portal cooldown
        out.write_varint(self.sea_level);
        out.write_bool(self.online_mode);
        out.write_bool(self.enforces_secure_chat);
    }
}

fn write_last_death(out: &mut Vec<u8>, last: Option<&(String, (i32, i32, i32))>) {
    out.write_bool(last.is_some());
    if let Some((dimension, (x, y, z))) = last {
        out.write_string(dimension);
        out.write_i64(pack_position(*x, *y, *z));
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
    /// Changes the player's game mode (the value is 0 survival, 1 creative, 2 adventure, 3 spectator).
    pub const CHANGE_GAME_MODE: u8 = 3;
    pub const BEGIN_RAINING: u8 = 1;
    pub const END_RAINING: u8 = 2;
    pub const RAIN_LEVEL: u8 = 7;
    pub const THUNDER_LEVEL: u8 = 8;
}

impl Packet for GameEvent {
    const ID: i32 = 0x28;
}

impl Encode for GameEvent {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_u8(self.event);
        out.write_f32(self.value);
    }
}

/// Clientbound, Play state, ID 0x61 (Set Center Chunk).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SetCenterChunk {
    pub x: i32,
    pub z: i32,
}

/// Clientbound, Play state (Set Chunk Cache Radius): how many chunks around them a player is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SetChunkCacheRadius(pub i32);

impl Packet for SetChunkCacheRadius {
    const ID: i32 = 0x62;
}

impl Encode for SetChunkCacheRadius {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_varint(self.0);
    }
}

/// Clientbound, Play state (Set Simulation Distance): how many chunks around them live.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SetSimulationDistance(pub i32);

impl Packet for SetSimulationDistance {
    const ID: i32 = 0x72;
}

impl Encode for SetSimulationDistance {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_varint(self.0);
    }
}

impl Packet for SetCenterChunk {
    const ID: i32 = 0x61;
}

impl Encode for SetCenterChunk {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_varint(self.x);
        out.write_varint(self.z);
    }
}

/// Clientbound, Play state, ID 0x27 (Forget Level Chunk): unload one chunk on the client.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ForgetLevelChunk {
    pub x: i32,
    pub z: i32,
}

impl Packet for ForgetLevelChunk {
    const ID: i32 = 0x27;
}

impl Encode for ForgetLevelChunk {
    fn encode(&self, out: &mut Vec<u8>) {
        // `ChunkPos.asLong`: x in the lower half, z in the upper half (as in `ChunkBiomes`).
        let pos = (i64::from(self.x) & 0xFFFF_FFFF) | (i64::from(self.z) << 32);
        out.write_i64(pos);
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
    const ID: i32 = 0x64;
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
    /// Keeps the way the player looks (the yaw and pitch above are then added to it).
    pub keep_look: bool,
}

impl Packet for SyncPlayerPosition {
    const ID: i32 = 0x4A;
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
        // Absolute, but for the look when it is kept (the yaw and pitch flags).
        out.write_i32(if self.keep_look { 0x18 } else { 0 });
    }
}

/// The same packet moving a player up from where their own game has them, with their way
/// of looking and moving kept (every one of its values is added to what is).
#[derive(Debug, Clone, PartialEq)]
pub struct NudgePlayer {
    pub teleport_id: i32,
    pub up: f64,
}

impl Packet for NudgePlayer {
    const ID: i32 = SyncPlayerPosition::ID;
}

impl Encode for NudgePlayer {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_varint(self.teleport_id);
        for v in [0.0, self.up, 0.0, 0.0, 0.0, 0.0] {
            out.write_f64(v);
        }
        out.write_f32(0.0);
        out.write_f32(0.0);
        out.write_i32(0x1FF);
    }
}

/// Clientbound, Play state (Open Book): the written book in a hand is shown to read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenBook {
    pub off_hand: bool,
}

impl Packet for OpenBook {
    const ID: i32 = 0x3C;
}

impl Encode for OpenBook {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_varint(i32::from(self.off_hand));
    }
}

/// Clientbound, Play state (Cooldown): items of a group cannot be used for so many ticks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cooldown {
    /// The group, usually the item's name (`minecraft:ender_pearl`).
    pub group: String,
    pub ticks: i32,
}

impl Packet for Cooldown {
    const ID: i32 = 0x17;
}

impl Encode for Cooldown {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_string(&self.group);
        out.write_varint(self.ticks);
    }
}

/// Clientbound, Play state, ID 0x0C (Chunk Batch Start). No fields.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChunkBatchStart;

impl Packet for ChunkBatchStart {
    const ID: i32 = 0x0D;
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
    const ID: i32 = 0x0C;
}

impl Encode for ChunkBatchFinished {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_varint(self.batch_size);
    }
}

/// Clientbound, Play state, ID 0x2E (Chunk Data and Update Light).
pub const LEVEL_CHUNK_WITH_LIGHT_ID: i32 = 0x2F;

/// Clientbound, Play state, ID 0x32 (Update Light): `chunk_x: VarInt`,
/// `chunk_z: VarInt`, `light_data: ClientboundLightUpdatePacketData`.
pub const LIGHT_UPDATE_ID: i32 = 0x32;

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

impl PlayerAbilities {
    /// What a game mode lets the player do.
    pub fn for_game_mode(mode: i32) -> Self {
        Self {
            invulnerable: mode == 1 || mode == 3,
            flying: mode == 3,
            may_fly: mode == 1 || mode == 3,
            instant_build: mode == 1,
            flying_speed: 0.05,
            walking_speed: 0.1,
        }
    }
}

impl Packet for PlayerAbilities {
    const ID: i32 = 0x42;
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
    const ID: i32 = 0x2E;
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

/// One row of the player list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlayerListEntry {
    pub uuid: Uuid,
    pub name: String,
    pub game_mode: i32,
    /// Skin textures, when the player was verified online.
    pub properties: std::sync::Arc<[crate::packets::login::Property]>,
}

/// Clientbound, Play state, ID 0x47 (Player Info Update).
///
/// Always sends the actions Add Player, Update Game Mode, Update Listed and
/// Update Latency, which is everything needed to show a player in the tab list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlayerInfoUpdate {
    pub players: Vec<PlayerListEntry>,
}

impl PlayerInfoUpdate {
    /// Bit set of actions: ADD_PLAYER (0), UPDATE_GAME_MODE (2),
    /// UPDATE_LISTED (3), UPDATE_LATENCY (4).
    const ACTIONS: u8 = 0b1_1101;
}

impl Packet for PlayerInfoUpdate {
    const ID: i32 = 0x48;
}

impl Encode for PlayerInfoUpdate {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_u8(Self::ACTIONS);
        out.write_varint(self.players.len() as i32);
        for p in &self.players {
            out.write_uuid(p.uuid);
            // Add Player: the profile name and its properties (skins).
            out.write_string(&p.name);
            crate::packets::login::write_properties(out, &p.properties);
            out.write_varint(p.game_mode);
            out.write_bool(true); // listed
            out.write_varint(0); // latency
        }
    }
}

/// The same packet, for what the list of players calls somebody (`§` codes and all; `None` for their own name).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlayerListName {
    pub player: Uuid,
    pub name: Option<String>,
}

impl Packet for PlayerListName {
    const ID: i32 = PlayerInfoUpdate::ID;
}

impl Encode for PlayerListName {
    fn encode(&self, out: &mut Vec<u8>) {
        // UPDATE_DISPLAY_NAME (5) alone.
        out.write_u8(1 << 5);
        out.write_varint(1);
        out.write_uuid(self.player);
        out.write_bool(self.name.is_some());
        if let Some(name) = &self.name {
            text::write_styled_nbt(out, name);
        }
    }
}

/// Clientbound, Play state, ID 0x46 (Player Info Remove).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlayerInfoRemove {
    pub players: Vec<Uuid>,
}

impl Packet for PlayerInfoRemove {
    const ID: i32 = 0x47;
}

impl Encode for PlayerInfoRemove {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_varint(self.players.len() as i32);
        for id in &self.players {
            out.write_uuid(*id);
        }
    }
}

/// Clientbound, Play state, ID 0x7C (System Chat Message).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SystemChat {
    pub text: String,
    pub color: Option<&'static str>,
    /// Show above the hotbar instead of in the chat window.
    pub overlay: bool,
}

impl SystemChat {
    pub fn new(text: impl Into<String>) -> Self {
        Self { text: text.into(), color: None, overlay: false }
    }

    pub fn colored(text: impl Into<String>, color: &'static str) -> Self {
        Self { text: text.into(), color: Some(color), overlay: false }
    }

    /// Text with `§` colour codes (`§a` green, `§c` red, `§r` back to plain).
    /// Only for text the server wrote: players' own chat goes through
    /// [`new`](Self::new), so they cannot colour it.
    pub fn styled(text: impl Into<String>) -> Self {
        Self { text: text.into(), color: Some(STYLED), overlay: false }
    }
}

/// Marks a [`SystemChat`] whose text carries colour codes.
const STYLED: &str = "\u{0}styled";

impl Packet for SystemChat {
    const ID: i32 = 0x7D;
}

impl Encode for SystemChat {
    fn encode(&self, out: &mut Vec<u8>) {
        if self.color == Some(STYLED) {
            text::write_styled_nbt(out, &self.text);
        } else {
            text::write_component_nbt(out, &self.text, self.color);
        }
        out.write_bool(self.overlay);
    }
}

/// Clientbound, Play state, ID 0x73 (Update Time).
///
/// Since 26.1 time is driven by world clocks: a map from clock to its state
/// (the overworld's, the End's, and those of data packs).
#[derive(Debug, Clone, PartialEq)]
pub struct SetTime {
    /// Ticks the world has been running.
    pub game_time: i64,
    /// Index of the clock in the `minecraft:world_clock` registry.
    pub clock: i32,
    /// Ticks on that clock (the time of day is this modulo 24000).
    pub clock_ticks: i64,
    /// Clock speed: 1.0 runs at normal speed, 0.0 stops it.
    pub rate: f32,
    /// The part of a tick the clock has run on (when it runs at a rate that is not whole).
    pub partial: f32,
    /// The other clocks: the index, ticks, part of a tick and rate of each.
    pub others: Vec<(i32, i64, f32, f32)>,
}

impl Packet for SetTime {
    const ID: i32 = 0x74;
}

impl Encode for SetTime {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_i64(self.game_time);
        out.write_varint(1 + self.others.len() as i32);
        out.write_varint(self.clock);
        out.write_varlong(self.clock_ticks);
        out.write_f32(self.partial);
        out.write_f32(self.rate);
        for &(clock, ticks, partial, rate) in &self.others {
            out.write_varint(clock);
            out.write_varlong(ticks);
            out.write_f32(partial);
            out.write_f32(rate);
        }
    }
}

/// The entity type ID of a player in the `minecraft:entity_type` registry.
pub const PLAYER_ENTITY_TYPE: i32 = 161;

/// Clientbound, Play state, ID 0x01 (Spawn Entity), for a player entity.
#[derive(Debug, Clone, PartialEq)]
pub struct SpawnPlayer {
    pub entity_id: i32,
    pub uuid: Uuid,
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub yaw: f32,
    pub pitch: f32,
}

impl Packet for SpawnPlayer {
    const ID: i32 = 0x01;
}

impl Encode for SpawnPlayer {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_varint(self.entity_id);
        out.write_uuid(self.uuid);
        out.write_varint(PLAYER_ENTITY_TYPE);
        out.write_f64(self.x);
        out.write_f64(self.y);
        out.write_f64(self.z);
        out.write_u8(0); // velocity: the zero vector is a single byte
        out.write_u8(pack_angle(self.pitch));
        out.write_u8(pack_angle(self.yaw));
        out.write_u8(pack_angle(self.yaw)); // head rotation follows the yaw
        out.write_varint(0); // entity data
    }
}

/// Clientbound, Play state, ID 0x4E (Remove Entities).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoveEntities {
    pub entity_ids: Vec<i32>,
}

impl Packet for RemoveEntities {
    const ID: i32 = 0x4F;
}

impl Encode for RemoveEntities {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_varint(self.entity_ids.len() as i32);
        for id in &self.entity_ids {
            out.write_varint(*id);
        }
    }
}

/// How far a delta move can reach: positions are sent as multiples of 1/4096
/// of a block in a signed 16-bit value, so a little under eight blocks.
pub const MAX_DELTA: i64 = 32767;

/// Converts a coordinate to the fixed-point form used by delta moves.
pub fn quantize(coordinate: f64) -> i64 {
    (coordinate * 4096.0).round() as i64
}

/// Clientbound, Play state, ID 0x36 (Update Entity Position).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MoveEntityPos {
    pub entity_id: i32,
    pub delta: [i16; 3],
    pub on_ground: bool,
}

impl Packet for MoveEntityPos {
    const ID: i32 = 0x37;
}

impl Encode for MoveEntityPos {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_varint(self.entity_id);
        out.write_varint(i32::from(self.on_ground)); // flags: on ground, zero interpolation steps
        for d in self.delta {
            out.write_i16(d);
        }
    }
}

/// Clientbound, Play state, ID 0x37 (Update Entity Position and Rotation).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MoveEntityPosRot {
    pub entity_id: i32,
    pub delta: [i16; 3],
    pub yaw: f32,
    pub pitch: f32,
    pub on_ground: bool,
}

impl Packet for MoveEntityPosRot {
    const ID: i32 = 0x38;
}

impl Encode for MoveEntityPosRot {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_varint(self.entity_id);
        out.write_varint(i32::from(self.on_ground));
        for d in self.delta {
            out.write_i16(d);
        }
        out.write_u8(pack_angle(self.yaw));
        out.write_u8(pack_angle(self.pitch));
    }
}

/// A stretch of the way a minecart went in a tick.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CartStep {
    pub pos: (f64, f64, f64),
    pub velocity: (f64, f64, f64),
    pub yaw: f32,
    pub pitch: f32,
    /// How much of the time it took, against the others.
    pub weight: f32,
}

/// Clientbound, Play state, ID 0x39 (Move Minecart Along Track): the way a minecart went, with
/// the minecart experiment on.
#[derive(Debug, Clone, PartialEq)]
pub struct MoveMinecart {
    pub entity_id: i32,
    pub steps: Vec<CartStep>,
}

impl Packet for MoveMinecart {
    const ID: i32 = 0x39;
}

impl Encode for MoveMinecart {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_varint(self.entity_id);
        out.write_varint(self.steps.len() as i32);
        for step in &self.steps {
            for (x, y, z) in [step.pos, step.velocity] {
                out.write_f64(x);
                out.write_f64(y);
                out.write_f64(z);
            }
            out.write_u8(pack_angle(step.yaw));
            out.write_u8(pack_angle(step.pitch));
            out.write_f32(step.weight);
        }
    }
}

/// Clientbound, Play state, ID 0x3A (Update Entity Rotation).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MoveEntityRot {
    pub entity_id: i32,
    pub yaw: f32,
    pub pitch: f32,
    pub on_ground: bool,
}

impl Packet for MoveEntityRot {
    const ID: i32 = 0x3A;
}

impl Encode for MoveEntityRot {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_varint(self.entity_id);
        out.write_bool(self.on_ground);
        out.write_u8(pack_angle(self.yaw));
        out.write_u8(pack_angle(self.pitch));
    }
}

/// Clientbound, Play state, ID 0x55 (Set Head Rotation).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RotateHead {
    pub entity_id: i32,
    pub yaw: f32,
}

impl Packet for RotateHead {
    const ID: i32 = 0x56;
}

impl Encode for RotateHead {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_varint(self.entity_id);
        out.write_u8(pack_angle(self.yaw));
    }
}

/// Clientbound, Play state (Award Stats): a player's statistics, each as its
/// kind (in `minecraft:stat_type`), what it counts, and how many.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AwardStats {
    pub entries: Vec<(i32, i32, i32)>,
}

impl Packet for AwardStats {
    const ID: i32 = 0x04;
}

impl Encode for AwardStats {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_varint(self.entries.len() as i32);
        for &(kind, what, value) in &self.entries {
            out.write_varint(kind);
            out.write_varint(what);
            out.write_varint(value);
        }
    }
}

/// Clientbound, Play state (Map Item Data): a map's markers and the colours
/// of a rectangle of it (`width` 0 sends no colours).
#[derive(Debug, Clone, PartialEq)]
pub struct MapItemData {
    pub map_id: i32,
    pub scale: u8,
    pub locked: bool,
    /// Markers: type (in `minecraft:map_decoration_type`), x and z (-128 to 127), rotation (0 to 15).
    pub markers: Option<Vec<(i32, i8, i8, u8)>>,
    /// The colours of `width` by `height` pixels from (`x`, `z`), row by row.
    pub patch: Option<(u8, u8, u8, u8, Vec<u8>)>,
}

impl Packet for MapItemData {
    const ID: i32 = 0x35;
}

impl Encode for MapItemData {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_varint(self.map_id);
        out.write_u8(self.scale);
        out.write_bool(self.locked);
        out.write_bool(self.markers.is_some());
        if let Some(markers) = &self.markers {
            out.write_varint(markers.len() as i32);
            for &(kind, x, z, rotation) in markers {
                out.write_varint(kind);
                out.write_u8(x as u8);
                out.write_u8(z as u8);
                out.write_u8(rotation & 15);
                out.write_bool(false); // no name
            }
        }
        match &self.patch {
            Some((width, height, x, z, colors)) if *width > 0 => {
                out.write_u8(*width);
                out.write_u8(*height);
                out.write_u8(*x);
                out.write_u8(*z);
                out.write_varint(colors.len() as i32);
                out.extend_from_slice(colors);
            }
            _ => out.write_u8(0),
        }
    }
}

/// Clientbound, Play state, ID 0x23 (Teleport Entity, "entity position sync").
///
/// Moves an entity to an absolute position; used when it has travelled too far
/// for a delta move.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EntityPositionSync {
    pub entity_id: i32,
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub yaw: f32,
    pub pitch: f32,
    /// Where the head points (new in 26.4).
    pub head_yaw: f32,
    pub on_ground: bool,
}

impl Packet for EntityPositionSync {
    const ID: i32 = 0x24;
}

impl Encode for EntityPositionSync {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_varint(self.entity_id);
        out.write_varint(0); // a linear path...
        out.write_f64(self.x); // ...ending here
        out.write_f64(self.y);
        out.write_f64(self.z);
        out.write_f32(self.yaw);
        out.write_f32(self.pitch);
        out.write_f32(self.head_yaw);
        out.write_bool(self.on_ground);
    }
}

/// A decoded player movement packet from the client.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlayerMove {
    pub position: Option<(f64, f64, f64)>,
    /// `(yaw, pitch)` in degrees.
    pub rotation: Option<(f32, f32)>,
    pub on_ground: bool,
}

impl PlayerMove {
    /// Decodes any of the four movement packets, given its packet ID.
    pub fn decode(id: i32, body: &[u8]) -> Result<Self> {
        let mut r = Reader::new(body);
        let position = match id {
            serverbound::MOVE_PLAYER_POS | serverbound::MOVE_PLAYER_POS_ROT => {
                Some((r.read_f64()?, r.read_f64()?, r.read_f64()?))
            }
            _ => None,
        };
        let rotation = match id {
            serverbound::MOVE_PLAYER_POS_ROT | serverbound::MOVE_PLAYER_ROT => {
                Some((r.read_f32()?, r.read_f32()?))
            }
            _ => None,
        };
        let flags = r.read_u8()?;
        r.finish()?;
        Ok(Self { position, rotation, on_ground: flags & 1 != 0 })
    }
}

/// What a client's Player Action packet asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlockAction {
    StartDestroy,
    ChangeDestroyDirection,
    AbortDestroy,
    StopDestroy,
    /// Dropping items, swapping hands, releasing a bow, spear stabs: not handled.
    Other(i32),
}

/// `PlayerAction` numbers Titan does not give a name: letting go of an item in use, or cancelling its use.
pub const RELEASE_USE_ITEM: i32 = 6;
pub const CANCEL_USE_ITEM: i32 = 7;
/// Thrusting with a spear.
pub const STAB: i32 = 9;

/// Serverbound, Play state, ID 0x29 (Player Action).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlayerAction {
    pub action: BlockAction,
    pub pos: (i32, i32, i32),
    /// Face of the block, as a `Direction` ID (0 down, 1 up, 2 north, 3 south, 4 west, 5 east).
    pub face: u8,
    /// Acknowledge with Block Changed Ack once handled.
    pub sequence: i32,
}

impl Packet for PlayerAction {
    const ID: i32 = serverbound::PLAYER_ACTION;
}

impl Decode for PlayerAction {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        let action = match r.read_varint()? {
            0 => BlockAction::StartDestroy,
            1 => BlockAction::ChangeDestroyDirection,
            2 => BlockAction::AbortDestroy,
            3 => BlockAction::StopDestroy,
            other => BlockAction::Other(other),
        };
        let pos = unpack_position(r.read_i64()?);
        let face = r.read_u8()?;
        let sequence = r.read_varint()?;
        Ok(Self { action, pos, face, sequence })
    }
}

/// The offset a block face points in, as `(dx, dy, dz)`.
pub fn face_offset(face: u8) -> Option<(i32, i32, i32)> {
    match face {
        0 => Some((0, -1, 0)),
        1 => Some((0, 1, 0)),
        2 => Some((0, 0, -1)),
        3 => Some((0, 0, 1)),
        4 => Some((-1, 0, 0)),
        5 => Some((1, 0, 0)),
        _ => None,
    }
}

/// Serverbound, Play state, ID 0x43 (Use Item): using the held item on whatever
/// the player is looking at, such as a bucket.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct UseItem {
    pub off_hand: bool,
    pub sequence: i32,
    pub yaw: f32,
    pub pitch: f32,
}

impl Packet for UseItem {
    const ID: i32 = serverbound::USE_ITEM;
}

impl Decode for UseItem {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        Ok(Self { off_hand: r.read_varint()? == 1, sequence: r.read_varint()?, yaw: r.read_f32()?, pitch: r.read_f32()? })
    }
}

/// Serverbound, Play state, ID 0x42 (Use Item On): right-clicking a block.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct UseItemOn {
    pub off_hand: bool,
    /// The block that was clicked.
    pub pos: (i32, i32, i32),
    pub face: u8,
    /// Where on the block face the click landed, from 0 to 1 on each axis.
    pub cursor: [f32; 3],
    pub inside: bool,
    pub sequence: i32,
}

impl Packet for UseItemOn {
    const ID: i32 = serverbound::USE_ITEM_ON;
}

impl Decode for UseItemOn {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        let hand = r.read_varint()?;
        let pos = unpack_position(r.read_i64()?);
        let face = u8::try_from(r.read_varint()?)
            .ok()
            .filter(|f| *f < 6)
            .ok_or(ProtocolError::InvalidValue { what: "block face", value: -1 })?;
        let cursor = [r.read_f32()?, r.read_f32()?, r.read_f32()?];
        let inside = r.read_bool()?;
        let _world_border_hit = r.read_bool()?;
        let sequence = r.read_varint()?;
        Ok(Self { off_hand: hand == 1, pos, face, cursor, inside, sequence })
    }
}

/// Serverbound, Play state, ID 0x36 (Set Held Item): the selected hotbar slot, 0 to 8.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SetCarriedItem {
    pub slot: i16,
}

impl Packet for SetCarriedItem {
    const ID: i32 = serverbound::SET_CARRIED_ITEM;
}

impl Decode for SetCarriedItem {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        Ok(Self { slot: r.read_i16()? })
    }
}

/// Serverbound, Play state, ID 0x39 (Set Creative Mode Slot).
///
/// Only the start of the item stack is read: how many, and which item. The
/// optional data components that may follow (names, enchantments, ...) are
/// ignored, because they have no bearing on what block the item places.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetCreativeModeSlot {
    /// Inventory slot; the hotbar is slots 36 to 44.
    pub slot: i16,
    /// The item's ID in the `minecraft:item` registry, or `None` for an empty slot.
    pub item: Option<i32>,
    /// The whole item stack as the client wrote it, kept to give it back later.
    pub stack: Vec<u8>,
}

impl Packet for SetCreativeModeSlot {
    const ID: i32 = serverbound::SET_CREATIVE_MODE_SLOT;
}

/// An item stack the game wrote towards the server (from the creative
/// inventory) in the form the server writes towards the game. Going that way
/// each data component's value comes with its length in front, which the
/// game does not expect coming back; the lengths are taken out. `None` if the
/// stack does not read as that form to its very end.
pub fn trusted_stack(untrusted: &[u8]) -> Option<Vec<u8>> {
    let mut r = Reader::new(untrusted);
    let count = r.read_varint().ok()?;
    if count <= 0 {
        return Some(vec![0]);
    }
    let item = r.read_varint().ok()?;
    let added = r.read_varint().ok()?;
    let removed = r.read_varint().ok()?;
    if !(0..=256).contains(&added) || !(0..=256).contains(&removed) {
        return None;
    }
    let mut out = Vec::with_capacity(untrusted.len());
    out.write_varint(count);
    out.write_varint(item);
    out.write_varint(added);
    out.write_varint(removed);
    for _ in 0..added {
        out.write_varint(r.read_varint().ok()?);
        let len = usize::try_from(r.read_varint().ok()?).ok()?;
        out.extend_from_slice(r.read_bytes(len).ok()?);
    }
    for _ in 0..removed {
        out.write_varint(r.read_varint().ok()?);
    }
    r.is_empty().then_some(out)
}

impl Decode for SetCreativeModeSlot {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        let slot = r.read_i16()?;
        // Kept in the form it is sent back in; one that does not read is no item.
        let stack = trusted_stack(r.read_bytes(r.remaining())?).unwrap_or_else(|| vec![0]);
        let mut inner = Reader::new(&stack);
        let count = inner.read_varint()?;
        let item = if count > 0 { Some(inner.read_varint()?) } else { None };
        Ok(Self { slot, item, stack })
    }
}

/// Clientbound, Play state, ID 0x13 (Set Container Content): everything in a
/// window at once. Each stack is given as the bytes the client wrote.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContainerSetContent {
    pub window: i32,
    pub state_id: i32,
    pub stacks: Vec<Vec<u8>>,
    pub carried: Vec<u8>,
}

impl Packet for ContainerSetContent {
    const ID: i32 = 0x13;
}

/// Writes an item stack as the server holds it (already encoded). A stack that
/// is blank, or says it holds none, goes out as the one byte of an empty slot:
/// anything after a count of 0 would be read as the next stack and throw the
/// whole packet out of line, which makes the game drop the connection.
pub fn put_stack(out: &mut Vec<u8>, stack: &[u8]) {
    let mut r = Reader::new(stack);
    match (r.read_varint(), r.read_varint()) {
        // Nothing, none, or air.
        (Err(_), _) | (Ok(..=0), _) | (_, Err(_)) | (_, Ok(0)) => out.push(0),
        (Ok(_), Ok(_)) => {
            out.extend_from_slice(stack);
            // A count and an item with nothing after: the game still reads the two
            // counts of data components (added, removed), so they are put in.
            if r.is_empty() {
                out.extend_from_slice(&[0, 0]);
            }
        }
    }
}

impl Encode for ContainerSetContent {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_varint(self.window);
        out.write_varint(self.state_id);
        out.write_varint(self.stacks.len() as i32);
        for stack in &self.stacks {
            put_stack(out, stack);
        }
        put_stack(out, &self.carried);
    }
}

/// Clientbound, Play state, ID 0x08 (Block Update).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BlockUpdate {
    pub pos: (i32, i32, i32),
    /// Block state ID.
    pub state: i32,
}

impl Packet for BlockUpdate {
    const ID: i32 = 0x09;
}

impl Encode for BlockUpdate {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_i64(pack_position(self.pos.0, self.pos.1, self.pos.2));
        out.write_varint(self.state);
    }
}

/// Clientbound, Play state, ID 0x56 (Section Blocks Update): many changed
/// blocks inside one 16x16x16 section, in a single packet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SectionBlocksUpdate {
    /// Section coordinates (block coordinates divided by 16, rounding down).
    pub section: (i32, i32, i32),
    /// `(x, y, z, state)` with x, y and z relative to the section (0 to 15).
    pub blocks: Vec<(u8, u8, u8, i32)>,
}

impl Packet for SectionBlocksUpdate {
    const ID: i32 = 0x57;
}

impl Encode for SectionBlocksUpdate {
    fn encode(&self, out: &mut Vec<u8>) {
        let (x, y, z) = self.section;
        let packed = ((i64::from(x) & 0x3F_FFFF) << 42) | ((i64::from(z) & 0x3F_FFFF) << 20) | (i64::from(y) & 0xF_FFFF);
        out.write_i64(packed);
        out.write_varint(self.blocks.len() as i32);
        for &(bx, by, bz, state) in &self.blocks {
            let local = (i64::from(bx & 15) << 8) | (i64::from(bz & 15) << 4) | i64::from(by & 15);
            out.write_varlong((i64::from(state) << 12) | local);
        }
    }
}

/// Clientbound, Play state, ID 0x04 (Acknowledge Block Change).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BlockChangedAck {
    pub sequence: i32,
}

impl Packet for BlockChangedAck {
    const ID: i32 = 0x05;
}

impl Encode for BlockChangedAck {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_varint(self.sequence);
    }
}

/// The kinds of word a command argument can be, as the client completes them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArgType {
    /// A player's name (the client suggests the names in the player list).
    Player,
    Integer,
    Float,
    /// Three coordinates; `~` works and the client suggests the block you look at.
    BlockPos,
    /// Three coordinates that may have decimals.
    Position,
    /// A block with optional properties.
    BlockState,
    /// One word.
    Word,
    /// The rest of the line.
    Text,
    /// The rest of the line, said to somebody: a game with a chat key signs it.
    Message,
}

/// One node of a command's tree: a word to type, or an argument.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Spec {
    pub name: &'static str,
    /// `None` for a word to type exactly, otherwise the kind of argument.
    pub arg: Option<ArgType>,
    /// Whether the command may end here.
    pub run: bool,
    pub next: Vec<Spec>,
}

impl Spec {
    /// A word to type, after which the command may end.
    pub fn word(name: &'static str, next: Vec<Spec>) -> Self {
        Self { name, arg: None, run: true, next }
    }

    /// A word to type that needs something after it.
    pub fn word_then(name: &'static str, next: Vec<Spec>) -> Self {
        Self { name, arg: None, run: false, next }
    }

    /// An argument after which the command may end.
    pub fn arg(name: &'static str, kind: ArgType, next: Vec<Spec>) -> Self {
        Self { name, arg: Some(kind), run: true, next }
    }

    /// An argument that needs something after it.
    pub fn arg_then(name: &'static str, kind: ArgType, next: Vec<Spec>) -> Self {
        Self { name, arg: Some(kind), run: false, next }
    }
}

/// Clientbound, Play state, ID 0x10 (Commands): the command tree, which makes
/// the client complete command names and the words and names after them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Commands {
    pub commands: Vec<Spec>,
}

impl Commands {
    const LITERAL: u8 = 0b01;
    const ARGUMENT: u8 = 0b10;
    const EXECUTABLE: u8 = 0b100;
    const ASKS: u8 = 0b1_0000;

    fn write_node(spec: &Spec, nodes: &mut Vec<Node>) -> usize {
        let mut flags = if spec.arg.is_some() { Self::ARGUMENT } else { Self::LITERAL };
        // What is typed freely is the server's to complete.
        if matches!(spec.arg, Some(ArgType::Word | ArgType::Text)) {
            flags |= Self::ASKS;
        }
        if spec.run {
            flags |= Self::EXECUTABLE;
        }
        let index = nodes.len();
        nodes.push(Node { flags, children: Vec::new(), name: spec.name, arg: spec.arg });
        for child in &spec.next {
            let child = Self::write_node(child, nodes);
            nodes[index].children.push(child);
        }
        index
    }
}

impl Packet for Commands {
    const ID: i32 = 0x11;
}

/// One node of the tree before it is written.
struct Node {
    flags: u8,
    children: Vec<usize>,
    name: &'static str,
    arg: Option<ArgType>,
}

impl Encode for Commands {
    fn encode(&self, out: &mut Vec<u8>) {
        // Node 0 is the root.
        let mut nodes = vec![Node { flags: 0, children: Vec::new(), name: "", arg: None }];
        for command in &self.commands {
            let index = Self::write_node(command, &mut nodes);
            nodes[0].children.push(index);
        }
        out.write_varint(nodes.len() as i32);
        for node in &nodes {
            out.write_u8(node.flags);
            out.write_varint(node.children.len() as i32);
            for &child in &node.children {
                out.write_varint(child as i32);
            }
            if node.flags & 0b11 != 0 {
                out.write_string(node.name);
            }
            if let Some(kind) = node.arg {
                match kind {
                    // The ids are positions in the game's argument type registry
                    // (26.4 sorts it by name); words and text carry nothing more.
                    ArgType::Word => out.write_varint(62),
                    ArgType::Text => out.write_varint(20),
                    ArgType::Message => out.write_varint(33),
                    ArgType::Integer => {
                        out.write_varint(24);
                        out.write_u8(0);
                    }
                    ArgType::Float => {
                        out.write_varint(15);
                        out.write_u8(0);
                    }
                    ArgType::Player => out.write_varint(18),
                    ArgType::BlockPos => out.write_varint(1),
                    ArgType::Position => {
                        out.write_varint(61);
                        out.write_bool(true); // centre the block coordinates
                    }
                    ArgType::BlockState => out.write_varint(3),
                }
            }
            if node.flags & Self::ASKS != 0 {
                // (The kind of suggestions, by its number in the game's list: 0 asks the server.)
                out.write_varint(0);
            }
        }
        out.write_varint(0); // root index
    }
}

/// Serverbound, Play state, ID 0x09 (Chat Message).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatMessage {
    pub message: String,
    pub timestamp_millis: i64,
    pub salt: i64,
    /// Whether the client signed the message.
    pub signed: bool,
    /// The signature, when it did (256 bytes).
    pub signature: Option<Vec<u8>>,
    /// Which signed messages the game had seen when it sent this.
    pub seen: SeenUpdate,
}

/// What a game says of the signed messages it has been sent: how many more have left the
/// window of the last twenty since it last said, which of the twenty it has shown, and a sum
/// over their signatures (0 = not given).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SeenUpdate {
    pub offset: i32,
    pub shown: u32,
    pub checksum: u8,
}

impl Decode for SeenUpdate {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        let offset = r.read_varint()?;
        let bits = r.read_bytes(3)?;
        let shown = u32::from(bits[0]) | u32::from(bits[1]) << 8 | u32::from(bits[2]) << 16;
        Ok(Self { offset, shown, checksum: r.read_u8()? })
    }
}

impl Packet for ChatMessage {
    const ID: i32 = serverbound::CHAT;
}

impl Decode for ChatMessage {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        let message = r.read_string(256)?;
        let timestamp_millis = r.read_i64()?;
        let salt = r.read_i64()?;
        let signed = r.read_bool()?;
        let signature = if signed { Some(r.read_bytes(256)?.to_vec()) } else { None };
        let seen = SeenUpdate::decode(r)?;
        Ok(Self { message, timestamp_millis, salt, signed, signature, seen })
    }
}

/// Serverbound, Play state, ID 0x07 (Chat Command): a command without the `/`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatCommand {
    pub command: String,
}

impl Packet for ChatCommand {
    const ID: i32 = serverbound::CHAT_COMMAND;
}

impl Decode for ChatCommand {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        Ok(Self { command: r.read_string(32767)? })
    }
}

/// Serverbound, Play state, ID 0x08 (Signed Chat Command): a command with its arguments signed.
/// Titan does not check the signatures, so only the command is kept; what follows it (the time,
/// the salt, the signatures and which messages were seen) is passed over.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignedChatCommand {
    pub command: String,
    pub timestamp_millis: i64,
    pub salt: i64,
    /// The arguments the game signed, by name, each with its signature (each is one more
    /// link of its chain).
    pub signatures: Vec<(String, Vec<u8>)>,
    pub seen: SeenUpdate,
}

impl Packet for SignedChatCommand {
    const ID: i32 = serverbound::CHAT_COMMAND_SIGNED;
}

impl Decode for SignedChatCommand {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        let command = r.read_string(32767)?;
        type Rest = (i64, i64, Vec<(String, Vec<u8>)>, SeenUpdate);
        let rest = |r: &mut Reader<'_>| -> Result<Rest> {
            let timestamp_millis = r.read_i64()?;
            let salt = r.read_i64()?;
            let mut signatures = Vec::new();
            for _ in 0..r.read_varint()?.clamp(0, 8) {
                signatures.push((r.read_string(16)?, r.read_bytes(256)?.to_vec()));
            }
            Ok((timestamp_millis, salt, signatures, SeenUpdate::decode(r)?))
        };
        // An older game's command, as the translator hands it on, need not carry the rest.
        let (timestamp_millis, salt, signatures, seen) = rest(r).unwrap_or_default();
        r.read_bytes(r.remaining())?;
        Ok(Self { command, timestamp_millis, salt, signatures, seen })
    }
}

/// Serverbound, Play state, ID 0x2B (Player Input): which keys are held.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlayerInput {
    pub flags: u8,
}

impl PlayerInput {
    pub const FORWARD: u8 = 1;
    pub const BACKWARD: u8 = 2;
    pub const LEFT: u8 = 4;
    pub const RIGHT: u8 = 8;
    pub const JUMP: u8 = 16;
    pub const SHIFT: u8 = 32;
    pub const SPRINT: u8 = 64;

    /// Whether the sneak key is held.
    pub fn sneaking(self) -> bool {
        self.flags & Self::SHIFT != 0
    }
}

impl Packet for PlayerInput {
    const ID: i32 = serverbound::PLAYER_INPUT;
}

impl Decode for PlayerInput {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        Ok(Self { flags: r.read_u8()? })
    }
}

impl Encode for PlayerInput {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_u8(self.flags);
    }
}

/// What a Player Command asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommandAction {
    StartSprinting,
    StopSprinting,
    /// Leaving a bed, riding jumps, opening the inventory, gliding: not handled.
    Other(i32),
}

/// Serverbound, Play state, ID 0x2A (Player Command).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlayerCommand {
    pub entity_id: i32,
    pub action: CommandAction,
    pub data: i32,
}

impl Packet for PlayerCommand {
    const ID: i32 = serverbound::PLAYER_COMMAND;
}

impl Decode for PlayerCommand {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        let entity_id = r.read_varint()?;
        let action = match r.read_varint()? {
            1 => CommandAction::StartSprinting,
            2 => CommandAction::StopSprinting,
            other => CommandAction::Other(other),
        };
        Ok(Self { entity_id, action, data: r.read_varint()? })
    }
}

/// Serverbound, Play state, ID 0x28 (Player Abilities): the player started or stopped flying.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClientAbilities {
    pub flying: bool,
}

impl Packet for ClientAbilities {
    const ID: i32 = serverbound::PLAYER_ABILITIES;
}

impl Decode for ClientAbilities {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        Ok(Self { flying: r.read_u8()? & 0x02 != 0 })
    }
}

/// Serverbound, Play state, ID 0x2E (Punch): the player swung their arm.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Punch;

impl Packet for Punch {
    const ID: i32 = serverbound::PUNCH;
}

impl Decode for Punch {
    fn decode(_: &mut Reader<'_>) -> Result<Self> {
        Ok(Self)
    }
}

/// Clientbound, Play state, ID 0x7B (Swing Animation): an entity swings an arm.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SwingAnimation {
    pub entity_id: i32,
    pub off_hand: bool,
}

impl Packet for SwingAnimation {
    const ID: i32 = 0x7C;
}

impl Encode for SwingAnimation {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_varint(self.entity_id);
        out.write_varint(i32::from(self.off_hand));
        out.write_varint(1); // the ordinary "whack" swing...
        out.write_varint(6); // ...lasting six ticks
    }
}

/// Indices of the pieces of entity data Titan sets on players.
pub mod entity_data {
    /// Status flags (a byte): see [`SNEAKING`] and [`SPRINTING`].
    pub const FLAGS: u8 = 0;
    /// The pose.
    pub const POSE: u8 = 6;
    /// Main hand: 0 left, 1 right.
    pub const MAIN_HAND: u8 = 15;
    /// Which parts of the skin are shown (a byte).
    pub const SKIN_PARTS: u8 = 16;

    pub const ON_FIRE: u8 = 1;
    pub const SNEAKING: u8 = 1 << 1;
    pub const SPRINTING: u8 = 1 << 3;
    /// Swimming (sprinting under water).
    pub const SWIMMING: u8 = 1 << 4;
    pub const INVISIBLE: u8 = 1 << 5;
    pub const GLOWING: u8 = 1 << 6;
    /// Gliding with an elytra.
    pub const FALL_FLYING: u8 = 1 << 7;

    pub const POSE_STANDING: i32 = 0;
    pub const POSE_FALL_FLYING: i32 = 1;
    pub const POSE_SLEEPING: i32 = 2;
    /// Swimming, or crawling where nothing taller fits.
    pub const POSE_SWIMMING: i32 = 3;
    pub const POSE_CROUCHING: i32 = 5;
    /// Where a living entity sleeps (an optional block position).
    pub const SLEEPING_POS: u8 = 14;
}

/// One value of an entity's synchronised data.
#[derive(Debug, Clone, PartialEq)]
pub enum DataEntry {
    Flags(u8),
    Pose(i32),
    MainHand(i32),
    SkinParts(u8),
    /// A whole number at the given place (a creeper's swelling, for one).
    Int(u8, i32),
    /// A yes or no at the given place (whether an animal is a baby).
    Bool(u8, bool),
    /// A number with a fraction at the given place (a creature's health).
    Float(u8, f32),
    /// A villager's look: its kind (by biome), job and level.
    Villager { kind: i32, profession: i32, level: i32 },
    /// A zombie villager's: the same, in its own place.
    ZombieVillager { kind: i32, profession: i32, level: i32 },
    /// The bed a player or villager lies in, if any.
    SleepingAt(Option<(i32, i32, i32)>),
    /// A number that may be missing (what a firework rocket is attached to).
    OptionalUnsigned(u8, Option<i32>),
    /// A small number at the given place (how far a shulker has opened).
    Byte(u8, u8),
    /// A block state that may be missing (what an enderman carries).
    OptionalBlock(u8, Option<u16>),
    /// One of a list the game keeps (a cat's or a wolf's variety): the place, the
    /// number of the kind of list in the game's data types, and which of the list.
    Listed(u8, i32, i32),
    /// The name a creature was given with a name tag, if any.
    Name(Option<String>),
    /// Anything else: the place, the number of its data type, and its bytes.
    Raw(u8, i32, Vec<u8>),
}

impl DataEntry {
    // Serializer type IDs, in the order the game registers its data types:
    // 0 byte, 1 int, 3 float, 6 optional text, 8 boolean, 11 block position,
    // 15 optional block state, 19 optional varint, 20 pose, 42 humanoid arm.
    const BYTE: i32 = 0;
    const POSE: i32 = 20;
    const HUMANOID_ARM: i32 = 42;
}

/// Clientbound, Play state, ID 0x07 (Block Entity Data): the data of one block entity.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlockEntityData {
    pub pos: (i32, i32, i32),
    /// The id in the `minecraft:block_entity_type` registry.
    pub kind: i32,
    /// The data as an unnamed network compound tag.
    pub nbt: Vec<u8>,
}

impl Packet for BlockEntityData {
    const ID: i32 = 0x07;
}

impl Encode for BlockEntityData {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_i64(pack_position(self.pos.0, self.pos.1, self.pos.2));
        out.write_varint(self.kind);
        out.extend_from_slice(&self.nbt);
    }
}

/// Clientbound, Play state, ID 0x3E (Open Sign Editor).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OpenSignEditor {
    pub pos: (i32, i32, i32),
    pub front: bool,
}

impl Packet for OpenSignEditor {
    const ID: i32 = 0x3E;
}

impl Encode for OpenSignEditor {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_i64(pack_position(self.pos.0, self.pos.1, self.pos.2));
        out.write_bool(self.front);
    }
}

/// Serverbound, Play state, ID 0x3E (Update Sign): the player finished editing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateSign {
    pub pos: (i32, i32, i32),
    pub front: bool,
    pub lines: [String; 4],
}

impl Packet for UpdateSign {
    const ID: i32 = serverbound::SIGN_UPDATE;
}

impl Decode for UpdateSign {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        let pos = unpack_position(r.read_i64()?);
        // The four lines come first; which side was written comes last.
        let lines = [r.read_string(384)?, r.read_string(384)?, r.read_string(384)?, r.read_string(384)?];
        Ok(Self { pos, front: r.read_bool()?, lines })
    }
}

/// Clientbound, Play state, ID 0x69 (Set Equipment): what an entity holds and wears.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetEquipment {
    pub entity_id: i32,
    /// Equipment slot (0 main hand, 1 off hand, 2 feet, 3 legs, 4 chest, 5 head)
    /// and the stack as the client wrote it.
    pub entries: Vec<(u8, Vec<u8>)>,
}

impl Packet for SetEquipment {
    const ID: i32 = 0x69;
}

impl Encode for SetEquipment {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_varint(self.entity_id);
        for (i, (slot, stack)) in self.entries.iter().enumerate() {
            out.write_u8(if i + 1 < self.entries.len() { slot | 0x80 } else { *slot });
            put_stack(out, stack);
        }
    }
}

/// Clientbound, Play state, ID 0x66 (Set Entity Metadata).
#[derive(Debug, Clone, PartialEq)]
pub struct SetEntityData {
    pub entity_id: i32,
    pub entries: Vec<DataEntry>,
}

impl Packet for SetEntityData {
    const ID: i32 = 0x66;
}

impl Encode for SetEntityData {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_varint(self.entity_id);
        for entry in &self.entries {
            match *entry {
                DataEntry::Flags(v) => {
                    out.write_u8(entity_data::FLAGS);
                    out.write_varint(DataEntry::BYTE);
                    out.write_u8(v);
                }
                DataEntry::Pose(v) => {
                    out.write_u8(entity_data::POSE);
                    out.write_varint(DataEntry::POSE);
                    out.write_varint(v);
                }
                DataEntry::MainHand(v) => {
                    out.write_u8(entity_data::MAIN_HAND);
                    out.write_varint(DataEntry::HUMANOID_ARM);
                    out.write_varint(v);
                }
                DataEntry::SkinParts(v) => {
                    out.write_u8(entity_data::SKIN_PARTS);
                    out.write_varint(DataEntry::BYTE);
                    out.write_u8(v);
                }
                DataEntry::Bool(index, v) => {
                    out.write_u8(index);
                    out.write_varint(8);
                    out.write_bool(v);
                }
                DataEntry::Int(index, v) => {
                    out.write_u8(index);
                    out.write_varint(1);
                    out.write_varint(v);
                }
                DataEntry::Byte(index, v) => {
                    out.write_u8(index);
                    out.write_varint(DataEntry::BYTE);
                    out.write_u8(v);
                }
                DataEntry::Listed(index, kind, which) => {
                    out.write_u8(index);
                    out.write_varint(kind);
                    out.write_varint(which);
                }
                DataEntry::Name(ref name) => {
                    out.write_u8(2);
                    out.write_varint(6);
                    out.write_bool(name.is_some());
                    if let Some(name) = name {
                        text::write_component_nbt(out, name, None);
                    }
                }
                DataEntry::Raw(index, kind, ref bytes) => {
                    out.write_u8(index);
                    out.write_varint(kind);
                    out.extend_from_slice(bytes);
                }
                DataEntry::OptionalBlock(index, v) => {
                    out.write_u8(index);
                    out.write_varint(15);
                    out.write_varint(i32::from(v.unwrap_or(0)));
                }
                DataEntry::OptionalUnsigned(index, v) => {
                    out.write_u8(index);
                    out.write_varint(19);
                    out.write_varint(v.map_or(0, |v| v + 1));
                }
                DataEntry::SleepingAt(at) => {
                    out.write_u8(entity_data::SLEEPING_POS);
                    out.write_varint(11);
                    out.write_bool(at.is_some());
                    if let Some((x, y, z)) = at {
                        out.write_i64(pack_position(x, y, z));
                    }
                }
                DataEntry::Float(index, v) => {
                    out.write_u8(index);
                    out.write_varint(3);
                    out.write_f32(v);
                }
                DataEntry::Villager { kind, profession, level } | DataEntry::ZombieVillager { kind, profession, level } => {
                    // A villager's: entity 0-7, living 8-14, mob 15, ageable 16-17, abstract villager 18,
                    // then its data. A zombie villager's: zombie 16-18, converting 19, then its data.
                    out.write_u8(if matches!(entry, DataEntry::ZombieVillager { .. }) { 21 } else { 19 });
                    out.write_varint(18); // the villager data serializer
                    out.write_varint(kind);
                    out.write_varint(profession);
                    out.write_varint(level);
                }
            }
        }
        out.write_u8(0xFF); // end of the list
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
    fn a_packed_vector_reads_back_as_it_was() {
        for v in [(0.0, 0.0, 0.0), (0.25, 1.5, -0.3), (7.9, -3.0, 12.25)] {
            let mut out = Vec::new();
            write_lp_vec3(&mut out, v);
            let mut r = Reader::new(&out);
            let got = read_lp_vec3(&mut r).unwrap();
            assert!(r.is_empty() && (got.0 - v.0).abs() < 0.001 && (got.1 - v.1).abs() < 0.001 && (got.2 - v.2).abs() < 0.001, "{v:?} {got:?}");
        }
    }

    #[test]
    fn a_signed_command_keeps_only_the_command() {
        // "list", then a time, a salt, no signed arguments and what was seen
        let mut body = vec![4, b'l', b'i', b's', b't'];
        body.extend_from_slice(&[0; 16]);
        body.extend_from_slice(&[0, 0, 0, 0, 0, 0]);
        let mut r = Reader::new(&body);
        assert_eq!(SignedChatCommand::decode(&mut r).unwrap().command, "list");
        assert!(r.is_empty());
    }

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
        assert_eq!(LoginPlay::ID, 51);
        assert_eq!(KeepAlive::ID, 46);
        assert_eq!(LEVEL_CHUNK_WITH_LIGHT_ID, 47);
        assert_eq!(GameEvent::ID, 40);
        assert_eq!(SetCenterChunk::ID, 97);
        assert_eq!(SetDefaultSpawnPosition::ID, 100);
        assert_eq!(SyncPlayerPosition::ID, 74);
        assert_eq!(ChunkBatchStart::ID, 13);
        assert_eq!(ChunkBatchFinished::ID, 12);
        assert_eq!(PlayerAbilities::ID, 66);
        assert_eq!(PlayDisconnect::ID, 33);
        assert_eq!(KeepAliveResponse::ID, 28);
        assert_eq!(PlayerInfoUpdate::ID, 72);
        assert_eq!(PlayerInfoRemove::ID, 71);
        assert_eq!(SystemChat::ID, 125);
        assert_eq!(SetTime::ID, 116);
        assert_eq!(Commands::ID, 17);
        assert_eq!(SpawnPlayer::ID, 1);
        assert_eq!(RemoveEntities::ID, 79);
        assert_eq!(MoveEntityPos::ID, 55);
        assert_eq!(MoveEntityPosRot::ID, 56);
        assert_eq!(MoveEntityRot::ID, 58);
        assert_eq!(RotateHead::ID, 86);
        assert_eq!(EntityPositionSync::ID, 36);
        assert_eq!(serverbound::MOVE_PLAYER_ROT, 32);
        assert_eq!(PlayerAction::ID, 41);
        assert_eq!(UseItemOn::ID, 66);
        assert_eq!(SetCarriedItem::ID, 54);
        assert_eq!(SetCreativeModeSlot::ID, 57);
        assert_eq!(BlockUpdate::ID, 9);
        assert_eq!(BlockChangedAck::ID, 5);
        assert_eq!(PlayerInput::ID, 43);
        assert_eq!(PlayerCommand::ID, 42);
        assert_eq!(Punch::ID, 46);
        assert_eq!(SwingAnimation::ID, 124);
        assert_eq!(SetEntityData::ID, 102);
        assert_eq!(serverbound::CLIENT_INFORMATION, 14);
        assert_eq!(serverbound::MOVE_PLAYER_STATUS_ONLY, 33);
        assert_eq!(ChatMessage::ID, 9);
        assert_eq!(ChatCommand::ID, 7);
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

    #[test]
    fn angles_wrap_like_vanilla() {
        assert_eq!(pack_angle(0.0), 0);
        assert_eq!(pack_angle(90.0), 64);
        assert_eq!(pack_angle(180.0), 128);
        assert_eq!(pack_angle(-90.0), 192);
        assert_eq!(pack_angle(360.0), 0);
        assert_eq!(pack_angle(-0.5), 255);
    }

    #[test]
    fn quantize_rounds_to_the_nearest_4096th() {
        assert_eq!(quantize(1.0), 4096);
        assert_eq!(quantize(-1.0), -4096);
        assert_eq!(quantize(0.5 / 4096.0), 1, "halves round away from zero");
        assert_eq!(quantize(0.4 / 4096.0), 0);
    }

    #[test]
    fn move_packets_decode_by_id() {
        let mut pos_rot = Vec::new();
        for v in [1.5f64, 64.0, -2.0] {
            pos_rot.write_f64(v);
        }
        pos_rot.write_f32(90.0);
        pos_rot.write_f32(-10.0);
        pos_rot.write_u8(1);
        let m = PlayerMove::decode(serverbound::MOVE_PLAYER_POS_ROT, &pos_rot).unwrap();
        assert_eq!(m.position, Some((1.5, 64.0, -2.0)));
        assert_eq!(m.rotation, Some((90.0, -10.0)));
        assert!(m.on_ground);

        let status = PlayerMove::decode(serverbound::MOVE_PLAYER_STATUS_ONLY, &[0]).unwrap();
        assert_eq!((status.position, status.rotation, status.on_ground), (None, None, false));
        // Trailing bytes and truncation are rejected.
        assert!(PlayerMove::decode(serverbound::MOVE_PLAYER_STATUS_ONLY, &[0, 0]).is_err());
        assert!(PlayerMove::decode(serverbound::MOVE_PLAYER_POS, &pos_rot[..10]).is_err());
    }

    /// Prints the command packet in hex, for checking against the game's own decoder.
    #[test]
    #[ignore = "debugging aid"]
    fn dump_command_packet() {
        let mut out = Vec::new();
        Commands { commands: vec![Spec::word("help", vec![Spec::arg("page", ArgType::Integer, vec![])]), Spec::word("gmc", vec![Spec::arg("player", ArgType::Player, vec![])]), Spec::word_then("time", vec![Spec::arg("ticks", ArgType::Integer, vec![]), Spec::arg("v", ArgType::Position, vec![]), Spec::arg("f", ArgType::Float, vec![]), Spec::arg("t", ArgType::Text, vec![]), Spec::arg("b", ArgType::BlockPos, vec![Spec::arg("s", ArgType::BlockState, vec![])]), Spec::arg("w", ArgType::Word, vec![])])] }.encode(&mut out);
        println!("HEX {}", out.iter().map(|b| format!("{b:02x}")).collect::<String>());
    }

    #[test]
    fn equipment_marks_all_but_the_last_slot() {
        let mut out = Vec::new();
        SetEquipment { entity_id: 3, entries: vec![(0, vec![1, 1, 0, 0]), (5, vec![0])] }.encode(&mut out);
        assert_eq!(out, vec![3, 0x80, 1, 1, 0, 0, 5, 0]);
    }

    #[test]
    fn command_tree_layout() {
        let mut out = Vec::new();
        Commands { commands: vec![Spec::word("help", vec![]), Spec::word("gmc", vec![Spec::arg("player", ArgType::Player, vec![])]), Spec::word_then("time", vec![Spec::arg("ticks", ArgType::Integer, vec![])])] }.encode(&mut out);
        let mut want: Vec<u8> = vec![6, 0, 3, 1, 2, 4]; // six nodes; the root has children 1, 2 and 4
        want.extend([5, 0, 4]); // 1: literal and executable
        want.extend(b"help");
        want.extend([5, 1, 3, 3]); // 2: literal and executable, child 3
        want.extend(b"gmc");
        want.extend([6, 0, 6]); // 3: executable argument
        want.extend(b"player");
        want.push(18); // game profile (26.4 numbering)
        want.extend([1, 1, 5, 4]); // 4: literal, child 5
        want.extend(b"time");
        want.extend([6, 0, 5]); // 5: executable argument
        want.extend(b"ticks");
        want.extend([24, 0]); // integer without limits
        want.push(0); // the root is node 0
        assert_eq!(out, want);
    }

    fn unhex(s: &str) -> Vec<u8> {
        (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect()
    }

    // The next three fixtures were produced by the vanilla client's own
    // encoders (`ServerboundChatPacket.STREAM_CODEC` and friends in 26.3), so
    // they check our parsers against the real wire format, not our reading of it.
    #[test]
    fn decodes_vanilla_unsigned_chat() {
        let body = unhex("0b68656c6c6f20776f726c640000018bcfe5687b000000000000002a00030100085a");
        let chat = crate::RawPacket { id: ChatMessage::ID, body }.decode::<ChatMessage>().unwrap();
        assert_eq!(chat.message, "hello world");
        assert_eq!(chat.timestamp_millis, 1_700_000_000_123);
        assert_eq!(chat.salt, 42);
        assert!(!chat.signed);
    }

    #[test]
    fn decodes_vanilla_signed_chat() {
        let body = unhex("097369676e656420c3a90000000000000005fffffffffffffff901000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f202122232425262728292a2b2c2d2e2f303132333435363738393a3b3c3d3e3f404142434445464748494a4b4c4d4e4f505152535455565758595a5b5c5d5e5f606162636465666768696a6b6c6d6e6f707172737475767778797a7b7c7d7e7f808182838485868788898a8b8c8d8e8f909192939495969798999a9b9c9d9e9fa0a1a2a3a4a5a6a7a8a9aaabacadaeafb0b1b2b3b4b5b6b7b8b9babbbcbdbebfc0c1c2c3c4c5c6c7c8c9cacbcccdcecfd0d1d2d3d4d5d6d7d8d9dadbdcdddedfe0e1e2e3e4e5e6e7e8e9eaebecedeeeff0f1f2f3f4f5f6f7f8f9fafbfcfdfeff030100085a");
        let chat = crate::RawPacket { id: ChatMessage::ID, body }.decode::<ChatMessage>().unwrap();
        assert_eq!(chat.message, "signed \u{e9}");
        assert_eq!(chat.salt, -7);
        assert!(chat.signed);
    }

    #[test]
    fn decodes_vanilla_chat_command() {
        let body = unhex("046c697374");
        let cmd = crate::RawPacket { id: ChatCommand::ID, body }.decode::<ChatCommand>().unwrap();
        assert_eq!(cmd.command, "list");
    }

    #[test]
    fn truncated_chat_is_rejected() {
        let mut body = unhex("0b68656c6c6f20776f726c640000018bcfe5687b000000000000002a00030100085a");
        body.truncate(body.len() - 1);
        assert!(crate::RawPacket { id: ChatMessage::ID, body }.decode::<ChatMessage>().is_err());
    }

    #[test]
    fn positions_round_trip_including_negatives() {
        for p in [(0, 0, 0), (10, -61, -3), (-100, 300, 77), (-1, -64, -1), (33_554_431, 2047, -33_554_432)] {
            assert_eq!(unpack_position(pack_position(p.0, p.1, p.2)), p);
        }
    }

    #[test]
    fn faces_point_where_directions_do() {
        assert_eq!(face_offset(1), Some((0, 1, 0)));
        assert_eq!(face_offset(2), Some((0, 0, -1)));
        assert_eq!(face_offset(5), Some((1, 0, 0)));
        assert_eq!(face_offset(6), None);
    }

    // Bytes below were produced by the vanilla encoders of 26.3 (`Fixtures.java`
    // in tools/verify), except the item stacks, whose layout is taken from the
    // vanilla decoder: count, item ID, then a components patch.
    #[test]
    fn decodes_vanilla_player_actions() {
        let start = unhex("00000002bfffffdfc30105");
        let a = crate::RawPacket { id: PlayerAction::ID, body: start }.decode::<PlayerAction>().unwrap();
        assert_eq!(a, PlayerAction { action: BlockAction::StartDestroy, pos: (10, -61, -3), face: 1, sequence: 5 });

        let abort = unhex("02ffffe7000004d12c0400");
        let a = crate::RawPacket { id: PlayerAction::ID, body: abort }.decode::<PlayerAction>().unwrap();
        assert_eq!(a, PlayerAction { action: BlockAction::AbortDestroy, pos: (-100, 300, 77), face: 4, sequence: 0 });
    }

    #[test]
    fn decodes_vanilla_use_item_on() {
        let main = unhex("000000010000002fc3013e8000003f8000003f400000000006");
        let u = crate::RawPacket { id: UseItemOn::ID, body: main }.decode::<UseItemOn>().unwrap();
        assert_eq!(u, UseItemOn { off_hand: false, pos: (4, -61, 2), face: 1, cursor: [0.25, 1.0, 0.75], inside: false, sequence: 6 });

        let off = unhex("01ffffffbfffff7046023f0000003f000000000000000100e807");
        let u = crate::RawPacket { id: UseItemOn::ID, body: off }.decode::<UseItemOn>().unwrap();
        assert_eq!(u, UseItemOn { off_hand: true, pos: (-2, 70, -9), face: 2, cursor: [0.5, 0.5, 0.0], inside: true, sequence: 1000 });
    }

    #[test]
    fn use_item_on_rejects_a_bad_face() {
        let mut body = unhex("000000010000002fc3013e8000003f8000003f400000000006");
        body[9] = 9; // the face byte
        assert!(crate::RawPacket { id: UseItemOn::ID, body }.decode::<UseItemOn>().is_err());
    }

    #[test]
    fn reads_the_start_of_creative_item_stacks() {
        let decode = |bytes: &[u8]| {
            crate::RawPacket { id: SetCreativeModeSlot::ID, body: bytes.to_vec() }
                .decode_prefix::<SetCreativeModeSlot>()
                .unwrap()
        };
        // slot 36, count 1, item 1 (stone), no components added or removed
        assert_eq!(decode(&[0, 36, 1, 1, 0, 0]), SetCreativeModeSlot { slot: 36, item: Some(1), stack: vec![1, 1, 0, 0] });
        // a stack with components (each value after its length): kept without the lengths
        let with = decode(&[0, 40, 64, 0xB2, 0x01, 1, 0, 0x05, 2, 0xFF, 0x7F]);
        assert_eq!((with.item, with.stack), (Some(178), vec![64, 0xB2, 0x01, 1, 0, 0x05, 0xFF, 0x7F]));
        // an empty slot is a single zero count
        assert_eq!(decode(&[0, 36, 0]), SetCreativeModeSlot { slot: 36, item: None, stack: vec![0] });
        // negative slots (such as -1 for "dropped") decode too
        assert_eq!(decode(&[0xFF, 0xFF, 0]).slot, -1);
    }

    #[test]
    fn set_carried_item_reads_a_short() {
        let c = crate::RawPacket { id: SetCarriedItem::ID, body: vec![0, 3] }.decode::<SetCarriedItem>().unwrap();
        assert_eq!(c.slot, 3);
    }

    #[test]
    fn block_update_and_ack_layout() {
        let mut out = Vec::new();
        BlockUpdate { pos: (10, -61, -3), state: 9 }.encode(&mut out);
        assert_eq!(out, [0x00, 0x00, 0x02, 0xbf, 0xff, 0xff, 0xdf, 0xc3, 9]);
        let mut out = Vec::new();
        BlockChangedAck { sequence: 1000 }.encode(&mut out);
        assert_eq!(out, [0xe8, 0x07]);
    }

    #[test]
    fn player_input_flags() {
        let input = |flags| PlayerInput { flags };
        assert!(input(PlayerInput::SHIFT).sneaking());
        assert!(input(PlayerInput::FORWARD | PlayerInput::SHIFT | PlayerInput::SPRINT).sneaking());
        assert!(!input(PlayerInput::FORWARD | PlayerInput::JUMP | PlayerInput::SPRINT).sneaking());
        assert!(!input(0).sneaking());
    }

    #[test]
    fn player_commands_decode() {
        let decode = |bytes: &[u8]| {
            crate::RawPacket { id: PlayerCommand::ID, body: bytes.to_vec() }.decode::<PlayerCommand>().unwrap()
        };
        assert_eq!(
            decode(&[5, 1, 0]),
            PlayerCommand { entity_id: 5, action: CommandAction::StartSprinting, data: 0 }
        );
        assert_eq!(decode(&[0x90, 0x01, 2, 0]).action, CommandAction::StopSprinting);
        assert_eq!(decode(&[5, 6, 0]).action, CommandAction::Other(6), "open inventory");
        assert!(crate::RawPacket { id: PlayerCommand::ID, body: vec![5, 1] }.decode::<PlayerCommand>().is_err());
    }

    #[test]
    fn entity_data_is_encoded_with_the_registration_order_ids() {
        let mut out = Vec::new();
        SetEntityData {
            entity_id: 300,
            entries: vec![
                DataEntry::Flags(entity_data::SNEAKING | entity_data::SPRINTING),
                DataEntry::Pose(entity_data::POSE_CROUCHING),
                DataEntry::MainHand(1),
                DataEntry::SkinParts(0x7F),
            ],
        }
        .encode(&mut out);
        assert_eq!(
            out,
            [
                0xAC, 0x02, // entity 300
                0, 0, 0b1010, // index 0, byte, sneaking | sprinting
                6, 20, 5, // index 6, pose, crouching
                15, 42, 1, // index 15, humanoid arm, right
                16, 0, 0x7F, // index 16, byte, all skin parts
                0xFF, // end
            ]
        );
        let mut empty = Vec::new();
        SetEntityData { entity_id: 1, entries: vec![] }.encode(&mut empty);
        assert_eq!(empty, [1, 0xFF]);
    }

    #[test]
    fn swing_animation_layout() {
        let mut out = Vec::new();
        SwingAnimation { entity_id: 7, off_hand: false }.encode(&mut out);
        assert_eq!(out, [7, 0, 1, 6]);
        out.clear();
        SwingAnimation { entity_id: 7, off_hand: true }.encode(&mut out);
        assert_eq!(out, [7, 1, 1, 6]);
    }

    // Produced by the vanilla encoders of 26.3 (see docs/VERIFYING.md).
    #[test]
    fn decodes_vanilla_player_input() {
        let walk_sneaking = unhex("35");
        let input = crate::RawPacket { id: PlayerInput::ID, body: walk_sneaking }.decode::<PlayerInput>().unwrap();
        assert_eq!(input.flags, PlayerInput::FORWARD | PlayerInput::LEFT | PlayerInput::JUMP | PlayerInput::SHIFT);
        assert!(input.sneaking());
        let sprint = unhex("41");
        let input = crate::RawPacket { id: PlayerInput::ID, body: sprint }.decode::<PlayerInput>().unwrap();
        assert!(!input.sneaking());
        assert_eq!(input.flags, PlayerInput::FORWARD | PlayerInput::SPRINT);
    }

    #[test]
    fn section_blocks_update_packs_like_vanilla() {
        let p = SectionBlocksUpdate { section: (-1, -4, 2), blocks: vec![(3, 5, 7, 1), (15, 0, 0, 35_722)] };
        let mut out = Vec::new();
        p.encode(&mut out);
        let mut r = Reader::new(&out);
        let packed = r.read_i64().unwrap();
        assert_eq!(packed >> 42, -1, "x is the top 22 bits, sign-extended");
        assert_eq!((packed >> 20) & 0x3F_FFFF, 2);
        assert_eq!(((packed << 44) >> 44), -4, "y is the low 20 bits, sign-extended");
        assert_eq!(r.read_varint().unwrap(), 2);
        let mut varlong = || {
            let (mut v, mut shift) = (0i64, 0);
            loop {
                let b = r.read_u8().unwrap();
                v |= i64::from(b & 0x7F) << shift;
                shift += 7;
                if b & 0x80 == 0 {
                    return v;
                }
            }
        };
        let first = varlong();
        assert_eq!((first >> 12, (first >> 8) & 15, (first >> 4) & 15, first & 15), (1, 3, 7, 5));
        let second = varlong();
        assert_eq!((second >> 12, (second >> 8) & 15), (35_722, 15));
    }

    #[test]
    fn player_list_carries_skin_properties() {
        use crate::packets::login::Property;
        let entry = |properties: Vec<Property>| PlayerListEntry {
            uuid: Uuid::from_u128(1),
            name: "Notch".into(),
            game_mode: 1,
            properties: properties.into(),
        };
        let mut plain = Vec::new();
        PlayerInfoUpdate { players: vec![entry(vec![])] }.encode(&mut plain);
        let mut skinned = Vec::new();
        let textures = Property { name: "textures".into(), value: "VEVYVFVSRVM=".into(), signature: Some("c2ln".into()) };
        PlayerInfoUpdate { players: vec![entry(vec![textures])] }.encode(&mut skinned);
        assert!(skinned.len() > plain.len());
        assert!(skinned.windows(8).any(|w| w == b"textures") && skinned.windows(4).any(|w| w == b"c2ln"));
    }

    #[test]
    fn use_item_matches_the_vanilla_encoding() {
        // Produced by the game's own codec: main hand, sequence 300, yaw 90, pitch -45.5.
        let bytes = [0x00, 0xac, 0x02, 0x42, 0xb4, 0x00, 0x00, 0xc2, 0x36, 0x00, 0x00];
        let packet = UseItem::decode(&mut Reader::new(&bytes)).unwrap();
        assert_eq!(packet, UseItem { off_hand: false, sequence: 300, yaw: 90.0, pitch: -45.5 });
    }

    #[test]
    fn decodes_the_vanilla_punch() {
        // The packet has no fields at all.
        assert!(crate::RawPacket { id: Punch::ID, body: vec![] }.decode::<Punch>().is_ok());
        assert!(crate::RawPacket { id: Punch::ID, body: vec![0] }.decode::<Punch>().is_err());
    }

    #[test]
    fn a_command_block_set_reads_as_the_game_writes_it() {
        // Written by the game itself.
        let raw: Vec<u8> = [0x00, 0x00, 0x00, 0x40, 0x00, 0x00, 0x3f, 0xc4, 0x06].into_iter().chain(*b"say hi").chain([1, 5]).collect();
        let set = SetCommandBlock::decode(&mut Reader::new(&raw)).unwrap();
        assert_eq!(set, SetCommandBlock { pos: (1, -60, 3), command: "say hi".to_owned(), mode: 1, track_output: true, conditional: false, automatic: true });
    }
}

/// A stack as a click packet describes it: the item and count, with only a hash
/// of each changed component. `components` is how many components differ from
/// the item's defaults.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Hashed {
    pub item: i32,
    pub count: i32,
    pub components: usize,
}

fn read_hashed(r: &mut Reader<'_>) -> Result<Option<Hashed>> {
    if !r.read_bool()? {
        return Ok(None);
    }
    let item = r.read_varint()?;
    let count = r.read_varint()?;
    let added = r.read_varint()?;
    if !(0..=256).contains(&added) {
        return Err(ProtocolError::InvalidValue { what: "added components", value: added });
    }
    for _ in 0..added {
        r.read_varint()?;
        r.read_i32()?;
    }
    let removed = r.read_varint()?;
    if !(0..=256).contains(&removed) {
        return Err(ProtocolError::InvalidValue { what: "removed components", value: removed });
    }
    for _ in 0..removed {
        r.read_varint()?;
    }
    Ok(Some(Hashed { item, count, components: (added + removed) as usize }))
}

/// Serverbound, Play state, ID 0x12 (Container Click).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContainerClick {
    pub window: i32,
    pub state_id: i32,
    pub slot: i16,
    pub button: i8,
    /// 0 pick up, 1 quick move, 2 swap, 3 clone, 4 throw, 5 drag, 6 pick up all.
    pub mode: i32,
    /// Every slot the click changed, and what the client now shows in it.
    pub changed: Vec<(i16, Option<Hashed>)>,
    pub carried: Option<Hashed>,
}

impl Packet for ContainerClick {
    const ID: i32 = serverbound::CONTAINER_CLICK;
}

impl Decode for ContainerClick {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        let window = r.read_varint()?;
        let state_id = r.read_varint()?;
        let slot = r.read_i16()?;
        let button = r.read_u8()? as i8;
        let mode = r.read_varint()?;
        let n = r.read_varint()?;
        if !(0..=128).contains(&n) {
            return Err(ProtocolError::InvalidValue { what: "changed slots", value: n });
        }
        let mut changed = Vec::with_capacity(n as usize);
        for _ in 0..n {
            let slot = r.read_i16()?;
            changed.push((slot, read_hashed(r)?));
        }
        Ok(Self { window, state_id, slot, button, mode, changed, carried: read_hashed(r)? })
    }
}

/// Serverbound, Play state, ID 0x13 (Container Close).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ContainerCloseRequest {
    pub window: i32,
}

impl Packet for ContainerCloseRequest {
    const ID: i32 = serverbound::CONTAINER_CLOSE;
}

impl Decode for ContainerCloseRequest {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        Ok(Self { window: r.read_varint()? })
    }
}

/// One offer in a [`MerchantOffers`] packet.
#[derive(Debug, Clone, PartialEq)]
pub struct MerchantOffer {
    /// Item id and count of the first price.
    pub cost_a: (i32, i32),
    /// What the first price's item must carry, as the game writes an exact component match
    /// (how many, then each); empty for anything.
    pub cost_a_components: Vec<u8>,
    /// The item stack given, as the client writes stacks.
    pub result: Vec<u8>,
    pub cost_b: Option<(i32, i32)>,
    pub cost_b_components: Vec<u8>,
    pub out_of_stock: bool,
    pub uses: i32,
    pub max_uses: i32,
    pub xp: i32,
    /// What this buyer pays more or less than the first price.
    pub special_price: i32,
    pub price_multiplier: f32,
    /// How sought after it is: the game adds to the price by it.
    pub demand: i32,
}

/// Clientbound, Play state, ID 0x36 (Merchant Offers): what a villager trades.
#[derive(Debug, Clone, PartialEq)]
pub struct MerchantOffers {
    pub window: i32,
    pub offers: Vec<MerchantOffer>,
    pub level: i32,
    pub xp: i32,
    pub show_progress: bool,
    pub can_restock: bool,
}

impl Packet for MerchantOffers {
    const ID: i32 = 0x36;
}

impl Encode for MerchantOffers {
    fn encode(&self, out: &mut Vec<u8>) {
        let cost = |out: &mut Vec<u8>, (item, count): (i32, i32), components: &[u8]| {
            out.write_varint(item);
            out.write_varint(count);
            if components.is_empty() {
                out.write_varint(0); // no components asked for
            } else {
                out.extend_from_slice(components);
            }
        };
        out.write_varint(self.window);
        out.write_varint(self.offers.len() as i32);
        for o in &self.offers {
            cost(out, o.cost_a, &o.cost_a_components);
            out.extend_from_slice(&o.result);
            out.write_bool(o.cost_b.is_some());
            if let Some(b) = o.cost_b {
                cost(out, b, &o.cost_b_components);
            }
            out.write_bool(o.out_of_stock);
            out.write_i32(o.uses);
            out.write_i32(o.max_uses);
            out.write_i32(o.xp);
            out.write_i32(o.special_price);
            out.write_f32(o.price_multiplier);
            out.write_i32(o.demand);
        }
        out.write_varint(self.level);
        out.write_varint(self.xp);
        out.write_bool(self.show_progress);
        out.write_bool(self.can_restock);
    }
}

/// Clientbound, Play state, ID 0x2B (Open Mount Screen): opens the window of a horse or the like.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenMountScreen {
    pub window: i32,
    /// Columns of three in its chest, 0 without one.
    pub columns: i32,
    pub entity: i32,
}

impl Packet for OpenMountScreen {
    const ID: i32 = 0x2B;
}

impl Encode for OpenMountScreen {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_varint(self.window);
        out.write_varint(self.columns);
        out.write_i32(self.entity);
    }
}

/// Clientbound, Play state, ID 0x3D (Open Screen): opens a container window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenScreen {
    pub window: i32,
    /// 2 is the three-row chest.
    pub menu: i32,
    /// The title, as a text component in network NBT.
    pub title: Vec<u8>,
}

impl Packet for OpenScreen {
    const ID: i32 = 0x3D;
}

impl Encode for OpenScreen {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_varint(self.window);
        out.write_varint(self.menu);
        out.extend_from_slice(&self.title);
    }
}

/// Clientbound, Play state, ID 0x12 (Container Close): the server closes a window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ContainerClose {
    pub window: i32,
}

impl Packet for ContainerClose {
    const ID: i32 = 0x12;
}

impl Encode for ContainerClose {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_varint(self.window);
    }
}

#[cfg(test)]
mod container_tests {
    use super::*;

    #[test]
    fn a_click_written_by_the_game_decodes() {
        // From the game's own encoder: window 7, state 300, slot 5, right button, pick up,
        // slot 5 now three stone, slot 40 empty, carrying one stone.
        let hex = "07ac020005010002000501010300000028000101010000";
        let bytes: Vec<u8> = (0..hex.len() / 2).map(|i| u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).unwrap()).collect();
        let click = ContainerClick::decode(&mut Reader::new(&bytes)).unwrap();
        assert_eq!((click.window, click.state_id, click.slot, click.button, click.mode), (7, 300, 5, 1, 0));
        assert_eq!(click.changed, vec![(5, Some(Hashed { item: 1, count: 3, components: 0 })), (40, None)]);
        assert_eq!(click.carried, Some(Hashed { item: 1, count: 1, components: 0 }));
    }

    #[test]
    fn open_screen_matches_the_game() {
        let mut out = Vec::new();
        let mut title = Vec::new();
        text::write_plain_nbt(&mut title, "Chest");
        OpenScreen { window: 7, menu: 2, title }.encode(&mut out);
        assert_eq!(out, [0x07, 0x02, 0x08, 0x00, 0x05, b'C', b'h', b'e', b's', b't']);
    }
}

/// Clientbound, Play state, ID 0x7F (Tag Query): the data of a block or entity a player asked about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TagQueryAnswer {
    /// The number of the question.
    pub question: i32,
    /// The data in network NBT (a lone zero for none).
    pub nbt: Vec<u8>,
}

impl Packet for TagQueryAnswer {
    const ID: i32 = 0x7F;
}

impl Encode for TagQueryAnswer {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_varint(self.question);
        out.extend_from_slice(&self.nbt);
    }
}

/// The `minecraft:item` entity type.
pub const ITEM_ENTITY_TYPE: i32 = 74;

/// Clientbound, Play state, ID 0x01 (Spawn Entity), for a dropped item.
#[derive(Debug, Clone, PartialEq)]
pub struct SpawnItem {
    pub entity_id: i32,
    pub uuid: Uuid,
    pub x: f64,
    pub y: f64,
    pub z: f64,
    /// Blocks per tick; the client carries the item on from there.
    pub velocity: (f64, f64, f64),
}

impl Packet for SpawnItem {
    const ID: i32 = 0x01;
}

impl Encode for SpawnItem {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_varint(self.entity_id);
        out.write_uuid(self.uuid);
        out.write_varint(ITEM_ENTITY_TYPE);
        out.write_f64(self.x);
        out.write_f64(self.y);
        out.write_f64(self.z);
        write_lp_vec3(out, self.velocity);
        out.write_u8(0);
        out.write_u8(0);
        out.write_u8(0);
        out.write_varint(0);
    }
}

/// Clientbound, Play state, ID 0x66 (Set Entity Metadata), giving a dropped
/// item the stack it shows. The stack is as the client writes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemEntityData {
    pub entity_id: i32,
    pub stack: Vec<u8>,
}

impl Packet for ItemEntityData {
    const ID: i32 = 0x66;
}

impl Encode for ItemEntityData {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_varint(self.entity_id);
        out.write_u8(8); // the item entity's stack
        out.write_varint(7); // item stack serializer
        out.extend_from_slice(&self.stack);
        out.write_u8(0xFF);
    }
}

/// Clientbound, Play state, ID 0x80 (Take Item Entity): the pickup animation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TakeItemEntity {
    pub item: i32,
    pub collector: i32,
    pub count: i32,
}

impl Packet for TakeItemEntity {
    const ID: i32 = 0x80;
}

impl Encode for TakeItemEntity {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_varint(self.item);
        out.write_varint(self.collector);
        out.write_varint(self.count);
    }
}

/// Clientbound, Play state, ID 0x6F (Set Player Inventory): one slot of the
/// player's own inventory (0 to 8 the hotbar, 9 to 35 the rest).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetPlayerInventory {
    pub slot: i32,
    pub stack: Vec<u8>,
}

impl Packet for SetPlayerInventory {
    const ID: i32 = 0x6F;
}

impl Encode for SetPlayerInventory {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_varint(self.slot);
        put_stack(out, &self.stack);
    }
}

#[cfg(test)]
mod drop_tests {
    use super::*;

    #[test]
    fn spawn_and_pickup_match_the_game() {
        let mut out = Vec::new();
        SpawnItem { entity_id: 5, uuid: Uuid::from_u128(7), x: 1.5, y: 70.0, z: -2.5, velocity: (0.0, 0.0, 0.0) }.encode(&mut out);
        // The game's own bytes, with the angles zeroed as they are here.
        let expected = "05000000000000000000000000000000074a3ff80000000000004051800000000000c0040000000000000000000000";
        let hex: String = out.iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(hex, expected);
        let mut take = Vec::new();
        TakeItemEntity { item: 5, collector: 9, count: 3 }.encode(&mut take);
        assert_eq!(take, [5, 9, 3]);
    }
}

/// Clientbound, Play state, ID 0x6B (Set Health).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SetHealth {
    pub health: f32,
    pub food: i32,
    pub saturation: f32,
}

impl Packet for SetHealth {
    const ID: i32 = 0x6B;
}

impl Encode for SetHealth {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_f32(self.health);
        out.write_varint(self.food);
        out.write_f32(self.saturation);
    }
}

/// Clientbound, Play state, ID 0x46 (Player Combat Kill): the player died; shows the death screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlayerDied {
    pub entity_id: i32,
    pub message: String,
}

/// Player Combat Kill, as [`PlayerDied`], with the game's own death message
/// (`death.attack.mob` and the like), translated by the player's game.
#[derive(Debug, Clone, PartialEq)]
pub struct PlayerDiedTranslated {
    pub entity_id: i32,
    pub key: String,
    pub args: Vec<crate::text::TextPart>,
}

impl Packet for PlayerDiedTranslated {
    const ID: i32 = 0x46;
}

impl Encode for PlayerDiedTranslated {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_varint(self.entity_id);
        text::write_translated_nbt(out, &self.key, &self.args);
    }
}

/// System Chat with text the player's game translates (a death message, say).
#[derive(Debug, Clone, PartialEq)]
pub struct SystemChatTranslated {
    pub key: String,
    pub args: Vec<crate::text::TextPart>,
}

impl Packet for SystemChatTranslated {
    const ID: i32 = 0x7D;
}

impl Encode for SystemChatTranslated {
    fn encode(&self, out: &mut Vec<u8>) {
        text::write_translated_nbt(out, &self.key, &self.args);
        out.write_bool(false);
    }
}

impl Packet for PlayerDied {
    const ID: i32 = 0x46;
}

impl Encode for PlayerDied {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_varint(self.entity_id);
        text::write_styled_nbt(out, &self.message);
    }
}

/// Clientbound, Play state, ID 0x54 (Post Effects): the screen effects a player's game is to
/// draw with (shaders, by name), all of them at once.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PostEffects {
    pub effects: Vec<String>,
}

impl Packet for PostEffects {
    const ID: i32 = 0x54;
}

impl Encode for PostEffects {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_varint(self.effects.len() as i32);
        for effect in &self.effects {
            out.write_string(effect);
        }
    }
}

/// Clientbound, Play state, ID 0x40 (Pong Response): the number a ping request carried, back again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PongResponse {
    pub time: i64,
}

impl Packet for PongResponse {
    const ID: i32 = 0x40;
}

impl Encode for PongResponse {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_i64(self.time);
    }
}

/// Clientbound, Play state, ID 0x1F (Debug Sample): how long the server's last tick took, in
/// nanoseconds, for the debug screen's graph: all of it, the tick itself, tasks run between
/// ticks, and what was left of the fifty milliseconds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DebugSample {
    pub sample: [i64; 4],
}

impl Packet for DebugSample {
    const ID: i32 = 0x1F;
}

impl Encode for DebugSample {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_varint(self.sample.len() as i32);
        for nanos in self.sample {
            out.write_i64(nanos);
        }
        out.write_varint(0); // the kind of sample: tick time
    }
}

/// Clientbound, Play state, ID 0x58 (Select Advancements Tab): the tab the advancements
/// screen opens at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SelectAdvancementsTab {
    pub tab: Option<String>,
}

impl Packet for SelectAdvancementsTab {
    const ID: i32 = 0x58;
}

impl Encode for SelectAdvancementsTab {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_bool(self.tab.is_some());
        if let Some(tab) = &self.tab {
            out.write_string(tab);
        }
    }
}

/// Clientbound, Play state, ID 0x59 (Server Data): the server's message of the day and its
/// icon (a PNG), for a game that is on it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerData {
    pub motd: String,
    pub icon: Option<Vec<u8>>,
}

impl Packet for ServerData {
    const ID: i32 = 0x59;
}

impl Encode for ServerData {
    fn encode(&self, out: &mut Vec<u8>) {
        text::write_styled_nbt(out, &self.motd);
        out.write_bool(self.icon.is_some());
        if let Some(icon) = &self.icon {
            out.write_varint(icon.len() as i32);
            out.extend_from_slice(icon);
        }
    }
}

/// How the number beside a scoreboard line shows, when not as it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NumberFormat {
    /// Not at all.
    Blank,
    /// In a style: the style as NBT, as it goes on the wire.
    Styled(Vec<u8>),
    /// As these words in its place.
    Fixed(String),
}

impl NumberFormat {
    /// Writes one that may be there.
    pub fn write(format: Option<&Self>, out: &mut Vec<u8>) {
        out.write_bool(format.is_some());
        match format {
            Some(Self::Blank) => out.write_varint(0),
            Some(Self::Styled(style)) => {
                out.write_varint(1);
                out.extend_from_slice(style);
            }
            Some(Self::Fixed(words)) => {
                out.write_varint(2);
                text::write_styled_nbt(out, words);
            }
            None => {}
        }
    }
}

/// Clientbound, Play state (Set Objective): a scoreboard objective added (method 0), removed (1) or changed (2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetObjective {
    pub name: String,
    pub method: u8,
    pub display: String,
    /// Shown as hearts rather than a number.
    pub hearts: bool,
    /// How its numbers show, unless a line says otherwise.
    pub format: Option<NumberFormat>,
}

impl Packet for SetObjective {
    const ID: i32 = 0x6D;
}

impl Encode for SetObjective {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_string(&self.name);
        out.write_u8(self.method);
        if self.method != 1 {
            text::write_styled_nbt(out, &self.display);
            out.write_varint(i32::from(self.hearts));
            NumberFormat::write(self.format.as_ref(), out);
        }
    }
}

/// Clientbound, Play state (Set Score): one holder's score in an objective.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetScore {
    pub owner: String,
    pub objective: String,
    pub score: i32,
    /// Words shown for the line in place of the holder's name.
    pub shown: Option<String>,
    /// How this line's number shows.
    pub format: Option<NumberFormat>,
}

impl Packet for SetScore {
    const ID: i32 = 0x71;
}

impl Encode for SetScore {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_string(&self.owner);
        out.write_string(&self.objective);
        out.write_varint(self.score);
        out.write_bool(self.shown.is_some());
        if let Some(shown) = &self.shown {
            text::write_styled_nbt(out, shown);
        }
        NumberFormat::write(self.format.as_ref(), out);
    }
}

/// Clientbound, Play state (Reset Score): a holder's score taken away, in one objective or all.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResetScore {
    pub owner: String,
    pub objective: Option<String>,
}

impl Packet for ResetScore {
    const ID: i32 = 0x51;
}

impl Encode for ResetScore {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_string(&self.owner);
        out.write_bool(self.objective.is_some());
        if let Some(o) = &self.objective {
            out.write_string(o);
        }
    }
}

/// Clientbound, Play state (Set Display Objective): which objective a place shows
/// (0 the player list, 1 the sidebar, 2 below names, 3 to 18 a team colour's sidebar); empty for none.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetDisplayObjective {
    pub slot: i32,
    pub objective: String,
}

impl Packet for SetDisplayObjective {
    const ID: i32 = 0x65;
}

impl Encode for SetDisplayObjective {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_varint(self.slot);
        out.write_string(&self.objective);
    }
}

/// A team's settings, as Set Player Team sends them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TeamSettings {
    pub display: String,
    pub prefix: String,
    pub suffix: String,
    /// 0 always, 1 never, 2 hidden from other teams, 3 hidden from its own.
    pub nametag: i32,
    /// 0 always, 1 never, 2 push other teams, 3 push its own.
    pub collision: i32,
    /// The colour, 0 to 15 (black to white), if any.
    pub color: Option<i32>,
    /// 1 friendly fire, 2 see invisible teammates.
    pub options: u8,
}

/// Clientbound, Play state (Set Player Team): a team added (0, with its settings and members),
/// removed (1), changed (2), or players joining (3) or leaving (4) it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetPlayerTeam {
    pub name: String,
    pub method: u8,
    pub settings: Option<TeamSettings>,
    pub players: Vec<String>,
}

impl Packet for SetPlayerTeam {
    const ID: i32 = 0x70;
}

impl Encode for SetPlayerTeam {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_string(&self.name);
        out.write_u8(self.method);
        if matches!(self.method, 0 | 2) {
            let s = self.settings.clone().unwrap_or(TeamSettings { display: self.name.clone(), prefix: String::new(), suffix: String::new(), nametag: 0, collision: 0, color: None, options: 0 });
            text::write_styled_nbt(out, &s.display);
            text::write_styled_nbt(out, &s.prefix);
            text::write_styled_nbt(out, &s.suffix);
            out.write_varint(s.nametag);
            out.write_varint(s.collision);
            out.write_bool(s.color.is_some());
            if let Some(c) = s.color {
                out.write_varint(c);
            }
            out.write_u8(s.options);
        }
        if matches!(self.method, 0 | 3 | 4) {
            out.write_varint(self.players.len() as i32);
            for p in &self.players {
                out.write_string(p);
            }
        }
    }
}

/// Clientbound, Play state (Clear Titles): takes a title off the screen, and with `reset` forgets the times set.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClearTitles {
    pub reset: bool,
}

impl Packet for ClearTitles {
    const ID: i32 = 0x0F;
}

impl Encode for ClearTitles {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_bool(self.reset);
    }
}

/// Clientbound, Play state (Initialize World Border): the whole border, for a player joining.
/// Times are in ticks.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct InitializeBorder {
    pub center: (f64, f64),
    pub size: f64,
    pub target: f64,
    pub ticks: i64,
    /// The farthest from the middle of the world it can ever be.
    pub most: i32,
    pub warning_blocks: i32,
    pub warning_time: i32,
}

impl Packet for InitializeBorder {
    const ID: i32 = 0x2D;
}

impl Encode for InitializeBorder {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_f64(self.center.0);
        out.write_f64(self.center.1);
        out.write_f64(self.size);
        out.write_f64(self.target);
        out.write_varlong(self.ticks);
        out.write_varint(self.most);
        out.write_varint(self.warning_blocks);
        out.write_varint(self.warning_time);
    }
}

/// Clientbound, Play state (Set Border Center).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SetBorderCenter {
    pub center: (f64, f64),
}

impl Packet for SetBorderCenter {
    const ID: i32 = 0x5B;
}

impl Encode for SetBorderCenter {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_f64(self.center.0);
        out.write_f64(self.center.1);
    }
}

/// Clientbound, Play state, ID 0x5D (Set Border Size): the border is this wide at once.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SetBorderSize(pub f64);

impl Packet for SetBorderSize {
    const ID: i32 = 0x5D;
}

impl Encode for SetBorderSize {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_f64(self.0);
    }
}

/// Clientbound, Play state, ID 0x5E (Set Border Warning Delay): how many seconds before a
/// shrinking border comes their screen turns red.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SetBorderWarningDelay(pub i32);

impl Packet for SetBorderWarningDelay {
    const ID: i32 = 0x5E;
}

impl Encode for SetBorderWarningDelay {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_varint(self.0);
    }
}

/// Clientbound, Play state, ID 0x5F (Set Border Warning Distance): how many blocks from the
/// border it does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SetBorderWarningDistance(pub i32);

impl Packet for SetBorderWarningDistance {
    const ID: i32 = 0x5F;
}

impl Encode for SetBorderWarningDistance {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_varint(self.0);
    }
}

/// Clientbound, Play state (Set Border Lerp Size): the border grows or shrinks to `target` over `ticks`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SetBorderLerpSize {
    pub from: f64,
    pub target: f64,
    pub ticks: i64,
}

impl Packet for SetBorderLerpSize {
    const ID: i32 = 0x5C;
}

impl Encode for SetBorderLerpSize {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_f64(self.from);
        out.write_f64(self.target);
        out.write_varlong(self.ticks);
    }
}

/// Clientbound, Play state (Set Title Text): the big line of a title. Shown at once, with the times last set.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetTitleText {
    pub text: String,
}

impl Packet for SetTitleText {
    const ID: i32 = 0x75;
}

impl Encode for SetTitleText {
    fn encode(&self, out: &mut Vec<u8>) {
        text::write_styled_nbt(out, &self.text);
    }
}

/// Text whose NBT is ready made, in the chat window or above the hotbar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SystemChatNbt {
    pub nbt: Vec<u8>,
    pub overlay: bool,
}

impl Packet for SystemChatNbt {
    const ID: i32 = SystemChat::ID;
}

impl Encode for SystemChatNbt {
    fn encode(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(&self.nbt);
        out.write_bool(self.overlay);
    }
}

/// Clientbound, Play state, ID 0x5A (Set Action Bar Text): the line over the hotbar, its text's
/// NBT ready made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetActionBarNbt(pub Vec<u8>);

impl Packet for SetActionBarNbt {
    const ID: i32 = 0x5A;
}

impl Encode for SetActionBarNbt {
    fn encode(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(&self.0);
    }
}

/// Clientbound, Play state, ID 0x22 (Disguised Chat): something said that no player signed, shown
/// the way a chat type has it. The texts' NBT is ready made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DisguisedChat {
    pub message: Vec<u8>,
    /// The chat type's number in its registry.
    pub chat_type: i32,
    pub name: Vec<u8>,
}

impl Packet for DisguisedChat {
    const ID: i32 = 0x22;
}

impl Encode for DisguisedChat {
    fn encode(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(&self.message);
        out.write_varint(self.chat_type + 1); // (a holder: 0 would be one written out)
        out.extend_from_slice(&self.name);
        out.write_bool(false); // no one it is said to
    }
}

/// Clientbound, Play state, ID 0x63 (Set Cursor Item): the stack a player holds on the cursor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetCursorItem(pub Vec<u8>);

impl Packet for SetCursorItem {
    const ID: i32 = 0x63;
}

impl Encode for SetCursorItem {
    fn encode(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(&self.0);
    }
}

/// Clientbound, Play state, ID 0x00 (Bundle Delimiter): everything between two of these is taken
/// in at one go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BundleDelimiter;

impl Packet for BundleDelimiter {
    const ID: i32 = 0x00;
}

impl Encode for BundleDelimiter {
    fn encode(&self, _: &mut Vec<u8>) {}
}

/// Has a player's game take in the packets `write` adds to `out` at one go, so that nothing is
/// seen half there. (Not to be put inside another.)
pub fn bundled(out: &mut Vec<u8>, write: impl FnOnce(&mut Vec<u8>) -> Result<()>) -> Result<()> {
    crate::encode_typed(out, &BundleDelimiter)?;
    write(out)?;
    crate::encode_typed(out, &BundleDelimiter)
}

/// A title whose text's NBT is ready made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetTitleNbt(pub Vec<u8>);

impl Packet for SetTitleNbt {
    const ID: i32 = SetTitleText::ID;
}

impl Encode for SetTitleNbt {
    fn encode(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(&self.0);
    }
}

/// The smaller line under a title, its text's NBT ready made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetSubtitleNbt(pub Vec<u8>);

impl Packet for SetSubtitleNbt {
    const ID: i32 = SetSubtitleText::ID;
}

impl Encode for SetSubtitleNbt {
    fn encode(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(&self.0);
    }
}

/// Clientbound, Play state (Set Subtitle Text): the smaller line under a title, shown with the next title.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetSubtitleText {
    pub text: String,
}

impl Packet for SetSubtitleText {
    const ID: i32 = 0x73;
}

impl Encode for SetSubtitleText {
    fn encode(&self, out: &mut Vec<u8>) {
        text::write_styled_nbt(out, &self.text);
    }
}

/// Clientbound, Play state (Set Titles Animation): ticks a title takes to fade in, stays, and takes to fade out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SetTitlesAnimation {
    pub fade_in: i32,
    pub stay: i32,
    pub fade_out: i32,
}

impl Packet for SetTitlesAnimation {
    const ID: i32 = 0x76;
}

impl Encode for SetTitlesAnimation {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_i32(self.fade_in);
        out.write_i32(self.stay);
        out.write_i32(self.fade_out);
    }
}

/// Serverbound, Play state, ID 0x0C (Client Command).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClientCommand {
    /// 0 respawn, 1 request statistics, 2 request game rule values.
    pub action: i32,
}

impl Packet for ClientCommand {
    const ID: i32 = serverbound::CLIENT_COMMAND;
}

impl Decode for ClientCommand {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        Ok(Self { action: r.read_varint()? })
    }
}

/// Clientbound, Play state, ID 0x55 (Respawn): puts the player into a fresh
/// copy of the world, as after dying.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Respawn {
    pub dimension_type: i32,
    pub dimension: String,
    pub game_mode: i32,
    pub is_flat: bool,
    pub sea_level: i32,
    /// Where the player last died, as in the login.
    pub last_death: Option<(String, (i32, i32, i32))>,
    /// What the client keeps of the old player: 1 attributes, 2 entity data.
    pub keep: u8,
}

impl Packet for Respawn {
    const ID: i32 = 0x55;
}

impl Encode for Respawn {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_varint(self.dimension_type);
        out.write_string(&self.dimension);
        out.write_varint(self.game_mode);
        out.write_varint(0); // previous game mode: none
        out.write_bool(self.is_flat);
        write_last_death(out, self.last_death.as_ref());
        out.write_varint(0); // portal cooldown
        out.write_varint(self.sea_level);
        out.write_u8(self.keep);
    }
}

#[cfg(test)]
mod vitals_tests {
    use super::*;

    #[test]
    fn health_matches_the_game() {
        let mut out = Vec::new();
        SetHealth { health: 12.5, food: 17, saturation: 3.0 }.encode(&mut out);
        let hex: String = out.iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(hex, "414800001140400000");
        assert_eq!(ClientCommand::decode(&mut Reader::new(&[0])).unwrap(), ClientCommand { action: 0 });
    }
}

/// Clientbound, Play state, ID 0x01 (Spawn Entity), for a living creature at rest.
#[derive(Debug, Clone, PartialEq)]
pub struct SpawnMob {
    pub entity_id: i32,
    pub uuid: Uuid,
    /// The id in the `minecraft:entity_type` registry.
    pub kind: i32,
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub yaw: f32,
}

impl Packet for SpawnMob {
    const ID: i32 = 0x01;
}

impl Encode for SpawnMob {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_varint(self.entity_id);
        out.write_uuid(self.uuid);
        out.write_varint(self.kind);
        out.write_f64(self.x);
        out.write_f64(self.y);
        out.write_f64(self.z);
        out.write_u8(0); // no velocity
        out.write_u8(0); // pitch
        out.write_u8(pack_angle(self.yaw));
        out.write_u8(pack_angle(self.yaw)); // head
        out.write_varint(0);
    }
}

/// Clientbound, Play state, ID 0x01 (Add Entity) for an object that carries a
/// number: a falling block carries the block it is.
#[derive(Debug, Clone, PartialEq)]
pub struct SpawnObject {
    pub entity_id: i32,
    pub uuid: Uuid,
    pub kind: i32,
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub data: i32,
    /// Blocks a tick.
    pub velocity: (f64, f64, f64),
    pub yaw: f32,
    pub pitch: f32,
}

impl Packet for SpawnObject {
    const ID: i32 = 0x01;
}

impl Encode for SpawnObject {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_varint(self.entity_id);
        out.write_uuid(self.uuid);
        out.write_varint(self.kind);
        out.write_f64(self.x);
        out.write_f64(self.y);
        out.write_f64(self.z);
        write_lp_vec3(out, self.velocity);
        out.write_u8(pack_angle(self.pitch));
        out.write_u8(pack_angle(self.yaw));
        out.write_u8(pack_angle(self.yaw));
        out.write_varint(self.data);
    }
}

/// Serverbound, Play state, ID 0x01 (Attack): the player hit an entity.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Attack {
    pub entity_id: i32,
}

impl Packet for Attack {
    const ID: i32 = serverbound::ATTACK;
}

impl Decode for Attack {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        Ok(Self { entity_id: r.read_varint()? })
    }
}

/// Clientbound, Play state, ID 0x2C (Hurt Animation): the entity flinches away from `yaw`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HurtAnimation {
    pub entity_id: i32,
    pub yaw: f32,
}

impl Packet for HurtAnimation {
    const ID: i32 = 0x2C;
}

impl Encode for HurtAnimation {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_varint(self.entity_id);
        out.write_f32(self.yaw);
    }
}

/// Clientbound, Play state, ID 0x23 (Entity Event): 2 is hurt, 3 is death.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EntityEvent {
    pub entity_id: i32,
    pub event: u8,
}

impl Packet for EntityEvent {
    const ID: i32 = 0x23;
}

impl Encode for EntityEvent {
    fn encode(&self, out: &mut Vec<u8>) {
        // (The game writes this id as a whole int, unlike most: `ClientboundEntityEventPacket`.)
        out.write_i32(self.entity_id);
        out.write_u8(self.event);
    }
}

#[cfg(test)]
mod mob_tests {
    use super::*;

    #[test]
    fn attack_and_hurt_match_the_game() {
        assert_eq!(Attack::decode(&mut Reader::new(&[0xac, 0x02])).unwrap(), Attack { entity_id: 300 });
        let mut out = Vec::new();
        HurtAnimation { entity_id: 5, yaw: 90.0 }.encode(&mut out);
        assert_eq!(out, [0x05, 0x42, 0xb4, 0, 0]);
        let mut out = Vec::new();
        EntityEvent { entity_id: 5, event: 3 }.encode(&mut out);
        assert_eq!(out, [0, 0, 0, 5, 3]);
    }
}

/// Clientbound, Play state, ID 0x15 (Set Container Slot): one slot of a window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContainerSetSlot {
    pub window: i32,
    pub state_id: i32,
    pub slot: i16,
    pub stack: Vec<u8>,
}

impl Packet for ContainerSetSlot {
    const ID: i32 = 0x15;
}

impl Encode for ContainerSetSlot {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_varint(self.window);
        out.write_varint(self.state_id);
        out.write_i16(self.slot);
        put_stack(out, &self.stack);
    }
}

#[cfg(test)]
mod slot_tests {
    use super::*;

    #[test]
    fn creative_stacks_lose_the_lengths_in_front_of_their_data() {
        // 2 of item 900 with a damage of 5 (component 3) and one removed (component 7).
        assert_eq!(trusted_stack(&[2, 0x84, 0x07, 1, 1, 3, 1, 5, 7]), Some(vec![2, 0x84, 0x07, 1, 1, 3, 5, 7]));
        assert_eq!(trusted_stack(&[1, 9, 0, 0]), Some(vec![1, 9, 0, 0]));
        assert_eq!(trusted_stack(&[0]), Some(vec![0]));
        assert_eq!(trusted_stack(&[1, 9, 1, 0, 3, 4, 5]), None, "a length longer than what follows");
        let mut body = vec![0, 36];
        body.extend([2, 0x84, 0x07, 1, 1, 3, 1, 5, 7]);
        let set = SetCreativeModeSlot::decode(&mut Reader::new(&body)).unwrap();
        assert_eq!((set.slot, set.item, set.stack), (36, Some(900), vec![2, 0x84, 0x07, 1, 1, 3, 5, 7]));
    }

    #[test]
    fn blank_and_emptied_stacks_go_out_as_an_empty_slot() {
        let mut out = Vec::new();
        ContainerSetContent { window: 1, state_id: 2, stacks: vec![vec![], vec![0, 5, 0, 0], vec![3, 5, 0, 0], vec![2, 0], vec![4, 7]], carried: vec![] }.encode(&mut out);
        assert_eq!(out, [1, 2, 5, 0, 0, 3, 5, 0, 0, 0, 4, 7, 0, 0, 0], "blank, none, a stack, air, and one missing its component counts");
    }

    #[test]
    fn set_slot_matches_the_game() {
        let mut out = Vec::new();
        ContainerSetSlot { window: 7, state_id: 300, slot: 5, stack: vec![0] }.encode(&mut out);
        assert_eq!(out, [0x07, 0xac, 0x02, 0x00, 0x05, 0x00]);
    }
}

/// Clientbound, Play state, ID 0x14 (Set Container Property): a progress bar of a window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ContainerSetData {
    pub window: i32,
    pub property: i16,
    pub value: i16,
}

impl Packet for ContainerSetData {
    const ID: i32 = 0x14;
}

impl Encode for ContainerSetData {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_varint(self.window);
        out.write_i16(self.property);
        out.write_i16(self.value);
    }
}

#[cfg(test)]
mod data_tests {
    use super::*;

    #[test]
    fn container_data_matches_the_game() {
        let mut out = Vec::new();
        ContainerSetData { window: 7, property: 2, value: 123 }.encode(&mut out);
        assert_eq!(out, [0x07, 0x00, 0x02, 0x00, 0x7b]);
    }
}

/// Clientbound, Play state, ID 0x6A (Set Experience): the experience bar.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SetExperience {
    /// How far through the current level, 0 to 1.
    pub progress: f32,
    pub level: i32,
    pub total: i32,
}

impl Packet for SetExperience {
    const ID: i32 = 0x6A;
}

impl Encode for SetExperience {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_f32(self.progress);
        out.write_varint(self.level);
        out.write_varint(self.total);
    }
}

/// Clientbound, Play state, ID 0x1A (Damage Event): an entity was hurt. The
/// client plays the hurt sound, the red flash and the flinch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DamageEvent {
    pub entity_id: i32,
    /// The id in the `minecraft:damage_type` registry.
    pub kind: i32,
    /// The entity that caused it, if any.
    pub attacker: Option<i32>,
}

impl Packet for DamageEvent {
    const ID: i32 = 0x1A;
}

impl Encode for DamageEvent {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_varint(self.entity_id);
        out.write_varint(self.kind);
        // Cause and direct cause: the entity id plus one, or zero for none.
        let cause = self.attacker.map_or(0, |id| id + 1);
        out.write_varint(cause);
        out.write_varint(cause);
        out.write_bool(false); // no source position
    }
}

/// Clientbound, Play state, ID 0x68 (Set Entity Velocity), in blocks per tick.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SetEntityMotion {
    pub entity_id: i32,
    pub velocity: (f64, f64, f64),
}

impl Packet for SetEntityMotion {
    const ID: i32 = 0x68;
}

/// Clientbound, Play state, ID 0x02 (Add Entity Motion): a push on top of how it moves already, in
/// blocks a tick.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AddEntityMotion {
    pub entity_id: i32,
    pub push: (f64, f64, f64),
}

impl Packet for AddEntityMotion {
    const ID: i32 = 0x02;
}

impl Encode for AddEntityMotion {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_varint(self.entity_id);
        write_lp_vec3(out, self.push);
    }
}

/// Writes a vector the compact way 26.x does: three 15-bit parts scaled by a
/// whole number, or a single zero byte for no movement.
pub fn write_lp_vec3(out: &mut Vec<u8>, (x, y, z): (f64, f64, f64)) {
    let clean = |v: f64| if v.is_nan() { 0.0 } else { v.clamp(-1.7179869183e10, 1.7179869183e10) };
    let (x, y, z) = (clean(x), clean(y), clean(z));
    let longest = x.abs().max(y.abs()).max(z.abs());
    if longest < 3.051944088384301e-5 {
        out.write_u8(0);
        return;
    }
    let scale = longest.ceil() as u64;
    let partial = scale & 3 != scale;
    let markers = if partial { scale & 3 | 4 } else { scale };
    let pack = |v: f64| ((v / scale as f64 * 0.5 + 0.5) * 32766.0).round() as u64;
    let buffer = markers | pack(x) << 3 | pack(y) << 18 | pack(z) << 33;
    out.write_u8(buffer as u8);
    out.write_u8((buffer >> 8) as u8);
    out.write_i32((buffer >> 16) as u32 as i32);
    if partial {
        out.write_varint((scale >> 2) as i32);
    }
}

/// Reads a vector [`write_lp_vec3`] wrote.
pub fn read_lp_vec3(r: &mut Reader<'_>) -> Result<(f64, f64, f64)> {
    let first = u64::from(r.read_u8()?);
    if first == 0 {
        return Ok((0.0, 0.0, 0.0));
    }
    let buffer = first | u64::from(r.read_u8()?) << 8 | u64::from(r.read_i32()? as u32) << 16;
    let mut scale = first & 3;
    if first & 4 != 0 {
        scale |= u64::from(r.read_varint()? as u32) << 2;
    }
    let unpack = |v: u64| ((v & 32767) as f64).min(32766.0) * 2.0 / 32766.0 - 1.0;
    let scale = scale as f64;
    Ok((unpack(buffer >> 3) * scale, unpack(buffer >> 18) * scale, unpack(buffer >> 33) * scale))
}

impl Encode for SetEntityMotion {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_varint(self.entity_id);
        write_lp_vec3(out, self.velocity);
    }
}

/// Clientbound, Play state, ID 0x31 (Particle): particles of one kind,
/// `count` of them spread round a point. `options` is what the particle type
/// carries after its id (a block state, a colour...), already encoded.
#[derive(Debug, Clone, PartialEq)]
pub struct LevelParticles {
    pub particle: i32,
    pub options: Vec<u8>,
    pub pos: (f64, f64, f64),
    pub spread: (f32, f32, f32),
    pub speed: f32,
    pub count: i32,
    /// Drawn even far away and over the client's particle limit.
    pub important: bool,
}

impl Packet for LevelParticles {
    const ID: i32 = 0x31;
}

impl Encode for LevelParticles {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_varint(self.particle);
        out.extend_from_slice(&self.options);
        // Twice: once to pass the limit on how many are drawn, once to show them from afar.
        out.write_bool(self.important);
        out.write_bool(self.important);
        out.write_f64(self.pos.0);
        out.write_f64(self.pos.1);
        out.write_f64(self.pos.2);
        out.write_f32(self.spread.0);
        out.write_f32(self.spread.1);
        out.write_f32(self.spread.2);
        // The most speed along each of the three ways, which are alike here.
        out.write_f32(self.speed);
        out.write_f32(self.speed);
        out.write_f32(self.speed);
        out.write_varint(self.count);
        out.write_varint(0); // the ordinary way of scattering them
    }
}

/// Clientbound, Play state, ID 0x67 (Set Entity Link): the lead a creature is on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SetEntityLink {
    pub entity: i32,
    pub holder: Option<i32>,
}

impl Packet for SetEntityLink {
    const ID: i32 = 0x67;
}

impl Encode for SetEntityLink {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_i32(self.entity);
        out.write_i32(self.holder.unwrap_or(0));
    }
}

/// Clientbound, Play state, ID 0x6E (Set Passengers): who rides a vehicle.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetPassengers {
    pub vehicle: i32,
    pub passengers: Vec<i32>,
}

impl Packet for SetPassengers {
    const ID: i32 = 0x6E;
}

impl Encode for SetPassengers {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_varint(self.vehicle);
        out.write_varint(self.passengers.len() as i32);
        for p in &self.passengers {
            out.write_varint(*p);
        }
    }
}

/// Clientbound, Play state, ID 0x0B (Change Difficulty).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChangeDifficulty {
    /// 0 peaceful, 1 easy, 2 normal, 3 hard.
    pub difficulty: u8,
    pub locked: bool,
}

impl Packet for ChangeDifficulty {
    const ID: i32 = 0x0B;
}

impl Encode for ChangeDifficulty {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_varint(i32::from(self.difficulty));
        out.write_bool(self.locked);
    }
}

/// Clientbound, Play state, ID 0x03 (Animate): a critical hit's sparks on an
/// entity (1, or 2 for an enchanted weapon's), or a player waking (0).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Animate {
    pub entity_id: i32,
    pub action: u8,
}

impl Animate {
    pub const WAKE_UP: u8 = 0;
    pub const CRITICAL_HIT: u8 = 1;
    pub const MAGIC_CRITICAL_HIT: u8 = 2;
}

impl Packet for Animate {
    const ID: i32 = 0x03;
}

impl Encode for Animate {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_varint(self.entity_id);
        out.write_u8(self.action);
    }
}

/// Clientbound, Play state, ID 0x30 (World Event): an effect at a block, such
/// as 2001, the particles and sound of a block breaking (`data` is its state).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LevelEvent {
    pub event: i32,
    pub pos: (i32, i32, i32),
    pub data: i32,
}

impl LevelEvent {
    pub const BLOCK_BROKEN: i32 = 2001;
}

impl Packet for LevelEvent {
    const ID: i32 = 0x30;
}

impl Encode for LevelEvent {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_i32(self.event);
        out.write_i64(pack_position(self.pos.0, self.pos.1, self.pos.2));
        out.write_i32(self.data);
        out.write_bool(false);
    }
}

/// A [`LevelEvent`] heard however far away it is (the wither appearing, say).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GlobalLevelEvent(pub LevelEvent);

impl Packet for GlobalLevelEvent {
    const ID: i32 = LevelEvent::ID;
}

impl Encode for GlobalLevelEvent {
    fn encode(&self, out: &mut Vec<u8>) {
        self.0.encode(out);
        if let Some(global) = out.last_mut() {
            *global = 1;
        }
    }
}

/// What a waypoint packet does: adds a player to the locator bar, takes them off, or moves them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WaypointOperation {
    Track,
    Untrack,
    Update,
}

/// Where someone on the locator bar is, as exactly as they are to be known.
#[derive(Debug, Clone, PartialEq)]
pub enum WaypointPlace {
    Nowhere,
    Block((i32, i32, i32)),
    Chunk(i32, i32),
    /// The direction only, as a yaw in radians.
    Azimuth(f32),
}

/// Clientbound, Play state, ID 0x8E (Waypoint): someone on the locator bar.
#[derive(Debug, Clone, PartialEq)]
pub struct TrackedWaypoint {
    pub operation: WaypointOperation,
    pub who: Uuid,
    pub style: String,
    /// Their colour; by default the game picks one by who they are.
    pub color: Option<i32>,
    pub place: WaypointPlace,
}

impl TrackedWaypoint {
    /// Takes someone off the bar.
    pub fn gone(who: Uuid) -> Self {
        Self { operation: WaypointOperation::Untrack, who, style: "minecraft:default".to_owned(), color: None, place: WaypointPlace::Nowhere }
    }
}

impl Packet for TrackedWaypoint {
    const ID: i32 = 0x8E;
}

impl Encode for TrackedWaypoint {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_varint(self.operation as i32);
        // (A name could stand here instead of an id.)
        out.write_bool(true);
        out.write_uuid(self.who);
        out.write_string(&self.style);
        out.write_bool(self.color.is_some());
        if let Some(color) = self.color {
            out.write_bytes(&[(color >> 16) as u8, (color >> 8) as u8, color as u8]);
        }
        match self.place {
            WaypointPlace::Nowhere => out.write_varint(0),
            WaypointPlace::Block((x, y, z)) => {
                out.write_varint(1);
                out.write_varint(x);
                out.write_varint(y);
                out.write_varint(z);
            }
            WaypointPlace::Chunk(x, z) => {
                out.write_varint(2);
                out.write_varint(x);
                out.write_varint(z);
            }
            WaypointPlace::Azimuth(angle) => {
                out.write_varint(3);
                out.write_f32(angle);
            }
        }
    }
}

/// Clientbound, Play state, ID 0x08 (Block Action): a block doing something,
/// such as a chest lid (action 1, with how many players have it open).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BlockEvent {
    pub pos: (i32, i32, i32),
    pub action: u8,
    pub param: u8,
    /// The id in the `minecraft:block` registry.
    pub block: i32,
}

impl Packet for BlockEvent {
    const ID: i32 = 0x08;
}

impl Encode for BlockEvent {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_i64(pack_position(self.pos.0, self.pos.1, self.pos.2));
        out.write_u8(self.action);
        out.write_u8(self.param);
        out.write_varint(self.block);
    }
}

/// Sound categories, as the client's volume sliders have them.
pub mod sound_source {
    pub const MASTER: i32 = 0;
    pub const RECORDS: i32 = 2;
    pub const BLOCKS: i32 = 4;
    pub const HOSTILE: i32 = 5;
    pub const NEUTRAL: i32 = 6;
    pub const PLAYERS: i32 = 7;
    pub const AMBIENT: i32 = 8;
}

/// Clientbound, Play state, ID 0x78 (Sound Effect): a sound at a place.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sound {
    /// The id in the `minecraft:sound_event` registry.
    pub sound: i32,
    pub source: i32,
    pub pos: (f64, f64, f64),
    pub volume: f32,
    pub pitch: f32,
}

impl Packet for Sound {
    const ID: i32 = 0x78;
}

impl Encode for Sound {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_varint(self.sound + 1); // a registry entry: its id plus one
        out.write_varint(self.source);
        for v in [self.pos.0, self.pos.1, self.pos.2] {
            out.write_i32((v * 8.0) as i32);
        }
        out.write_f32(self.volume);
        out.write_f32(self.pitch);
        out.write_i64(0);
    }
}

/// Clientbound, Play state, ID 0x77 (Entity Sound Effect): a sound that follows an entity.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EntitySound {
    pub sound: i32,
    pub source: i32,
    pub entity_id: i32,
    pub volume: f32,
    pub pitch: f32,
}

impl Packet for EntitySound {
    const ID: i32 = 0x77;
}

impl Encode for EntitySound {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_varint(self.sound + 1);
        out.write_varint(self.source);
        out.write_varint(self.entity_id);
        out.write_f32(self.volume);
        out.write_f32(self.pitch);
        out.write_i64(0);
    }
}

/// Clientbound, Play state, ID 0x6C (Set Held Item): which hotbar slot is selected.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SetHeldSlot {
    pub slot: i32,
}

impl Packet for SetHeldSlot {
    const ID: i32 = 0x6C;
}

impl Encode for SetHeldSlot {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_varint(self.slot);
    }
}

/// Clientbound, Play state, ID 0x0A (Boss Event): a boss bar at the top of the screen.
#[derive(Debug, Clone, PartialEq)]
pub struct BossEvent {
    pub id: Uuid,
    pub change: BossChange,
}

#[derive(Debug, Clone, PartialEq)]
pub enum BossChange {
    /// Shows the bar: its title, how full, its colour (5 purple), and its flags
    /// (1 darkens the sky, 2 plays boss music, 4 makes fog).
    /// `notches` is how the bar is divided: 0 not at all, then 6, 10, 12 or 20 parts.
    Add { title: Title, progress: f32, color: i32, notches: i32, flags: u8 },
    Remove,
    Progress(f32),
    Title(Title),
    /// The colour (0 pink, 1 blue, 2 red, 3 green, 4 yellow, 5 purple, 6 white) and the notches.
    Style { color: i32, notches: i32 },
}

/// What a bar says.
#[derive(Debug, Clone, PartialEq)]
pub enum Title {
    /// As written.
    Text(String),
    /// In the player's own language.
    Key(String),
    /// Two such with a dash between, the second telling how many.
    Count(&'static str, &'static str, u32),
}

impl From<String> for Title {
    fn from(text: String) -> Self {
        Title::Text(text)
    }
}

impl Title {
    fn write(&self, out: &mut Vec<u8>) {
        match self {
            Title::Text(text) => crate::text::write_component_nbt(out, text, None),
            Title::Key(key) => crate::text::write_translated_nbt(out, key, &[]),
            Title::Count(first, second, many) => crate::text::write_counted_nbt(out, first, second, *many),
        }
    }
}

impl Packet for BossEvent {
    const ID: i32 = 0x0A;
}

impl Encode for BossEvent {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_uuid(self.id);
        match &self.change {
            BossChange::Add { title, progress, color, notches, flags } => {
                out.write_varint(0);
                title.write(out);
                out.write_f32(*progress);
                out.write_varint(*color);
                out.write_varint(*notches);
                out.write_u8(*flags);
            }
            BossChange::Remove => out.write_varint(1),
            BossChange::Progress(progress) => {
                out.write_varint(2);
                out.write_f32(*progress);
            }
            BossChange::Title(title) => {
                out.write_varint(3);
                title.write(out);
            }
            BossChange::Style { color, notches } => {
                out.write_varint(4);
                out.write_varint(*color);
                out.write_varint(*notches);
            }
        }
    }
}

/// Clientbound, Play state, ID 0x83 (Ticking State): how fast the world runs, and whether it stands still.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TickingState {
    pub rate: f32,
    pub frozen: bool,
}

impl Packet for TickingState {
    const ID: i32 = 0x83;
}

impl Encode for TickingState {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_f32(self.rate);
        out.write_bool(self.frozen);
    }
}

/// Clientbound, Play state, ID 0x84 (Ticking Step): ticks a world standing still is to move on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TickingStep {
    pub steps: i32,
}

impl Packet for TickingStep {
    const ID: i32 = 0x84;
}

impl Encode for TickingStep {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_varint(self.steps);
    }
}

/// Clientbound, Play state, ID 0x7A (Stop Sound): of a source, by name, or both; every sound with neither.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StopSound {
    pub source: Option<i32>,
    pub name: Option<String>,
}

impl Packet for StopSound {
    const ID: i32 = 0x7A;
}

impl Encode for StopSound {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_u8(u8::from(self.source.is_some()) | u8::from(self.name.is_some()) << 1);
        if let Some(source) = self.source {
            out.write_varint(source);
        }
        if let Some(name) = &self.name {
            out.write_string(name);
        }
    }
}

/// Clientbound, Play state, ID 0x78 (Sound Effect), the sound by name: also one only a resource pack has.
#[derive(Debug, Clone, PartialEq)]
pub struct NamedSound {
    pub name: String,
    pub source: i32,
    pub pos: (f64, f64, f64),
    pub volume: f32,
    pub pitch: f32,
}

impl Packet for NamedSound {
    const ID: i32 = Sound::ID;
}

impl Encode for NamedSound {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_varint(0); // not one of the list: written out
        out.write_string(&self.name);
        out.write_bool(false); // no range of its own
        out.write_varint(self.source);
        for v in [self.pos.0, self.pos.1, self.pos.2] {
            out.write_i32((v * 8.0) as i32);
        }
        out.write_f32(self.volume);
        out.write_f32(self.pitch);
        out.write_i64(0);
    }
}

/// Clientbound, Play state, ID 0x60 (Set Camera): whose eyes a player sees with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SetCamera {
    pub entity_id: i32,
}

impl Packet for SetCamera {
    const ID: i32 = 0x60;
}

impl Encode for SetCamera {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_varint(self.entity_id);
    }
}

/// Clientbound, Play state, ID 0x0E (Chunk Biomes): one chunk's biomes, each section's container in turn.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChunkBiomes {
    pub chunk: (i32, i32),
    pub sections: Vec<u8>,
}

impl Packet for ChunkBiomes {
    const ID: i32 = 0x0E;
}

impl Encode for ChunkBiomes {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_varint(1);
        out.write_i64(i64::from(self.chunk.0) & 0xFFFF_FFFF | i64::from(self.chunk.1) << 32);
        out.write_varint(self.sections.len() as i32);
        out.extend_from_slice(&self.sections);
    }
}

/// Serverbound, Play state, ID 0x37 (Set Command Block): the command block screen was closed with Done.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetCommandBlock {
    pub pos: (i32, i32, i32),
    pub command: String,
    /// 0 chain, 1 repeating, 2 impulse; 3 from clients too old to know (1.8): as the block is.
    pub mode: i32,
    pub track_output: bool,
    pub conditional: bool,
    pub automatic: bool,
}

impl Packet for SetCommandBlock {
    const ID: i32 = serverbound::SET_COMMAND_BLOCK;
}

impl Decode for SetCommandBlock {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        let pos = unpack_position(r.read_i64()?);
        let command = r.read_string(32767)?;
        let mode = r.read_varint()?;
        let flags = r.read_u8()?;
        Ok(Self { pos, command, mode, track_output: flags & 1 != 0, conditional: flags & 2 != 0, automatic: flags & 4 != 0 })
    }
}

/// Serverbound, Play state, ID 0x0F (Command Suggestion): what fits where the player is typing?
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandSuggestion {
    /// The asker's own number, said back with the answer.
    pub id: i32,
    /// The line as it stands, slash and all.
    pub typed: String,
}

impl Packet for CommandSuggestion {
    const ID: i32 = serverbound::COMMAND_SUGGESTION;
}

impl Decode for CommandSuggestion {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        Ok(Self { id: r.read_varint()?, typed: r.read_string(32500)? })
    }
}

/// Clientbound, Play state, ID 0x10 (Command Suggestions): the words that fit, and the part
/// of the line they stand in for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandSuggestions {
    pub id: i32,
    pub start: i32,
    pub length: i32,
    pub fit: Vec<String>,
}

impl Packet for CommandSuggestions {
    const ID: i32 = 0x10;
}

impl Encode for CommandSuggestions {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_varint(self.id);
        out.write_varint(self.start);
        out.write_varint(self.length);
        out.write_varint(self.fit.len() as i32);
        for word in &self.fit {
            out.write_string(word);
            out.write_bool(false); // nothing to say about it
        }
    }
}

/// Serverbound, Play state, ID 0x06 (Chat Ack): see [`serverbound::CHAT_ACK`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChatAck {
    pub offset: i32,
}

impl Packet for ChatAck {
    const ID: i32 = serverbound::CHAT_ACK;
}

impl Decode for ChatAck {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        Ok(Self { offset: r.read_varint()? })
    }
}

/// A player's chat session: the key their game signs with, until when it holds, and the
/// account service's signature saying the key is theirs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatSession {
    pub id: Uuid,
    pub expires_millis: i64,
    /// DER SubjectPublicKeyInfo.
    pub key: Vec<u8>,
    pub key_signature: Vec<u8>,
}

/// Serverbound, Play state, ID 0x0A (Chat Session Update).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatSessionUpdate {
    pub session: ChatSession,
}

impl Packet for ChatSessionUpdate {
    const ID: i32 = serverbound::CHAT_SESSION_UPDATE;
}

impl Decode for ChatSessionUpdate {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        let id = r.read_uuid()?;
        let expires_millis = r.read_i64()?;
        let mut bytes = |most: i32| -> Result<Vec<u8>> {
            let long = r.read_varint()?;
            if !(0..=most).contains(&long) {
                return Err(crate::ProtocolError::StringTooLong { len: long.max(0) as usize, max: most as usize });
            }
            Ok(r.read_bytes(long as usize)?.to_vec())
        };
        let key = bytes(512)?;
        let key_signature = bytes(4096)?;
        Ok(Self { session: ChatSession { id, expires_millis, key, key_signature } })
    }
}

/// Clientbound, Play state, ID 0x48 (Player Info Update) with the one action Initialize
/// Chat: the chat sessions of players already in the list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlayerChatSessions {
    pub players: Vec<(Uuid, ChatSession)>,
}

impl Packet for PlayerChatSessions {
    const ID: i32 = 0x48;
}

impl Encode for PlayerChatSessions {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_u8(0b10);
        out.write_varint(self.players.len() as i32);
        for (uuid, session) in &self.players {
            out.write_uuid(*uuid);
            out.write_bool(true);
            out.write_uuid(session.id);
            out.write_i64(session.expires_millis);
            out.write_varint(session.key.len() as i32);
            out.write_bytes(&session.key);
            out.write_varint(session.key_signature.len() as i32);
            out.write_bytes(&session.key_signature);
        }
    }
}

/// Clientbound, Play state, ID 0x48 (Player Info Update) with the one action Update
/// Latency: how long each player's connection takes, in milliseconds, which the player
/// list draws as bars.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlayerLatency {
    pub players: Vec<(Uuid, i32)>,
}

impl Packet for PlayerLatency {
    const ID: i32 = 0x48;
}

impl Encode for PlayerLatency {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_u8(0b1_0000);
        out.write_varint(self.players.len() as i32);
        for (uuid, latency) in &self.players {
            out.write_uuid(*uuid);
            out.write_varint(*latency);
        }
    }
}

/// A signature a game was sent before, by its place among those it keeps, or in full.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SeenSignature<'a> {
    Kept(i32),
    Full(&'a [u8]),
}

/// Clientbound, Play state, ID 0x43 (Player Chat): what a player said, as their game
/// signed it. Each game it goes to is sent its own (`global_index` counts what that game has
/// been sent, and `seen` is packed against what that game keeps).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlayerChat<'a> {
    pub global_index: i32,
    pub sender: Uuid,
    /// The message's place in its sender's chain.
    pub index: i32,
    pub signature: &'a [u8],
    pub text: &'a str,
    pub timestamp_millis: i64,
    pub salt: i64,
    pub seen: Vec<SeenSignature<'a>>,
    /// The chat type's number in the registry.
    pub chat_type: i32,
    /// The sender's name as it is shown (with `§` codes for a team's colours).
    pub name: &'a str,
    /// Whom it was said to, for the chat types that show it (a whisper, a team's message).
    pub target: Option<&'a str>,
}

impl Packet for PlayerChat<'_> {
    const ID: i32 = 0x43;
}

impl Encode for PlayerChat<'_> {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_varint(self.global_index);
        out.write_uuid(self.sender);
        out.write_varint(self.index);
        out.write_bool(true);
        out.write_bytes(self.signature);
        out.write_string(self.text);
        out.write_i64(self.timestamp_millis);
        out.write_i64(self.salt);
        out.write_varint(self.seen.len() as i32);
        for seen in &self.seen {
            match seen {
                SeenSignature::Kept(place) => out.write_varint(place + 1),
                SeenSignature::Full(signature) => {
                    out.write_varint(0);
                    out.write_bytes(signature);
                }
            }
        }
        out.write_bool(false); // nothing unsigned put in its place
        out.write_varint(0); // nothing filtered out
        out.write_varint(self.chat_type + 1);
        let named = |out: &mut Vec<u8>, name: &str| {
            if name.contains('\u{a7}') {
                crate::text::write_styled_nbt(out, name);
            } else {
                crate::text::write_plain_nbt(out, name);
            }
        };
        named(out, self.name);
        out.write_bool(self.target.is_some());
        if let Some(target) = self.target {
            named(out, target);
        }
    }
}

/// Clientbound, Play state, ID 0x06 (Block Destruction): how far a block someone is digging
/// has cracked, 0 to 9 (anything else takes the cracks away). `entity_id` is whose digging it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BlockDestruction {
    pub entity_id: i32,
    pub pos: (i32, i32, i32),
    pub stage: i8,
}

impl Packet for BlockDestruction {
    const ID: i32 = 0x06;
}

impl Encode for BlockDestruction {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_varint(self.entity_id);
        out.write_i64(pack_position(self.pos.0, self.pos.1, self.pos.2));
        out.write_u8(self.stage as u8);
    }
}

/// Clientbound, Play state, ID 0x7E (Tab List): the lines above and below the list of
/// players, with `§` codes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TabList {
    pub header: String,
    pub footer: String,
}

impl Packet for TabList {
    const ID: i32 = 0x7E;
}

impl Encode for TabList {
    fn encode(&self, out: &mut Vec<u8>) {
        text::write_styled_nbt(out, &self.header);
        text::write_styled_nbt(out, &self.footer);
    }
}

/// Clientbound, Play state, ID 0x90 (Show Dialog): one of the screens the game knows by
/// number, or one written out in full (as network NBT).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShowDialog {
    pub known: Option<i32>,
    pub written: Vec<u8>,
}

impl Packet for ShowDialog {
    const ID: i32 = 0x90;
}

impl Encode for ShowDialog {
    fn encode(&self, out: &mut Vec<u8>) {
        match self.known {
            Some(id) => out.write_varint(id + 1),
            None => {
                out.write_varint(0);
                out.extend_from_slice(&self.written);
            }
        }
    }
}

/// Clientbound, Play state, ID 0x8F (Clear Dialog): the screen is taken away.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClearDialog;

impl Packet for ClearDialog {
    const ID: i32 = 0x8F;
}

impl Encode for ClearDialog {
    fn encode(&self, _out: &mut Vec<u8>) {}
}

/// Clientbound, Play state, ID 0x85 (Transfer): the game is to join another server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Transfer {
    pub host: String,
    pub port: i32,
}

impl Packet for Transfer {
    const ID: i32 = 0x85;
}

impl Encode for Transfer {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_string(&self.host);
        out.write_varint(self.port);
        // (Properties sent along to the server they go to: none.)
        out.write_varint(0);
    }
}

/// Serverbound, Play state, ID 0x35 (Set Beacon): the Done button of a beacon's window, with
/// the two powers chosen (their numbers among the effects).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SetBeacon {
    pub primary: Option<i32>,
    pub secondary: Option<i32>,
}

impl Packet for SetBeacon {
    const ID: i32 = serverbound::SET_BEACON;
}

impl Decode for SetBeacon {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        let mut one = || -> Result<Option<i32>> { Ok(if r.read_bool()? { Some(r.read_varint()?) } else { None }) };
        Ok(Self { primary: one()?, secondary: one()? })
    }
}

/// Serverbound, Play state, ID 0x38 (Set Command Minecart): the screen of a minecart with a command block was closed with Done.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetCommandMinecart {
    pub entity_id: i32,
    pub command: String,
    pub track_output: bool,
}

impl Packet for SetCommandMinecart {
    const ID: i32 = serverbound::SET_COMMAND_MINECART;
}

impl Decode for SetCommandMinecart {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        Ok(Self { entity_id: r.read_varint()?, command: r.read_string(32767)?, track_output: r.read_bool()? })
    }
}

/// Serverbound, Play state, ID 0x3C (Set Structure Block).
#[derive(Debug, Clone, PartialEq)]
pub struct SetStructureBlock {
    pub pos: (i32, i32, i32),
    /// 0 only the data, 1 save, 2 load, 3 find the size.
    pub deed: i32,
    /// 0 save, 1 load, 2 corner, 3 data.
    pub mode: i32,
    pub name: String,
    pub offset: (i32, i32, i32),
    pub size: (i32, i32, i32),
    /// 0 none, 1 left for right, 2 front for back.
    pub mirror: i32,
    /// Quarter turns clockwise.
    pub rotation: i32,
    pub metadata: String,
    pub integrity: f32,
    pub seed: i64,
    pub ignore_entities: bool,
    pub show_air: bool,
    pub show_box: bool,
    pub strict: bool,
}

impl Packet for SetStructureBlock {
    const ID: i32 = serverbound::SET_STRUCTURE_BLOCK;
}

impl Decode for SetStructureBlock {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        let pos = unpack_position(r.read_i64()?);
        let (deed, mode, name) = (r.read_varint()?, r.read_varint()?, r.read_string(32767)?);
        let mut small = |low: i32| -> Result<i32> { Ok(i32::from(r.read_u8()? as i8).clamp(low, 48)) };
        let offset = (small(-48)?, small(-48)?, small(-48)?);
        let size = (small(0)?, small(0)?, small(0)?);
        let (mirror, rotation, metadata) = (r.read_varint()?, r.read_varint()?, r.read_string(128)?);
        let integrity = r.read_f32()?;
        // A long of as many bytes as it needs, seven bits in each.
        let mut seed = 0i64;
        for i in 0..10 {
            let byte = r.read_u8()?;
            seed |= i64::from(byte & 0x7F).wrapping_shl(7 * i);
            if byte & 0x80 == 0 {
                break;
            }
        }
        let flags = r.read_u8()?;
        Ok(Self {
            pos,
            deed,
            mode,
            name,
            offset,
            size,
            mirror,
            rotation,
            metadata,
            integrity: if integrity.is_nan() { 1.0 } else { integrity.clamp(0.0, 1.0) },
            seed,
            ignore_entities: flags & 1 != 0,
            show_air: flags & 2 != 0,
            show_box: flags & 4 != 0,
            strict: flags & 8 != 0,
        })
    }
}

/// Serverbound, Play state, ID 0x3B (Set Jigsaw Block).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetJigsawBlock {
    pub pos: (i32, i32, i32),
    pub name: String,
    pub target: String,
    pub pool: String,
    pub final_state: String,
    pub joint: String,
    pub selection_priority: i32,
    pub placement_priority: i32,
}

impl Packet for SetJigsawBlock {
    const ID: i32 = serverbound::SET_JIGSAW_BLOCK;
}

impl Decode for SetJigsawBlock {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        Ok(Self {
            pos: unpack_position(r.read_i64()?),
            name: r.read_string(32767)?,
            target: r.read_string(32767)?,
            pool: r.read_string(32767)?,
            final_state: r.read_string(32767)?,
            joint: r.read_string(32767)?,
            selection_priority: r.read_varint()?,
            placement_priority: r.read_varint()?,
        })
    }
}

/// Serverbound, Play state, ID 0x1B (Jigsaw Generate): the button of a jigsaw block's screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JigsawGenerate {
    pub pos: (i32, i32, i32),
    pub levels: i32,
    pub keep_jigsaws: bool,
}

impl Packet for JigsawGenerate {
    const ID: i32 = serverbound::JIGSAW_GENERATE;
}

impl Decode for JigsawGenerate {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        Ok(Self { pos: unpack_position(r.read_i64()?), levels: r.read_varint()?, keep_jigsaws: r.read_bool()? })
    }
}

/// Serverbound, Play state, ID 0x3D (Set Test Block).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetTestBlock {
    pub pos: (i32, i32, i32),
    /// 0 start, 1 log, 2 fail, 3 accept.
    pub mode: i32,
    pub message: String,
}

impl Packet for SetTestBlock {
    const ID: i32 = serverbound::SET_TEST_BLOCK;
}

impl Decode for SetTestBlock {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        Ok(Self { pos: unpack_position(r.read_i64()?), mode: r.read_varint()?, message: r.read_string(32767)? })
    }
}

/// Serverbound, Play state, ID 0x41 (Test Instance Block Action). The error the client
/// has for it comes last and is not read: the server knows its own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TestInstanceBlockAction {
    pub pos: (i32, i32, i32),
    /// 0 the screen opened, 1 what of this test, 2 set, 3 reset, 4 save, 5 export, 6 run.
    pub action: i32,
    pub test: Option<String>,
    pub size: (i32, i32, i32),
    pub rotation: i32,
    pub ignore_entities: bool,
    /// 0 cleared, 1 running, 2 finished.
    pub status: i32,
}

impl Packet for TestInstanceBlockAction {
    const ID: i32 = serverbound::TEST_INSTANCE_BLOCK_ACTION;
}

impl Decode for TestInstanceBlockAction {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        let (pos, action) = (unpack_position(r.read_i64()?), r.read_varint()?);
        let test = if r.read_bool()? { Some(r.read_string(32767)?) } else { None };
        let size = (r.read_varint()?, r.read_varint()?, r.read_varint()?);
        let rotation = r.read_varint()?;
        let ignore_entities = r.read_bool()?;
        let status = r.read_varint()?;
        // The client's own error text, if it has one, comes last and is not
        // used: the server knows its own. Discard it rather than refuse the
        // packet for carrying it.
        let _error = if r.read_bool()? { Some(r.read_string(32767)?) } else { None };
        Ok(Self { pos, action, test, size, rotation, ignore_entities, status })
    }
}

/// Clientbound, Play state, ID 0x82 (Test Instance Block Status): what a test is, and how
/// large its structure.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TestInstanceBlockStatus {
    /// The text, as network NBT.
    pub status: Vec<u8>,
    pub size: Option<(i32, i32, i32)>,
}

impl Packet for TestInstanceBlockStatus {
    const ID: i32 = 0x82;
}

impl Encode for TestInstanceBlockStatus {
    fn encode(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(&self.status);
        out.write_bool(self.size.is_some());
        if let Some((x, y, z)) = self.size {
            out.write_varint(x);
            out.write_varint(y);
            out.write_varint(z);
        }
    }
}

/// Serverbound, Play state, ID 0x3A (Set Game Rule): rules by name, and what each is to be.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetGameRule {
    pub rules: Vec<(String, String)>,
}

impl Packet for SetGameRule {
    const ID: i32 = serverbound::SET_GAME_RULE;
}

impl Decode for SetGameRule {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        let count = r.read_varint()?;
        if !(0..=1024).contains(&count) {
            return Err(ProtocolError::InvalidValue { what: "game rules", value: count });
        }
        let mut rules = Vec::with_capacity(count as usize);
        for _ in 0..count {
            rules.push((r.read_string(32767)?, r.read_string(32767)?));
        }
        Ok(Self { rules })
    }
}

/// Clientbound, Play state, ID 0x29 (Game Rule Values): every rule as it is, for the client's screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GameRuleValues {
    pub rules: Vec<(String, String)>,
}

impl Packet for GameRuleValues {
    const ID: i32 = 0x29;
}

impl Encode for GameRuleValues {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_varint(self.rules.len() as i32);
        for (rule, value) in &self.rules {
            out.write_string(rule);
            out.write_string(value);
        }
    }
}

/// Serverbound, Play state, ID 0x3F (Spectator Action): what a spectator clicked on, if anything.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpectatorAction {
    pub entity_id: Option<i32>,
}

impl Packet for SpectatorAction {
    const ID: i32 = serverbound::SPECTATOR_ACTION;
}

impl Decode for SpectatorAction {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        // One more than the number; none at all is 0.
        Ok(Self { entity_id: r.read_varint()?.checked_sub(1).filter(|id| *id >= 0) })
    }
}

#[cfg(test)]
mod map_maker_tests {
    use super::*;

    #[test]
    fn a_structure_block_is_read_field_by_field() {
        let mut out = Vec::new();
        out.write_i64(0);
        for n in [1, 0] {
            out.write_varint(n);
        }
        out.write_string("me:hut");
        out.extend_from_slice(&[0xFF, 2, 100, 5, 0xF0, 100]);
        out.write_varint(2);
        out.write_varint(3);
        out.write_string("");
        out.extend_from_slice(&0.5f32.to_be_bytes());
        // -1, as long as they come.
        out.extend_from_slice(&[0xFF; 9]);
        out.push(1);
        out.push(0b1001);
        let mut r = Reader::new(&out);
        let p = SetStructureBlock::decode(&mut r).unwrap();
        assert_eq!(r.remaining(), 0);
        assert_eq!((p.offset, p.size, p.mirror, p.rotation), ((-1, 2, 48), (5, 0, 48), 2, 3));
        assert_eq!((p.integrity, p.seed, p.ignore_entities, p.show_box, p.strict), (0.5, -1, true, false, true));
    }

    #[test]
    fn a_spectator_may_click_on_nothing() {
        let read = |n: i32| {
            let mut out = Vec::new();
            out.write_varint(n);
            SpectatorAction::decode(&mut Reader::new(&out)).unwrap().entity_id
        };
        assert_eq!((read(0), read(1), read(78)), (None, Some(0), Some(77)));
    }
}

#[cfg(test)]
mod cart_tests {
    use super::*;

    /// (These bytes were read back by the game's own code.)
    #[test]
    fn the_way_a_minecart_went_is_written_as_the_game_reads_it() {
        let step = |pos, yaw, pitch, weight| CartStep { pos, velocity: (0.4, 0.0, 0.0), yaw, pitch, weight };
        let mut out = Vec::new();
        MoveMinecart { entity_id: 7, steps: vec![step((1.5, -59.9, 0.5), 90.0, -45.0, 0.25), step((2.0, -59.0, 0.5), 0.0, 0.0, 1.0)] }.encode(&mut out);
        let hex: String = out.iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(hex, "07023ff8000000000000c04df333333333333fe00000000000003fd999999999999a0000000000000000000000000000000040e03e8000004000000000000000c04d8000000000003fe00000000000003fd999999999999a0000000000000000000000000000000000003f800000");
    }
}
