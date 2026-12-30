//! Loose things: dropped items, experience, lit TNT, falling blocks, all that is shot or
//! thrown, and minecarts and boats. Each kind is kept and moved by its own file; here is
//! what they share: how the game writes them down, how commands find and change them, how
//! they are shown to players, and how they are kept over a restart (in `things.dat` in the
//! dimension's folder, and as the game keeps them for whoever takes the world there).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};

use titan_protocol::packets::play::{DataEntry, EntityPositionSync, RemoveEntities, SetEntityData, SetEntityMotion, SpawnObject};
use uuid::Uuid;

use crate::nbt::{Tag, compound};
use crate::physics::{self, Aabb, Body, Build, World};
use crate::players::frame;
use crate::script::snbt::number;
use crate::script::{uuid_of, uuid_tag};
use crate::state::Shared;

pub type V3 = (f64, f64, f64);
pub type Fields = Vec<(String, Tag)>;

/// The data types of entity data, by number, that [`DataEntry`] has no word for.
pub mod serial {
    pub const MAYBE_TEXT: i32 = 6;
    pub const STACK: i32 = 7;
    pub const POSITION: i32 = 10;
    pub const BLOCK: i32 = 14;
    pub const PARTICLE: i32 = 16;
    pub const TEXT: i32 = 4;
}

/// What every loose thing has.
#[derive(Clone, Debug)]
pub struct Core {
    pub id: i32,
    pub uuid: Uuid,
    pub pos: V3,
    pub vel: V3,
    pub rot: (f32, f32),
    pub on_ground: bool,
    /// It bumped into something as it last moved.
    pub bumped: bool,
    /// How far it has fallen.
    pub fall: f64,
    /// Where players were last told it is, and how it was moving.
    pub told: (V3, V3),
    /// The fields commands gave it that most do without: its name, tags, data and the like.
    pub more: Fields,
}

impl Core {
    pub fn new(shared: &Shared, pos: V3, vel: V3) -> Self {
        Self::with_id(shared.next_entity_id(), pos, vel)
    }

    pub fn with_id(id: i32, pos: V3, vel: V3) -> Self {
        Self { id, uuid: Uuid::new_v4(), pos, vel, rot: (0.0, 0.0), on_ground: false, bumped: false, fall: 0.0, told: (pos, vel), more: Vec::new() }
    }

    pub fn facing(self, rot: (f32, f32)) -> Self {
        Self { rot, ..self }
    }

    pub fn cell(&self) -> (i32, i32, i32) {
        (self.pos.0.floor() as i32, self.pos.1.floor() as i32, self.pos.2.floor() as i32)
    }

    /// Whether the land it is over is in memory: over other land it stays as it is.
    pub fn awake(&self, shared: &Shared) -> bool {
        let c = self.cell();
        shared.world.is_resident(c.0 >> 4, c.2 >> 4)
    }

    /// Fallen out of the bottom of the world.
    pub fn lost(&self, shared: &Shared) -> bool {
        self.pos.1 < shared.void_y()
    }

    pub fn flag(&self, key: &str) -> bool {
        !self.more.is_empty() && self.more.iter().any(|(k, v)| k == key && number(v).is_some_and(|n| n != 0.0))
    }

    pub fn floats(&self) -> bool {
        self.flag("NoGravity")
    }

    pub fn tags(&self) -> Vec<String> {
        self.more.iter().find(|(k, _)| k == "Tags").and_then(|(_, t)| t.as_list()).unwrap_or(&[]).iter().filter_map(|t| t.as_str().map(str::to_owned)).collect()
    }

    /// The flags every entity has, with those of its kind (1: on fire).
    pub fn flags(&self, own: u8) -> u8 {
        own | u8::from(self.flag("HasVisualFire")) | if self.flag("Glowing") { 0x40 } else { 0 }
    }

    /// Its entity data as any entity has it; `flags` are those of its kind (1: on fire).
    fn looks(&self, flags: u8) -> Vec<DataEntry> {
        let mut out = Vec::new();
        let flags = self.flags(flags);
        if flags != 0 {
            out.push(DataEntry::Byte(0, flags));
        }
        if let Some((_, name)) = self.more.iter().find(|(k, _)| k == "CustomName") {
            out.push(DataEntry::Raw(2, serial::MAYBE_TEXT, [vec![1], crate::nbt::write_network(name)].concat()));
        }
        for (at, k) in [(3, "CustomNameVisible"), (4, "Silent"), (5, "NoGravity")] {
            if self.flag(k) {
                out.push(DataEntry::Bool(at, true));
            }
        }
        out
    }

    /// Moves it by the game's rules (`Entity.move`): slid along what is in its way. Gives how
    /// far it fell onto the ground, if it landed.
    pub fn slide(&mut self, shared: &Shared, size: (f64, f64), step: f64) -> Option<f64> {
        let landed = self.slide_among(shared, size, step, &[]);
        self.bubbled(shared);
        landed
    }

    /// The same with other bodies in the way too, and bubble columns left to whoever asks.
    pub fn slide_among(&mut self, shared: &Shared, (width, height): (f64, f64), step: f64, others: &[Aabb]) -> Option<f64> {
        let world = World { shared, on_lava: false };
        // (A cobweb holds on to what is in it.)
        let c = self.cell();
        let web = shared.world.block_at_resident(c.0, c.1, c.2).is_some_and(|s| shared.world.blocks().name_of(s) == "cobweb");
        if web {
            self.vel = (self.vel.0 * 0.25, self.vel.1 * 0.05, self.vel.2 * 0.25);
        }
        let mut body = Body { pos: self.pos, vel: self.vel, on_ground: self.on_ground, horizontal_collision: false, fall: self.fall, jump_delay: 0 };
        let landed = physics::move_among(&world, &mut body, &Build { width, height, step, jump: 0.0, gravity: 0.04, on_lava: false, low: false, feel: Default::default() }, others);
        (self.pos, self.vel, self.on_ground, self.bumped, self.fall) = (body.pos, body.vel, body.on_ground, body.horizontal_collision, body.fall);
        if web {
            (self.vel, self.fall) = ((0.0, 0.0, 0.0), 0.0);
        }
        landed
    }

    /// The bubble column it is in: whether that draws down, and whether this is the top of it.
    pub fn bubbles(&self, shared: &Shared) -> Option<(bool, bool)> {
        let (c, blocks) = (self.cell(), shared.world.blocks());
        let state = shared.world.block_at_resident(c.0, c.1, c.2).filter(|s| blocks.name_of(*s) == "bubble_column")?;
        Some((blocks.property(state, "drag") != Some("false"), shared.world.block_at_resident(c.0, c.1 + 1, c.2).is_some_and(|s| blocks.is_air(s))))
    }

    /// Drawn down or carried up by a bubble column.
    pub fn bubbled(&mut self, shared: &Shared) {
        let Some((down, top)) = self.bubbles(shared) else { return };
        self.vel.1 = match (down, top) {
            (true, true) => (self.vel.1 - 0.03).max(-0.9),
            (false, true) => (self.vel.1 + 0.1).min(1.8),
            (true, false) => (self.vel.1 - 0.03).max(-0.3),
            (false, false) => (self.vel.1 + 0.06).min(0.7),
        };
        self.fall = 0.0;
    }

    /// How well the ground under it lets things slide.
    pub fn grip(&self, shared: &Shared) -> f64 {
        let below = shared.world.block_at_resident(self.pos.0.floor() as i32, (self.pos.1 - 0.999_999).floor() as i32, self.pos.2.floor() as i32);
        below.map_or(0.6, |s| physics::friction_of(shared.world.blocks().name_of(s)))
    }

    pub fn area(&self, (width, height): (f64, f64)) -> Aabb {
        Aabb::of(self.pos, width, height)
    }

    /// Tells players near where it is and how it moves, if that has changed: their own games
    /// move it in between.
    pub fn tell(&mut self, shared: &Shared) {
        let far = |a: V3, b: V3| (a.0 - b.0).powi(2) + (a.1 - b.1).powi(2) + (a.2 - b.2).powi(2);
        let c = self.cell();
        if far(self.pos, self.told.0) > 1.0e-6 {
            shared.players.broadcast_near(frame(&EntityPositionSync { entity_id: self.id, x: self.pos.0, y: self.pos.1, z: self.pos.2, yaw: self.rot.0, pitch: self.rot.1, head_yaw: 0.0, on_ground: self.on_ground }), c.0, c.2);
            self.told.0 = self.pos;
        }
        if far(self.vel, self.told.1) > 1.0e-7 {
            shared.players.broadcast_near(frame(&SetEntityMotion { entity_id: self.id, velocity: self.vel }), c.0, c.2);
            self.told.1 = self.vel;
        }
    }

    /// It only turned: players near are told of that.
    pub fn turned(&mut self) {
        self.told.0.1 = f64::MIN;
    }

    /// Players have been told of it as it is some other way.
    pub fn passed_on(&mut self) {
        self.told = (self.pos, self.vel);
    }

    /// Takes in the fields every entity has.
    fn read(&mut self, t: &Tag) {
        let numbers = |k: &str| -> Vec<f64> { t.get(k).and_then(Tag::as_list).unwrap_or(&[]).iter().filter_map(number).filter(|n| n.is_finite()).collect() };
        if let [x, y, z] = numbers("Pos")[..] {
            self.pos = (x.clamp(-3.0e7, 3.0e7), y.clamp(-2.0e7, 2.0e7), z.clamp(-3.0e7, 3.0e7));
        }
        if let [x, y, z] = numbers("Motion")[..] {
            let sound = |v: f64| if v.abs() > 10.0 { 0.0 } else { v };
            self.vel = (sound(x), sound(y), sound(z));
        }
        if let [yaw, pitch] = numbers("Rotation")[..] {
            self.rot = (yaw as f32, pitch as f32);
        }
        if let Some(uuid) = t.get("UUID").and_then(uuid_of) {
            self.uuid = uuid;
        }
        self.on_ground = t.get("OnGround").and_then(number).is_some_and(|n| n != 0.0);
        self.fall = t.get("fall_distance").and_then(number).filter(|n| n.is_finite()).unwrap_or(0.0);
        self.more.clear();
        for k in ["CustomNameVisible", "Silent", "NoGravity", "Glowing", "HasVisualFire", "Invulnerable"] {
            if t.get(k).and_then(number).is_some_and(|n| n != 0.0) {
                self.more.push((k.to_owned(), Tag::Byte(1)));
            }
        }
        if let Some(name) = t.get("CustomName").and_then(crate::script::rich::sound) {
            self.more.push(("CustomName".to_owned(), name));
        }
        if let Some(Tag::List(tags)) = t.get("Tags") {
            let tags: Vec<Tag> = tags.iter().filter(|t| t.as_str().is_some()).take(1024).cloned().collect();
            if !tags.is_empty() {
                self.more.push(("Tags".to_owned(), Tag::List(tags)));
            }
        }
        if let Some(Tag::Compound(data)) = t.get("data") {
            self.more.push(("data".to_owned(), Tag::Compound(data.clone())));
        }
    }

    fn write(&self, kind: &str) -> Fields {
        let doubles = |(x, y, z): V3| Tag::List(vec![Tag::Double(x), Tag::Double(y), Tag::Double(z)]);
        let mut f = vec![
            ("id".to_owned(), Tag::String(format!("minecraft:{kind}"))),
            ("Pos".to_owned(), doubles(self.pos)),
            ("Motion".to_owned(), doubles(self.vel)),
            ("Rotation".to_owned(), Tag::List(vec![Tag::Float(self.rot.0), Tag::Float(self.rot.1)])),
            ("fall_distance".to_owned(), Tag::Double(self.fall)),
            ("Fire".to_owned(), Tag::Short(0)),
            ("Air".to_owned(), Tag::Short(300)),
            ("OnGround".to_owned(), Tag::Byte(i8::from(self.on_ground))),
            ("Invulnerable".to_owned(), Tag::Byte(i8::from(self.flag("Invulnerable")))),
            ("PortalCooldown".to_owned(), Tag::Int(0)),
            ("UUID".to_owned(), uuid_tag(self.uuid)),
        ];
        f.extend(self.more.iter().filter(|(k, _)| k != "Invulnerable").cloned());
        f
    }
}

/// Gives a kind of thing its [`Core`]'s fields as its own.
macro_rules! has_core {
    ($t:ty) => {
        impl std::ops::Deref for $t {
            type Target = crate::things::Core;
            fn deref(&self) -> &crate::things::Core {
                &self.core
            }
        }
        impl std::ops::DerefMut for $t {
            fn deref_mut(&mut self) -> &mut crate::things::Core {
                &mut self.core
            }
        }
    };
}
pub(crate) use has_core;

pub trait Thing {
    fn core(&self) -> &Core;
    fn core_mut(&mut self) -> &mut Core;
    /// Its entity type, by the game's name.
    fn kind(&self) -> &'static str;
    /// How wide and high it is.
    fn size(&self) -> (f64, f64);
    /// The entity id of whoever it belongs to (0 for nobody), and their id for good where it has that.
    fn owner(&self) -> (i32, Option<Uuid>) {
        (0, None)
    }
    /// Its own fields, as the game writes them.
    fn write(&self, shared: &Shared, who: &Names, f: &mut Fields);
    /// Makes it what its own fields say; what they do not say is as the game has it.
    fn read(&mut self, shared: &Shared, who: &Names, t: &Tag);
    /// The number that goes with the packet that shows it.
    fn detail(&self) -> i32 {
        0
    }
    /// Its own entity data, and its flags (1: on fire).
    fn looks(&self, out: &mut Vec<DataEntry>) -> u8;
    /// The entity ids of those in or on it.
    fn riders(&self) -> Vec<i32> {
        Vec::new()
    }
    /// An explosion does it so much harm. Whether that is the end of it.
    fn breaks(&mut self, _damage: f32) -> bool {
        false
    }
    /// What else a player who comes to see it is sent.
    fn show_more(&self, _out: &mut Vec<u8>) {}

    /// Everything a player who comes to see it is sent, taken in at one go.
    fn show(&self, out: &mut Vec<u8>) {
        let _ = titan_protocol::packets::play::bundled(out, |out| {
            self.show_all(out);
            Ok(())
        });
    }

    fn show_all(&self, out: &mut Vec<u8>) {
        let c = self.core();
        let _ = titan_protocol::encode_typed(out, &SpawnObject { entity_id: c.id, uuid: c.uuid, kind: type_id(self.kind()), x: c.pos.0, y: c.pos.1, z: c.pos.2, data: self.detail(), velocity: c.vel, yaw: c.rot.0, pitch: c.rot.1 });
        let mut entries = Vec::new();
        let flags = self.looks(&mut entries);
        let mut all = c.looks(flags);
        all.append(&mut entries);
        if !all.is_empty() {
            let _ = titan_protocol::encode_typed(out, &SetEntityData { entity_id: c.id, entries: all });
        }
        let riders = self.riders();
        if !riders.is_empty() {
            let _ = titan_protocol::encode_typed(out, &titan_protocol::packets::play::SetPassengers { vehicle: c.id, passengers: riders });
        }
        self.show_more(out);
    }
}

/// Whoever keeps things of some kinds.
pub trait Keeper {
    /// Runs `f` on each, until it says to stop.
    fn each(&self, f: &mut dyn FnMut(&mut dyn Thing) -> bool);
    /// Takes one away, if it is here. (It is not told to players here.)
    fn take(&self, shared: &Shared, id: i32) -> bool;
    /// Makes one of `kind`, if that is one of these; `set` has it before anyone else sees it,
    /// and says whether it is to be.
    fn make(&self, shared: &Shared, kind: &'static str, core: Core, set: &mut dyn FnMut(&mut dyn Thing) -> bool) -> bool;
}

/// The entity type number of a kind.
pub fn type_id(kind: &str) -> i32 {
    // (A bobber comes only off a rod: it cannot be made by its name.)
    KINDS.iter().chain(&[("fishing_bobber", BOBBER)]).find(|k| k.0 == kind).map_or(0, |k| k.1)
}

/// The names of every kind there is.
pub fn kind_names() -> Vec<&'static str> {
    KINDS.iter().map(|k| k.0).collect()
}

/// Every kind there is, as the game names them, and its number among entity types.
const KINDS: &[(&str, i32)] = &[
    ("item", 74), ("experience_orb", 50), ("tnt", 138), ("falling_block", 52), ("arrow", 6), ("spectral_arrow", 128), ("trident", 141), ("snowball", 125), ("ice_ball", 70), ("egg", 40), ("ender_pearl", 45),
    ("experience_bottle", 49), ("splash_potion", 110), ("lingering_potion", 111), ("area_effect_cloud", 3), ("dragon_fireball", 38), ("ominous_item_spawner", 95), ("fireball", 53), ("small_fireball", 123), ("shulker_bullet", 118), ("breeze_wind_charge", 18), ("wind_charge", 149),
    ("wither_skull", 153), ("firework_rocket", 54), ("minecart", 88), ("chest_minecart", 25), ("hopper_minecart", 67), ("furnace_minecart", 58), ("tnt_minecart", 139), ("spawner_minecart", 127), ("llama_spit", 121),
    ("command_block_minecart", 29), ("oak_boat", 92), ("spruce_boat", 130), ("birch_boat", 12), ("jungle_boat", 77), ("acacia_boat", 0), ("cherry_boat", 23), ("dark_oak_boat", 34),
    ("pale_oak_boat", 97), ("mangrove_boat", 84), ("poplar_boat", 108), ("bamboo_raft", 9), ("oak_chest_boat", 93), ("spruce_chest_boat", 131), ("birch_chest_boat", 13), ("jungle_chest_boat", 78),
    ("acacia_chest_boat", 1), ("cherry_chest_boat", 24), ("dark_oak_chest_boat", 35), ("pale_oak_chest_boat", 98), ("mangrove_chest_boat", 85), ("poplar_chest_boat", 109), ("bamboo_chest_raft", 8), ("eye_of_ender", 51), ("ender_dragon", 44), ("end_crystal", 46), ("leash_knot", 79), ("evoker_fangs", 48),
];

/// The number of a bobber's entity type.
pub const BOBBER: i32 = 162;

pub fn named(kind: &str) -> Option<&'static str> {
    KINDS.iter().find(|k| k.0 == kind).map(|k| k.0)
}

fn keepers(shared: &Shared) -> [&dyn Keeper; 13] {
    [&shared.drops, &shared.orbs, &shared.primed, &shared.falling, &shared.arrows, &shared.throws, &shared.splashes, &shared.clouds, &shared.omens, &shared.shots, &shared.rockets, &shared.vehicles, &shared.eyes]
}

/// All that commands reach: those too that are kept and moved apart from the rest.
fn all_keepers(shared: &Shared) -> impl Iterator<Item = &dyn Keeper> {
    keepers(shared).into_iter().chain([&shared.fight as &dyn Keeper, &shared.fishing, &shared.mobs])
}

/// Runs `f` on the one with this entity id.
pub fn with<R>(shared: &Shared, id: i32, f: impl FnOnce(&mut dyn Thing) -> R) -> Option<R> {
    among(keepers(shared).into_iter(), id, f)
}

/// The same, with the dragon, crystals, knots, fangs and bobbers among them.
fn with_any<R>(shared: &Shared, id: i32, f: impl FnOnce(&mut dyn Thing) -> R) -> Option<R> {
    among(all_keepers(shared), id, f)
}

fn among<'a, R>(keepers: impl Iterator<Item = &'a dyn Keeper>, id: i32, f: impl FnOnce(&mut dyn Thing) -> R) -> Option<R> {
    let (mut f, mut out) = (Some(f), None);
    for keeper in keepers {
        keeper.each(&mut |t| {
            if t.core().id == id {
                out = f.take().map(|f| f(t));
            }
            out.is_none()
        });
        if out.is_some() {
            break;
        }
    }
    out
}

/// One of them as commands see it.
pub struct Seen {
    pub id: i32,
    pub uuid: Uuid,
    pub kind: &'static str,
    pub name: Option<String>,
    pub pos: V3,
    pub rot: (f32, f32),
    pub size: (f64, f64),
    pub tags: Vec<String>,
    /// Whoever it belongs to.
    pub owner: Option<Uuid>,
    pub riders: Vec<i32>,
}

fn see(t: &dyn Thing, who: &Names) -> Seen {
    let c = t.core();
    let name = c.more.iter().find(|(k, _)| k == "CustomName").map(|(_, n)| crate::script::rich::plain(n));
    Seen { id: c.id, uuid: c.uuid, kind: t.kind(), name, pos: c.pos, rot: c.rot, size: t.size(), tags: c.tags(), owner: t.owner().1.or_else(|| who.uuid(t.owner().0)), riders: t.riders() }
}

pub fn seen(shared: &Shared) -> Vec<Seen> {
    let who = Names::now(shared);
    let mut out = Vec::new();
    for keeper in all_keepers(shared) {
        keeper.each(&mut |t| {
            out.push(see(t, &who));
            true
        });
    }
    out
}

pub fn seen_one(shared: &Shared, id: i32) -> Option<Seen> {
    let who = Names::now(shared);
    with_any(shared, id, |t| see(t, &who))
}

/// Shows one to everybody afresh, as it is now.
fn show(shared: &Shared, t: &mut dyn Thing) {
    let mut out = Vec::new();
    t.show(&mut out);
    let c = t.core_mut();
    c.told = (c.pos, c.vel);
    shared.players.broadcast(out.into());
}

/// Puts a new one in the world: shown to everybody.
pub fn born(shared: &Shared, t: &mut dyn Thing) {
    crate::java::heard::launched(shared, t.core().id);
    if crate::vibrations::wanted(shared) && !crate::vehicles::is_vehicle(t.kind()) && !matches!(t.kind(), "tnt" | "falling_block" | "eye_of_ender") {
        crate::vibrations::emit(shared, "projectile_shoot", t.core().pos, crate::vibrations::Who::of(shared, t.owner().0));
    }
    show(shared, t);
}

/// Makes one from its NBT, as `/summon` does. Its entity id, unless it came to nothing.
pub fn summon(shared: &Shared, kind: &'static str, at: V3, tag: &Tag) -> Option<i32> {
    shared.keep.load(shared);
    let made = make(shared, kind, at, tag);
    if let Some(id) = made {
        crate::java::heard::launched(shared, id);
        if crate::vehicles::is_vehicle(kind) {
            crate::happen::later(crate::happen::Of::VehicleMade, || about![id]);
        }
    }
    made
}

fn make(shared: &Shared, kind: &'static str, at: V3, tag: &Tag) -> Option<i32> {
    make_as(shared, kind, shared.next_entity_id(), at, tag)
}

/// Makes one with a given entity id.
fn make_as(shared: &Shared, kind: &'static str, id: i32, at: V3, tag: &Tag) -> Option<i32> {
    let who = Names::now(shared);
    let core = Core { id, ..Core::new(shared, at, (0.0, 0.0, 0.0)) };
    let mut made = None;
    for keeper in all_keepers(shared) {
        let took = keeper.make(shared, kind, core.clone(), &mut |t| {
            t.core_mut().read(tag);
            t.read(shared, &who, tag);
            // (A dragon has its own idea of its id: those of its parts come after it.)
            let id = t.core().id;
            made = (kind != "item" || tag.get("Item").and_then(crate::playerdata::item_from_tag).is_some()).then_some(id);
            if made.is_some() {
                show(shared, t);
            }
            made.is_some()
        });
        if took {
            break;
        }
    }
    made
}

/// One as the game writes it, without what only Titan reads.
pub fn nbt_of(shared: &Shared, id: i32) -> Option<Tag> {
    let who = Names::now(shared);
    with_any(shared, id, |t| {
        let mut f = t.core().write(t.kind());
        f.remove(0);
        t.write(shared, &who, &mut f);
        let mut tag = Tag::Compound(f);
        without_ours(&mut tag);
        tag
    })
}

/// Makes one what its NBT says (`/data`).
pub fn set_nbt(shared: &Shared, id: i32, tag: &Tag) -> bool {
    let who = Names::now(shared);
    with_any(shared, id, |t| {
        let uuid = t.core().uuid;
        t.core_mut().read(tag);
        t.core_mut().uuid = uuid;
        t.read(shared, &who, tag);
        // (Its entity data can only be taken back by showing it anew.)
        shared.players.broadcast(frame(&RemoveEntities { entity_ids: vec![id] }));
        show(shared, t);
    })
    .is_some()
}

/// Gives one a tag or takes it off. Whether that changed anything.
pub fn tag(shared: &Shared, id: i32, tag: &str, add: bool) -> bool {
    with_any(shared, id, |t| {
        let c = t.core_mut();
        let mut tags = c.tags();
        let changed = crate::mobs::script::retag(&mut tags, tag, add);
        if changed {
            c.more.retain(|(k, _)| k != "Tags");
            if !tags.is_empty() {
                c.more.push(("Tags".to_owned(), Tag::List(tags.into_iter().map(Tag::String).collect())));
            }
        }
        changed
    })
    .unwrap_or(false)
}

pub fn move_to(shared: &Shared, id: i32, to: V3, rot: Option<(f32, f32)>) -> bool {
    with_any(shared, id, |t| {
        let c = t.core_mut();
        (c.pos, c.on_ground, c.fall) = (to, false, 0.0);
        c.rot = rot.unwrap_or(c.rot);
        // (Its game may be showing it nowhere near.)
        c.told.0 = to;
        shared.players.broadcast(frame(&EntityPositionSync { entity_id: id, x: to.0, y: to.1, z: to.2, yaw: c.rot.0, pitch: c.rot.1, head_yaw: 0.0, on_ground: false }));
    })
    .is_some()
}

/// Runs `f` on every one of them.
pub fn each(shared: &Shared, f: &mut dyn FnMut(&mut dyn Thing)) {
    for keeper in keepers(shared) {
        keeper.each(&mut |t| {
            f(t);
            true
        });
    }
}

/// Moves one into another world with all it holds, under the same entity id. `None` if it is
/// not here.
pub fn hand_over(here: &Shared, there: &Shared, id: i32, to: V3, turned: bool) -> Option<i32> {
    let mut tag = nbt_of(here, id)?;
    let (kind, (vx, vy, vz), rot) = with(here, id, |t| (t.kind(), t.core().vel, t.core().rot))?;
    here.vehicles.clear_out(here, id);
    dismiss(here, id);
    if let Tag::Compound(f) = &mut tag {
        f.retain(|(k, _)| !matches!(k.as_str(), "Pos" | "Motion" | "Rotation" | "leash" | "OnGround" | "fall_distance"));
        let doubles = |(x, y, z): V3| Tag::List(vec![Tag::Double(x), Tag::Double(y), Tag::Double(z)]);
        f.push(("Pos".to_owned(), doubles(to)));
        f.push(("Motion".to_owned(), doubles(if turned { (-vz, vy, vx) } else { (vx, vy, vz) })));
        f.push(("Rotation".to_owned(), Tag::List(vec![Tag::Float(rot.0 + if turned { 90.0 } else { 0.0 }), Tag::Float(rot.1)])));
    }
    there.keep.load(there);
    make_as(there, kind, id, to, &tag)
}

/// Takes one away.
pub fn remove(shared: &Shared, id: i32) -> bool {
    taken(shared, id, keepers(shared))
}

/// The same for all that commands reach.
pub fn dismiss(shared: &Shared, id: i32) -> bool {
    taken(shared, id, all_keepers(shared))
}

fn taken<'a>(shared: &Shared, id: i32, from: impl IntoIterator<Item = &'a dyn Keeper>) -> bool {
    let gone = from.into_iter().any(|k| k.take(shared, id));
    if gone {
        shared.players.broadcast(frame(&RemoveEntities { entity_ids: vec![id] }));
    }
    gone
}

/// All of them, for whoever may have come near.
pub fn looked_at(shared: &Shared, look: &mut crate::sight::Look) {
    for keeper in all_keepers(shared) {
        keeper.each(&mut |t| {
            let (id, pos, riders) = (t.core().id, t.core().pos, t.riders());
            // (With a player in it, it is seen as far as they are.)
            let far = crate::sight::far(if riders.iter().any(|r| look.player(*r)) { "player" } else { t.kind() });
            look.at(id, far, (pos.0, pos.2), &mut |out| t.show(out));
            if !riders.is_empty() {
                look.on(id, &riders);
            }
            true
        });
    }
}

/// What a player who arrives is shown.
pub fn join_packets(shared: &Shared, out: &mut Vec<u8>) {
    for keeper in keepers(shared) {
        keeper.each(&mut |t| {
            t.show(out);
            true
        });
    }
    // Leads whose other end is one of these.
    shared.mobs.lead_packets(&shared.players, &shared.vehicles.boats(), out);
}

/// Everybody's entity id for now and their id for good. (Asked for before a list is held:
/// creatures shoot while theirs is.)
pub struct Names {
    players: Vec<(i32, Uuid)>,
    creatures: Vec<(i32, Uuid)>,
}

impl Names {
    pub fn nobody() -> Self {
        Self { players: Vec::new(), creatures: Vec::new() }
    }

    pub fn now(shared: &Shared) -> Self {
        Self { players: shared.players.names_now(), creatures: shared.mobs.names_now() }
    }

    pub fn uuid(&self, id: i32) -> Option<Uuid> {
        self.players.iter().chain(&self.creatures).find(|n| id != 0 && n.0 == id).map(|n| n.1)
    }

    pub fn id(&self, uuid: Uuid) -> Option<i32> {
        self.players.iter().chain(&self.creatures).find(|n| n.1 == uuid).map(|n| n.0)
    }

    pub fn player(&self, id: i32) -> Option<Uuid> {
        self.players.iter().find(|n| n.0 == id).map(|n| n.1)
    }

    /// The `Owner` field: somebody's entity id (0 if they are not about), and their id for good.
    pub fn owner(&self, t: &Tag, key: &str) -> (i32, Option<Uuid>) {
        let uuid = t.get(key).and_then(uuid_of);
        (uuid.and_then(|u| self.id(u)).unwrap_or(0), uuid)
    }
}

pub fn double(t: &Tag, key: &str) -> Option<f64> {
    t.get(key).and_then(number).filter(|n| n.is_finite())
}

pub fn int(t: &Tag, key: &str) -> Option<i32> {
    double(t, key).map(|n| n as i64 as i32)
}

pub fn yes(t: &Tag, key: &str) -> bool {
    double(t, key).is_some_and(|n| n != 0.0)
}

/// A block state as entity data.
pub fn block_entry(at: u8, state: u16) -> DataEntry {
    let mut bytes = Vec::new();
    titan_protocol::WriteExt::write_varint(&mut bytes, i32::from(state));
    DataEntry::Raw(at, serial::BLOCK, bytes)
}

/// An item in a field, as raw bytes; an empty hand if there is none.
pub fn item(t: &Tag, key: &str) -> Option<Vec<u8>> {
    t.get(key).and_then(crate::playerdata::item_from_tag).filter(|s| crate::container::item_of(s).is_some())
}

pub fn item_field(f: &mut Fields, key: &str, stack: &[u8]) {
    if crate::container::item_of(stack).is_none() {
        return;
    }
    if let Some(Tag::Compound(mut item)) = crate::playerdata::item_tag(0, stack) {
        item.retain(|(k, _)| k != "Slot");
        f.push((key.to_owned(), Tag::Compound(item)));
    }
}

/// Takes out what Titan keeps for itself.
fn without_ours(t: &mut Tag) {
    match t {
        Tag::Compound(f) => {
            f.retain(|(k, _)| !k.starts_with("titan_"));
            f.iter_mut().for_each(|(_, v)| without_ours(v));
        }
        Tag::List(l) => l.iter_mut().for_each(without_ours),
        _ => {}
    }
}

/// An explosion throws them back from it, and does its harm (items and experience are gone,
/// carts and boats knocked to pieces). `amount` gives, for a body at a place with its eyes so
/// high and so big, how it is thrown and what it takes.
pub fn blown(shared: &Shared, amount: &dyn Fn(V3, f64, f64, f64) -> Option<(f32, V3)>, hurts: bool) {
    let mut gone = Vec::new();
    for keeper in keepers(shared) {
        let (mut broken, mut wrecked) = (Vec::new(), Vec::new());
        keeper.each(&mut |t| {
            let (kind, (w, h)) = (t.kind(), t.size());
            let Some((damage, thrown)) = amount(t.core().pos, if kind == "tnt" { 0.0 } else { h * 0.85 }, w, h) else { return true };
            if hurts && matches!(kind, "item" | "experience_orb") && !t.core().flag("Invulnerable") && t.breaks(damage) {
                broken.push(t.core().id);
                return true;
            }
            if hurts && crate::vehicles::is_vehicle(kind) && !t.core().flag("Invulnerable") {
                wrecked.push((t.core().id, damage));
            }
            if t.riders().is_empty() && (hurts || kind != "item") {
                let c = t.core_mut();
                c.vel = (c.vel.0 + thrown.0, c.vel.1 + thrown.1, c.vel.2 + thrown.2);
                c.on_ground = false;
                c.tell(shared);
            }
            true
        });
        for id in broken {
            keeper.take(shared, id);
            gone.push(id);
        }
        for (id, damage) in wrecked {
            shared.vehicles.hurt(shared, id, damage, crate::vehicles::Hurt::Blast);
        }
    }
    if !gone.is_empty() {
        shared.players.broadcast(frame(&RemoveEntities { entity_ids: gone }));
    }
}

// ---- keeping them ----

/// Where a dimension's loose things are kept, and whether they have been read.
#[derive(Default)]
pub struct Keep {
    folder: Mutex<Option<std::path::PathBuf>>,
    loaded: OnceLock<()>,
    /// Whether there was anything last time, so an empty list is only written once.
    any: AtomicBool,
}

impl Keep {
    pub fn set_folder(&self, dir: &std::path::Path) {
        *self.folder.lock().unwrap_or_else(|e| e.into_inner()) = Some(dir.to_owned());
    }

    /// Reads them back, the first time round: from `things.dat`; or in a world that has none,
    /// from the `entities` files of the game or Paper and the `vehicles.txt` of an older Titan.
    pub fn load(&self, shared: &Shared) {
        self.loaded.get_or_init(|| {
            let Some(dir) = self.folder.lock().unwrap_or_else(|e| e.into_inner()).clone() else { return };
            if let Ok(bytes) = std::fs::read(dir.join("things.dat")) {
                self.any.store(true, Ordering::Relaxed);
                match crate::nbt::ungzip(&bytes).and_then(|b| crate::nbt::read_root(&b)) {
                    Ok(root) => root.get("Things").and_then(Tag::as_list).unwrap_or(&[]).iter().for_each(|t| take_in(shared, t)),
                    Err(err) => {
                        tracing::warn!(%err, "could not read things.dat; it is kept as things.dat.bad");
                        let _ = std::fs::rename(dir.join("things.dat"), dir.join("things.dat.bad"));
                    }
                }
                return;
            }
            let old = std::fs::read_to_string(dir.join("vehicles.txt")).ok();
            shared.vehicles.read_old(shared, old.as_deref().unwrap_or_default());
            for entry in std::fs::read_dir(crate::layout::land(&dir).join("entities")).into_iter().flatten().flatten() {
                if !entry.file_name().to_string_lossy().ends_with(".mca") {
                    continue;
                }
                let Ok(bytes) = std::fs::read(entry.path()) else { continue };
                for chunk in crate::anvil::decode_tag_region(&bytes) {
                    for t in chunk.get("Entities").and_then(Tag::as_list).unwrap_or(&[]) {
                        take_in(shared, t);
                    }
                }
            }
        });
    }

    pub fn save(&self, shared: &Shared) {
        if self.loaded.get().is_none() {
            return;
        }
        let Some(dir) = self.folder.lock().unwrap_or_else(|e| e.into_inner()).clone() else { return };
        let all: Vec<Tag> = written(shared).into_iter().map(|(_, t)| t).collect();
        if !self.any.swap(!all.is_empty(), Ordering::Relaxed) && all.is_empty() && !dir.join("vehicles.txt").exists() {
            return;
        }
        let bytes = crate::nbt::gzip(&crate::nbt::write_root(&compound([("Things", Tag::List(all))])));
        let (path, new) = (dir.join("things.dat"), dir.join("things.dat.tmp"));
        match std::fs::write(&new, bytes).and_then(|()| std::fs::rename(&new, &path)) {
            // (An older Titan's list, taken in and kept here from now on.)
            Ok(()) => drop(std::fs::remove_file(dir.join("vehicles.txt"))),
            Err(err) => tracing::warn!(%err, "could not save dropped items, projectiles and vehicles"),
        }
    }
}

/// Gives a new one all that was written down of it. (For those that belong to nobody.)
pub fn made_of(shared: &Shared, t: &mut dyn Thing, tag: &Tag) {
    t.core_mut().read(tag);
    t.read(shared, &Names::nobody(), tag);
}

/// Puts back one that was written down. (The dragon and crystals see to themselves.)
fn take_in(shared: &Shared, t: &Tag) {
    let kind = t.get("id").and_then(Tag::as_str).and_then(|n| named(n.trim_start_matches("minecraft:")));
    let Some(kind) = kind.filter(|k| !matches!(*k, "ender_dragon" | "end_crystal" | "leash_knot" | "evoker_fangs")) else { return };
    if t.get("Pos").and_then(Tag::as_list).is_none_or(|p| p.len() != 3) {
        return;
    }
    make(shared, kind, (0.0, 0.0, 0.0), t);
}

/// Every one with its chunk, as Titan keeps them.
fn written(shared: &Shared) -> Vec<((i32, i32), Tag)> {
    let who = Names::now(shared);
    // (Not while arrows and rockets are out of their lists, being moved.)
    let _still = shared.flight.lock().unwrap_or_else(|e| e.into_inner());
    let mut out = Vec::new();
    for keeper in keepers(shared) {
        keeper.each(&mut |t| {
            let c = t.core();
            let mut f = c.write(t.kind());
            t.write(shared, &who, &mut f);
            out.push(((c.cell().0 >> 4, c.cell().2 >> 4), Tag::Compound(f)));
            true
        });
    }
    out
}

/// One of them alone, to be put back later: as Titan keeps it, but for who rides it and the
/// number of its store, which are not to be again.
pub fn whole(shared: &Shared, who: &Names, t: &dyn Thing) -> Tag {
    let mut f = t.core().write(t.kind());
    t.write(shared, who, &mut f);
    f.retain(|(k, _)| !matches!(k.as_str(), "titan_store" | "titan_riders"));
    Tag::Compound(f)
}

/// The same as the game keeps them.
pub fn for_the_game(shared: &Shared) -> Vec<((i32, i32), Tag)> {
    let mut all = written(shared);
    all.iter_mut().for_each(|(_, t)| without_ours(t));
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flat() -> Shared {
        let config = crate::config::Config { world_dir: std::path::PathBuf::new(), world_type: "flat".into(), ..Default::default() };
        Shared::new(config, crate::state::PlayTiming::default()).unwrap()
    }

    /// Every kind can be made, found, tagged, changed, written, moved and taken away.
    #[test]
    fn every_kind_answers_to_commands() {
        let shared = flat();
        let item = crate::script::snbt::parse("{Item:{id:\"minecraft:stone\",count:3},Tags:[\"first\"]}").unwrap();
        // (A knot is always in the middle of its block.)
        for (kind, number) in KINDS.iter().filter(|k| k.0 != "leash_knot") {
            let id = summon(&shared, kind, (4.5, -40.0, 4.5), &item).unwrap_or_else(|| panic!("{kind} is not made"));
            let it = seen_one(&shared, id).unwrap();
            assert_eq!((it.kind, it.tags.as_slice(), it.pos), (*kind, &["first".to_owned()][..], (4.5, -40.0, 4.5)));
            assert_eq!(type_id(kind), *number);
            assert!(tag(&shared, id, "second", true) && tag(&shared, id, "first", false) && !tag(&shared, id, "first", false));
            let mut nbt = nbt_of(&shared, id).unwrap();
            crate::script::snbt::merge(&mut nbt, &crate::script::snbt::parse("{CustomName:\"Pat\",Motion:[0d,1d,0d]}").unwrap());
            assert!(set_nbt(&shared, id, &nbt), "{kind}");
            assert!(move_to(&shared, id, (5.5, -41.0, 4.5), Some((90.0, 0.0))));
            let it = seen_one(&shared, id).unwrap();
            assert_eq!((it.name.as_deref(), it.tags.as_slice(), it.pos), (Some("Pat"), &["second".to_owned()][..], (5.5, -41.0, 4.5)), "{kind}");
            assert_eq!(seen(&shared).len(), 1);
            assert!(dismiss(&shared, id) && !dismiss(&shared, id), "{kind}");
        }
    }

    #[test]
    fn they_are_kept_over_a_restart() {
        let dir = std::env::temp_dir().join(format!("titan-things-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let shared = flat();
        shared.keep.set_folder(&dir);
        let parse = |t: &str| crate::script::snbt::parse(t).unwrap();
        let made = [
            ("item", "{Item:{id:\"minecraft:diamond\",count:2},Age:100s}"),
            ("experience_orb", "{Value:7s}"),
            ("tnt", "{fuse:33s}"),
            ("falling_block", "{BlockState:{Name:\"minecraft:anvil\"},Time:5}"),
            ("arrow", "{pickup:1b,damage:4d,inGround:0b}"),
            ("firework_rocket", "{LifeTime:60,Life:3}"),
            ("chest_minecart", "{Items:[{Slot:4b,id:\"minecraft:apple\",count:9}]}"),
            ("snowball", "{}"),
            ("ice_ball", "{}"),
        ];
        for (kind, nbt) in made {
            summon(&shared, named(kind).unwrap(), (4.5, -40.0, 4.5), &parse(nbt)).unwrap();
        }
        let before: Vec<Tag> = seen(&shared).iter().map(|s| nbt_of(&shared, s.id).unwrap()).collect();
        shared.keep.save(&shared);
        let again = flat();
        again.keep.set_folder(&dir);
        again.keep.load(&again);
        let mut after: Vec<Tag> = seen(&again).iter().map(|s| nbt_of(&again, s.id).unwrap()).collect();
        assert_eq!(after.len(), made.len());
        // (The same down to their ids for good.)
        after.sort_by_key(|t| format!("{:?}", t.get("UUID")));
        let mut before = before;
        before.sort_by_key(|t| format!("{:?}", t.get("UUID")));
        assert_eq!(before, after);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
