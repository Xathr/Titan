//! Who is online, and how the server talks to everyone at once.
//!
//! Packets meant for all players (chat, the player list, the clock) are
//! encoded once into a [`Frame`] and fanned out through a broadcast channel;
//! each connection just copies the shared bytes to its socket.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};

use titan_protocol::packets::play::{
    DataEntry, EntityPositionSync, SetEntityData, SwingAnimation, entity_data, MAX_DELTA, MoveEntityPos, MoveEntityPosRot, MoveEntityRot, PlayerInfoRemove,
    PlayerInfoUpdate, PlayerListEntry, PlayerMove, RemoveEntities, RotateHead, SetEquipment, SpawnPlayer,
    SystemChat, pack_angle, quantize,
};
use titan_protocol::packets::login::Property;
use titan_protocol::{Encode, Packet, encode_typed};
use tokio::sync::{Notify, broadcast};
use tracing::{info, warn};
use uuid::Uuid;

/// A complete, ready-to-send packet frame shared between connections.
pub type Frame = Arc<[u8]>;

/// Where an explosion went off by a player, and what set it off (if that is known).
type Impact = ((f64, f64, f64), Option<&'static str>);

/// A shared frame plus who should not receive it.
#[derive(Clone)]
pub struct Message {
    pub frame: Frame,
    /// Entity ID of the player this message is not for, such as the player an
    /// entity packet describes.
    pub except: Option<i32>,
    /// If set, the message is for this player alone.
    pub only: Option<i32>,
    /// If set, the chunk the message is about: players who are too far away
    /// to have that chunk are not sent it.
    pub near: Option<(i32, i32)>,
    /// If set as well, a chunk: players who have that one are not sent it.
    pub not_near: Option<(i32, i32)>,
    /// If set, only players in this dimension are sent it.
    pub dim: Option<u8>,
    /// If set, signed chat, which each game is sent in its own way (see [`crate::signed::Said`]).
    pub chat: Option<Arc<crate::signed::Said>>,
}

/// How many undelivered frames a connection may fall behind before it is
/// disconnected rather than allowed to hold memory. A world full of creatures
/// makes a couple of thousand small frames a second, and a connection is busy
/// for a second or so at a time when a player's chunks are sent afresh (after
/// dying, or coming through a portal), so this is several seconds' worth. The
/// queue is one for the whole server, about half a megabyte at this size.
const BACKLOG: usize = 8192;

/// Encodes `packet` once for sharing.
pub fn frame<P: Packet + Encode>(packet: &P) -> Frame {
    let mut out = Vec::new();
    encode_typed(&mut out, packet).expect("broadcast packets are small");
    out.into()
}

/// What a Java plugin would have of a player, done by their own connection.
pub enum Order {
    /// Health, food, saturation, exhaustion, golden hearts or breath set to a number.
    Vital(Vital, f32),
    /// A hotbar slot taken in hand.
    Hold(u8),
    /// The window of a kind of block opened, at a place.
    Open(String, (i32, i32, i32)),
    /// A workstation's or trader's window opened wherever the player is: the number the plugin
    /// knows it by, its kind, where it is taken to stand, and its title if not the usual.
    Work { token: i64, kind: String, at: (i32, i32, i32), title: Option<Vec<u8>> },
    /// The open window shown under another title.
    Title(Vec<u8>),
    /// The offers of the trader they are with sent again.
    Offers,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Vital {
    Health,
    Food,
    Saturation,
    Exhaustion,
    Absorption,
    Air,
}

#[derive(Debug, PartialEq, Eq)]
pub enum JoinError {
    Full(usize),
    AlreadyOnline,
}

/// Where a player is, and what other players have been told about it.
///
/// Other players are sent *changes* relative to the last position they were
/// told about (`base_*`), as vanilla does, so a player standing still costs
/// nothing and every viewer's picture stays exactly in step.
#[derive(Debug, Clone, PartialEq)]
struct Motion {
    x: f64,
    y: f64,
    z: f64,
    yaw: f32,
    pitch: f32,
    on_ground: bool,
    /// Changed since the last tick's synchronisation.
    dirty: bool,
    /// The position and rotation viewers currently believe in.
    base: [f64; 3],
    base_yaw: f32,
    base_pitch: f32,
    /// How far their last step took them, and when that was.
    moved: Option<((f64, f64, f64), std::time::Instant)>,
}

impl Motion {
    fn at(x: f64, y: f64, z: f64) -> Self {
        Self {
            x,
            y,
            z,
            yaw: 0.0,
            pitch: 0.0,
            on_ground: true,
            dirty: false,
            base: [x, y, z],
            base_yaw: 0.0,
            base_pitch: 0.0,
            moved: None,
        }
    }

    fn apply(&mut self, mv: &PlayerMove) {
        if let Some((x, y, z)) = mv.position {
            self.moved = Some(((x - self.x, y - self.y, z - self.z), std::time::Instant::now()));
            (self.x, self.y, self.z) = (x, y, z);
        }
        if let Some((yaw, pitch)) = mv.rotation {
            (self.yaw, self.pitch) = (yaw, pitch);
        }
        self.on_ground = mv.on_ground;
        self.dirty = true;
    }

    /// The packets that bring viewers up to date, if any are needed.
    fn sync(&mut self, entity_id: i32) -> Vec<Frame> {
        if !std::mem::take(&mut self.dirty) {
            return Vec::new();
        }
        let now = [self.x, self.y, self.z];
        let delta = [0, 1, 2].map(|i| quantize(now[i]) - quantize(self.base[i]));
        let moved = delta != [0, 0, 0];
        let turned = pack_angle(self.yaw) != pack_angle(self.base_yaw)
            || pack_angle(self.pitch) != pack_angle(self.base_pitch);
        let on_ground = self.on_ground;
        let (yaw, pitch) = (self.yaw, self.pitch);

        let mut frames = Vec::new();
        if delta.iter().any(|d| d.abs() > MAX_DELTA) {
            frames.push(frame(&EntityPositionSync {
                entity_id,
                x: now[0],
                y: now[1],
                z: now[2],
                yaw,
                pitch,
                head_yaw: yaw,
                on_ground,
            }));
        } else {
            let d = delta.map(|v| v as i16);
            match (moved, turned) {
                (true, true) => frames.push(frame(&MoveEntityPosRot {
                    entity_id,
                    delta: d,
                    yaw,
                    pitch,
                    on_ground,
                })),
                (true, false) => {
                    frames.push(frame(&MoveEntityPos { entity_id, delta: d, on_ground }));
                }
                (false, true) => {
                    frames.push(frame(&MoveEntityRot { entity_id, yaw, pitch, on_ground }));
                }
                (false, false) => {}
            }
        }
        if turned {
            frames.push(frame(&RotateHead { entity_id, yaw }));
        }
        if moved || turned {
            self.base = now;
            self.base_yaw = yaw;
            self.base_pitch = pitch;
        }
        frames
    }
}

/// How tall a player is in a pose (`Player.POSES`).
pub fn pose_height(pose: i32) -> f64 {
    use titan_protocol::packets::play::entity_data::{POSE_CROUCHING, POSE_FALL_FLYING, POSE_SLEEPING, POSE_SWIMMING};
    match pose {
        POSE_CROUCHING => 1.5,
        POSE_FALL_FLYING | POSE_SWIMMING => 0.6,
        POSE_SLEEPING => 0.2,
        _ => 1.8,
    }
}

/// How far over a player's feet their eyes are in a pose (`Avatar.POSES`).
pub fn eyes_of_pose(pose: i32) -> f64 {
    use titan_protocol::packets::play::entity_data::{POSE_CROUCHING, POSE_FALL_FLYING, POSE_SLEEPING, POSE_SWIMMING};
    match pose {
        POSE_CROUCHING => 1.27,
        POSE_FALL_FLYING | POSE_SWIMMING => 0.4,
        POSE_SLEEPING => 0.2,
        _ => 1.62,
    }
}

/// What other players see of a player beyond where they stand and look.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Look {
    sneaking: bool,
    sprinting: bool,
    /// Spectators cannot be seen by other players.
    invisible: bool,
    /// Nor those under an invisibility effect, but for what they wear and hold.
    veiled: bool,
    /// Outlined through walls, by a glowing effect.
    glowing: bool,
    /// Burning: flames are drawn round the player.
    burning: bool,
    /// Which parts of the skin to show (cape, jacket, sleeves, legs, hat).
    skin_parts: u8,
    /// 0 for the left hand, 1 for the right.
    main_hand: i32,
    /// The bed they lie in.
    sleeping: Option<(i32, i32, i32)>,
    /// Gliding with an elytra.
    gliding: bool,
    /// Swimming: sprinting under water.
    swimming: bool,
    /// The pose they are pressed into where the one they want does not fit (crouching,
    /// or crawling), as the game's `Player.updatePlayerPose` works it out.
    squeezed: Option<i32>,
    /// The kinds of parrot on their left and right shoulders.
    parrots: [Option<i32>; 2],
    /// The effects that swirl round them.
    swirls: crate::effects::Swirls,
}

impl Default for Look {
    fn default() -> Self {
        Self { sneaking: false, sprinting: false, invisible: false, veiled: false, glowing: false, burning: false, skin_parts: 0, main_hand: 1, sleeping: None, gliding: false, swimming: false, squeezed: None, parrots: [None, None], swirls: crate::effects::Swirls::default() }
    }
}

impl Look {
    fn flags(&self) -> u8 {
        (if self.sneaking { entity_data::SNEAKING } else { 0 })
            | (if self.sprinting { entity_data::SPRINTING } else { 0 })
            | (if self.invisible || self.veiled { entity_data::INVISIBLE } else { 0 })
            | (if self.glowing { entity_data::GLOWING } else { 0 })
            | (if self.burning { entity_data::ON_FIRE } else { 0 })
            | (if self.gliding { entity_data::FALL_FLYING } else { 0 })
            | (if self.swimming { entity_data::SWIMMING } else { 0 })
    }

    /// The pose they want, in the game's order: gliding, asleep, swimming, crouching, standing.
    fn wanted_pose(&self) -> i32 {
        if self.gliding {
            entity_data::POSE_FALL_FLYING
        } else if self.sleeping.is_some() {
            entity_data::POSE_SLEEPING
        } else if self.swimming {
            entity_data::POSE_SWIMMING
        } else if self.sneaking {
            entity_data::POSE_CROUCHING
        } else {
            entity_data::POSE_STANDING
        }
    }

    fn pose(&self) -> i32 {
        self.squeezed.unwrap_or_else(|| self.wanted_pose())
    }

    /// The parrots on their shoulders, where that is not as it was.
    fn parrot_entries(&self, old: &[Option<i32>; 2]) -> Vec<DataEntry> {
        (0..2).filter(|i| self.parrots[*i] != old[*i]).map(|i| DataEntry::OptionalUnsigned(19 + i as u8, self.parrots[i])).collect()
    }

    /// Every value, for someone who has not seen this player before.
    fn entries(&self) -> Vec<DataEntry> {
        let mut entries = vec![
            DataEntry::Flags(self.flags()),
            DataEntry::Pose(self.pose()),
            DataEntry::MainHand(self.main_hand),
            DataEntry::SkinParts(self.skin_parts),
        ];
        // Only someone asleep needs their bed sent; nobody is, to begin with.
        if self.sleeping.is_some() {
            entries.push(DataEntry::SleepingAt(self.sleeping));
        }
        entries.extend(self.parrot_entries(&[None, None]));
        if self.swirls.any() {
            entries.extend(self.swirls.entries());
        }
        entries
    }

    /// Only the values that differ from `old`, for someone who has.
    fn changes_from(&self, old: &Look) -> Vec<DataEntry> {
        let mut changes = Vec::new();
        if self.flags() != old.flags() {
            changes.push(DataEntry::Flags(self.flags()));
        }
        if self.pose() != old.pose() {
            changes.push(DataEntry::Pose(self.pose()));
        }
        if self.main_hand != old.main_hand {
            changes.push(DataEntry::MainHand(self.main_hand));
        }
        if self.skin_parts != old.skin_parts {
            changes.push(DataEntry::SkinParts(self.skin_parts));
        }
        if self.sleeping != old.sleeping {
            changes.push(DataEntry::SleepingAt(self.sleeping));
        }
        changes.extend(self.parrot_entries(&old.parrots));
        if self.swirls != old.swirls {
            changes.extend(self.swirls.entries());
        }
        changes
    }
}

/// A number no move the server makes of a player has had yet: their game answers with it.
pub fn next_teleport() -> i32 {
    static NEXT: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(1000);
    NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed) & i32::MAX
}

struct Member {
    name: String,
    /// Whose eyes a spectator sees through, by entity id.
    camera: Option<i32>,
    /// How many chunks far they see.
    sight: i32,
    game_mode: i32,
    entity_id: i32,
    /// True once the player is in the world and visible to others.
    announced: bool,
    motion: Motion,
    look: Look,
    /// The parrots on their left and right shoulders, as the game saves them, and since when.
    shoulders: [Option<crate::nbt::Tag>; 2],
    /// What they rode when they left: between their coming and being on it, and once they leave.
    mount: Option<crate::nbt::Tag>,
    perched: std::time::Instant,
    /// Skin textures from Mojang, empty for offline players.
    properties: Arc<[Property]>,
    /// Milliseconds a keep-alive took to come back, once one has.
    latency: Option<u32>,
    /// How many times the usual walking and flying speed `/speed` gave them.
    walk_speed: f32,
    fly_speed: f32,
    /// Whether the player is flying right now (as their client last said).
    flying: bool,
    /// What the player's inventory holds: slot and the stack as the client wrote it.
    slots: std::collections::BTreeMap<u8, Vec<u8>>,
    /// The hotbar slot (0 to 8) the player holds.
    selected: u8,
    /// The hardest blow waiting for the player's connection.
    blow: Option<Blow>,
    /// How they were last thrown (`fling`), and when.
    flung: Option<((f64, f64, f64), std::time::Instant)>,
    /// How far they have fallen so far.
    fell: f64,
    /// What has tired them, for their connection to take.
    tired: f32,
    /// Where a gust of wind (or a mace) caught them: they fall from no higher than that.
    softened: Option<f64>,
    /// Where an explosion caught them, and what caused it, for `fall_after_explosion`.
    explosion_impact: Option<Impact>,
    /// A move to another dimension a plugin asked for, for the player's connection to make.
    travel: Option<(u8, (f64, f64, f64))>,
    /// Experience points earned in all, and whether the client has yet to be told.
    xp: crate::xp::Experience,
    /// Whether a level was come to that others hear of.
    levelled: bool,
    /// What the offers of an enchanting table come of.
    enchant_seed: i32,
    /// Which way they looked as they lay down in the bed they come back to.
    bed_look: (f32, f32),
    xp_changed: bool,
    /// Whether the server has moved the player (`teleport`) since their connection last looked.
    put: Option<i32>,
    /// Whether they let the server list show their name.
    listed: bool,
    /// Inventory slots the server changed that the client has not been shown.
    slots_changed: Vec<u8>,
    /// Where the player comes back to after dying, once they have slept.
    bed: Option<(f64, f64, f64)>,
    /// Whether that spot was set by `/spawnpoint` (no bed needed there).
    spawn_forced: bool,
    seen_credits: bool,
    /// How much of a hero of the village they are now (the effect's level), if at all.
    hero: Option<u8>,
    /// The key their game signs chat with, once it has said and it has been checked.
    chat_session: Option<Arc<titan_protocol::packets::play::ChatSession>>,
    /// Where they joined from.
    ip: Option<std::net::IpAddr>,
    /// And its port there.
    port: u16,
    /// The dimension that spot is in.
    bed_dim: u8,
    /// Where they last died.
    died: Option<(u8, (i32, i32, i32))>,
    /// The block being dug and when the player started.
    dig: Option<((i32, i32, i32), std::time::Instant)>,
    /// How many ticks that block takes to dig, and how far cracked the others were last shown it (0 to 9).
    dig_shown: (u32, i8),
    /// They were done with that block before its time: it breaks at this time.
    dig_late: Option<((i32, i32, i32), std::time::Instant)>,
    /// The dimension they are in: 0 the overworld, 1 the nether.
    dim: u8,
    /// When they lay down in a bed.
    asleep_since: Option<std::time::Instant>,
    /// Effects given to them from elsewhere (a splash, a command), for their connection to take on.
    effects_in: Vec<crate::effects::Effect>,
    /// How fast they dig, from their effects (1 normally).
    dig_speed: f32,
    /// What their effects lay on their attributes, all of those as last worked out, and a
    /// mark of what they were worked out from (0 to have them worked out afresh).
    laid: Vec<(&'static str, crate::attributes::Laid)>,
    sheet: crate::attributes::Sheet,
    worked_from: u64,
    /// Their health, hunger and effects, as their connection last told them, to be saved.
    body: Option<crate::vitals::Body>,
    /// Seconds to set the player burning for (a blaze's fireball), for their connection to take.
    ignite: u32,
    /// How full the player is (as their connection last said), and food given
    /// to them by a block (a slice of cake) for their connection to take.
    food: i32,
    fed: (i32, f32),
    /// What a Java plugin would have of them, for their connection to do.
    orders: Vec<Order>,
    /// A window a Java plugin asked for: one of its menus to open (its number, slots and title), or whatever is open to close.
    menu: Option<Option<(i64, i32, Vec<u8>)>>,
    /// A Java plugin lets this player fly, whatever their game mode.
    granted_flight: bool,
    /// Their health, as their connection last told them.
    health: f32,
    /// The recipes they know.
    book: crate::recipebook::Book,
    /// Here for the first time: they start somewhere round the spawn.
    fresh: bool,
}

/// A player as commands see them: uuid, entity id, name, how they are, where, and their experience.
/// Minutes a player may do nothing before being kicked (0 = never): `/setidletimeout`.
static IDLE_MINUTES: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

pub fn set_idle_minutes(minutes: u32) {
    IDLE_MINUTES.store(minutes, std::sync::atomic::Ordering::Relaxed);
}

pub fn idle_minutes() -> u32 {
    IDLE_MINUTES.load(std::sync::atomic::Ordering::Relaxed)
}

pub type Someone = (Uuid, i32, String, PluginView, (f64, f64, f64), crate::xp::Experience);

/// A player as the locator bar knows them.
pub struct Seen {
    pub uuid: Uuid,
    pub id: i32,
    pub name: String,
    pub dim: u8,
    pub pos: (f64, f64, f64),
    pub spectator: bool,
    /// Crouching, invisible, or with a head or carved pumpkin on.
    pub hidden: bool,
    /// How far they are seen, and see others.
    pub transmits: f64,
    pub receives: f64,
}

/// What a plugin may know of a player.
pub struct PluginView {
    pub uuid: Uuid,
    pub dim: u8,
    pub yaw: f32,
    pub pitch: f32,
    pub game_mode: i32,
    pub health: f32,
    pub food: i32,
    pub goes: crate::script::select::Goes,
}

/// A blow for a player, which their connection takes when it next looks.
#[derive(Clone, Debug)]
pub struct Blow {
    pub amount: f32,
    /// The kind of harm, by the game's name for it.
    pub cause: &'static str,
    /// Who is behind it (an entity id, 0 for nobody).
    pub by: i32,
    /// What struck, where that is not whoever is behind it: an arrow, say.
    pub direct: Option<&'static str>,
    /// Which way it came from (none for harm that comes from nowhere) and how hard it pushes:
    /// a length of 1 is the usual 0.4.
    pub push: Option<(f64, f64)>,
    /// How much further up it throws them, as an iron golem does.
    pub lift: f64,
    /// The enchanted weapon it was dealt with, for what that does once it lands.
    pub weapon: Vec<u8>,
    /// Whoever is behind it, as they were as they struck, if a player.
    pub striker: Option<Box<crate::script::Being>>,
    /// For how many seconds it knocks a raised shield aside, as an axe does.
    pub aside: f32,
    /// A creature's blow with an enchanted weapon: how hard it is before that and the difficulty
    /// have been reckoned in, which is done where it lands.
    pub unweighed: Option<f32>,
}

impl Blow {
    /// Harm of a kind, from nobody.
    pub fn of(cause: &'static str) -> Self {
        Self { cause, ..Self::default() }
    }
}

impl Default for Blow {
    fn default() -> Self {
        Self { amount: 0.0, cause: "generic", by: 0, direct: None, push: None, lift: 0.0, weapon: Vec::new(), striker: None, aside: 0.0, unweighed: None }
    }
}

/// Which parrot one kept as the game saves it is.
fn variant_of(tag: &crate::nbt::Tag) -> i32 {
    tag.get("Variant").and_then(crate::nbt::Tag::as_int).unwrap_or(0)
}

impl Member {
    fn someone(&self, uuid: Uuid) -> Someone {
        (uuid, self.entity_id, self.name.clone(), self.view(uuid), (self.motion.x, self.motion.y, self.motion.z), self.xp)
    }

    fn view(&self, uuid: Uuid) -> PluginView {
        let (motion, look) = (&self.motion, &self.look);
        let speed = motion.moved.filter(|m| m.1.elapsed() < std::time::Duration::from_millis(100)).map_or((0.0, 0.0, 0.0), |m| m.0);
        let goes = crate::script::select::Goes { speed, fell: self.fell, on_ground: motion.on_ground, flying: self.flying, gliding: look.gliding, sprinting: look.sprinting, swimming: look.swimming };
        PluginView { uuid, dim: self.dim, yaw: motion.yaw, pitch: motion.pitch, game_mode: self.game_mode, health: self.health, food: self.food, goes }
    }

    fn data(&self, world_seed: Option<i64>) -> crate::playerdata::PlayerData {
        crate::playerdata::PlayerData { seen_credits: self.seen_credits, died: self.died, position: (self.motion.x, self.motion.y, self.motion.z), yaw: self.motion.yaw, pitch: self.motion.pitch, game_mode: self.game_mode, xp: self.xp, enchant_seed: self.enchant_seed, selected: self.selected, bed_look: self.bed_look, slots: self.slots.iter().map(|(k, v)| (*k, v.clone())).collect(), bed: self.bed.map(|b| (b.0.floor() as i32, b.1.floor() as i32, b.2.floor() as i32)), respawn_forced: self.spawn_forced, bed_dim: self.bed_dim, world_seed, dim: self.dim, book: self.book.clone(), shoulders: self.shoulders.clone(), mount: self.mount.clone(), body: self.body.clone() }
    }

    /// What they hold and wear, if anything.
    fn equipment(&self) -> Option<SetEquipment> {
        // Inventory slot for each equipment slot: main hand, off hand, feet, legs, chest, head.
        let places = [36 + self.selected, 45, 8, 7, 6, 5];
        let entries: Vec<(u8, Vec<u8>)> = places.iter().enumerate().map(|(equip, place)| (equip as u8, self.slots.get(place).cloned().unwrap_or_else(|| vec![0]))).collect();
        entries.iter().any(|(_, stack)| stack[0] != 0).then_some(SetEquipment { entity_id: self.entity_id, entries })
    }
}

/// The slot in window numbering of a player-inventory number (0 to 8 the hotbar, 9 to 35
/// the rest, 36 to 39 feet, legs, chest and head, 40 the other hand).
pub fn window_key(index: i32) -> Option<u8> {
    match index {
        0..=8 => Some(36 + index as u8),
        9..=35 => Some(index as u8),
        36..=39 => Some(44 - index as u8),
        40 => Some(45),
        _ => None,
    }
}

/// The player-inventory number (as Set Player Inventory counts) of a slot in window numbering.
pub fn inventory_index(key: u8) -> Option<i32> {
    match key {
        36..=44 => Some(i32::from(key) - 36),
        9..=35 => Some(i32::from(key)),
        5..=8 => Some(44 - i32::from(key)),
        45 => Some(40),
        _ => None,
    }
}

/// Where players first appear.
/// Where players appear in a superflat world (the default for tests).
#[cfg(test)]
const FLAT_SPAWN: (f64, f64, f64) = (0.5, crate::world::SURFACE_Y as f64, 0.5);

/// Another player, as a newly joined player needs to see them.
pub struct Peer {
    pub entry: PlayerListEntry,
    pub spawn: SpawnPlayer,
    /// What others see of their attributes, if any of it is not as usual.
    pub attributes: Option<Vec<u8>>,
    /// Their sneaking, skin layers and so on.
    pub data: SetEntityData,
    /// What they hold and wear.
    pub equipment: Option<SetEquipment>,
    /// In the same dimension, so to be shown (others are only listed).
    pub here: bool,
}

/// Everyone online, in whichever dimension.
struct Everyone {
    members: Mutex<HashMap<Uuid, Member>>,
    tx: broadcast::Sender<Message>,
    wake: Notify,
    max: std::sync::atomic::AtomicUsize,
    /// Game mode of a player with no saved data.
    default_mode: std::sync::atomic::AtomicI32,
    /// Whether everyone who joins gets the default mode, whatever they left in.
    force_mode: std::sync::atomic::AtomicBool,
    /// Who (by entity id) is not to see what, for a plugin.
    hidden: Mutex<std::collections::HashSet<(i32, i32)>>,
    spawn: Mutex<(f64, f64, f64)>,
    /// Where each player's data is kept, if the world is saved.
    data_dir: Mutex<Option<std::path::PathBuf>>,
    /// The seed of the world, which saved players are checked against.
    world_seed: std::sync::OnceLock<i64>,
}

/// The players online, as one dimension sees them: what it broadcasts reaches
/// only the players in it, and only they are found nearby. Joining, leaving,
/// names and the like cover everyone.
/// Where a player's eyes are, and which way they look (yaw, pitch).
pub type Gaze = ((f64, f64, f64), (f32, f32));

#[derive(Clone)]
pub struct Players {
    inner: Arc<Everyone>,
    /// The dimension this handle sees, or every one.
    dim: Option<u8>,
}

/// Instead of seconds to burn for: out goes the fire.
pub const DOUSE: u32 = u32::MAX;

/// What the cold lays on a player's speed.
const COLD: &str = "minecraft:powder_snow";

/// A player with parrots on their shoulders: who, where, how many, and whether those are to take off.
pub type Perched = (Uuid, (f64, f64, f64), usize, bool);

/// A player with what is in their hands: who, where, the names of the items in the main hand and the
/// other, and which way they look (round and up).
pub type Holding = (Uuid, (f64, f64, f64), [Option<&'static str>; 2], (f32, f32));

impl Players {
    #[cfg(test)]
    pub fn new(max: usize) -> Self {
        Self::with_spawn(max, FLAT_SPAWN)
    }

    /// The same players as seen from a dimension.
    pub fn in_dim(&self, dim: u8) -> Self {
        Self { inner: self.inner.clone(), dim: Some(dim) }
    }

    fn sees(&self, m: &Member) -> bool {
        self.dim.is_none_or(|d| m.dim == d)
    }

    /// Sends to everyone, in every dimension (chat, the player list, the clock).
    pub fn broadcast_everywhere(&self, frame: Frame) {
        let _ = self.inner.tx.send(Message { frame, except: None, only: None, near: None, not_near: None, dim: None, chat: None });
    }

    /// Sends something a player said, to everyone or to one: whoever turned chat off is spared it.
    pub fn say(&self, only: Option<i32>, frame: Frame) {
        let _ = self.inner.tx.send(Message { frame, except: None, only, near: None, not_near: None, dim: None, chat: Some(Arc::new(crate::signed::Said::Plain)) });
    }

    /// Tells games that check signatures a player's key, and keeps it for those who join later.
    pub fn set_chat_session(&self, uuid: Uuid, session: Arc<titan_protocol::packets::play::ChatSession>) {
        match self.members().get_mut(&uuid) {
            Some(m) => m.chat_session = Some(session.clone()),
            None => return,
        }
        let frame = frame(&titan_protocol::packets::play::PlayerChatSessions { players: vec![(uuid, (*session).clone())] });
        let _ = self.inner.tx.send(Message { frame, except: None, only: None, near: None, not_near: None, dim: None, chat: Some(Arc::new(crate::signed::Said::Key)) });
    }

    /// The keys of everyone who has one.
    pub fn chat_sessions(&self) -> Vec<(Uuid, titan_protocol::packets::play::ChatSession)> {
        self.members().iter().filter_map(|(uuid, m)| Some((*uuid, (**m.chat_session.as_ref()?).clone()))).collect()
    }

    /// Sends everyone what a player said as their game signed it; `plain` holds the same
    /// words for games that cannot take it so.
    pub fn broadcast_signed(&self, plain: Frame, line: crate::signed::Line) {
        self.send_signed(None, plain, line);
    }

    /// The same, to one player only when `only` is theirs.
    pub fn send_signed(&self, only: Option<i32>, plain: Frame, line: crate::signed::Line) {
        let _ = self.inner.tx.send(Message { frame: plain, except: None, only, near: None, not_near: None, dim: None, chat: Some(Arc::new(crate::signed::Said::Line(line))) });
    }

    /// The dimension a player is in.
    pub fn dim_of(&self, uuid: Uuid) -> u8 {
        self.members().get(&uuid).map_or(0, |m| m.dim)
    }

    /// The game mode given to players joining for the first time.
    pub fn default_game_mode(&self) -> i32 {
        self.inner.default_mode.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// Sets the game mode given to players joining for the first time.
    pub fn set_default_game_mode(&self, mode: i32) {
        self.inner.default_mode.store(mode, std::sync::atomic::Ordering::Relaxed);
    }

    /// Puts everyone who joins from now on in the default mode, or only those who are new.
    pub fn force_game_mode(&self, always: bool) {
        self.inner.force_mode.store(always, std::sync::atomic::Ordering::Relaxed);
    }

    pub fn with_spawn(max: usize, spawn: (f64, f64, f64)) -> Self {
        Self { inner: Arc::new(Everyone { members: Mutex::default(), tx: broadcast::channel(BACKLOG).0, wake: Notify::new(), max: max.into(), default_mode: std::sync::atomic::AtomicI32::new(1), force_mode: Default::default(), hidden: Default::default(), spawn: Mutex::new(spawn), data_dir: Mutex::new(None), world_seed: std::sync::OnceLock::new() }), dim: Some(0) }
    }

    /// Notes the seed of the world, which saved players are checked against.
    pub fn set_world_seed(&self, seed: i64) {
        let _ = self.inner.world_seed.set(seed);
    }

    fn world_seed(&self) -> Option<i64> {
        self.inner.world_seed.get().copied()
    }

    /// Players' positions and inventories are kept in this folder from now on.
    pub fn set_data_dir(&self, dir: std::path::PathBuf) {
        *self.inner.data_dir.lock().unwrap_or_else(|e| e.into_inner()) = Some(dir);
    }

    fn data_dir(&self) -> Option<std::path::PathBuf> {
        self.inner.data_dir.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Writes the data of everyone in the world to their files (what a player
    /// leaving does), so a crash costs little. Returns how many were written.
    pub fn save_all(&self) -> usize {
        let Some(dir) = self.data_dir() else { return 0 };
        let all: Vec<(Uuid, crate::playerdata::PlayerData)> = self
            .members()
            .iter()
            .filter(|(_, m)| m.announced)
            .map(|(id, m)| (*id, m.data(self.world_seed())))
            .collect();
        let mut written = 0;
        for (id, data) in &all {
            match data.save(&dir, *id) {
                Ok(()) => written += 1,
                Err(e) => warn!("could not save the data of player {id}: {e}"),
            }
        }
        written
    }

    fn members(&self) -> MutexGuard<'_, HashMap<Uuid, Member>> {
        // A panic elsewhere must not take the whole player list down with it.
        crate::stats::locked("the players", &self.inner.members)
    }

    /// Players in the world, as shown in the server list.
    pub fn online(&self) -> u32 {
        self.members().values().filter(|m| m.announced).count() as u32
    }

    /// Names of the players in the world.
    pub fn names(&self) -> Vec<String> {
        let mut names: Vec<_> =
            self.members().values().filter(|m| m.announced).map(|m| m.name.clone()).collect();
        names.sort_unstable_by_key(|n| n.to_lowercase());
        names
    }

    pub fn max(&self) -> usize {
        self.inner.max.load(std::sync::atomic::Ordering::Relaxed)
    }

    pub fn set_max(&self, most: usize) {
        self.inner.max.store(most, std::sync::atomic::Ordering::Relaxed);
    }

    /// Changes the game mode of the player called `name` (any letter case):
    /// tells them what they may now do and everyone's player list. Returns
    /// their name as it is spelt, or `None` if nobody is called that.
    pub fn set_game_mode(&self, name: &str, mode: i32) -> Option<String> {
        use titan_protocol::packets::play::GameEvent;
        let (entity_id, real_name, entry, data) = {
            let mut members = self.members();
            let (uuid, member) = members.iter_mut().find(|(_, m)| m.announced && m.name.eq_ignore_ascii_case(name))?;
            let old = member.look;
            member.game_mode = mode;
            member.flying = mode == 3;
            member.look.invisible = mode == 3;
            let entries = member.look.changes_from(&old);
            let entry = PlayerListEntry { uuid: *uuid, name: member.name.clone(), game_mode: mode, properties: member.properties.clone() };
            (member.entity_id, member.name.clone(), entry, (!entries.is_empty()).then_some((member.dim, SetEntityData { entity_id: member.entity_id, entries })))
        };
        self.broadcast_everywhere(frame(&PlayerInfoUpdate { players: vec![entry] }));
        self.send_to(entity_id, frame(&GameEvent { event: GameEvent::CHANGE_GAME_MODE, value: mode as f32 }));
        self.send_abilities(entity_id);
        if let Some((dim, data)) = data {
            self.in_dim(dim).broadcast_except(frame(&data), entity_id);
        }
        Some(real_name)
    }

    /// Tells a player what they may do, at the speeds `/speed` gave them.
    pub(crate) fn send_abilities(&self, entity_id: i32) {
        if let Some(abilities) = self.abilities(entity_id) {
            self.send_to(entity_id, abilities);
        }
    }

    fn abilities(&self, entity_id: i32) -> Option<Frame> {
        use titan_protocol::packets::play::PlayerAbilities;
        let abilities = {
            let members = self.members();
            let member = members.values().find(|m| m.entity_id == entity_id)?;
            let mut a = PlayerAbilities::for_game_mode(member.game_mode);
            a.may_fly |= member.granted_flight;
            a.flying = a.may_fly && member.flying;
            a.walking_speed *= member.walk_speed;
            // The flying_speed attribute (base 0.4) is scaled by an eighth,
            // as the game does it, before the /speed multiplier.
            a.flying_speed = member.sheet.value("flying_speed") as f32 * 0.125 * member.fly_speed;
            a
        };
        Some(frame(&abilities))
    }

    /// Sets how fast a player walks and/or flies (1 is the usual speed).
    /// Returns their name as spelt, or `None` if nobody is called that.
    /// With neither kind given, `either` goes to the one the player is using now.
    pub fn set_speed(&self, name: &str, walk: Option<f32>, fly: Option<f32>, either: Option<f32>) -> Option<String> {
        let (entity_id, real) = {
            let mut members = self.members();
            let member = members.values_mut().find(|m| m.announced && m.name.eq_ignore_ascii_case(name))?;
            let (walk, fly) = match either {
                Some(v) if member.flying => (walk, fly.or(Some(v))),
                Some(v) => (walk.or(Some(v)), fly),
                None => (walk, fly),
            };
            if let Some(w) = walk {
                member.walk_speed = w;
            }
            if let Some(f) = fly {
                member.fly_speed = f;
            }
            (member.entity_id, member.name.clone())
        };
        self.send_abilities(entity_id);
        Some(real)
    }

    /// Players who can be hurt (survival and adventure), with where they stand.
    /// In this dimension: how many players have slept long enough to pass
    /// the night (five seconds), and how many could sleep (spectators cannot).
    pub fn sleepers(&self) -> (usize, usize) {
        let members = self.members();
        let here: Vec<&Member> = members.values().filter(|m| m.announced && self.sees(m) && m.game_mode != 3).collect();
        let slept = here.iter().filter(|m| m.asleep_since.is_some_and(|t| t.elapsed() >= std::time::Duration::from_secs(5))).count();
        (slept, here.len())
    }

    /// Gives a player an effect (a splash potion, a command); their
    /// connection takes it on. An effect of id 255 clears them all, and one
    /// lasting 0 ticks clears that effect.
    pub fn give_effect(&self, uuid: Uuid, effect: crate::effects::Effect) -> bool {
        match self.members().get_mut(&uuid) {
            Some(m) => {
                m.effects_in.push(effect);
                true
            }
            None => false,
        }
    }

    /// The names of what a player wears.
    pub fn worn_by(&self, uuid: Uuid) -> Vec<&'static str> {
        let members = self.members();
        let Some(m) = members.get(&uuid) else { return Vec::new() };
        (5..=8u8).filter_map(|s| m.slots.get(&s)).filter_map(|raw| crate::container::item_of(raw)).filter_map(crate::drops::item_name).collect()
    }

    /// Where a player joined from.
    pub fn ip_of(&self, name: &str) -> Option<std::net::IpAddr> {
        self.members().values().find(|m| m.name.eq_ignore_ascii_case(name))?.ip
    }

    /// The same with its port, as "ip port".
    pub fn address_of(&self, name: &str) -> Option<String> {
        let members = self.members();
        let m = members.values().find(|m| m.name.eq_ignore_ascii_case(name))?;
        Some(format!("{} {}", m.ip?, m.port))
    }

    /// Everyone who joined from an address.
    pub fn joined_from(&self, ip: std::net::IpAddr) -> Vec<String> {
        self.members().values().filter(|m| m.ip == Some(ip)).map(|m| m.name.clone()).collect()
    }

    /// How many are in bed here, of how many who count.
    pub fn in_bed(&self) -> (usize, usize) {
        let members = self.members();
        let here = || members.values().filter(|m| m.announced && self.sees(m) && m.game_mode != 3);
        (here().filter(|m| m.look.sleeping.is_some()).count(), here().count())
    }

    /// Gets those in this dimension out of bed whose bed (its head) is one `of` these. Returns
    /// who slept and the bed they were in.
    pub fn wake_where(&self, of: impl Fn(&(i32, i32, i32)) -> bool) -> Vec<(Uuid, (i32, i32, i32))> {
        // (Which beds is asked with nobody's list held on to.)
        let beds: Vec<(i32, i32, i32)> = self.members().values().filter(|m| self.sees(m)).filter_map(|m| m.look.sleeping).collect();
        let beds: Vec<(i32, i32, i32)> = beds.into_iter().filter(|b| of(b)).collect();
        if beds.is_empty() { Vec::new() } else { self.rouse(|_, m| self.sees(m) && m.look.sleeping.is_some_and(|b| beds.contains(&b))) }
    }

    /// Gets one player out of bed, if they are in one: hurt, or moved out of it. (Their bed is
    /// made free by [`crate::farming::see_beds`].)
    pub fn wake(&self, uuid: Uuid) -> bool {
        !self.rouse(|id, _| *id == uuid).is_empty()
    }

    /// Those in bed in this dimension: who, and the head of their bed.
    pub fn abed(&self) -> Vec<(Uuid, (i32, i32, i32))> {
        self.members().iter().filter(|(_, m)| m.announced && self.sees(m)).filter_map(|(id, m)| Some((*id, m.look.sleeping?))).collect()
    }

    fn rouse(&self, whom: impl Fn(&Uuid, &Member) -> bool) -> Vec<(Uuid, (i32, i32, i32))> {
        let (mut woken, mut ids) = (Vec::new(), Vec::new());
        for (id, m) in self.members().iter_mut().filter(|(id, m)| m.look.sleeping.is_some() && whom(id, m)) {
            ids.push(m.entity_id);
            woken.push((*id, m.look.sleeping.take().unwrap_or_default()));
            m.asleep_since = None;
        }
        for entity_id in ids {
            self.broadcast(frame(&SetEntityData { entity_id, entries: vec![DataEntry::Pose(entity_data::POSE_STANDING), DataEntry::SleepingAt(None)] }));
            self.broadcast(frame(&titan_protocol::packets::play::Animate { entity_id, action: titan_protocol::packets::play::Animate::WAKE_UP }));
        }
        woken
    }

    /// Every player here with where they are, whatever their game mode.
    /// The players in bed.
    pub fn asleep(&self) -> Vec<Uuid> {
        self.members().iter().filter(|(_, m)| m.asleep_since.is_some()).map(|(id, _)| *id).collect()
    }

    /// Where each player in this dimension stands (eyes at 1.62 above) and which way they look (yaw, pitch).
    pub fn eyes(&self) -> Vec<Gaze> {
        self.members().values().filter(|m| m.announced && self.sees(m) && m.game_mode != 3).map(|m| ((m.motion.x, m.motion.y + 1.62, m.motion.z), (m.motion.yaw, m.motion.pitch))).collect()
    }

    /// The players wearing something of a kind (gold, which piglins respect; a
    /// carved pumpkin, which hides a stare from an enderman).
    pub fn wearing(&self, what: fn(&str) -> bool) -> std::collections::HashSet<Uuid> {
        self.members().iter().filter(|(_, m)| (5..=8u8).filter_map(|s| m.slots.get(&s)).filter_map(|raw| crate::container::item_of(raw)).filter_map(crate::drops::item_name).any(what)).map(|(id, _)| *id).collect()
    }

    /// Each player's eyes with who they are, for creatures that mind being looked at.
    pub fn gazes(&self) -> Vec<(Uuid, Gaze)> {
        self.members().iter().filter(|(_, m)| m.announced && self.sees(m) && matches!(m.game_mode, 0 | 2)).map(|(id, m)| (*id, ((m.motion.x, m.motion.y + 1.62, m.motion.z), (m.motion.yaw, m.motion.pitch)))).collect()
    }

    /// What each player (not the onlookers) holds in their hands.
    pub fn holding(&self) -> Vec<Holding> {
        let name = |m: &Member, slot: u8| m.slots.get(&slot).and_then(|raw| crate::container::item_of(raw)).and_then(crate::drops::item_name);
        self.members().iter().filter(|(_, m)| m.announced && self.sees(m) && m.game_mode != 3).map(|(id, m)| (*id, (m.motion.x, m.motion.y, m.motion.z), [name(m, 36 + m.selected), name(m, 45)], (m.motion.yaw, m.motion.pitch))).collect()
    }

    /// The name of the player with this id, if they are online.
    /// The UUID of somebody by name, from the moment they have a place here.
    pub fn id_named(&self, name: &str) -> Option<Uuid> {
        self.members().iter().find(|(_, m)| m.name.eq_ignore_ascii_case(name)).map(|(id, _)| *id)
    }

    pub fn name_of_uuid(&self, uuid: Uuid) -> Option<String> {
        self.members().get(&uuid).map(|m| m.name.clone())
    }

    /// How much health a player has.
    pub fn health_of(&self, uuid: Uuid) -> Option<f32> {
        self.members().get(&uuid).map(|m| m.health)
    }

    /// Which way a player looks (yaw, pitch).
    pub fn look_at(&self, uuid: Uuid) -> Option<(f32, f32)> {
        self.members().get(&uuid).map(|m| (m.motion.yaw, m.motion.pitch))
    }

    /// Moves a player, turning them too if told.
    pub fn place(&self, uuid: Uuid, to: (f64, f64, f64), look: Option<(f32, f32)>) {
        let Some(name) = self.name_of_uuid(uuid) else { return };
        let Some((yaw, pitch)) = look else {
            self.teleport(&name, to);
            return;
        };
        let teleport_id = next_teleport();
        let id = {
            let mut members = self.members();
            let Some(m) = members.get_mut(&uuid) else { return };
            (m.motion.x, m.motion.y, m.motion.z, m.motion.yaw, m.motion.pitch, m.put) = (to.0, to.1, to.2, yaw, pitch, Some(teleport_id));
            m.entity_id
        };
        self.send_to(id, frame(&titan_protocol::packets::play::SyncPlayerPosition { teleport_id, x: to.0, y: to.1, z: to.2, yaw, pitch, keep_look: false }));
    }

    /// Turns a player where they stand: to a look, or to face something, which their own game
    /// then works out from where it has them.
    pub fn turn(&self, uuid: Uuid, (yaw, pitch): (f32, f32), at: Option<titan_protocol::packets::play::LookAt>) {
        let id = {
            let mut members = self.members();
            let Some(m) = members.get_mut(&uuid) else { return };
            (m.motion.yaw, m.motion.pitch) = (yaw, pitch);
            m.entity_id
        };
        self.send_to(id, at.map_or_else(|| frame(&titan_protocol::packets::play::TurnPlayer { yaw, pitch }), |at| frame(&at)));
    }

    /// Changes a player's experience; their connection tells them. `how` says whether a level was
    /// come to that is told of with a sound.
    pub fn change_xp(&self, uuid: Uuid, how: impl FnOnce(&mut crate::xp::Experience) -> bool) {
        if let Some(m) = self.members().get_mut(&uuid) {
            m.levelled |= how(&mut m.xp);
            m.xp_changed = true;
        }
    }

    /// What a player rode when they left, to be kept with them; or, given nothing, taken from them.
    pub fn swap_mount(&self, uuid: Uuid, mount: Option<crate::nbt::Tag>) -> Option<crate::nbt::Tag> {
        self.members().get_mut(&uuid).and_then(|m| std::mem::replace(&mut m.mount, mount))
    }

    /// A player's data as it would be saved now.
    pub fn data_of(&self, uuid: Uuid) -> Option<crate::playerdata::PlayerData> {
        let seed = self.world_seed();
        self.members().get(&uuid).map(|m| m.data(seed))
    }

    /// Looks at, or changes, the recipes a player knows.
    pub fn with_book<R>(&self, uuid: Uuid, what: impl FnOnce(&mut crate::recipebook::Book) -> R) -> Option<R> {
        self.members().get_mut(&uuid).map(|m| what(&mut m.book))
    }

    /// Whether a player is in creative.
    pub fn in_creative(&self, uuid: Uuid) -> bool {
        self.members().get(&uuid).is_some_and(|m| m.game_mode == 1)
    }

    /// Everyone in the world, in every dimension, as commands see them.
    pub fn everyone(&self) -> Vec<Someone> {
        self.members()
            .iter()
            .filter(|(_, m)| m.announced)
            .map(|(uuid, m)| m.someone(*uuid))
            .collect()
    }

    /// One of them.
    pub fn someone(&self, uuid: Uuid) -> Option<Someone> {
        self.members().get(&uuid).filter(|m| m.announced).map(|m| m.someone(uuid))
    }

    /// Whose entity id this is, if a player's.
    /// Everybody's entity id and their id for good.
    pub fn names_now(&self) -> Vec<(i32, Uuid)> {
        self.members().iter().filter(|(_, m)| m.announced).map(|(id, m)| (m.entity_id, *id)).collect()
    }

    pub fn uuid_of_entity(&self, entity_id: i32) -> Option<Uuid> {
        self.members().iter().find(|(_, m)| m.entity_id == entity_id && m.announced).map(|(id, _)| *id)
    }

    /// Everyone in the world, as the locator bar knows them.
    pub fn seen_by_all(&self) -> Vec<Seen> {
        let masked = |m: &Member| m.slots.get(&5).and_then(|raw| crate::container::item_of(raw)).and_then(crate::drops::item_name).is_some_and(|n| n == "carved_pumpkin" || n.ends_with("_head") || n.ends_with("_skull"));
        self.members()
            .iter()
            .filter(|(_, m)| m.announced)
            .map(|(uuid, m)| Seen { uuid: *uuid, id: m.entity_id, name: m.name.clone(), dim: m.dim, pos: (m.motion.x, m.motion.y, m.motion.z), spectator: m.game_mode == 3, hidden: m.look.sneaking || m.look.veiled || masked(m), transmits: 0.0, receives: 0.0 })
            .collect()
    }

    /// Everyone here that can be pushed: who, where, and whether they are crouching.
    pub fn solid_bodies(&self) -> Vec<(Uuid, (f64, f64, f64), bool)> {
        self.members().iter().filter(|(_, m)| m.announced && self.sees(m) && m.game_mode != 3 && m.health > 0.0).map(|(id, m)| (*id, (m.motion.x, m.motion.y, m.motion.z), m.look.sneaking)).collect()
    }

    /// Everyone who may be heard moving about. (Who rides something does not walk.)
    pub fn movers(&self) -> Vec<crate::vibrations::Mover> {
        let on = |m: &Member| m.announced && self.sees(m) && m.game_mode != 3 && m.health > 0.0 && !m.flying;
        self.members().iter().filter(|(_, m)| on(m)).map(|(id, m)| crate::vibrations::Mover { id: m.entity_id, who: crate::vibrations::Who::Player(*id), at: (m.motion.x, m.motion.y, m.motion.z), grounded: m.motion.on_ground, gliding: m.look.gliding, sneaking: m.look.sneaking, flaps: false }).collect()
    }

    /// Everyone who presses what they stand on, with how tall they are as they stand.
    pub fn standing(&self) -> Vec<(i32, (f64, f64, f64), f64)> {
        self.members().values().filter(|m| m.announced && self.sees(m) && m.game_mode != 3 && m.health > 0.0).map(|m| (m.entity_id, (m.motion.x, m.motion.y, m.motion.z), pose_height(m.look.pose()))).collect()
    }

    /// The entity ids of everyone within so many blocks of a spot.
    pub fn within(&self, at: crate::things::V3, far: f64) -> Vec<i32> {
        self.members().values().filter(|m| m.announced && self.sees(m) && (m.motion.x - at.0).powi(2) + (m.motion.y - at.1).powi(2) + (m.motion.z - at.2).powi(2) < far * far).map(|m| m.entity_id).collect()
    }

    /// Everyone about, with where they are and how far their last step took them.
    pub fn strides(&self) -> Vec<(Uuid, crate::things::V3, crate::things::V3)> {
        let step = |m: &Motion| m.moved.filter(|s| s.1.elapsed() < std::time::Duration::from_millis(100)).map_or((0.0, 0.0, 0.0), |s| s.0);
        self.members().iter().filter(|(_, m)| m.announced && self.sees(m) && m.game_mode != 3 && m.health > 0.0).map(|(id, m)| (*id, (m.motion.x, m.motion.y, m.motion.z), step(&m.motion))).collect()
    }

    /// The way a player looks, from side to side.
    pub fn yaw_of(&self, who: Uuid) -> f32 {
        self.members().get(&who).map_or(0.0, |m| m.motion.yaw)
    }

    /// What an attribute of a player comes to.
    pub fn attribute(&self, who: Uuid, name: &str) -> f64 {
        match self.members().get(&who) {
            Some(m) => m.sheet.value(name),
            None => crate::attributes::Sheet::default().value(name),
        }
    }

    /// All there is of one attribute of a player.
    pub fn instance(&self, who: Uuid, which: usize) -> Option<crate::attributes::Instance> {
        self.members().get(&who)?.sheet.0.get(&which).cloned()
    }

    /// What a player's attributes go by.
    pub fn look_of(&self, who: Uuid) -> Option<crate::attributes::Look> {
        self.members().get(&who).map(|m| crate::attributes::Look {
            entity_id: m.entity_id,
            gear: crate::attributes::SLOTS.map(|(_, key)| m.slots.get(&key.unwrap_or(36 + m.selected)).map_or(crate::menu::Stack::EMPTY, |raw| crate::menu::Stack::from_raw(raw))),
            creative: m.game_mode == 1,
            sprinting: m.look.sprinting,
            sneaking: m.look.sneaking,
            effects: m.laid.clone(),
        })
    }

    /// Takes on a player's attributes as worked out; what they were before, if they are here.
    pub fn set_sheet(&self, who: Uuid, sheet: &crate::attributes::Sheet) -> Option<crate::attributes::Sheet> {
        let mut members = self.members();
        let m = members.get_mut(&who).filter(|m| m.announced)?;
        Some(if m.sheet == *sheet { sheet.clone() } else { std::mem::replace(&mut m.sheet, sheet.clone()) })
    }

    /// The players whose attributes may have changed since this was last asked.
    pub fn changed_looks(&self) -> Vec<Uuid> {
        use std::hash::{Hash, Hasher};
        let mut changed = Vec::new();
        for (who, m) in self.members().iter_mut().filter(|(_, m)| m.announced) {
            let mut mark = std::collections::hash_map::DefaultHasher::new();
            for (_, key) in crate::attributes::SLOTS {
                m.slots.get(&key.unwrap_or(36 + m.selected)).hash(&mut mark);
            }
            (m.game_mode == 1, m.look.sprinting, m.look.sneaking).hash(&mut mark);
            let mark = mark.finish().max(1);
            if m.worked_from != mark {
                m.worked_from = mark;
                changed.push(*who);
            }
        }
        changed
    }

    pub fn game_mode_of(&self, uuid: Uuid) -> Option<i32> {
        self.members().get(&uuid).map(|m| m.game_mode)
    }

    /// Whether a player is here and alive.
    pub fn is_alive(&self, uuid: Uuid) -> bool {
        self.members().get(&uuid).is_some_and(|m| m.health > 0.0)
    }

    /// Something everybody on the server hears, wherever they are (the wither appearing, say):
    /// from no further off than 32 blocks, or beside them in another dimension. With the
    /// `global_sound_events` rule off, only those near it.
    pub fn global_event(&self, rules: &crate::gamerules::Rules, event: i32, pos: (i32, i32, i32)) {
        use titan_protocol::packets::play::{GlobalLevelEvent, LevelEvent};
        if !rules.on(crate::gamerules::rule::GLOBAL_SOUND_EVENTS) {
            self.broadcast_near(frame(&LevelEvent { event, pos, data: 0 }), pos.0, pos.2);
            return;
        }
        let centre = (f64::from(pos.0) + 0.5, f64::from(pos.1) + 0.5, f64::from(pos.2) + 0.5);
        let heard: Vec<(i32, (f64, f64, f64))> = self.members().values().filter(|m| m.announced).map(|m| {
            let at = (m.motion.x, m.motion.y, m.motion.z);
            let way = (centre.0 - at.0, centre.1 - at.1, centre.2 - at.2);
            let far = (way.0 * way.0 + way.1 * way.1 + way.2 * way.2).sqrt();
            let from = if !self.sees(m) {
                at
            } else if far < 32.0 {
                centre
            } else {
                (at.0 + way.0 / far * 32.0, at.1 + way.1 / far * 32.0, at.2 + way.2 / far * 32.0)
            };
            (m.entity_id, from)
        }).collect();
        for (id, from) in heard {
            let pos = (from.0.floor() as i32, from.1.floor() as i32, from.2.floor() as i32);
            self.send_to(id, frame(&GlobalLevelEvent(LevelEvent { event, pos, data: 0 })));
        }
    }

    /// A player, by name, as plugins see them.
    pub fn plugin_view(&self, name: &str) -> Option<PluginView> {
        let members = self.members();
        let (uuid, m) = members.iter().find(|(_, m)| m.announced && m.name.eq_ignore_ascii_case(name))?;
        Some(m.view(*uuid))
    }

    /// More of a player for a plugin, as numbers in a row: experience level, the way to the
    /// next (0 to 1), experience in all, then sneaking, sprinting, gliding, swimming, flying
    /// and burning (1 or 0 each), ping in ms, walking and flying speed, and how far fallen.
    pub fn plugin_more(&self, name: &str) -> Option<String> {
        let members = self.members();
        let m = members.values().find(|m| m.announced && m.name.eq_ignore_ascii_case(name))?;
        let yes = |b: bool| u8::from(b);
        Some(format!(
            "{} {} {} {} {} {} {} {} {} {} {} {} {}",
            m.xp.level,
            m.xp.bar,
            m.xp.total,
            yes(m.look.sneaking),
            yes(m.look.sprinting),
            yes(m.look.gliding),
            yes(m.look.swimming),
            yes(m.flying),
            yes(m.look.burning),
            m.latency.unwrap_or(0),
            m.walk_speed,
            m.fly_speed,
            m.fell
        ))
    }

    /// A plugin says how far a player has fallen (nothing, to spare them the landing).
    pub fn plugin_fell(&self, name: &str, fell: f64) {
        if let Some(m) = self.members().values_mut().find(|m| m.announced && m.name.eq_ignore_ascii_case(name)) {
            m.fell = fell.max(0.0);
        }
    }

    /// Where players with nowhere saved appear.
    pub fn spawn(&self) -> (f64, f64, f64) {
        *self.inner.spawn.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Moves where players with nowhere saved appear (`/setworldspawn`).
    pub fn set_spawn(&self, at: (f64, f64, f64)) {
        *self.inner.spawn.lock().unwrap_or_else(|e| e.into_inner()) = at;
    }

    /// Where a player comes back to after dying, set by `/spawnpoint`.
    pub fn set_spawn_point(&self, uuid: Uuid, at: (f64, f64, f64), dim: u8) -> bool {
        let mut members = self.members();
        let Some(m) = members.get_mut(&uuid) else { return false };
        m.bed = Some(at);
        m.spawn_forced = true;
        m.bed_look = (0.0, 0.0);
        m.bed_dim = dim;
        true
    }

    /// What is in one of a player's inventory slots (window numbering: 36 to 44 the hotbar, 45 the other hand, 5 to 8 armour).
    pub fn slot_of(&self, uuid: Uuid, key: u8) -> Option<Vec<u8>> {
        self.members().get(&uuid).and_then(|m| m.slots.get(&key).cloned())
    }

    /// The window number of the slot a player holds.
    pub fn held_key(&self, uuid: Uuid) -> Option<u8> {
        // (One a plugin has just chosen for them counts already.)
        self.members().get(&uuid).map(|m| 36 + m.orders.iter().rev().find_map(|o| if let Order::Hold(n) = o { Some(*n) } else { None }).unwrap_or(m.selected))
    }

    /// The effects given to a player that their connection has yet to take on.
    pub fn effects_waiting(&self, uuid: Uuid) -> Vec<crate::effects::Effect> {
        self.members().get(&uuid).map(|m| m.effects_in.clone()).unwrap_or_default()
    }

    /// Puts a stack in one of a player's slots (an empty one, `[0]`, clears it), and tells them and those who see them.
    pub fn set_slot(&self, uuid: Uuid, key: u8, stack: Vec<u8>) {
        let mut members = self.members();
        let Some(m) = members.get_mut(&uuid) else { return };
        if stack.first().is_none_or(|c| *c == 0) {
            m.slots.remove(&key);
        } else {
            m.slots.insert(key, stack.clone());
        }
        let (entity, dim) = (m.entity_id, m.dim);
        let seen = key == 36 + m.selected || matches!(key, 5..=8 | 45);
        let equipment = m.equipment().unwrap_or_else(|| SetEquipment { entity_id: entity, entries: vec![(0, vec![0]), (1, vec![0]), (2, vec![0]), (3, vec![0]), (4, vec![0]), (5, vec![0])] });
        drop(members);
        if let Some(index) = inventory_index(key) {
            let _ = self.inner.tx.send(Message { frame: frame(&titan_protocol::packets::play::SetPlayerInventory { slot: index, stack }), except: None, only: Some(entity), near: None, not_near: None, dim: Some(dim), chat: None });
        }
        if seen {
            let _ = self.inner.tx.send(Message { frame: frame(&equipment), except: Some(entity), only: None, near: None, not_near: None, dim: Some(dim), chat: None });
        }
    }

    /// Takes items out of a player's inventory: those that `fits` says are meant,
    /// up to `most` of them. Returns how many were (or, with `most` 0, would be) taken.
    pub fn clear_items(&self, uuid: Uuid, fits: &dyn Fn(&[u8]) -> bool, most: Option<u32>) -> u32 {
        let found: Vec<(u8, Vec<u8>)> = self.members().get(&uuid).map(|m| m.slots.iter().filter(|(k, _)| inventory_index(**k).is_some()).map(|(k, v)| (*k, v.clone())).collect()).unwrap_or_default();
        let mut taken = 0u32;
        for (key, stack) in found {
            if crate::container::item_of(&stack).is_none() || !fits(&stack) {
                continue;
            }
            let count = crate::drops::count_of(&stack);
            if most == Some(0) {
                taken += count;
                continue;
            }
            let room = most.map_or(u32::MAX, |m| m.saturating_sub(taken));
            if room == 0 {
                break;
            }
            let take = count.min(room);
            taken += take;
            let left = if take == count { vec![0] } else { crate::drops::with_count(&stack, count - take).unwrap_or_else(|| vec![0]) };
            self.set_slot(uuid, key, left);
        }
        taken
    }

    /// The players who can take experience orbs (in this dimension, not onlookers): who, their entity, where.
    pub fn collectors(&self) -> Vec<(Uuid, i32, (f64, f64, f64))> {
        self.members().iter().filter(|(_, m)| m.announced && self.sees(m) && m.game_mode != 3).map(|(id, m)| (*id, m.entity_id, (m.motion.x, m.motion.y, m.motion.z))).collect()
    }

    /// Up to `most` of those online, by name and id (or without either, for those who would not be shown).
    pub fn sample(&self, most: usize) -> Vec<(String, Uuid)> {
        self.members().iter().filter(|(_, m)| m.announced).take(most).map(|(id, m)| if m.listed { (m.name.clone(), *id) } else { ("Anonymous Player".to_owned(), Uuid::nil()) }).collect()
    }

    #[cfg(test)]
    pub fn set_hero_for_tests(&self, uuid: Uuid, level: Option<u8>) {
        if let Some(m) = self.members().get_mut(&uuid) {
            m.hero = level;
        }
    }

    /// Where the heroes of the village stand: those under that effect.
    pub fn heroes(&self) -> Vec<(f64, f64, f64)> {
        self.members().values().filter(|m| m.announced && self.sees(m) && m.hero.is_some() && m.game_mode != 3).map(|m| (m.motion.x, m.motion.y, m.motion.z)).collect()
    }

    /// The players running.
    pub fn sprinting(&self) -> std::collections::HashSet<Uuid> {
        self.members().iter().filter(|(_, m)| m.look.sprinting && m.game_mode != 3).map(|(id, _)| *id).collect()
    }

    /// The players creeping about: creatures notice them from less far off.
    pub fn sneaking(&self) -> std::collections::HashSet<Uuid> {
        self.members().iter().filter(|(_, m)| m.look.sneaking).map(|(id, _)| *id).collect()
    }

    /// The players creatures notice less than others: how plain each is (1 for in full view), from
    /// being invisible and how much of them their armour gives away; and what they wear that some creatures take for one of their own.
    pub fn veils(&self) -> std::collections::HashMap<Uuid, (f64, Vec<crate::nbt::Tag>)> {
        // (Only what is worn where it belongs disguises.)
        let mask = |m: &Member, key: u8| {
            let stack = crate::menu::Stack::from_raw(m.slots.get(&key).filter(|raw| raw.len() > 1)?);
            let says = crate::uses::says(&stack, "mob_visibility")?;
            crate::uses::worn_at(&stack).is_some_and(|(at, _)| at == key).then_some(says)
        };
        let worn = |m: &Member, key: u8| m.slots.get(&key).is_some_and(|raw| crate::container::item_of(raw).is_some());
        self.members().iter().filter_map(|(id, m)| {
            let masks: Vec<_> = [5, 6, 7, 8, 45].into_iter().filter_map(|key| mask(m, key)).collect();
            let hidden = m.look.invisible || m.look.veiled;
            (hidden || !masks.is_empty()).then(|| {
                let covered = (5..=8).filter(|s| worn(m, *s)).count() as f64 / 4.0;
                (*id, (if hidden { 0.7 * covered.max(0.1) } else { 1.0 }, masks))
            })
        }).collect()
    }

    pub fn targets_all(&self) -> Vec<(Uuid, (f64, f64, f64))> {
        self.members().iter().filter(|(_, m)| m.announced && self.sees(m)).map(|(id, m)| (*id, (m.motion.x, m.motion.y, m.motion.z))).collect()
    }

    /// Where a player in survival or creative stands, for a creature that is fond of them.
    pub fn friend(&self, uuid: Uuid) -> Option<(f64, f64, f64)> {
        self.members().get(&uuid).filter(|m| m.announced && self.sees(m) && matches!(m.game_mode, 0 | 1)).map(|m| (m.motion.x, m.motion.y, m.motion.z))
    }

    /// Everyone who is swimming (not just wading), and where.
    pub fn swimmers(&self) -> Vec<(Uuid, (f64, f64, f64))> {
        self.members().iter().filter(|(_, m)| m.announced && m.look.swimming && self.sees(m) && m.game_mode != 3).map(|(id, m)| (*id, (m.motion.x, m.motion.y, m.motion.z))).collect()
    }

    pub fn targets(&self) -> Vec<(Uuid, (f64, f64, f64))> {
        self.members().iter().filter(|(_, m)| m.announced && m.health > 0.0 && self.sees(m) && matches!(m.game_mode, 0 | 2)).map(|(id, m)| (*id, (m.motion.x, m.motion.y, m.motion.z))).collect()
    }

    /// Whose eyes somebody sees through, if not their own.
    pub fn camera_of(&self, uuid: Uuid) -> Option<i32> {
        self.members().get(&uuid)?.camera
    }

    /// Has a spectator see through somebody's eyes, or their own again.
    pub fn look_through(&self, uuid: Uuid, whose: Option<i32>) {
        let own = {
            let mut members = self.members();
            let Some(m) = members.get_mut(&uuid) else { return };
            m.camera = whose;
            m.entity_id
        };
        self.send_to(own, frame(&titan_protocol::packets::play::SetCamera { entity_id: whose.unwrap_or(own) }));
    }

    /// Gives a player experience points; their connection tells them. (What they have that
    /// mends with it takes its share first: `powers::award_xp`.)
    pub fn award_xp(&self, uuid: Uuid, amount: u32) {
        self.change_xp(uuid, |xp| xp.give(amount.min(i32::MAX as u32) as i32));
    }

    /// The player with this entity id who can be hurt, and where they stand.
    pub fn target_by_entity(&self, entity_id: i32) -> Option<(Uuid, (f64, f64, f64))> {
        self.members().iter().find(|(_, m)| m.entity_id == entity_id && m.announced && self.sees(m) && matches!(m.game_mode, 0 | 2)).map(|(id, m)| (*id, (m.motion.x, m.motion.y, m.motion.z)))
    }

    /// A creature hit a player: damage, who did it, and the direction of the push.
    pub fn hit_player(&self, uuid: Uuid, amount: f32, attacker: i32, push: (f64, f64)) {
        self.strike(uuid, Blow { amount, cause: "mob_attack", by: attacker, push: Some(push), ..Blow::default() });
    }

    /// Something struck a player. Blows landing together count as the strongest of them.
    pub fn strike(&self, uuid: Uuid, blow: Blow) {
        if let Some(m) = self.members().get_mut(&uuid) {
            if m.blow.as_ref().is_none_or(|b| blow.amount > b.amount || (blow.amount == b.amount && blow.push.is_some())) {
                m.blow = Some(blow);
            }
        }
    }

    /// The last blow they were dealt, whole (and forgets it).
    #[cfg(test)]
    pub fn take_blow(&self, uuid: Uuid) -> Option<Blow> {
        self.members().get_mut(&uuid).and_then(|m| m.blow.take())
    }

    /// What the last blow they were dealt was (and forgets it).
    #[cfg(test)]
    pub fn last_blow(&self, uuid: Uuid) -> Option<&'static str> {
        self.members().get_mut(&uuid).and_then(|m| m.blow.take()).map(|b| b.cause)
    }

    /// Where a player stands, if a parrot could land on them.
    pub fn shoulder_free(&self, uuid: Uuid) -> Option<(f64, f64, f64)> {
        self.members().get(&uuid).filter(|m| m.announced && self.sees(m) && m.game_mode != 3 && !m.flying && m.motion.on_ground && m.health > 0.0 && m.shoulders.iter().any(Option::is_none)).map(|m| (m.motion.x, m.motion.y, m.motion.z))
    }

    /// A parrot lands on a player's free shoulder, the left one first.
    pub fn perch(&self, uuid: Uuid, parrot: crate::nbt::Tag, variant: i32) -> bool {
        self.set_shoulders(uuid, |m| {
            let Some(i) = m.shoulders.iter().position(Option::is_none) else { return false };
            m.shoulders[i] = Some(parrot);
            m.look.parrots[i] = Some(variant);
            m.perched = std::time::Instant::now();
            true
        })
    }

    /// The players here with parrots on them: where they are, how many, and whether those are to take off.
    pub fn perched(&self) -> Vec<Perched> {
        let members = self.members();
        let with = members.iter().map(|(id, m)| (id, m, m.shoulders.iter().flatten().count()));
        with.filter(|(_, m, n)| *n > 0 && m.announced && self.sees(m)).map(|(id, m, n)| (*id, (m.motion.x, m.motion.y, m.motion.z), n, m.fell > 0.5 || m.flying || m.look.sleeping.is_some() || m.game_mode == 3)).collect()
    }

    /// Takes the parrots off a player's shoulders, unless one landed there within the last second.
    pub fn shake_off(&self, uuid: Uuid) -> Option<((f64, f64, f64), Vec<crate::nbt::Tag>)> {
        let mut off = None;
        self.set_shoulders(uuid, |m| {
            if m.perched.elapsed() < std::time::Duration::from_secs(1) {
                return false;
            }
            off = Some(((m.motion.x, m.motion.y, m.motion.z), std::mem::take(&mut m.shoulders).into_iter().flatten().collect()));
            m.look.parrots = [None, None];
            true
        });
        off
    }

    /// Changes what is on a player's shoulders, and shows everyone (them too).
    fn set_shoulders(&self, uuid: Uuid, change: impl FnOnce(&mut Member) -> bool) -> bool {
        let (dim, data) = {
            let mut members = self.members();
            let Some(m) = members.get_mut(&uuid) else { return false };
            let old = m.look;
            if !change(m) {
                return false;
            }
            (m.dim, SetEntityData { entity_id: m.entity_id, entries: m.look.changes_from(&old) })
        };
        self.in_dim(dim).broadcast(frame(&data));
        true
    }

    #[cfg(test)]
    pub fn set_game_mode_for_tests(&self, uuid: Uuid, mode: i32) {
        if let Some(m) = self.members().get_mut(&uuid) {
            m.game_mode = mode;
            m.motion.on_ground = true;
        }
    }

    #[cfg(test)]
    pub fn fallen(&self, uuid: Uuid, far: f64) {
        if let Some(m) = self.members().get_mut(&uuid) {
            m.fell = far;
        }
    }

    #[cfg(test)]
    pub fn flung_of(&self, uuid: Uuid) -> Option<(f64, f64, f64)> {
        self.members().get(&uuid).and_then(|m| m.flung).map(|f| f.0)
    }

    /// Throws a player, in blocks a tick: their own game does the moving. (Throws that come
    /// together count together.)
    pub fn fling(&self, uuid: Uuid, by: (f64, f64, f64)) {
        if let Some((entity_id, velocity)) = self.thrown(uuid, by) {
            self.send_to(entity_id, frame(&titan_protocol::packets::play::SetEntityMotion { entity_id, velocity }));
        }
    }

    /// Notes that a player is thrown, for a throw that comes with it to be added to. Their
    /// entity and how they are thrown altogether.
    fn thrown(&self, uuid: Uuid, by: (f64, f64, f64)) -> Option<(i32, (f64, f64, f64))> {
        self.members().get_mut(&uuid).map(|m| {
            let was = m.flung.filter(|f| f.1.elapsed() < std::time::Duration::from_millis(40)).map_or((0.0, 0.0, 0.0), |f| f.0);
            let now = (was.0 + by.0, was.1 + by.1, was.2 + by.2);
            m.flung = Some((now, std::time::Instant::now()));
            (m.entity_id, now)
        })
    }

    /// Pushes a player on top of how they move already, as an explosion does.
    pub fn push(&self, uuid: Uuid, push: (f64, f64, f64)) {
        if let Some((entity_id, _)) = self.thrown(uuid, push) {
            self.send_to(entity_id, frame(&titan_protocol::packets::play::AddEntityMotion { entity_id, push }));
        }
    }

    /// Has a player move this way from now on, however they were moving.
    pub fn launch(&self, uuid: Uuid, velocity: (f64, f64, f64)) {
        let entity_id = self.members().get_mut(&uuid).map(|m| {
            m.flung = Some((velocity, std::time::Instant::now()));
            m.entity_id
        });
        if let Some(entity_id) = entity_id {
            self.send_to(entity_id, frame(&titan_protocol::packets::play::SetEntityMotion { entity_id, velocity }));
        }
    }

    /// Has one player's game see another, or forget that they are there.
    pub fn show_to(&self, viewer: i32, uuid: Uuid, seen: bool) {
        let frames = {
            let members = self.members();
            let Some(m) = members.get(&uuid) else { return };
            self.hide(viewer, m.entity_id, !seen);
            if seen {
                let entry = PlayerListEntry { uuid, name: m.name.clone(), game_mode: m.game_mode, properties: m.properties.clone() };
                let spawn = SpawnPlayer { entity_id: m.entity_id, uuid, x: m.motion.base[0], y: m.motion.base[1], z: m.motion.base[2], yaw: m.motion.base_yaw, pitch: m.motion.base_pitch };
                let here = members.values().any(|v| v.entity_id == viewer && v.dim == m.dim);
                [Some(frame(&PlayerInfoUpdate { players: vec![entry] })), here.then(|| arrival(&spawn, m))]
            } else {
                [Some(frame(&RemoveEntities { entity_ids: vec![m.entity_id] })), Some(frame(&titan_protocol::packets::play::PlayerInfoRemove { players: vec![uuid] }))]
            }
        };
        for one in frames.into_iter().flatten() {
            self.send_to(viewer, one);
        }
    }

    /// The hotbar slot (0 to 8) a player has selected.
    pub fn selected_of(&self, uuid: Uuid) -> u8 {
        self.members().get(&uuid).map_or(0, |m| m.selected)
    }

    /// Where a player is.
    pub fn target_of(&self, uuid: Uuid) -> Option<(f64, f64, f64)> {
        self.members().get(&uuid).map(|m| (m.motion.x, m.motion.y, m.motion.z))
    }

    /// A gust throws a player up from here: the fall back down to here does no harm.
    pub fn soften(&self, uuid: Uuid) {
        if let Some(m) = self.members().get_mut(&uuid) {
            m.softened = Some(m.motion.y);
        }
    }

    /// An explosion caught a player here; `cause` is the entity type that set it
    /// off (a wind charge), if any, for `fall_after_explosion`.
    pub fn note_explosion_impact(&self, uuid: Uuid, at: (f64, f64, f64), cause: Option<&'static str>) {
        if let Some(m) = self.members().get_mut(&uuid) {
            m.explosion_impact = Some((at, cause));
        }
    }

    /// Takes where an explosion last caught a player, as they start to fall.
    pub fn take_explosion_impact(&self, uuid: Uuid) -> Option<Impact> {
        self.members().get_mut(&uuid).and_then(|m| m.explosion_impact.take())
    }

    /// Tires a player (`causeFoodExhaustion`).
    pub fn tire(&self, uuid: Uuid, by: f32) {
        if let Some(m) = self.members().get_mut(&uuid) {
            m.tired += by;
        }
    }

    /// Puts what has worn back in its slot, and shows them. (Others see it only once it is gone.)
    pub fn set_worn(&self, uuid: Uuid, key: u8, stack: &[u8]) {
        if stack.first().is_none_or(|c| *c == 0) {
            self.set_slot(uuid, key, vec![0]);
            return;
        }
        let entity = {
            let mut members = self.members();
            let Some(m) = members.get_mut(&uuid) else { return };
            m.slots.insert(key, stack.to_vec());
            m.entity_id
        };
        if let Some(slot) = inventory_index(key) {
            self.send_to(entity, frame(&titan_protocol::packets::play::SetPlayerInventory { slot, stack: stack.to_vec() }));
        }
    }

    /// Puts a mended thing back where it was.
    pub fn mend(&self, uuid: Uuid, key: u8, stack: Vec<u8>) {
        if let Some(m) = self.members().get_mut(&uuid) {
            m.slots.insert(key, stack);
            m.slots_changed.push(key);
        }
    }

    /// Gives a player food from elsewhere (their connection takes it in).
    pub fn feed(&self, uuid: Uuid, nutrition: i32, saturation: f32) {
        if let Some(m) = self.members().get_mut(&uuid) {
            m.fed = (m.fed.0 + nutrition, m.fed.1 + saturation);
        }
    }

    /// A Java plugin lets a player fly (or takes that back), and has them in the air or not.
    pub fn grant_flight(&self, uuid: Uuid, may: bool, flying: bool) {
        let entity = {
            let mut members = self.members();
            let Some(m) = members.get_mut(&uuid) else { return };
            m.granted_flight = may;
            m.flying = flying && (may || matches!(m.game_mode, 1 | 3));
            m.entity_id
        };
        self.send_abilities(entity);
    }

    /// Something a Java plugin would have of a player.
    pub fn order(&self, uuid: Uuid, what: Order) {
        if let Some(m) = self.members().get_mut(&uuid) {
            m.orders.push(what);
        }
    }

    /// Has a player's connection open one of a Java plugin's menus, or close what is open.
    pub fn ask_menu(&self, uuid: Uuid, menu: Option<(i64, i32, Vec<u8>)>) {
        if let Some(m) = self.members().get_mut(&uuid) {
            // (It takes the place of what else was to be opened.)
            m.orders.retain(|o| !matches!(o, Order::Open(..) | Order::Work { .. } | Order::Title(_) | Order::Offers));
            m.menu = Some(menu);
        }
    }

    /// Sets a player burning for `seconds`.
    pub fn ignite(&self, uuid: Uuid, seconds: u32) {
        if seconds > 0 && seconds != DOUSE {
            crate::happen::later(crate::happen::Of::Burn, || about![uuid, seconds]);
        }
        if let Some(m) = self.members().get_mut(&uuid) {
            m.ignite = m.ignite.max(seconds);
        }
    }

    /// Whether a player is in this dimension, as others see them.
    pub fn is_here(&self, uuid: Uuid) -> bool {
        self.members().get(&uuid).is_some_and(|m| m.announced && self.sees(m))
    }

    /// Sends a player to a dimension (0 overworld, 1 nether, 2 end) and a spot; their connection makes the move.
    pub fn send_to_dimension(&self, uuid: Uuid, dim: u8, at: (f64, f64, f64)) -> bool {
        self.members().get_mut(&uuid).map(|m| m.travel = Some((dim, at))).is_some()
    }

    /// What harm is waiting for a player, taken (for tests).
    #[cfg(test)]
    pub fn take_harm_of(&self, uuid: Uuid) -> Option<(f32, &'static str)> {
        self.members().get_mut(&uuid).and_then(|m| m.blow.take()).map(|b| (b.amount, b.cause))
    }

    /// Harm of a kind for a player, dealt by nobody (an ender pearl's landing, and the like).
    pub fn harm_player(&self, uuid: Uuid, amount: f32, cause: &'static str) {
        self.strike(uuid, Blow { amount, cause, ..Blow::default() });
    }

    /// The same, done by a creature (its id).
    pub fn harm_player_by(&self, uuid: Uuid, amount: f32, cause: &'static str, by: i32) {
        self.strike(uuid, Blow { amount, cause, by, ..Blow::default() });
    }

    /// Where the player with an entity id is.
    pub fn spot_of(&self, entity_id: i32) -> Option<(f64, f64, f64)> {
        self.members().values().find(|m| m.entity_id == entity_id).map(|m| (m.motion.x, m.motion.y, m.motion.z))
    }

    /// The name of the player with an entity id.
    pub fn name_of(&self, entity_id: i32) -> Option<String> {
        self.members().values().find(|m| m.entity_id == entity_id).map(|m| m.name.clone())
    }

    /// A player's skin, as the session server signed it (nothing for one who came unasked for).
    pub fn properties_of(&self, uuid: Uuid) -> Arc<[Property]> {
        self.members().get(&uuid).map(|m| m.properties.clone()).unwrap_or_default()
    }

    /// A player's id and their name as spelt.
    pub fn uuid_of(&self, name: &str) -> Option<(Uuid, String)> {
        let members = self.members();
        members.iter().find(|(_, m)| m.announced && m.name.eq_ignore_ascii_case(name)).map(|(id, m)| (*id, m.name.clone()))
    }

    /// A player's entity id and their name as spelt.
    pub fn entity_of(&self, name: &str) -> Option<(i32, String)> {
        let members = self.members();
        members.values().find(|m| m.announced && m.name.eq_ignore_ascii_case(name)).map(|m| (m.entity_id, m.name.clone()))
    }

    /// Sends a player off the server with a reason. Returns their name as spelt.
    pub fn kick(&self, name: &str, reason: &str) -> Option<String> {
        let (entity_id, spelt) = self.entity_of(name)?;
        // A reason typed by an operator may use & codes, as the language file does.
        let reason = titan_protocol::text::ampersand(reason);
        let Some(reason) = self.uuid_of(name).map_or(Some(reason.clone()), |who| crate::java::heard::kicked(who.0, reason)) else { return Some(spelt) };
        tracing::info!("§c! §f{spelt}§r was kicked: §c{}", titan_protocol::text::strip_codes(&reason).replace('\n', " "));
        self.send_to(entity_id, frame(&titan_protocol::packets::play::PlayDisconnect { reason }));
        Some(spelt)
    }

    /// Where every visible player stands.
    pub fn positions(&self) -> Vec<(f64, f64, f64)> {
        self.members().values().filter(|m| m.announced && self.sees(m)).map(|m| (m.motion.x, m.motion.y, m.motion.z)).collect()
    }

    /// Where everyone who is not a spectator is.
    pub fn lively(&self) -> Vec<(f64, f64, f64)> {
        self.members().values().filter(|m| m.announced && self.sees(m) && m.game_mode != 3).map(|m| (m.motion.x, m.motion.y, m.motion.z)).collect()
    }

    /// The same, with who each is.
    pub fn lively_ids(&self) -> Vec<(Uuid, (f64, f64, f64))> {
        self.members().iter().filter(|(_, m)| m.announced && self.sees(m) && m.game_mode != 3).map(|(id, m)| (*id, (m.motion.x, m.motion.y, m.motion.z))).collect()
    }

    /// Where a player is, with their name as spelt.
    pub fn position_of(&self, name: &str) -> Option<(String, (f64, f64, f64))> {
        let members = self.members();
        let m = members.values().find(|m| m.announced && m.name.eq_ignore_ascii_case(name))?;
        Some((m.name.clone(), (m.motion.x, m.motion.y, m.motion.z)))
    }

    /// Moves a player. Returns their name as spelt, or `None` if nobody is called that.
    pub fn teleport(&self, name: &str, (x, y, z): (f64, f64, f64)) -> Option<String> {
        use titan_protocol::packets::play::SyncPlayerPosition;
        let teleport_id = next_teleport();
        // (Whoever is in bed is out of it first: their game puts them beside it.)
        self.rouse(|_, m| m.announced && m.name.eq_ignore_ascii_case(name));
        let (entity_id, real) = {
            let mut members = self.members();
            let member = members.values_mut().find(|m| m.announced && m.name.eq_ignore_ascii_case(name))?;
            member.motion.x = x;
            member.motion.y = y;
            member.motion.z = z;
            member.put = Some(teleport_id);
            (member.entity_id, member.name.clone())
        };
        self.send_to(entity_id, frame(&SyncPlayerPosition { teleport_id, x, y, z, yaw: 0.0, pitch: 0.0, keep_look: true }));
        Some(real)
    }

    /// Lifts those sunk in the top of a block that has grown a little on to it, still moving as they were.
    pub fn lift_onto(&self, block: (i32, i32, i32)) {
        let mut lifted = Vec::new();
        for m in self.members().values_mut().filter(|m| self.sees(m) && m.announced && m.game_mode != 3) {
            if crate::physics::in_top((m.motion.x, m.motion.y, m.motion.z), 0.3, block) {
                let by = f64::from(block.1 + 1) - m.motion.y;
                m.motion.y += by;
                m.put = Some(901);
                lifted.push((m.entity_id, by));
            }
        }
        for (id, by) in lifted {
            self.send_to(id, frame(&titan_protocol::packets::play::NudgePlayer { teleport_id: 901, up: by }));
        }
    }

    pub fn is_empty(&self) -> bool {
        self.members().is_empty()
    }

    /// Receives every broadcast from now on.
    pub fn subscribe(&self) -> broadcast::Receiver<Message> {
        self.inner.tx.subscribe()
    }

    pub fn broadcast(&self, frame: Frame) {
        // Fails only when nobody is listening, which is fine.
        let _ = self.inner.tx.send(Message { frame, except: None, only: None, near: None, not_near: None, dim: self.dim, chat: None });
    }

    /// Sends to everyone close enough to see the block column at `(x, z)`.
    pub fn broadcast_near(&self, frame: Frame, x: i32, z: i32) {
        let _ = self.inner.tx.send(Message { frame, except: None, only: None, near: Some((x >> 4, z >> 4)), not_near: None, dim: self.dim, chat: None });
    }

    /// Sends to those who have the chunk `near` but not the chunk `far`.
    pub fn broadcast_between(&self, frame: Frame, near: (i32, i32), far: (i32, i32)) {
        let _ = self.inner.tx.send(Message { frame, except: None, only: None, near: Some(near), not_near: Some(far), dim: self.dim, chat: None });
    }

    /// Sends to everyone except the player with this entity ID.
    pub fn broadcast_except(&self, frame: Frame, entity_id: i32) {
        let _ = self.inner.tx.send(Message { frame, except: Some(entity_id), only: None, near: None, not_near: None, dim: self.dim, chat: None });
    }

    /// The entity id of a player in this server, by their UUID.
    pub fn entity_id_of(&self, uuid: Uuid) -> Option<i32> {
        self.members().get(&uuid).map(|m| m.entity_id)
    }

    /// Sends to one player only, in order with everything else that is broadcast.
    pub fn send_to(&self, entity_id: i32, frame: Frame) {
        let _ = self.inner.tx.send(Message { frame, except: None, only: Some(entity_id), near: None, not_near: None, dim: None, chat: None });
    }

    /// The same, but only while they are in this dimension.
    pub fn send_here(&self, entity_id: i32, frame: Frame) {
        let _ = self.inner.tx.send(Message { frame, except: None, only: Some(entity_id), near: None, not_near: None, dim: self.dim, chat: None });
    }

    /// The closest player (not a spectator) within reach of an item lying at `pos`.
    pub fn nearest_taker(&self, pos: (f64, f64, f64), xz: f64, dy: (f64, f64)) -> Option<(Uuid, i32)> {
        let members = self.members();
        members
            .iter()
            .filter(|(_, m)| m.announced && m.health > 0.0 && self.sees(m) && m.game_mode != 3)
            .filter(|(_, m)| (m.motion.x - pos.0).abs() <= xz && (m.motion.z - pos.2).abs() <= xz && (dy.0..=dy.1).contains(&(pos.1 - m.motion.y)))
            .min_by(|a, b| {
                let d = |m: &Member| (m.motion.x - pos.0).powi(2) + (m.motion.z - pos.2).powi(2);
                d(a.1).total_cmp(&d(b.1))
            })
            .map(|(id, m)| (*id, m.entity_id))
    }

    /// The closest players within reach of an item lying at `pos`, nearest first (not spectators).
    pub fn takers(&self, pos: (f64, f64, f64), xz: f64, dy: (f64, f64)) -> Vec<(Uuid, i32)> {
        let members = self.members();
        let near = |m: &Member| (m.motion.x - pos.0).abs() <= xz && (m.motion.z - pos.2).abs() <= xz && (dy.0..=dy.1).contains(&(pos.1 - m.motion.y));
        let mut found: Vec<(f64, Uuid, i32)> = members.iter().filter(|(_, m)| near(m) && m.announced && m.health > 0.0 && self.sees(m) && m.game_mode != 3).map(|(id, m)| ((m.motion.x - pos.0).powi(2) + (m.motion.z - pos.2).powi(2), *id, m.entity_id)).collect();
        found.sort_by(|a, b| a.0.total_cmp(&b.0));
        found.into_iter().map(|(_, id, entity)| (id, entity)).collect()
    }

    /// Puts a stack in the player's inventory. False (and nothing is) if there is no room for all of it.
    pub fn give(&self, uuid: Uuid, stack: &[u8]) -> bool {
        self.put_in(uuid, stack, true) == Some(0)
    }

    /// Puts back what was theirs: how many of it there is no room for.
    pub fn put_back(&self, uuid: Uuid, stack: &[u8]) -> u32 {
        self.put_in(uuid, stack, false).unwrap_or_else(|| crate::drops::count_of(stack))
    }

    /// Puts as much of a stack in the player's inventory as there is room for: how many of it
    /// are left over. In creative, what there is no room for at all is gone.
    pub fn take_in(&self, uuid: Uuid, stack: &[u8]) -> Option<u32> {
        let left = self.put_in(uuid, stack, false)?;
        Some(if left == crate::drops::count_of(stack) && self.in_creative(uuid) { 0 } else { left })
    }

    /// As the game does it (`Inventory.add`): on top of the same in the hand, the off hand, the
    /// hotbar and the rest, then into empty places, the hotbar's first. `whole` for all or nothing.
    fn put_in(&self, uuid: Uuid, stack: &[u8], whole: bool) -> Option<u32> {
        use crate::drops::{count_of, with_count};
        const OFF_HAND: u8 = 45;
        let mut members = self.members();
        let m = members.get_mut(&uuid)?;
        let order: Vec<u8> = (36..=44).chain(9..=35).collect();
        let most = crate::iteminfo::most(&crate::menu::Stack::from_raw(stack));
        let mut left = count_of(stack);
        let mut into: Vec<(u8, Vec<u8>)> = Vec::new();
        let selected = 36 + m.selected;
        for slot in [selected, OFF_HAND].into_iter().chain(order.iter().copied().filter(|s| *s != selected)) {
            let Some(held) = m.slots.get(&slot).filter(|_| left > 0) else { continue };
            let more = most.saturating_sub(count_of(held)).min(left);
            if let Some(both) = with_count(stack, more).filter(|_| more > 0).and_then(|part| crate::drops::merged(held, &part)) {
                into.push((slot, both));
                left -= more;
            }
        }
        for slot in order.iter().filter(|s| !m.slots.contains_key(s)) {
            if left == 0 {
                break;
            }
            let some = left.min(most.max(1));
            into.push((*slot, with_count(stack, some)?));
            left -= some;
        }
        if whole && left > 0 {
            return Some(left);
        }
        let (entity, announced, dim) = (m.entity_id, m.announced, m.dim);
        let in_hands = into.iter().any(|(slot, _)| *slot == selected || *slot == OFF_HAND);
        for (slot, new) in into {
            m.slots.insert(slot, new.clone());
            let index = match slot {
                OFF_HAND => 40,
                36.. => i32::from(slot) - 36,
                _ => i32::from(slot),
            };
            let _ = self.inner.tx.send(Message { frame: frame(&titan_protocol::packets::play::SetPlayerInventory { slot: index, stack: new }), except: None, only: Some(entity), near: None, not_near: None, dim: None, chat: None });
        }
        if in_hands && announced {
            if let Some(equipment) = m.equipment() {
                let _ = self.inner.tx.send(Message { frame: frame(&equipment), except: Some(entity), only: None, near: None, not_near: None, dim: Some(dim), chat: None });
            }
        }
        Some(left)
    }

    /// Who stands where a block has come, with where each started and where it ends up.
    pub fn carried_by(&self, cell: (i32, i32, i32), dir: (i32, i32, i32)) -> crate::physics::Carry<String> {
        self
            .members()
            .values()
            .filter(|m| m.announced && self.sees(m) && m.health > 0.0 && m.game_mode != 3)
            .filter_map(|m| {
                let height = if m.look.sneaking { 1.5 } else { 1.8 };
                let at = (m.motion.x, m.motion.y, m.motion.z);
                crate::physics::carried_out(at, 0.6, height, cell, dir).map(|to| (m.name.clone(), at, to))
            })
            .collect()
    }

    /// Whether any player's body overlaps the block cell at `cell`.
    pub fn occupies(&self, cell: (i32, i32, i32)) -> bool {
        const HALF_WIDTH: f64 = 0.3;
        self.members().values().filter(|m| m.announced && self.sees(m)).any(|m| {
            let height = if m.look.sneaking { 1.5 } else { 1.8 };
            let (x, y, z) = (m.motion.x, m.motion.y, m.motion.z);
            let overlap = |lo: f64, hi: f64, cell: i32| lo < f64::from(cell) + 1.0 && hi > f64::from(cell);
            overlap(x - HALF_WIDTH, x + HALF_WIDTH, cell.0)
                && overlap(y, y + height, cell.1)
                && overlap(z - HALF_WIDTH, z + HALF_WIDTH, cell.2)
        })
    }

    /// The players here, as those who look at what is round them.
    pub fn viewers(&self) -> Vec<crate::sight::Viewer> {
        self.members().values().filter(|m| m.announced && self.sees(m)).map(|m| crate::sight::Viewer { id: m.entity_id, at: (m.motion.x, m.motion.z), sight: m.sight }).collect()
    }

    /// How many chunks far a player sees from now on.
    pub fn set_sight(&self, uuid: Uuid, chunks: i32) {
        if let Some(m) = self.members().get_mut(&uuid) {
            m.sight = chunks;
        }
    }

    /// Who is not to see what.
    pub fn hidden(&self) -> std::collections::HashSet<(i32, i32)> {
        self.inner.hidden.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Keeps something from being shown to a player again, or no longer.
    pub fn hide(&self, viewer: i32, entity: i32, on: bool) {
        let mut hidden = self.inner.hidden.lock().unwrap_or_else(|e| e.into_inner());
        if on {
            hidden.insert((viewer, entity));
        } else {
            hidden.remove(&(viewer, entity));
        }
    }

    /// The players themselves, for whoever may have come near them.
    pub fn looked_at(&self, look: &mut crate::sight::Look) {
        for (id, m) in self.members().iter().filter(|(_, m)| m.announced && self.sees(m)) {
            let spawn = SpawnPlayer { entity_id: m.entity_id, uuid: *id, x: m.motion.base[0], y: m.motion.base[1], z: m.motion.base[2], yaw: m.motion.base_yaw, pitch: m.motion.base_pitch };
            look.at(m.entity_id, crate::sight::far("player"), (m.motion.x, m.motion.z), &mut |out| out.extend_from_slice(&arrival(&spawn, m)));
        }
    }

    /// Takes players in dimension `dim` to where what they ride is.
    pub fn carry(&self, dim: u8, riders: &[(Uuid, (f64, f64, f64))]) {
        let mut members = self.members();
        for (who, at) in riders {
            if let Some(m) = members.get_mut(who).filter(|m| m.dim == dim && (m.motion.x, m.motion.y, m.motion.z) != *at) {
                m.motion.apply(&PlayerMove { position: Some(*at), rotation: None, on_ground: true });
            }
        }
    }

    /// Tells viewers near about players who moved since the last tick.
    pub fn sync_entities(&self) {
        for member in self.members().values_mut().filter(|m| m.announced) {
            for frame in member.motion.sync(member.entity_id) {
                let near = Some((member.motion.x.floor() as i32 >> 4, member.motion.z.floor() as i32 >> 4));
                let _ = self.inner.tx.send(Message { frame, except: Some(member.entity_id), only: None, near, not_near: None, dim: Some(member.dim), chat: None });
            }
        }
    }

    /// Resolves once at least one player is connected.
    pub async fn wait_for_players(&self) {
        while self.is_empty() {
            self.inner.wake.notified().await;
        }
    }

    /// Claims a place for a player who is logging in. The place is released
    /// when the returned slot is dropped.
    pub fn reserve(
        &self,
        uuid: Uuid,
        name: &str,
        entity_id: i32,
    ) -> Result<PlayerSlot<'_>, JoinError> {
        let mut members = self.members();
        if members.contains_key(&uuid) {
            return Err(JoinError::AlreadyOnline);
        }
        // (Some operators come in all the same.)
        if members.len() >= self.max() && !crate::access::operator(name).is_some_and(|o| o.2) {
            return Err(JoinError::Full(self.max()));
        }
        let saved = self.data_dir().and_then(|dir| crate::playerdata::PlayerData::load(&dir, uuid));
        let spawn = self.spawn();
        let mut motion = Motion::at(spawn.0, spawn.1, spawn.2);
        let (mut game_mode, mut slots, mut xp) = (self.inner.default_mode.load(std::sync::atomic::Ordering::Relaxed), std::collections::BTreeMap::new(), crate::xp::Experience::default());
        let (mut selected, mut enchant_seed, mut bed_look) = (0, 0, (0.0, 0.0));
        let mut bed = None;
        let mut spawn_forced = false;
        let mut seen_credits = false;
        let mut bed_dim = 0;
        let mut died = None;
        let mut saved_dim = 0;
        let mut book = crate::recipebook::Book::default();
        let mut body = None;
        let mut shoulders = [None, None];
        let mut mount = None;
        // A place saved in another world (one made again with another seed) would put them anywhere, even underground.
        let mut fresh = saved.is_none();
        let saved = saved.map(|mut data| {
            if data.world_seed.is_some_and(|seed| Some(seed) != self.world_seed()) {
                tracing::info!("§7{name}'s saved place is from another world; they start at the spawn");
                data.position = spawn;
                fresh = true;
                data.bed = None;
                data.died = None;
                data.dim = 0;
                data.mount = None;
            }
            data
        });
        if let Some(data) = saved {
            motion = Motion::at(data.position.0, data.position.1, data.position.2);
            motion.yaw = data.yaw;
            motion.pitch = data.pitch;
            motion.base_yaw = data.yaw;
            motion.base_pitch = data.pitch;
            if !self.inner.force_mode.load(std::sync::atomic::Ordering::Relaxed) {
                game_mode = data.game_mode;
            }
            slots = data.slots.into_iter().collect();
            xp = data.xp;
            (selected, enchant_seed, bed_look) = (data.selected, data.enchant_seed, data.bed_look);
            bed = data.bed.map(|(x, y, z)| (f64::from(x) + 0.5, f64::from(y) + 0.6, f64::from(z) + 0.5));
            spawn_forced = data.respawn_forced;
            seen_credits = data.seen_credits;
            bed_dim = data.bed_dim;
            died = data.died;
            saved_dim = data.dim;
            book = data.book;
            body = data.body;
            shoulders = data.shoulders;
            mount = data.mount;
        }
        members.insert(
            uuid,
            Member {
                camera: None,
                sight: 32,
                name: name.to_owned(),
                game_mode,
                entity_id,
                announced: false,
                motion,
                look: Look { parrots: [0, 1].map(|i: usize| shoulders[i].as_ref().map(variant_of)), ..Look::default() },
                shoulders,
                mount,
                perched: std::time::Instant::now(),
                properties: Arc::from([]),
                latency: None,
                walk_speed: 1.0,
                fly_speed: 1.0,
                flying: false,
                slots,
                selected,
                blow: None,
                flung: None,
                fell: 0.0,
                tired: 0.0,
                softened: None,
                explosion_impact: None,
                travel: None,
                xp,
                levelled: false,
                enchant_seed: if enchant_seed == 0 { crate::enchant::chance(u32::MAX) as i32 } else { enchant_seed },
                bed_look,
                xp_changed: false,
                put: None,
                listed: true,
                slots_changed: Vec::new(),
                bed,
                spawn_forced,
                seen_credits,
                hero: None,
                chat_session: None,
                ip: None,
                port: 0,
                bed_dim,
                died,
                dig: None,
                dig_shown: (0, -1),
                dig_late: None,
                dim: saved_dim,
                fresh,
                asleep_since: None,
                effects_in: Vec::new(),
                dig_speed: 1.0,
                laid: Vec::new(),
                sheet: crate::attributes::Sheet::default(),
                worked_from: 0,
                body,
                ignite: 0,
                food: 20,
                fed: (0, 0.0),
                orders: Vec::new(),
                menu: None,
                granted_flight: false,
                health: 20.0,
                book,
            },
        );
        drop(members);
        self.inner.wake.notify_one();
        Ok(PlayerSlot { players: self, uuid, name: name.to_owned(), entity_id, joined: std::time::Instant::now(), address: Mutex::new(None), last_packet: std::sync::atomic::AtomicI32::new(-1), game_protocol: std::sync::atomic::AtomicI32::new(titan_protocol::PROTOCOL_VERSION), off_hand: std::sync::atomic::AtomicBool::new(false) })
    }
}

/// A player's place on the server, held from login until disconnect.
pub struct PlayerSlot<'a> {
    players: &'a Players,
    uuid: Uuid,
    name: String,
    entity_id: i32,
    joined: std::time::Instant,
    address: Mutex<Option<std::net::SocketAddr>>,
    /// The number of the packet being handled, for saying which one went wrong.
    last_packet: std::sync::atomic::AtomicI32,
    /// The protocol of the player's own game (another version's, when it is translated).
    game_protocol: std::sync::atomic::AtomicI32,
    /// Whether what is being done is done with the off hand (see [`PlayerSlot::using`]).
    off_hand: std::sync::atomic::AtomicBool,
}

/// The hotbar number that stands for the off hand: its key (45) follows on from the ninth slot's.
pub const OFF_HAND: u8 = 9;

/// How a player's own inventory numbers a hand: the hotbar from 0, the off hand 40.
pub fn shown_slot(hand: u8) -> i32 {
    if hand >= OFF_HAND { 40 } else { i32::from(hand) }
}

/// While it lives, what the player "holds" is what the hand it was made for holds.
pub struct Using<'a>(&'a PlayerSlot<'a>);

impl Drop for Using<'_> {
    fn drop(&mut self) {
        self.0.off_hand.store(false, std::sync::atomic::Ordering::Relaxed);
    }
}

impl PlayerSlot<'_> {
    /// Notes which packet from the player is being handled.
    pub fn note_packet(&self, id: i32) {
        self.last_packet.store(id, std::sync::atomic::Ordering::Relaxed);
    }

    pub fn last_packet(&self) -> i32 {
        self.last_packet.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// Remembers where the player connected from, for the console.
    pub fn set_address(&self, address: std::net::SocketAddr) {
        *self.address.lock().unwrap_or_else(|e| e.into_inner()) = Some(address);
        if let Some(m) = self.players.members().get_mut(&self.uuid) {
            m.ip = Some(address.ip());
            m.port = address.port();
        }
    }

    /// Takes in how long the last keep-alive took to answer, evened out against those before
    /// it as the game does (three parts old to one part new), and tells everyone's player
    /// list, which draws it as bars.
    pub fn set_latency(&self, milliseconds: u32) {
        let now = {
            let mut members = self.players.members();
            let Some(member) = members.get_mut(&self.uuid) else { return };
            let now = member.latency.map_or(milliseconds, |before| (before * 3 + milliseconds) / 4);
            member.latency = Some(now);
            now
        };
        self.players.broadcast_everywhere(frame(&titan_protocol::packets::play::PlayerLatency { players: vec![(self.uuid, now as i32)] }));
    }

    pub fn latency(&self) -> Option<u32> {
        self.players.members().get(&self.uuid).and_then(|m| m.latency)
    }

    /// 0 survival, 1 creative, 2 adventure, 3 spectator.
    pub fn game_mode(&self) -> i32 {
        self.players.members().get(&self.uuid).map_or(1, |m| m.game_mode)
    }

    /// Whether what the player uses is used up, worn or tiring: in survival and adventure,
    /// not in creative or spectator (the game's `hasInfiniteMaterials`, and for tiring, its
    /// invulnerable players).
    pub fn spends(&self) -> bool {
        matches!(self.game_mode(), 0 | 2)
    }

    /// Sets the skin textures other players will see.
    /// Notes the protocol of the player's own game.
    pub fn set_game_protocol(&self, protocol: i32) {
        self.game_protocol.store(protocol, std::sync::atomic::Ordering::Relaxed);
    }

    /// The protocol of the player's own game (47 for 1.8).
    pub fn game_protocol(&self) -> i32 {
        self.game_protocol.load(std::sync::atomic::Ordering::Relaxed)
    }

    pub fn set_properties(&self, properties: Vec<Property>) {
        if let Some(member) = self.players.members().get_mut(&self.uuid) {
            member.properties = properties.into();
        }
    }

    pub fn address(&self) -> Option<std::net::SocketAddr> {
        *self.address.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn entity_id(&self) -> i32 {
        self.entity_id
    }

    /// The player lies down in the bed at `bed`, or (`None`) gets up. They
    /// and everyone near see it.
    pub fn set_sleeping(&self, bed: Option<(i32, i32, i32)>) {
        self.update_look(|look| look.sleeping = bed);
        if let Some(m) = self.players.members().get_mut(&self.uuid) {
            m.asleep_since = bed.map(|_| std::time::Instant::now());
        }
        let pose = if bed.is_some() { entity_data::POSE_SLEEPING } else { entity_data::POSE_STANDING };
        self.players.send_to(self.entity_id, frame(&SetEntityData { entity_id: self.entity_id, entries: vec![DataEntry::Pose(pose), DataEntry::SleepingAt(bed)] }));
        if bed.is_none() {
            self.players.in_dim(self.dim()).broadcast(frame(&titan_protocol::packets::play::Animate { entity_id: self.entity_id, action: titan_protocol::packets::play::Animate::WAKE_UP }));
        }
    }

    /// Effects given to this player from elsewhere since the last look.
    /// How full the player is, 0 to 20.
    /// The connection says how healthy the player is now (for plugins asking).
    pub fn set_health(&self, health: f32) {
        if let Some(m) = self.players.members().get_mut(&self.uuid) {
            m.health = health;
        }
    }

    pub fn food(&self) -> i32 {
        self.players.members().get(&self.uuid).map_or(20, |m| m.food)
    }

    pub fn set_food(&self, food: i32) {
        if let Some(m) = self.players.members().get_mut(&self.uuid) {
            m.food = food;
        }
    }

    /// Gives the player food to eat (their connection takes it in).
    pub fn feed(&self, nutrition: i32, saturation: f32) {
        if let Some(m) = self.players.members().get_mut(&self.uuid) {
            m.fed = (m.fed.0 + nutrition, m.fed.1 + saturation);
        }
    }

    pub fn is_flying(&self) -> bool {
        self.players.members().get(&self.uuid).is_some_and(|m| m.flying)
    }

    /// Whether a Java plugin lets them fly and they are flying: their moves are then judged as a creative player's are.
    pub fn flies_by_leave(&self) -> bool {
        self.players.members().get(&self.uuid).is_some_and(|m| m.granted_flight && m.flying)
    }

    /// What a Java plugin asked this player's window to do since the last look.
    pub fn take_menu(&self) -> Option<Option<(i64, i32, Vec<u8>)>> {
        self.players.members().get_mut(&self.uuid).and_then(|m| m.menu.take())
    }

    pub fn take_fed(&self) -> (i32, f32) {
        self.players.members().get_mut(&self.uuid).map_or((0, 0.0), |m| std::mem::take(&mut m.fed))
    }

    pub fn take_orders(&self) -> Vec<Order> {
        self.players.members().get_mut(&self.uuid).map(|m| std::mem::take(&mut m.orders)).unwrap_or_default()
    }

    pub fn take_ignite(&self) -> u32 {
        self.players.members().get_mut(&self.uuid).map_or(0, |m| std::mem::take(&mut m.ignite))
    }

    pub fn take_effects(&self) -> Vec<crate::effects::Effect> {
        self.players.members().get_mut(&self.uuid).map(|m| std::mem::take(&mut m.effects_in)).unwrap_or_default()
    }

    /// What an attribute of theirs comes to.
    pub fn attribute(&self, name: &str) -> f64 {
        self.players.attribute(self.uuid, name)
    }

    /// Whose eyes they see through, if not their own.
    pub fn camera(&self) -> Option<i32> {
        self.players.camera_of(self.uuid)
    }

    /// Whether a block is in their reach.
    pub fn reaches(&self, block: (i32, i32, i32)) -> bool {
        crate::building::within_reach(self.position(), block, self.attribute("block_interaction_range") - 4.5)
    }

    pub fn on_ground(&self) -> bool {
        self.players.members().get(&self.uuid).is_none_or(|m| m.motion.on_ground)
    }

    /// Whether the villages count them a hero just now, and how much of one.
    pub fn set_hero(&self, level: Option<u8>) {
        if let Some(m) = self.players.members().get_mut(&self.uuid) {
            m.hero = level;
        }
    }

    pub fn hero(&self) -> Option<u8> {
        self.players.members().get(&self.uuid).and_then(|m| m.hero)
    }

    /// Takes on what their effects lay on their attributes.
    pub fn lay_effects(&self, laid: Vec<(&'static str, crate::attributes::Laid)>) {
        if let Some(m) = self.players.members().get_mut(&self.uuid) {
            let cold = m.laid.iter().find(|l| l.1.0 == COLD).cloned();
            m.laid = laid;
            m.laid.extend(cold);
            m.worked_from = 0;
        }
    }

    /// How far they are frozen through (0 to 1), which slows them.
    pub fn set_frozen(&self, part: f64) {
        if let Some(m) = self.players.members().get_mut(&self.uuid) {
            m.laid.retain(|l| l.1.0 != COLD);
            if part > 0.0 {
                m.laid.push(("movement_speed", (COLD.to_owned(), -0.05 * part, 0)));
            }
            m.worked_from = 0;
        }
    }

    /// Their game starts afresh (another dimension, or after dying) and has to be told of all their attributes again.
    pub fn forget_attributes(&self) {
        if let Some(m) = self.players.members().get_mut(&self.uuid) {
            m.sheet = crate::attributes::Sheet::default();
            m.worked_from = 0;
        }
    }

    /// Their health, hunger and effects as they were saved.
    pub fn body(&self) -> Option<crate::vitals::Body> {
        self.players.members().get(&self.uuid).and_then(|m| m.body.clone())
    }

    pub fn set_body(&self, body: crate::vitals::Body) {
        if let Some(m) = self.players.members().get_mut(&self.uuid) {
            m.body = Some(body);
        }
    }

    /// How fast the player digs, from their effects.
    pub fn dig_speed(&self) -> f32 {
        self.players.members().get(&self.uuid).map_or(1.0, |m| m.dig_speed)
    }

    /// How many chunks far they see from now on.
    pub fn set_sight(&self, chunks: i32) {
        self.players.set_sight(self.uuid, chunks);
    }

    pub fn set_dig_speed(&self, speed: f32) {
        if let Some(m) = self.players.members().get_mut(&self.uuid) {
            m.dig_speed = speed;
        }
    }

    /// The bed the player lies in, if they are asleep.
    pub fn sleeping(&self) -> Option<(i32, i32, i32)> {
        self.players.members().get(&self.uuid).and_then(|m| m.look.sleeping)
    }

    /// The player started or stopped gliding with an elytra.
    pub fn set_gliding(&self, gliding: bool) {
        self.update_look(|look| look.gliding = gliding);
    }

    pub fn is_gliding(&self) -> bool {
        self.players.members().get(&self.uuid).is_some_and(|m| m.look.gliding)
    }

    /// The player started or stopped sneaking.
    pub fn set_sneaking(&self, sneaking: bool) {
        self.update_look(|look| look.sneaking = sneaking);
    }

    /// Puts a stack in the player's inventory; false if there is no room.
    pub fn give(&self, stack: &[u8]) -> bool {
        self.players.give(self.uuid, stack)
    }

    pub fn uuid(&self) -> Uuid {
        self.uuid
    }

    /// The items the player has that are not in `seen` yet (they are put in it), and in
    /// how many places they have anything.
    pub fn new_items(&self, seen: &mut std::collections::HashSet<i32>) -> (Vec<i32>, usize) {
        let members = self.players.members();
        let Some(m) = members.get(&self.uuid) else { return (Vec::new(), 0) };
        (m.slots.values().filter_map(|s| crate::container::item_of(s)).filter(|i| seen.insert(*i)).collect(), m.slots.len())
    }

    /// Inventory slots the server changed, with what is in them now, for the client.
    pub fn take_slot_changes(&self) -> Vec<(u8, Vec<u8>)> {
        let mut members = self.players.members();
        let Some(m) = members.get_mut(&self.uuid) else { return Vec::new() };
        let changed = std::mem::take(&mut m.slots_changed);
        changed.into_iter().map(|k| (k, m.slots.get(&k).cloned().unwrap_or_else(|| vec![0]))).collect()
    }

    /// The number of the move, if the server has moved the player since this was last asked
    /// (their moves until the game has taken that in are from where they were).
    pub fn take_put(&self) -> Option<i32> {
        self.players.members().get_mut(&self.uuid).and_then(|m| m.put.take())
    }

    /// The player's experience if it changed since the client was told, and whether they came to
    /// a level that others hear of.
    pub fn take_xp_change(&self) -> Option<(crate::xp::Experience, bool)> {
        let mut members = self.players.members();
        let m = members.get_mut(&self.uuid)?;
        std::mem::take(&mut m.xp_changed).then_some((m.xp, std::mem::take(&mut m.levelled)))
    }

    /// The player's experience.
    pub fn xp(&self) -> crate::xp::Experience {
        self.players.members().get(&self.uuid).map(|m| m.xp).unwrap_or_default()
    }

    /// What an enchanting table's offers come of for this player.
    pub fn enchant_seed(&self) -> i32 {
        self.players.members().get(&self.uuid).map_or(0, |m| m.enchant_seed)
    }

    /// They enchanted something: the next offers are others.
    pub fn new_enchant_seed(&self) -> i32 {
        let seed = crate::enchant::chance(u32::MAX) as i32;
        if let Some(m) = self.players.members().get_mut(&self.uuid) {
            m.enchant_seed = seed;
        }
        seed
    }

    /// Which way they looked as they lay down in the bed they come back to.
    pub fn bed_look(&self) -> (f32, f32) {
        self.players.members().get(&self.uuid).map_or((0.0, 0.0), |m| m.bed_look)
    }

    /// The bed or respawn anchor they come back to, and the dimension it is in.
    pub fn set_bed(&self, bed: Option<(f64, f64, f64)>, dim: u8) {
        if let Some(m) = self.players.members().get_mut(&self.uuid) {
            m.bed = bed;
            m.bed_dim = dim;
            m.spawn_forced = false;
            m.bed_look = (crate::script::wrap(m.motion.yaw), m.motion.pitch.clamp(-90.0, 90.0));
        }
    }

    pub fn bed(&self) -> Option<(f64, f64, f64)> {
        self.players.members().get(&self.uuid).and_then(|m| m.bed)
    }

    /// The player died here, in dimension `dim`.
    pub fn died_at(&self, dim: u8) {
        if let Some(m) = self.players.members().get_mut(&self.uuid) {
            m.died = Some((dim, (m.motion.x.floor() as i32, m.motion.y.floor() as i32, m.motion.z.floor() as i32)));
        }
    }

    /// Where the player last died, as clients are told.
    pub fn last_death(&self) -> Option<(String, (i32, i32, i32))> {
        let (dim, at) = self.players.members().get(&self.uuid)?.died?;
        Some((crate::land::name_of(dim).to_owned(), at))
    }

    /// The dimension the place they come back to is in.
    pub fn bed_dim(&self) -> u8 {
        self.players.members().get(&self.uuid).map_or(0, |m| m.bed_dim)
    }

    /// Whether the spot they come back to was set by `/spawnpoint`, so no bed need be there.
    /// Whether they have seen the credits.
    pub fn seen_credits(&self) -> bool {
        self.players.members().get(&self.uuid).is_some_and(|m| m.seen_credits)
    }

    pub fn see_credits(&self) {
        if let Some(m) = self.players.members().get_mut(&self.uuid) {
            m.seen_credits = true;
        }
    }

    pub fn spawn_forced(&self) -> bool {
        self.players.members().get(&self.uuid).is_some_and(|m| m.spawn_forced)
    }

    /// Spends levels (at an anvil or an enchanting table). How full the bar is stays as it was.
    pub fn take_levels(&self, levels: u32) {
        self.players.change_xp(self.uuid, |xp| xp.give_levels(-(levels.min(i32::MAX as u32) as i32)));
    }

    /// Back to no experience (after dying); the score, which the death screen tells, only once
    /// they come back to life.
    pub fn reset_xp(&self, score: bool) {
        self.players.change_xp(self.uuid, |xp| {
            *xp = crate::xp::Experience { score: if score { 0 } else { xp.score }, ..Default::default() };
            false
        });
    }

    /// Armour points and toughness of what the player wears.
    pub fn armour(&self) -> (f32, f32) {
        let members = self.players.members();
        let Some(m) = members.get(&self.uuid) else { return (0.0, 0.0) };
        (m.sheet.value("armor").floor() as f32, m.sheet.value("armor_toughness") as f32)
    }

    /// The names of what the player wears.
    pub fn worn(&self) -> Vec<&'static str> {
        self.players.worn_by(self.uuid)
    }

    /// Harm of a named kind dealt since the last call.
    /// A move to another dimension asked for (and forgets it).
    pub fn take_travel(&self) -> Option<(u8, (f64, f64, f64))> {
        self.players.members().get_mut(&self.uuid).and_then(|m| m.travel.take())
    }

    /// Whether the blow just taken was from an axe (and forgets it).
    /// What has struck them since the last call.
    pub fn take_blow(&self) -> Option<Blow> {
        self.players.members().get_mut(&self.uuid).and_then(|m| m.blow.take())
    }

    #[cfg(test)]
    pub fn take_harm(&self) -> Option<(f32, &'static str)> {
        self.take_blow().map(|b| (b.amount, b.cause))
    }

    pub fn take_softened(&self) -> Option<f64> {
        self.players.members().get_mut(&self.uuid).and_then(|m| m.softened.take())
    }

    pub fn take_tired(&self) -> f32 {
        self.players.members().get_mut(&self.uuid).map_or(0.0, |m| std::mem::take(&mut m.tired))
    }

    pub fn set_fell(&self, fell: f64) {
        if let Some(m) = self.players.members().get_mut(&self.uuid) {
            m.fell = fell;
        }
    }

    /// The player started or stopped swimming.
    pub fn set_swimming(&self, swimming: bool) {
        self.update_look(|look| look.swimming = swimming);
    }

    pub fn is_swimming(&self) -> bool {
        self.players.members().get(&self.uuid).is_some_and(|m| m.look.swimming)
    }

    /// The pose the player is pressed into where the one they want does not fit, or `None`.
    pub fn set_squeezed(&self, pose: Option<i32>) {
        self.update_look(|look| look.squeezed = pose);
    }

    /// How tall the player is in the pose they are in.
    pub fn height(&self) -> f64 {
        let pose = self.players.members().get(&self.uuid).map_or(titan_protocol::packets::play::entity_data::POSE_STANDING, |m| m.look.pose());
        pose_height(pose)
    }

    pub fn is_sprinting(&self) -> bool {
        self.players.members().get(&self.uuid).is_some_and(|m| m.look.sprinting)
    }

    /// Uses the off hand (or not) for all that asks what is held, until the result is dropped.
    pub fn using(&self, off_hand: bool) -> Using<'_> {
        self.off_hand.store(off_hand, std::sync::atomic::Ordering::Relaxed);
        Using(self)
    }

    /// The hotbar slot (0 to 8) the player has selected, or [`OFF_HAND`] while that is used.
    pub fn selected_hotbar(&self) -> u8 {
        if self.off_hand.load(std::sync::atomic::Ordering::Relaxed) {
            return OFF_HAND;
        }
        self.players.members().get(&self.uuid).map_or(0, |m| m.selected)
    }

    /// Takes one item (or the whole stack) out of the hand; returns what was taken.
    pub fn take_held(&self, all: bool) -> Option<Vec<u8>> {
        let hand = self.selected_hotbar();
        let whole = self.players.members().get(&self.uuid)?.slots.get(&(36 + hand)).cloned()?;
        if all {
            self.record_stack(36 + i16::from(hand), &[0]);
            return Some(whole);
        }
        let left = crate::drops::one_less(&whole)?;
        self.record_stack(36 + i16::from(hand), left.as_deref().unwrap_or(&[0]));
        crate::drops::with_count_one(&whole)
    }

    /// Swaps what is in the hand with what is in the off hand.
    pub fn swap_hands(&self) {
        let hand = 36 + i16::from(self.selected_hotbar());
        let (a, b) = {
            let members = self.players.members();
            let Some(m) = members.get(&self.uuid) else { return };
            (m.slots.get(&(hand as u8)).cloned().unwrap_or_else(|| vec![0]), m.slots.get(&45).cloned().unwrap_or_else(|| vec![0]))
        };
        self.record_stack(hand, &b);
        self.record_stack(45, &a);
    }

    /// A middle click on something that gives `wanted`: selects a stack just like it if it is in
    /// the hotbar, brings it there from the bag, or (in creative) makes one. Returns
    /// the inventory slots that changed (0 to 8 the hotbar, 9 to 35 the bag) with
    /// their new stacks, for the client.
    pub fn pick_item(&self, wanted: &crate::menu::Stack) -> Vec<(u8, Vec<u8>)> {
        let inventory: Vec<_> = self.inventory().unwrap_or_else(|| vec![vec![0]; 46]).iter().map(|s| crate::menu::Stack::from_raw(s)).collect();
        let like = wanted.data.iter().all(|b| *b == 0);
        let holds = |slot: usize| !inventory[slot].is_empty() && inventory[slot].item == wanted.item && (inventory[slot].data == wanted.data || like && inventory[slot].data.iter().all(|b| *b == 0));
        let selected = self.selected_hotbar();
        if let Some(found) = (36..=44).find(|s| holds(*s)) {
            self.select_hotbar((found - 36) as u8);
            return Vec::new();
        }
        // Where it goes: the first empty hotbar slot from the hand on, else the first with
        // nothing enchanted in it.
        let from_hand = || (0..9u8).map(|i| (selected + i) % 9);
        let at = |i: u8| &inventory[36 + usize::from(i)];
        let target = from_hand().find(|i| at(*i).is_empty()).or_else(|| from_hand().find(|i| crate::enchant::on(at(*i)).is_empty())).unwrap_or(selected);
        let there = at(target).to_raw();
        let hand = 36 + i16::from(target);
        if let Some(found) = (9..=35).find(|s| holds(*s)) {
            let brought = inventory[found].to_raw();
            self.record_stack(hand, &brought);
            self.record_stack(found as i16, &there);
            self.select_hotbar(target);
            return vec![(target, brought), (found as u8, there)];
        }
        if self.game_mode() != 1 {
            return Vec::new();
        }
        let mut changed = Vec::new();
        // What was in the way goes in the bag, if there is room.
        if !at(target).is_empty()
            && let Some(free) = (9..=35).find(|s| inventory[*s].is_empty())
        {
            self.record_stack(free as i16, &there);
            changed.push((free as u8, there));
        }
        let made = wanted.to_raw();
        self.record_stack(hand, &made);
        self.select_hotbar(target);
        changed.push((target, made));
        changed
    }

    /// The player began digging the block at `pos`.
    /// It will take them `ticks` ticks.
    pub fn start_dig(&self, pos: (i32, i32, i32), ticks: u32) {
        self.stop_dig();
        if let Some(m) = self.players.members().get_mut(&self.uuid) {
            m.dig = Some((pos, std::time::Instant::now()));
            m.dig_shown = (ticks.max(1), -1);
        }
    }

    /// Shows everyone else how far the block they are digging has cracked, when it has cracked further.
    pub fn show_dig(&self) {
        let shown = {
            let mut members = self.players.members();
            let Some(m) = members.get_mut(&self.uuid) else { return };
            let Some((pos, since)) = m.dig else { return };
            let stage = ((since.elapsed().as_millis() as u64 * 10 / (u64::from(m.dig_shown.0) * 50)) as i8).min(9);
            if stage == m.dig_shown.1 {
                return;
            }
            m.dig_shown.1 = stage;
            (pos, stage)
        };
        self.players.broadcast_except(frame(&titan_protocol::packets::play::BlockDestruction { entity_id: self.entity_id, pos: shown.0, stage: shown.1 }), self.entity_id);
    }

    /// How long the player has been digging the block at `pos`, if they started on it.
    pub fn dig_time(&self, pos: (i32, i32, i32)) -> Option<std::time::Duration> {
        let members = self.players.members();
        let (at, since) = members.get(&self.uuid)?.dig?;
        (at == pos).then(|| since.elapsed())
    }

    /// The block they are digging breaks once `ticks` ticks have gone by since they began.
    pub fn finish_dig_later(&self, ticks: u32) {
        if let Some(m) = self.players.members().get_mut(&self.uuid) {
            m.dig_late = m.dig.take().map(|(pos, since)| (pos, since + std::time::Duration::from_millis(u64::from(ticks) * 50)));
        }
    }

    /// The block they were done with before its time, once that has come.
    pub fn late_dig(&self) -> Option<(i32, i32, i32)> {
        self.players.members().get(&self.uuid)?.dig_late.filter(|l| l.1 <= std::time::Instant::now()).map(|l| l.0)
    }

    /// Whether the block at `pos` is one they are done with now after all (which is then forgotten).
    pub fn take_late_dig(&self, pos: (i32, i32, i32)) -> bool {
        self.late_dig() == Some(pos) && self.players.members().get_mut(&self.uuid).is_some_and(|m| m.dig_late.take().is_some())
    }

    pub fn stop_dig(&self) {
        let was = self.players.members().get_mut(&self.uuid).and_then(|m| m.dig.take().filter(|_| m.dig_shown.1 >= 0).map(|d| d.0));
        // The cracks the others saw go.
        if let Some(pos) = was {
            self.players.broadcast_except(frame(&titan_protocol::packets::play::BlockDestruction { entity_id: self.entity_id, pos, stage: -1 }), self.entity_id);
        }
    }

    /// Takes one item out of a hotbar slot; returns the stack that is left, as the client writes it.
    pub fn use_one(&self, hotbar: u8) -> Option<Vec<u8>> {
        let mut members = self.players.members();
        let member = members.get_mut(&self.uuid)?;
        let key = 36 + hotbar;
        let left = crate::drops::one_less(member.slots.get(&key)?)?;
        match &left {
            Some(rest) => member.slots.insert(key, rest.clone()),
            None => member.slots.remove(&key),
        };
        Some(left.unwrap_or_else(|| vec![0]))
    }

    /// The player started or stopped sprinting.
    /// The player started or stopped flying (double-tapping jump in creative).
    /// Whether they may fly: by their game mode, or because a plugin lets them.
    pub fn may_fly(&self) -> bool {
        self.players.members().get(&self.uuid).is_some_and(|m| m.granted_flight || matches!(m.game_mode, 1 | 3))
    }

    /// Whether the server list may show their name.
    pub fn set_listed(&self, listed: bool) {
        if let Some(m) = self.players.members().get_mut(&self.uuid) {
            m.listed = listed;
        }
    }

    pub fn set_flying(&self, flying: bool) {
        if let Some(m) = self.players.members().get_mut(&self.uuid) {
            m.flying = flying;
        }
    }

    pub fn set_sprinting(&self, sprinting: bool) {
        self.update_look(|look| look.sprinting = sprinting);
    }

    /// Sets the player alight (or puts them out), for everyone to see, themselves included.
    pub fn set_burning(&self, burning: bool) {
        self.update_look(|look| look.burning = burning);
        // (Their own game shows the flames over the screen by this.)
        self.send_own_flags();
    }

    /// Tells the player's own game whether they burn, are unseen, glow and so on.
    fn send_own_flags(&self) {
        let flags = self.players.members().get(&self.uuid).filter(|m| m.announced).map(|m| m.look.flags());
        if let Some(flags) = flags {
            self.players.send_to(self.entity_id, frame(&SetEntityData { entity_id: self.entity_id, entries: vec![DataEntry::Flags(flags)] }));
        }
    }

    /// Whether an effect hides the player, or outlines them, for everyone to see.
    /// (What swirls round them they are shown too: their game draws nobody's by itself.)
    pub fn set_veiled(&self, effects: &[crate::effects::Effect]) {
        use crate::effects::id;
        let under = |id: u8| effects.iter().any(|e| e.id == id);
        let swirls = crate::effects::Swirls::of(effects);
        let mut changed = false;
        self.update_look(|look| {
            (look.veiled, look.glowing) = (under(id::INVISIBILITY), under(id::GLOWING));
            changed = std::mem::replace(&mut look.swirls, swirls) != swirls;
        });
        self.send_own_flags();
        if changed {
            self.players.send_to(self.entity_id, frame(&SetEntityData { entity_id: self.entity_id, entries: swirls.entries().into() }));
        }
    }

    /// The player's settings say which skin layers to show and which hand is main.
    pub fn set_client_info(&self, skin_parts: u8, main_hand: i32) {
        self.update_look(|look| {
            look.skin_parts = skin_parts;
            look.main_hand = i32::from(main_hand == 1);
        });
        self.send_own_look();
    }

    /// Tells the player's own game which skin layers and main hand they
    /// have. Without it they see their own skin without its outer layer.
    pub fn send_own_look(&self) {
        let look = {
            let members = self.players.members();
            match members.get(&self.uuid) {
                Some(member) if member.announced => member.look,
                _ => return,
            }
        };
        let mut entries = vec![DataEntry::MainHand(look.main_hand), DataEntry::SkinParts(look.skin_parts)];
        entries.extend(look.parrot_entries(&[None, None]));
        if look.swirls.any() {
            entries.extend(look.swirls.entries());
        }
        self.players.send_to(self.entity_id, frame(&SetEntityData { entity_id: self.entity_id, entries }));
    }

    /// Tells everyone else about whatever changed in the player's look.
    fn update_look(&self, change: impl FnOnce(&mut Look)) {
        let mut members = self.players.members();
        let Some(member) = members.get_mut(&self.uuid) else { return };
        let old = member.look;
        change(&mut member.look);
        let entries = member.look.changes_from(&old);
        if member.announced && !entries.is_empty() {
            let data = SetEntityData { entity_id: self.entity_id, entries };
            self.players.in_dim(member.dim).broadcast_except(frame(&data), self.entity_id);
        }
    }

    /// The players of the dimension this player is in.
    pub fn here(&self) -> Players {
        self.players.in_dim(self.players.dim_of(self.uuid))
    }

    /// The dimension the player is in.
    pub fn dim(&self) -> u8 {
        self.players.dim_of(self.uuid)
    }

    /// The player is moving to another dimension, to `pos`: the players there
    /// are to see them, and those they leave no longer.
    pub fn change_dim(&self, dim: u8, pos: (f64, f64, f64), (yaw, pitch): (f32, f32)) -> Vec<Peer> {
        self.players.wake(self.uuid);
        let mut members = self.players.members();
        let Some(me) = members.get_mut(&self.uuid) else { return Vec::new() };
        let old = me.dim;
        me.dim = dim;
        me.motion = Motion { yaw, pitch, base_yaw: yaw, base_pitch: pitch, ..Motion::at(pos.0, pos.1, pos.2) };
        let gone = frame(&RemoveEntities { entity_ids: vec![self.entity_id] });
        let _ = self.players.inner.tx.send(Message { frame: gone, except: Some(self.entity_id), only: None, near: None, not_near: None, dim: Some(old), chat: None });
        let spawn = SpawnPlayer { entity_id: me.entity_id, uuid: self.uuid, x: pos.0, y: pos.1, z: pos.2, yaw, pitch };
        let there = self.players.in_dim(dim);
        there.broadcast_except(arrival(&spawn, me), self.entity_id);
        members
            .iter()
            .filter(|(id, m)| m.announced && m.dim == dim && **id != self.uuid)
            .map(|(id, m)| Peer {
                entry: PlayerListEntry { uuid: *id, name: m.name.clone(), game_mode: m.game_mode, properties: m.properties.clone() },
                spawn: SpawnPlayer { entity_id: m.entity_id, uuid: *id, x: m.motion.base[0], y: m.motion.base[1], z: m.motion.base[2], yaw: m.motion.base_yaw, pitch: m.motion.base_pitch },
                data: SetEntityData { entity_id: m.entity_id, entries: m.look.entries() },
                equipment: m.equipment(),
                attributes: crate::attributes::seen_packet(&m.sheet, m.entity_id),
                here: true,
            })
            .collect()
    }

    /// The player swung their arm.
    pub fn swing(&self) {
        let swing = SwingAnimation { entity_id: self.entity_id, off_hand: false };
        self.here().broadcast_except(frame(&swing), self.entity_id);
    }

    /// Shows everyone else the player swinging the off-hand arm, which the
    /// client does not report: it uses an item held there.
    pub fn swing_off_hand(&self) {
        let swing = SwingAnimation { entity_id: self.entity_id, off_hand: true };
        self.here().broadcast_except(frame(&swing), self.entity_id);
    }

    /// Where the player's feet are, as last reported by the client.
    /// Moves the player before they have joined (to a safe place to stand).
    /// Whether the player has never been here before (asked once).
    pub fn take_fresh(&self) -> bool {
        self.players.members().get_mut(&self.uuid).is_some_and(|m| std::mem::take(&mut m.fresh))
    }

    pub fn set_start(&self, at: (f64, f64, f64)) {
        if let Some(m) = self.players.members().get_mut(&self.uuid) {
            (m.motion.x, m.motion.y, m.motion.z) = at;
        }
    }

    pub fn set_start_height(&self, y: f64) {
        if let Some(m) = self.players.members().get_mut(&self.uuid) {
            m.motion.y = y;
        }
    }

    pub fn position(&self) -> (f64, f64, f64) {
        self.players
            .members()
            .get(&self.uuid)
            .map_or_else(|| self.players.spawn(), |m| (m.motion.x, m.motion.y, m.motion.z))
    }

    /// The whole stack in the hand the player is holding.
    pub fn held_stack(&self) -> crate::menu::Stack {
        let key = 36 + self.selected_hotbar();
        self.players.members().get(&self.uuid).and_then(|m| m.slots.get(&key)).map_or(crate::menu::Stack::EMPTY, |raw| crate::menu::Stack::from_raw(raw))
    }

    /// The item id in the hand the player is holding, if any.
    pub fn held_item(&self) -> Option<i32> {
        let key = 36 + self.selected_hotbar();
        crate::container::item_of(self.players.members().get(&self.uuid)?.slots.get(&key)?)
    }

    /// Remembers what the client says is in an inventory slot.
    pub fn record_stack(&self, slot: i16, stack: &[u8]) {
        let Ok(slot) = u8::try_from(slot) else { return };
        if slot > 45 {
            return;
        }
        if let Some(member) = self.players.members().get_mut(&self.uuid) {
            if stack.first().is_none_or(|count| *count == 0) {
                member.slots.remove(&slot);
            } else {
                member.slots.insert(slot, stack.to_vec());
            }
            // Others see it if it is in a hand or on the body.
            if member.announced && (matches!(slot, 5..=8 | 45) || slot == 36 + member.selected) {
                let equipment = member.equipment().unwrap_or(SetEquipment { entity_id: member.entity_id, entries: (0..6).map(|i| (i, vec![0])).collect() });
                self.players.in_dim(member.dim).broadcast_except(frame(&equipment), self.entity_id);
            }
        }
    }

    /// The player moved their selection to another hotbar slot.
    pub fn select_hotbar(&self, selected: u8) {
        if let Some(member) = self.players.members().get_mut(&self.uuid) {
            if member.selected != selected {
                member.selected = selected;
                if member.announced {
                    let equipment = member.equipment().unwrap_or(SetEquipment { entity_id: member.entity_id, entries: (0..6).map(|i| (i, vec![0])).collect() });
                    self.players.in_dim(member.dim).broadcast_except(frame(&equipment), self.entity_id);
                }
            }
        }
    }

    /// The 46 slots of the player's inventory window, each as the bytes of a
    /// stack (a single zero for an empty slot), if anything is in it.
    pub fn inventory(&self) -> Option<Vec<Vec<u8>>> {
        let members = self.players.members();
        let member = members.get(&self.uuid)?;
        if member.slots.is_empty() {
            return None;
        }
        Some((0..46u8).map(|i| member.slots.get(&i).cloned().unwrap_or_else(|| vec![0])).collect())
    }

    /// How far over their feet the player's eyes are, as they stand, crouch, swim or glide.
    pub fn eye_height(&self) -> f64 {
        // (The members are let go of before the attribute asks for them.)
        let pose = self.players.members().get(&self.uuid).map_or(0, |m| m.look.pose());
        eyes_of_pose(pose) * self.attribute("scale")
    }

    pub fn is_sneaking(&self) -> bool {
        self.players.members().get(&self.uuid).is_some_and(|m| m.look.sneaking)
    }

    /// The way the player is looking: yaw and pitch in degrees.
    pub fn rotation(&self) -> (f32, f32) {
        self.players.members().get(&self.uuid).map_or((0.0, 0.0), |m| (m.motion.yaw, m.motion.pitch))
    }

    /// What tells their game what they may do.
    pub fn abilities(&self) -> Frame {
        self.players.abilities(self.entity_id).unwrap_or_default()
    }

    /// Records where the client says the player now is. Other players are
    /// told on the next tick.
    pub fn apply_move(&self, mv: &PlayerMove) {
        if let Some(member) = self.players.members().get_mut(&self.uuid) {
            member.motion.apply(mv);
        }
    }

    /// Makes the player visible: tells everyone they joined and returns the
    /// players who were already there.
    ///
    /// Call [`Players::subscribe`] first so the announcement reaches this
    /// player's own connection too.
    pub fn announce(&self) -> Vec<Peer> {
        let mut members = self.players.members();
        let mine = members.get(&self.uuid).map_or(0, |m| m.dim);
        let others = members
            .iter()
            .filter(|(id, m)| m.announced && **id != self.uuid)
            .map(|(id, m)| Peer {
                entry: PlayerListEntry { uuid: *id, name: m.name.clone(), game_mode: m.game_mode, properties: m.properties.clone() },
                spawn: SpawnPlayer {
                    entity_id: m.entity_id,
                    uuid: *id,
                    x: m.motion.base[0],
                    y: m.motion.base[1],
                    z: m.motion.base[2],
                    yaw: m.motion.base_yaw,
                    pitch: m.motion.base_pitch,
                },
                data: SetEntityData { entity_id: m.entity_id, entries: m.look.entries() },
                equipment: m.equipment(),
                attributes: crate::attributes::seen_packet(&m.sheet, m.entity_id),
                here: m.dim == mine,
            })
            .collect();
        let me = members.get_mut(&self.uuid).expect("slot is reserved");
        me.announced = true;
        let entry = PlayerListEntry { uuid: self.uuid, name: self.name.clone(), game_mode: me.game_mode, properties: me.properties.clone() };
        let spawn = SpawnPlayer {
            entity_id: me.entity_id,
            uuid: self.uuid,
            x: me.motion.base[0],
            y: me.motion.base[1],
            z: me.motion.base[2],
            yaw: me.motion.base_yaw,
            pitch: me.motion.base_pitch,
        };
        // Sent while the lock is held so no join or leave can slip in between
        // the snapshot above and this announcement.
        let here = self.players.in_dim(mine);
        self.players.broadcast_everywhere(frame(&PlayerInfoUpdate { players: vec![entry] }));
        here.broadcast_except(arrival(&spawn, me), self.entity_id);
        // (A Java plugin that listens for players coming in says it itself, or says something else, or nothing.)
        if !crate::java::listens(crate::java::JOIN) {
            self.players.broadcast_everywhere(frame(&SystemChat::colored(crate::lang::tr_with("player_joined", &[("name", &self.name)]), "yellow")));
        }
        others
    }
}

impl Peer {
    /// The packets that show them, taken in at one go.
    pub fn show(&self, out: &mut Vec<u8>) -> Result<(), titan_protocol::ProtocolError> {
        titan_protocol::packets::play::bundled(out, |out| {
            encode_typed(out, &self.spawn)?;
            encode_typed(out, &self.data)?;
            if let Some(equipment) = &self.equipment {
                encode_typed(out, equipment)?;
            }
            out.extend_from_slice(self.attributes.as_deref().unwrap_or_default());
            Ok(())
        })
    }
}

/// What the others are shown of a player who comes to where they are.
fn arrival(spawn: &SpawnPlayer, me: &Member) -> Frame {
    let mut out = Vec::new();
    let peer = Peer {
        entry: PlayerListEntry { uuid: spawn.uuid, name: String::new(), game_mode: me.game_mode, properties: Arc::from([]) },
        spawn: spawn.clone(),
        data: SetEntityData { entity_id: me.entity_id, entries: me.look.entries() },
        equipment: me.equipment(),
        attributes: crate::attributes::seen_packet(&me.sheet, me.entity_id),
        here: true,
    };
    peer.show(&mut out).expect("encodes");
    out.into()
}

impl Drop for PlayerSlot<'_> {
    fn drop(&mut self) {
        let mut members = self.players.members();
        let gone = members.remove(&self.uuid);
        let announced = gone.as_ref().is_some_and(|m| m.announced);
        if let (Some(m), Some(dir)) = (&gone, self.players.data_dir()) {
            if m.announced {
                let data = m.data(self.players.world_seed());
                if let Err(e) = data.save(&dir, self.uuid) {
                    warn!("could not save the data of {}: {e}", self.name);
                }
            }
        }
        self.players.inner.hidden.lock().unwrap_or_else(|e| e.into_inner()).retain(|h| h.0 != self.entity_id && h.1 != self.entity_id);
        if announced {
            let secs = self.joined.elapsed().as_secs();
            let played = if secs >= 3600 { format!("{}h {:02}m", secs / 3600, secs / 60 % 60) } else { format!("{}m {:02}s", secs / 60, secs % 60) };
            info!("§c- §f{}§r left the game after {played}§7 ({}/{} online)", self.name, members.values().filter(|m| m.announced).count(), self.players.max());
            self.players.broadcast_everywhere(frame(&RemoveEntities { entity_ids: vec![self.entity_id] }));
            self.players.broadcast_everywhere(frame(&PlayerInfoRemove { players: vec![self.uuid] }));
            crate::manage::player("players/left", &self.name, self.uuid);
            if !crate::java::listens(crate::java::QUIT) {
                self.players.broadcast_everywhere(frame(&SystemChat::colored(crate::lang::tr_with("player_left", &[("name", &self.name)]), "yellow")));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picked_up_items_stack_in_the_hotbar_first_and_stop_when_full() {
        let players = Players::new(2);
        let a = players.reserve(id(1), "A", 1).unwrap();
        a.announce();
        let stone = crate::drops::stack_of(1, 1);
        assert!(players.give(id(1), &stone));
        assert!(players.give(id(1), &stone));
        assert_eq!(players.members().get(&id(1)).unwrap().slots.get(&36), Some(&crate::drops::stack_of(1, 2)));
        assert_eq!(a.held_item(), Some(1));
        for slot in (36..=44).chain(9..=35) {
            players.members().get_mut(&id(1)).unwrap().slots.insert(slot, crate::drops::stack_of(2, 64));
        }
        assert!(!players.give(id(1), &stone), "no room");
        // Ten more on sixty: four on top of it and six in a place of their own. With no such
        // place only the four go in, and nothing at all where all of it must.
        let ten = crate::drops::stack_of(1, 10);
        let set = |slot: u8, n: Option<u32>| {
            let mut members = players.members();
            let slots = &mut members.get_mut(&id(1)).unwrap().slots;
            match n {
                Some(n) => slots.insert(slot, crate::drops::stack_of(1, n)),
                None => slots.remove(&slot),
            }
        };
        let held = |slot: u8| players.members().get(&id(1)).unwrap().slots.get(&slot).map(|s| crate::drops::count_of(s));
        set(20, Some(60));
        assert!(!players.give(id(1), &ten) && held(20) == Some(60));
        assert_eq!((players.take_in(id(1), &ten), held(20)), (Some(6), Some(64)));
        set(20, Some(60));
        set(30, None);
        assert_eq!((players.take_in(id(1), &ten), held(20), held(30)), (Some(0), Some(64), Some(6)));
        // The off hand is topped up too, before the rest.
        set(45, Some(1));
        assert_eq!((players.take_in(id(1), &ten), held(45), held(30)), (Some(0), Some(11), Some(6)));
        set(45, None);
        let spot = players.members().get(&id(1)).map(|m| (m.motion.x, m.motion.y, m.motion.z)).unwrap();
        assert!(players.nearest_taker(spot, 1.0, (-1.0, 2.0)).is_some());
        assert!(players.nearest_taker((spot.0 + 5.0, spot.1, spot.2), 1.0, (-1.0, 2.0)).is_none());
    }

    #[test]
    fn a_burning_player_hears_of_it_themselves() {
        let players = Players::new(2);
        let a = players.reserve(id(1), "A", 7).unwrap();
        a.announce();
        let mut heard = players.subscribe();
        for (burning, flags) in [(true, entity_data::ON_FIRE), (false, 0)] {
            a.set_burning(burning);
            let own = std::iter::from_fn(|| heard.try_recv().ok()).find(|m| m.only == Some(7)).expect("told themselves");
            assert_eq!(own.frame, frame(&SetEntityData { entity_id: 7, entries: vec![DataEntry::Flags(flags)] }));
        }
        a.set_veiled(&[crate::effects::id::INVISIBILITY, crate::effects::id::GLOWING].map(|id| crate::effects::Effect { id, amplifier: 0, ticks: 100, how: crate::effects::Effect::UNSEEN }));
        let own = std::iter::from_fn(|| heard.try_recv().ok()).find(|m| m.only == Some(7)).expect("told themselves");
        assert_eq!(own.frame, frame(&SetEntityData { entity_id: 7, entries: vec![DataEntry::Flags(entity_data::INVISIBLE | entity_data::GLOWING)] }));
    }

    #[test]
    fn dropping_and_swapping_hands_keep_the_inventory_in_step() {
        let players = Players::new(2);
        let a = players.reserve(id(1), "A", 1).unwrap();
        a.announce();
        let stone = |n| crate::drops::stack_of(1, n);
        a.record_stack(36, &stone(5));
        assert_eq!(a.take_held(false), Some(stone(1)), "Q drops one");
        assert_eq!(a.inventory().unwrap()[36], stone(4));
        a.swap_hands();
        let inv = a.inventory().unwrap();
        assert_eq!((inv[36].clone(), inv[45].clone()), (vec![0], stone(4)));
        a.swap_hands();
        assert_eq!(a.take_held(true), Some(stone(4)), "Ctrl+Q drops the stack");
        assert!(a.take_held(false).is_none() && a.held_item().is_none());
    }

    #[test]
    fn a_middle_click_selects_fetches_or_in_creative_makes_the_item() {
        let players = Players::new(2);
        let a = players.reserve(id(1), "A", 1).unwrap();
        a.announce();
        let stack = |item, n| crate::drops::stack_of(item, n);
        a.record_stack(38, &stack(7, 3)); // third hotbar slot
        a.record_stack(20, &stack(9, 5)); // in the bag
        // In the hotbar already: just select it.
        let pick = |item| a.pick_item(&crate::menu::Stack::new(item, 1));
        assert!(pick(7).is_empty());
        assert_eq!(a.selected_hotbar(), 2);
        // In the bag: it comes to the next empty hotbar slot, which becomes the hand.
        assert_eq!(pick(9), vec![(3, stack(9, 5)), (20, vec![0])]);
        assert_eq!((a.selected_hotbar(), a.held_item()), (3, Some(9)));
        // Not there at all: creative (the default mode here) makes one.
        assert_eq!(pick(11), vec![(4, stack(11, 1))]);
        assert_eq!(a.held_item(), Some(11));
    }

    fn id(n: u128) -> Uuid {
        Uuid::from_u128(n)
    }

    #[tokio::test]
    async fn what_a_player_holds_is_shown_to_others() {
        let players = Players::new(4);
        let mut rx = players.subscribe();
        let a = players.reserve(id(1), "Ann", 1).unwrap();
        a.announce();
        let b = players.reserve(id(2), "Bob", 2).unwrap();
        b.record_stack(36, &[1, 1, 0, 0]); // not announced yet: nobody is told
        let peers = b.announce();
        assert!(peers[0].equipment.is_none(), "Ann holds nothing");
        a.record_stack(36, &[1, 1, 0, 0]);
        a.select_hotbar(2); // now holding an empty slot
        a.record_stack(5, &[1, 2, 0, 0]); // a helmet
        let mut seen = Vec::new();
        while let Ok(m) = rx.try_recv() {
            if inside(&m.frame).contains(&SetEquipment::ID) {
                seen.push(m);
            }
        }
        // Bob joined holding stone, then Ann's three changes.
        assert_eq!(seen.len(), 4);
        assert_eq!(seen[0].except, Some(2));
        assert_eq!(seen[3].except, Some(1));
    }

    #[test]
    fn a_returning_player_gets_their_place_and_inventory_back() {
        let dir = std::env::temp_dir().join(format!("titan-return-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let players = Players::new(2);
        players.set_data_dir(dir.clone());
        {
            let a = players.reserve(id(5), "Ann", 1).unwrap();
            let _rx = players.subscribe();
            a.announce();
            a.apply_move(&PlayerMove { position: Some((100.5, 70.0, -20.5)), rotation: Some((45.0, 10.0)), on_ground: true });
            a.record_stack(36, &[1, 1, 0, 0]);
            a.record_stack(40, &[3, 5, 0, 0]);
            a.record_stack(40, &[0]); // taken out again
            assert!(players.set_game_mode("Ann", 0).is_some());
        }
        let back = players.reserve(id(5), "Ann", 2).unwrap();
        assert_eq!(back.position(), (100.5, 70.0, -20.5));
        assert_eq!(back.rotation(), (45.0, 10.0));
        assert_eq!(back.game_mode(), 0);
        let inventory = back.inventory().expect("something is in it");
        assert_eq!(inventory.len(), 46);
        assert_eq!(inventory[36], vec![1, 1, 0, 0]);
        assert_eq!(inventory[40], vec![0]);
        assert_eq!(players.save_all(), 0, "nobody is announced now");
        let stranger = players.reserve(id(6), "Bo", 3).unwrap();
        assert_eq!(stranger.position(), players.spawn());
        assert!(stranger.inventory().is_none());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn duplicate_and_full_are_refused() {
        let players = Players::new(2);
        let a = players.reserve(id(1), "A", 1).unwrap();
        assert_eq!(players.reserve(id(1), "A", 1).err(), Some(JoinError::AlreadyOnline));
        let _b = players.reserve(id(2), "B", 2).unwrap();
        assert_eq!(players.reserve(id(3), "C", 3).err(), Some(JoinError::Full(2)));
        drop(a);
        assert!(players.reserve(id(3), "C", 3).is_ok(), "a freed place can be reused");
    }

    #[test]
    fn only_announced_players_are_online() {
        let players = Players::new(4);
        let a = players.reserve(id(1), "Bob", 1).unwrap();
        let b = players.reserve(id(2), "alice", 2).unwrap();
        assert_eq!(players.online(), 0, "logging in is not the same as being in the world");
        let _rx = players.subscribe();
        assert!(a.announce().is_empty());
        assert_eq!(b.announce().len(), 1, "the second player sees the first");
        assert_eq!(players.online(), 2);
        assert_eq!(players.names(), ["alice", "Bob"], "sorted ignoring case");
    }

    /// The packets in a frame, by their ids.
    fn inside(mut frame: &[u8]) -> Vec<i32> {
        let mut out = Vec::new();
        while !frame.is_empty() {
            let mut r = titan_protocol::Reader::new(frame);
            let size = r.read_varint().unwrap() as usize;
            let body = frame.len() - r.remaining();
            out.push(r.read_varint().unwrap());
            frame = &frame[body + size..];
        }
        out
    }

    #[tokio::test]
    async fn announcements_reach_subscribers_in_order() {
        let players = Players::new(4);
        let mut rx = players.subscribe();
        let a = players.reserve(id(1), "Ann", 1).unwrap();
        a.announce();
        // The player list entry comes before the entity that uses it.
        assert_eq!(rx.recv().await.unwrap().frame[1], PlayerInfoUpdate::ID as u8);
        assert_eq!(inside(&rx.recv().await.unwrap().frame), [0, SpawnPlayer::ID, SetEntityData::ID, 0], "their look comes with them, taken in at one go");
        assert_eq!(rx.recv().await.unwrap().frame[1], SystemChat::ID as u8);
        drop(a);
        assert_eq!(rx.recv().await.unwrap().frame[1], RemoveEntities::ID as u8);
        assert_eq!(rx.recv().await.unwrap().frame[1], PlayerInfoRemove::ID as u8);
        assert_eq!(rx.recv().await.unwrap().frame[1], SystemChat::ID as u8);
        assert!(players.is_empty());
    }

    fn mv(x: f64, y: f64, z: f64) -> PlayerMove {
        PlayerMove { position: Some((x, y, z)), rotation: None, on_ground: true }
    }

    fn ids(frames: &[Frame]) -> Vec<u8> {
        frames.iter().map(|f| f[1]).collect()
    }

    #[test]
    fn standing_still_sends_nothing() {
        let mut m = Motion::at(0.5, -60.0, 0.5);
        assert!(m.sync(7).is_empty(), "nothing changed");
        m.apply(&mv(0.5, -60.0, 0.5));
        assert!(m.sync(7).is_empty(), "a move to the same spot changes nothing");
    }

    #[test]
    fn small_moves_are_deltas_in_4096ths() {
        let mut m = Motion::at(0.0, 0.0, 0.0);
        m.apply(&mv(0.25, 0.0, -0.5));
        let frames = m.sync(7);
        assert_eq!(ids(&frames), [MoveEntityPos::ID as u8]);
        // [length, id, entity 7, flags (on ground), dx, dy, dz as big-endian shorts]
        assert_eq!(&frames[0][2..], [7, 1, 0x04, 0x00, 0x00, 0x00, 0xF8, 0x00]);
        // 0.25 * 4096 = 1024 = 0x0400, and -0.5 * 4096 = -2048 = 0xF800.
        assert!(m.sync(7).is_empty(), "the change was consumed");
    }

    #[test]
    fn turning_sends_rotation_and_head_packets() {
        let mut m = Motion::at(0.0, 0.0, 0.0);
        m.apply(&PlayerMove { position: None, rotation: Some((90.0, 10.0)), on_ground: true });
        assert_eq!(ids(&m.sync(1)), [MoveEntityRot::ID as u8, RotateHead::ID as u8]);

        // Moving and turning together is one packet plus the head.
        m.apply(&PlayerMove { position: Some((1.0, 0.0, 0.0)), rotation: Some((180.0, 10.0)), on_ground: false });
        assert_eq!(ids(&m.sync(1)), [MoveEntityPosRot::ID as u8, RotateHead::ID as u8]);

        // Moving without turning needs no head packet.
        m.apply(&PlayerMove { position: Some((2.0, 0.0, 0.0)), rotation: Some((180.0, 10.0)), on_ground: true });
        assert_eq!(ids(&m.sync(1)), [MoveEntityPos::ID as u8]);
    }

    #[test]
    fn tiny_rotations_that_round_to_the_same_angle_are_not_sent() {
        let mut m = Motion::at(0.0, 0.0, 0.0);
        m.apply(&PlayerMove { position: None, rotation: Some((0.1, 0.0)), on_ground: true });
        assert!(m.sync(1).is_empty(), "0.1 degrees is below one angle step (1.4 degrees)");
    }

    #[test]
    fn long_jumps_use_an_absolute_position() {
        let mut m = Motion::at(0.0, 0.0, 0.0);
        m.apply(&mv(7.9, 0.0, 0.0));
        assert_eq!(ids(&m.sync(1)), [MoveEntityPos::ID as u8], "just under eight blocks is still a delta");
        m.apply(&mv(100.0, 0.0, 0.0));
        assert_eq!(ids(&m.sync(1)), [EntityPositionSync::ID as u8]);
        // Afterwards deltas continue from the new position.
        m.apply(&mv(100.5, 0.0, 0.0));
        assert_eq!(ids(&m.sync(1)), [MoveEntityPos::ID as u8]);
    }

    /// Replays what a viewer's client does: apply each delta to its own copy
    /// of the position. Rounding errors must never accumulate.
    #[test]
    fn many_small_moves_never_drift_from_the_real_position() {
        let mut m = Motion::at(0.5, -60.0, 0.5);
        let mut client = [quantize(0.5), quantize(-60.0), quantize(0.5)];
        let (mut x, mut z) = (0.5f64, 0.5f64);
        for step in 0..5000 {
            // An irregular walk with values that are not multiples of 1/4096.
            x += 0.2155 + f64::from(step % 7) * 0.0111;
            z -= 0.1789 + f64::from(step % 5) * 0.0137;
            m.apply(&mv(x, -60.0, z));
            for f in m.sync(1) {
                if f[1] == MoveEntityPos::ID as u8 {
                    // [len, id, entity, flags, dx(2), dy(2), dz(2)]
                    let d = |i: usize| i64::from(i16::from_be_bytes([f[4 + 2 * i], f[5 + 2 * i]]));
                    client[0] += d(0);
                    client[1] += d(1);
                    client[2] += d(2);
                } else if f[1] == EntityPositionSync::ID as u8 {
                    panic!("steps this small never need an absolute move");
                }
            }
            assert_eq!(client, [quantize(x), quantize(-60.0), quantize(z)], "step {step}");
        }
    }

    #[test]
    fn a_new_player_sees_others_where_everyone_last_saw_them() {
        let players = Players::new(4);
        let _rx = players.subscribe();
        let a = players.reserve(id(1), "A", 11).unwrap();
        a.announce();
        a.apply_move(&mv(3.0, -60.0, 3.0));
        // Before the tick syncs the move, a newcomer is told the old position
        // so the delta that follows lands everyone in the same place.
        let b = players.reserve(id(2), "B", 12).unwrap();
        let peers = b.announce();
        assert_eq!(peers.len(), 1);
        assert_eq!((peers[0].spawn.x, peers[0].spawn.z), (0.5, 0.5));
        assert_eq!(peers[0].spawn.entity_id, 11);
        players.sync_entities();
    }

    #[tokio::test]
    async fn movement_is_broadcast_to_others_but_not_the_mover() {
        let players = Players::new(4);
        let mut rx = players.subscribe();
        let a = players.reserve(id(1), "A", 11).unwrap();
        a.announce();
        while rx.try_recv().is_ok() {}
        a.apply_move(&mv(2.0, -60.0, 0.5));
        players.sync_entities();
        let msg = rx.recv().await.unwrap();
        assert_eq!(msg.frame[1], MoveEntityPos::ID as u8);
        assert_eq!(msg.except, Some(11), "never sent back to the player who moved");
    }

    #[tokio::test]
    async fn joining_spawns_the_entity_for_others_only_and_leaving_removes_it() {
        let players = Players::new(4);
        let mut rx = players.subscribe();
        let a = players.reserve(id(1), "A", 11).unwrap();
        a.announce();
        let kinds: Vec<_> = (0..3).map(|_| rx.try_recv().unwrap()).collect();
        assert_eq!(kinds[0].frame[1], PlayerInfoUpdate::ID as u8);
        assert_eq!((inside(&kinds[1].frame), kinds[1].except), (vec![0, SpawnPlayer::ID, SetEntityData::ID, 0], Some(11)));
        assert_eq!(kinds[2].frame[1], SystemChat::ID as u8);
        drop(a);
        assert_eq!(rx.recv().await.unwrap().frame[1], RemoveEntities::ID as u8);
    }

    #[tokio::test]
    async fn changing_a_game_mode_tells_the_player_the_list_and_hides_spectators() {
        use titan_protocol::packets::play::{GameEvent, PlayerAbilities};
        let players = Players::new(4);
        let mut rx = players.subscribe();
        let a = players.reserve(id(1), "Alex", 11).unwrap();
        a.announce();
        while rx.try_recv().is_ok() {}
        assert_eq!(a.game_mode(), 1, "new players are in creative");
        assert_eq!(players.set_game_mode("alex", 3).as_deref(), Some("Alex"), "any letter case");
        assert_eq!(a.game_mode(), 3);
        let got: Vec<_> = (0..4).map(|_| rx.try_recv().unwrap()).collect();
        assert_eq!(got[0].frame[1], PlayerInfoUpdate::ID as u8, "everyone's list");
        assert_eq!((got[1].frame[1], got[1].only), (GameEvent::ID as u8, Some(11)), "the player is told");
        assert_eq!((got[2].frame[1], got[2].only), (PlayerAbilities::ID as u8, Some(11)));
        assert_eq!((got[3].frame[1], got[3].except), (SetEntityData::ID as u8, Some(11)), "others stop seeing a spectator");
        assert!(players.set_game_mode("nobody", 0).is_none());
        assert!(PlayerAbilities::for_game_mode(3).flying && PlayerAbilities::for_game_mode(3).may_fly);
        assert!(!PlayerAbilities::for_game_mode(0).may_fly);
    }

    #[test]
    fn a_look_sends_everything_to_newcomers_and_only_changes_to_the_rest() {
        let plain = Look::default();
        assert_eq!(
            plain.entries(),
            [DataEntry::Flags(0), DataEntry::Pose(0), DataEntry::MainHand(1), DataEntry::SkinParts(0)]
        );
        let crouching = Look { sneaking: true, ..plain };
        assert_eq!(crouching.changes_from(&plain), [DataEntry::Flags(0b10), DataEntry::Pose(5)]);
        assert_eq!(plain.changes_from(&crouching), [DataEntry::Flags(0), DataEntry::Pose(0)]);
        let running = Look { sprinting: true, ..plain };
        assert_eq!(running.changes_from(&plain), [DataEntry::Flags(0b1000)], "sprinting does not change the pose");
        let both = Look { sneaking: true, sprinting: true, ..plain };
        assert_eq!(both.entries()[0], DataEntry::Flags(0b1010));
        let dressed = Look { skin_parts: 0x7F, main_hand: 0, ..plain };
        assert_eq!(dressed.changes_from(&plain), [DataEntry::MainHand(0), DataEntry::SkinParts(0x7F)]);
        assert!(plain.changes_from(&plain).is_empty(), "nothing changed, nothing to say");
    }

    #[tokio::test]
    async fn looks_are_announced_and_changes_reach_only_the_others() {
        let players = Players::new(4);
        let mut rx = players.subscribe();
        let a = players.reserve(id(1), "A", 11).unwrap();
        a.set_client_info(0x7F, 1); // before joining: remembered, not announced
        assert!(rx.try_recv().is_err());
        a.announce();
        let kinds: Vec<_> = (0..3).map(|_| rx.try_recv().unwrap()).collect();
        assert_eq!(inside(&kinds[1].frame)[2], SetEntityData::ID, "right after the spawn");
        assert_eq!(kinds[1].except, Some(11));
        assert!(kinds[1].frame.windows(3).any(|w| w == [16, 0, 0x7F]), "with the skin layers");

        // A newcomer is handed the existing look.
        let b = players.reserve(id(2), "B", 12).unwrap();
        let peers = b.announce();
        assert_eq!(peers[0].data.entries[3], DataEntry::SkinParts(0x7F));

        while rx.try_recv().is_ok() {}
        a.set_sneaking(true);
        let msg = rx.try_recv().unwrap();
        assert_eq!((msg.frame[1], msg.except), (SetEntityData::ID as u8, Some(11)));
        a.set_sneaking(true);
        assert!(rx.try_recv().is_err(), "no change, no packet");
        a.swing();
        let msg = rx.try_recv().unwrap();
        assert_eq!((msg.frame[1], msg.except), (SwingAnimation::ID as u8, Some(11)));
    }

    #[test]
    fn a_player_blocks_the_cells_their_body_is_in() {
        let players = Players::new(4);
        let a = players.reserve(id(1), "A", 1).unwrap();
        a.announce();
        let (x, y, z) = a.position();
        let (bx, by, bz) = (x.floor() as i32, y.floor() as i32, z.floor() as i32);
        assert!(players.occupies((bx, by, bz)), "their feet");
        assert!(players.occupies((bx, by + 1, bz)), "their head");
        assert!(!players.occupies((bx, by + 2, bz)), "above them");
        assert!(!players.occupies((bx, by - 1, bz)), "below them");
    }

    #[test]
    fn leaving_before_joining_the_world_is_silent() {
        let players = Players::new(4);
        let mut rx = players.subscribe();
        drop(players.reserve(id(1), "Ghost", 1).unwrap());
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn eyes_are_as_high_as_somebody_stands() {
        let shared = crate::script::tests::flat(None);
        let slot = shared.players.reserve(Uuid::from_u128(5), "Looker", 99).unwrap();
        assert!((slot.eye_height() - 1.62).abs() < 1.0e-6, "{}", slot.eye_height());
        assert!(eyes_of_pose(0) > eyes_of_pose(5) && eyes_of_pose(5) > eyes_of_pose(3), "crouching, and swimming");
        std::mem::forget(slot);
    }
}
