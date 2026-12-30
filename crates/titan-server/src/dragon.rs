//! The fight with the ender dragon, in the end.
//!
//! When a player first comes to the end the dragon rises over the main island
//! and the crystals light on top of the obsidian spikes. The dragon circles
//! the island, spits balls of breath at players, and lands on the exit portal
//! to breathe on whoever is near; a crystal near it heals it. Hitting any part of it hurts it
//! (the head most), and a crystal that is hit blows up. Once it dies the exit
//! portal opens, the dragon egg is left on top of it, an end gateway forms,
//! and everyone in the end is given its experience. Whether it has been beaten
//! is kept in the end's folder as the game keeps it, and the dragon and the crystals beside it.

use std::path::PathBuf;
use std::sync::Mutex;

use titan_protocol::packets::play::{BossChange, BossEvent, DataEntry, DamageEvent, EntityEvent, EntityPositionSync, HurtAnimation, RemoveEntities, SetEntityData, Title};
use uuid::Uuid;

use crate::nbt::Tag;
use crate::players::frame;
use crate::state::Shared;
use crate::things::{self, Core, Fields, Keeper, Names, Thing, has_core};
use titan_protocol::WriteExt;

/// Where a living creature's health is in its entity data, and the dragon's phase.
const HEALTH: u8 = 9;
const PHASE: u8 = 16;
/// Where a crystal's beam is in its entity data, and the data type of that; its slab comes next.
const BEAM: u8 = 8;
const MAYBE_POSITION: i32 = 11;
const MAX_HEALTH: f32 = 200.0;
/// The boss bar's id: one fight, one bar.
const BAR: Uuid = Uuid::from_u128(0xD7A6_0000_0000_4000_8000_0000_0000_0001);
/// How long the dragon takes to die, in ticks.
const DEATH_TICKS: u32 = 200;
/// Its parts (head, neck, body, tail, wings) have the ids after its own.
const PARTS: i32 = 8;

/// What it is about (`EnderDragonPhase`).
#[derive(Clone, Copy, PartialEq, Debug)]
enum Phase {
    /// Round the island, from one point to the next.
    Holding,
    /// After a player, to spit a ball of breath at them.
    Strafing(Uuid),
    Approach,
    Landing,
    Takeoff,
    /// On the portal: breathing, looking round, and roaring before it breathes.
    Flaming,
    Scanning,
    Roaring,
    /// Straight at where a player was.
    Charging,
    Dying,
    /// Where it is, as one a command or an egg made stays.
    Hovering,
}

impl Phase {
    /// The number the client knows it by.
    fn number(self) -> i32 {
        match self {
            Phase::Holding => 0,
            Phase::Strafing(_) => 1,
            Phase::Approach => 2,
            Phase::Landing => 3,
            Phase::Takeoff => 4,
            Phase::Flaming => 5,
            Phase::Scanning => 6,
            Phase::Roaring => 7,
            Phase::Charging => 8,
            Phase::Dying => 9,
            Phase::Hovering => 10,
        }
    }

    /// The phase it goes on in, by the number it was kept as.
    fn kept(number: i32) -> Phase {
        match number {
            9 => Phase::Dying,
            2 => Phase::Approach,
            3 => Phase::Landing,
            4 => Phase::Takeoff,
            5..=7 => Phase::Scanning,
            10 => Phase::Hovering,
            _ => Phase::Holding,
        }
    }

    fn sits(self) -> bool {
        matches!(self, Phase::Flaming | Phase::Scanning | Phase::Roaring | Phase::Hovering)
    }
}

type V3 = (f64, f64, f64);

struct Dragon {
    core: Core,
    /// Whether it is the one the fight is about, with a bar over it.
    fights: bool,
    /// It does nothing (`NoAI`).
    still: bool,
    /// How fast it turns.
    turn: f32,
    health: f32,
    phase: Phase,
    /// Ticks in the phase, and in the last of dying.
    clock: u32,
    fading: u32,
    /// Where it flies to.
    goal: Option<V3>,
    clockwise: bool,
    /// How ready it is to spit; how often it has breathed since it landed, how much it was hurt
    /// there, and the cloud it breathed.
    ready: u32,
    flames: u8,
    sat_through: f32,
    breath: Option<i32>,
    /// The crystal that heals it.
    crystal: Option<i32>,
    /// Ticks since it was hurt in which it does no harm.
    sore: u32,
}

impl Dragon {
    fn new(shared: &Shared, pos: V3) -> Dragon {
        let id = shared.reserve_entity_ids(1 + PARTS);
        Dragon { core: Core::with_id(id, pos, (0.0, 0.0, 0.0)), fights: true, still: false, turn: 0.0, health: MAX_HEALTH, phase: Phase::Holding, clock: 0, fading: 0, goal: None, clockwise: false, ready: 0, flames: 0, sat_through: 0.0, breath: None, crystal: None, sore: 0 }
    }

    /// Which way it faces. (Its model faces the other way to other creatures'.)
    fn ahead(&self) -> (f64, f64) {
        let (sin, cos) = f64::from(self.rot.0).to_radians().sin_cos();
        (sin, -cos)
    }

    /// Its parts: how much further on their ids are, where they are, and how wide and high.
    fn parts(&self) -> [(i32, V3, f64, f64); 8] {
        let (x, z) = self.ahead();
        let low = if self.phase.sits() { -1.0 } else { 0.0 };
        let on = |far: f64, side: f64, up: f64| (self.pos.0 + x * far - z * side, self.pos.1 + up, self.pos.2 + z * far + x * side);
        [
            (1, on(6.5, 0.0, low), 1.0, 1.0),
            (2, on(5.5, 0.0, low), 3.0, 3.0),
            (3, on(0.5, 0.0, 0.0), 5.0, 3.0),
            (4, on(-3.5, 0.0, 1.5), 2.0, 2.0),
            (5, on(-5.5, 0.0, 1.5), 2.0, 2.0),
            (6, on(-7.5, 0.0, 1.5), 2.0, 2.0),
            (7, on(0.0, 4.5, 2.0), 4.0, 2.0),
            (8, on(0.0, -4.5, 2.0), 4.0, 2.0),
        ]
    }

    /// One tick of it. True once it has died away.
    fn turn(&mut self, shared: &Shared, crystals: &[Crystal], targets: &[(Uuid, V3)], perch: Option<V3>, rng: &mut u64, ticks: i64) -> bool {
        let d = self;
        if d.still && d.phase != Phase::Dying {
            return false;
        }
        think(shared, d, crystals.len(), targets, perch, rng);
        let walled = d.fading == 0 && breaks_through(shared, d, rng);
        if d.fading > 0 {
            d.pos.1 += 0.1;
        } else {
            d.fly(walled);
        }
        if d.phase != Phase::Dying {
            // The crystal nearest it heals it, a point every half second.
            if roll(rng) < 0.1 {
                let near = |c: &&Crystal| (c.pos.0 - d.pos.0).abs() < 41.0 && (c.pos.2 - d.pos.2).abs() < 41.0 && (-34.0..40.0).contains(&(c.pos.1 - d.pos.1));
                d.crystal = crystals.iter().filter(near).min_by(|a, b| away2(a.pos, d.pos).total_cmp(&away2(b.pos, d.pos))).map(|c| c.id);
            }
            if d.crystal.is_some_and(|id| crystals.iter().any(|c| c.id == id)) && ticks % 10 == 0 && d.health < MAX_HEALTH {
                d.health = (d.health + 1.0).min(MAX_HEALTH);
                show_health(shared, d);
            }
            d.sore = d.sore.saturating_sub(1);
            if d.sore == 0 {
                batter(shared, d, targets);
            }
        }
        shared.players.broadcast(frame(&EntityPositionSync { entity_id: d.id, x: d.pos.0, y: d.pos.1, z: d.pos.2, yaw: d.rot.0, pitch: 0.0, head_yaw: d.rot.0, on_ground: false }));
        // How fast it goes sets how fast its wings beat in players' games: never told, they beat
        // as if it stood still, a dozen times too fast.
        shared.players.broadcast(frame(&titan_protocol::packets::play::SetEntityMotion { entity_id: d.id, velocity: d.vel }));
        if d.fading > 0 {
            // It breaks up in bursts of light: big ones at the end.
            if d.fading % 10 == 0 {
                let spread = (8.0 * roll(rng) - 4.0, 4.0 * roll(rng) - 2.0, 8.0 * roll(rng) - 4.0);
                let kind = if d.fading > DEATH_TICKS - 20 { "explosion_emitter" } else { "explosion" };
                crate::particles::show(shared, kind, (d.pos.0 + spread.0, d.pos.1 + 2.0 + spread.1, d.pos.2 + spread.2), (0.0, 0.0, 0.0), 0.0, 1);
            }
            d.fading += 1;
            return d.fading > DEATH_TICKS;
        }
        false
    }

    /// It breathes no more.
    fn rests(&mut self, shared: &Shared) {
        if let Some(cloud) = self.breath.take() {
            shared.clouds.remove(shared, cloud);
        }
    }

    fn turn_to(&mut self, shared: &Shared, phase: Phase) {
        if self.phase == Phase::Dying {
            return;
        }
        if self.phase == Phase::Flaming && phase != Phase::Flaming {
            self.rests(shared);
        }
        (self.phase, self.clock, self.goal, self.ready) = (phase, 0, None, 0);
        shared.players.broadcast(frame(&SetEntityData { entity_id: self.id, entries: vec![DataEntry::Int(PHASE, phase.number())] }));
    }

    /// The nearest of the points it flies between: twelve far out while crystals stand, eight nearer after.
    fn next_point(&mut self, shared: &Shared, crystals: usize, rng: &mut u64) -> V3 {
        let (count, far, up) = if crystals > 0 { (12, 60.0, 5) } else { (8, 40.0, 15) };
        let place = |i: i32| {
            let a = f64::from(i) * std::f64::consts::TAU / f64::from(count);
            (a.cos() * far, a.sin() * far)
        };
        let near = |i: &i32| (place(*i).0 - self.pos.0).powi(2) + (place(*i).1 - self.pos.2).powi(2);
        let mut to = (0..count).min_by(|a, b| near(a).total_cmp(&near(b))).unwrap_or(0);
        if roll(rng) < 0.125 {
            self.clockwise = !self.clockwise;
            to += count / 2;
        }
        to += if self.clockwise { 1 } else { -1 };
        let (x, z) = place(to.rem_euclid(count));
        let ground = top_at(shared, x.floor() as i32, z.floor() as i32).map_or(73, |y| (y + 1 + up).max(73));
        (x, f64::from(ground) + roll(rng) * 20.0, z)
    }

    /// Flies towards its goal (`EnderDragon.aiStep`).
    fn fly(&mut self, walled: bool) {
        let Some(goal) = self.goal else { return };
        let (climb, eager) = match self.phase {
            Phase::Landing => (1.5, true),
            Phase::Charging | Phase::Dying => (3.0, false),
            Phase::Hovering => (1.0, false),
            _ => (0.6, false),
        };
        let d = (goal.0 - self.pos.0, goal.1 - self.pos.1, goal.2 - self.pos.2);
        let far2 = d.0 * d.0 + d.1 * d.1 + d.2 * d.2;
        let flat = d.0.hypot(d.2);
        self.vel.1 += if flat > 0.0 { (d.1 / flat).clamp(-climb, climb) } else { d.1 } * 0.1;
        let long = far2.sqrt().max(1.0e-6);
        let unit = |v: V3| {
            let l = (v.0 * v.0 + v.1 * v.1 + v.2 * v.2).sqrt();
            if l < 1.0e-5 { (0.0, 0.0, 0.0) } else { (v.0 / l, v.1 / l, v.2 / l) }
        };
        let dot3 = |a: V3, b: V3| a.0 * b.0 + a.1 * b.1 + a.2 * b.2;
        let ahead = self.ahead();
        let dir = unit((ahead.0, self.vel.1, ahead.1));
        let dot = ((dot3(dir, (d.0 / long, d.1 / long, d.2 / long)) + 0.5) / 1.5).max(0.0);
        if d.0.abs() > 1.0e-5 || d.2.abs() > 1.0e-5 {
            let speed = self.vel.0.hypot(self.vel.2) + 1.0;
            let most = speed.min(40.0);
            let quick = if eager { most / speed } else { 0.7 / most / speed };
            let off = wrap(180.0 - d.0.atan2(d.2).to_degrees() as f32 - self.rot.0).clamp(-50.0, 50.0);
            self.turn = self.turn * 0.8 + off * quick as f32;
            self.rot.0 = wrap(self.rot.0 + self.turn * 0.1);
        }
        let span = 2.0 / (far2 + 1.0);
        let push = 0.06 * (dot * span + (1.0 - span));
        let ahead = self.ahead();
        self.vel = (self.vel.0 + ahead.0 * push, self.vel.1, self.vel.2 + ahead.1 * push);
        let pace = if walled { 0.8 } else { 1.0 };
        self.pos = (self.pos.0 + self.vel.0 * pace, self.pos.1 + self.vel.1 * pace, self.pos.2 + self.vel.2 * pace);
        let slide = 0.8 + 0.15 * (dot3(unit(self.vel), dir) + 1.0) / 2.0;
        self.vel = (self.vel.0 * slide, self.vel.1 * 0.91, self.vel.2 * slide);
    }
}

fn wrap(degrees: f32) -> f32 {
    (degrees + 180.0).rem_euclid(360.0) - 180.0
}

fn roll(rng: &mut u64) -> f64 {
    *rng ^= *rng << 13;
    *rng ^= *rng >> 7;
    *rng ^= *rng << 17;
    (*rng >> 11) as f64 / (1u64 << 53) as f64
}

fn away2(a: V3, b: V3) -> f64 {
    (a.0 - b.0).powi(2) + (a.1 - b.1).powi(2) + (a.2 - b.2).powi(2)
}

struct Crystal {
    core: Core,
    /// Where its beam goes, and whether it stands on its slab of bedrock.
    beam: Option<(i32, i32, i32)>,
    slab: bool,
}

has_core!(Dragon);
has_core!(Crystal);

fn id_tag(uuid: Uuid) -> Tag {
    let n = uuid.as_u128();
    Tag::IntArray(vec![(n >> 96) as i32, (n >> 64) as i32, (n >> 32) as i32, n as i32])
}

/// One as the game keeps it.
fn tag(shared: &Shared, t: &dyn Thing) -> Tag {
    // (Neither says whose it is.)
    things::whole(shared, &Names::nobody(), t)
}

impl Crystal {
    fn new(shared: &Shared, pos: V3) -> Self {
        Self { core: Core::new(shared, pos, (0.0, 0.0, 0.0)), beam: None, slab: true }
    }
}

impl Thing for Crystal {
    fn core(&self) -> &Core {
        &self.core
    }

    fn core_mut(&mut self) -> &mut Core {
        &mut self.core
    }

    fn kind(&self) -> &'static str {
        "end_crystal"
    }

    fn size(&self) -> (f64, f64) {
        (2.0, 2.0)
    }

    fn write(&self, _: &Shared, _: &Names, f: &mut Fields) {
        if let Some((x, y, z)) = self.beam {
            f.push(("beam_target".to_owned(), Tag::IntArray(vec![x, y, z])));
        }
        f.push(("ShowBottom".to_owned(), Tag::Byte(i8::from(self.slab))));
    }

    fn read(&mut self, _: &Shared, _: &Names, t: &Tag) {
        self.beam = match t.get("beam_target") {
            Some(Tag::IntArray(p)) if p.len() == 3 => Some((p[0], p[1], p[2])),
            Some(Tag::List(l)) if l.len() == 3 => l.iter().map(Tag::as_int).collect::<Option<Vec<i32>>>().map(|p| (p[0], p[1], p[2])),
            _ => None,
        };
        self.slab = t.get("ShowBottom").and_then(Tag::as_number).is_none_or(|n| n != 0.0);
    }

    fn looks(&self, out: &mut Vec<DataEntry>) -> u8 {
        if let Some((x, y, z)) = self.beam {
            let mut to = vec![1];
            to.write_i64(titan_protocol::packets::play::pack_position(x, y, z));
            out.push(DataEntry::Raw(BEAM, MAYBE_POSITION, to));
        }
        if !self.slab {
            out.push(DataEntry::Bool(BEAM + 1, false));
        }
        0
    }
}

impl Thing for Dragon {
    fn core(&self) -> &Core {
        &self.core
    }

    fn core_mut(&mut self) -> &mut Core {
        &mut self.core
    }

    fn kind(&self) -> &'static str {
        "ender_dragon"
    }

    fn size(&self) -> (f64, f64) {
        (16.0, 8.0)
    }

    fn write(&self, _: &Shared, _: &Names, f: &mut Fields) {
        f.push(("Health".to_owned(), Tag::Float(self.health)));
        f.push(("DragonPhase".to_owned(), Tag::Int(self.phase.number())));
        f.push(("DragonDeathTime".to_owned(), Tag::Int(self.fading as i32)));
        f.push(("SittingDamageReceived".to_owned(), Tag::Float(self.sat_through)));
        if self.still {
            f.push(("NoAI".to_owned(), Tag::Byte(1)));
        }
    }

    fn read(&mut self, _: &Shared, _: &Names, t: &Tag) {
        let number = |key: &str| t.get(key).and_then(Tag::as_number).filter(|n| n.is_finite());
        self.rot = (wrap(self.rot.0), 0.0);
        self.health = number("Health").map_or(MAX_HEALTH, |h| h as f32).clamp(1.0, MAX_HEALTH);
        self.fading = number("DragonDeathTime").map_or(0, |n| n as u32).min(DEATH_TICKS);
        self.sat_through = number("SittingDamageReceived").map_or(0.0, |n| n as f32);
        self.still = number("NoAI").is_some_and(|n| n != 0.0);
        if let Some(phase) = number("DragonPhase").map(|n| n as i32).filter(|n| *n != self.phase.number()) {
            (self.phase, self.clock, self.goal, self.ready) = (Phase::kept(phase), 0, None, 0);
        }
    }

    fn looks(&self, out: &mut Vec<DataEntry>) -> u8 {
        out.extend([DataEntry::Float(HEALTH, self.health), DataEntry::Int(PHASE, self.phase.number())]);
        0
    }
}

/// The four crystals on the rim of the exit portal, one each side, that call the dragon back.
fn callers(crystals: &[Crystal], top: i32) -> Option<[i32; 4]> {
    let rim = f64::from(top - 3 + 1);
    let on_side = |dx: f64, dz: f64| crystals.iter().find(|c| (c.pos.1 - rim).abs() < 0.5 && (c.pos.0 - 0.5 - dx * 3.0).abs() < 1.6 && (c.pos.2 - 0.5 - dz * 3.0).abs() < 1.6).map(|c| c.id);
    Some([on_side(1.0, 0.0)?, on_side(-1.0, 0.0)?, on_side(0.0, 1.0)?, on_side(0.0, -1.0)?])
}

#[derive(Default)]
struct State {
    loaded: bool,
    /// Whether the dragon and the crystals last left here are back.
    woken: bool,
    /// Whether the dragon is beaten now, and whether one ever was (only the first leaves its egg).
    killed: bool,
    before: bool,
    /// How many gateways the dragon's deaths have opened.
    gateways: u32,
    dragon: Option<Dragon>,
    /// Dragons that commands and eggs made, which no fight is about.
    loose: Vec<Dragon>,
    crystals: Vec<Crystal>,
    rng: u64,
    /// Ticks until a dragon called back by four crystals rises.
    respawn: u32,
}

impl State {
    fn dragons(&self) -> impl Iterator<Item = &Dragon> {
        self.dragon.iter().chain(&self.loose)
    }

    fn dragons_mut(&mut self) -> impl Iterator<Item = &mut Dragon> {
        self.dragon.iter_mut().chain(&mut self.loose)
    }
}

/// Dragons and crystals, for commands. (The fight's own comes first.)
impl Keeper for Fight {
    fn each(&self, f: &mut dyn FnMut(&mut dyn Thing) -> bool) {
        let mut state = self.state();
        let _ = state.dragons_mut().all(|d| f(d)) && state.crystals.iter_mut().all(|c| f(c));
    }

    fn take(&self, shared: &Shared, id: i32) -> bool {
        let mut state = self.state();
        let found = state.dragons_mut().find(|d| d.id == id).map(|d| {
            d.rests(shared);
            d.fights
        });
        if let Some(fights) = found {
            if fights {
                state.dragon = None;
                shared.players.broadcast(frame(&Fight::leave_packet()));
            }
            state.loose.retain(|d| d.id != id);
            return true;
        }
        state.crystals.iter().position(|c| c.id == id).map(|i| state.crystals.remove(i)).is_some()
    }

    fn make(&self, shared: &Shared, kind: &'static str, core: Core, set: &mut dyn FnMut(&mut dyn Thing) -> bool) -> bool {
        if !matches!(kind, "ender_dragon" | "end_crystal") {
            return false;
        }
        let mut state = self.state();
        self.load(&mut state);
        if kind == "end_crystal" {
            let mut c = Crystal { core, beam: None, slab: true };
            if set(&mut c) {
                state.crystals.push(c);
            }
        } else {
            let mut d = Dragon { fights: false, phase: Phase::Hovering, ..Dragon::new(shared, core.pos) };
            d.core = Core { id: d.id, ..core };
            if set(&mut d) {
                state.loose.push(d);
            }
        }
        true
    }
}

/// A turn of the dragons no fight is about.
fn loose(shared: &Shared, state: &mut State, ticks: i64) {
    if state.loose.is_empty() {
        return;
    }
    let targets = shared.players.targets();
    let perch = if shared.dim == 2 { podium_top(shared) } else { top_at(shared, 0, 0) }.map(|top| (0.5, f64::from(top) + 1.0, 0.5));
    let State { loose, crystals, rng, .. } = state;
    let mut gone = Vec::new();
    loose.retain_mut(|d| {
        let over = d.turn(shared, crystals, &targets, perch, rng, ticks);
        if over {
            shared.players.broadcast(frame(&EntityEvent { entity_id: d.id, event: 3 }));
            shared.orbs.drop_xp(shared, d.pos, 500);
            gone.push(d.id);
        }
        !over
    });
    if !gone.is_empty() {
        shared.players.broadcast(frame(&RemoveEntities { entity_ids: gone }));
    }
}

#[derive(Default)]
pub struct Fight {
    state: Mutex<State>,
    file: Mutex<Option<PathBuf>>,
    /// The world's seed, which the order of the gateways goes by.
    seed: Mutex<i64>,
    /// What the file of the dragon and the crystals last held.
    written: Mutex<Vec<u8>>,
}

/// Where a dimension's dragon and end crystals are kept, in its folder.
const BODIES: &str = "crystals.dat";

/// Where the fight is kept in the end's folder, as the game keeps it.
const FILE: &str = "data/minecraft/ender_dragon_fight.dat";

impl Fight {
    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Where the fight is kept (the end's folder of the world).
    /// (With the world's seed: the gateways are kept in the order that seed gives.)
    pub fn set_folder(&self, dir: PathBuf, seed: i64) {
        *self.seed.lock().unwrap_or_else(|e| e.into_inner()) = seed;
        *self.file.lock().unwrap_or_else(|e| e.into_inner()) = Some(dir.join(FILE));
    }

    /// Whether the dragon has been beaten (so the exit portal is open).
    pub fn beaten(&self) -> bool {
        let mut state = self.state();
        self.load(&mut state);
        state.killed
    }

    fn load(&self, state: &mut State) {
        if state.loaded {
            return;
        }
        state.loaded = true;
        state.rng = if cfg!(test) { 7 } else { std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(7, |d| d.as_nanos() as u64) | 1 };
        let Some(file) = self.file.lock().unwrap_or_else(|e| e.into_inner()).clone() else { return };
        // As the game keeps it (`EnderDragonFight`): whether a dragon was ever beaten, and
        // the gateways still to open, in the order they will.
        if let Some(data) = crate::nbt::read_data(&file) {
            let yes = |key: &str| data.get(key).and_then(crate::nbt::Tag::as_number).is_some_and(|n| n != 0.0);
            state.killed = yes("dragon_killed");
            state.before = state.killed || yes("previously_killed");
            let left = data.get("gateways").map(|list| match list {
                crate::nbt::Tag::List(l) => l.len(),
                crate::nbt::Tag::IntArray(l) => l.len(),
                _ => 0,
            });
            // (None left to open is also how the game keeps a fight that has opened none yet.)
            state.gateways = left.filter(|n| (1..=20).contains(n)).map_or(0, |n| 20 - n as u32);
            return;
        }
        // Titan's older `dragon.txt`, beside where the new file goes: read once.
        let Some(old) = file.parent().and_then(|d| d.parent()).and_then(|d| d.parent()).map(|d| d.join("dragon.txt")) else { return };
        let Ok(text) = std::fs::read_to_string(&old) else { return };
        for line in text.lines() {
            match line.split_once('=').map(|(k, v)| (k.trim(), v.trim())) {
                Some(("killed", v)) => state.killed = v == "true",
                Some(("gateways", v)) => state.gateways = v.parse().unwrap_or(0),
                _ => {}
            }
        }
        state.before = state.killed;
        self.save(state);
        if file.exists() {
            let _ = std::fs::remove_file(old);
        }
    }

    fn save(&self, state: &State) {
        let Some(file) = self.file.lock().unwrap_or_else(|e| e.into_inner()).clone() else { return };
        // The gateways still to open: the game's shuffled twenty, less those opened from the end of the list.
        let seed = *self.seed.lock().unwrap_or_else(|e| e.into_inner());
        let left: Vec<Tag> = gateway_order(seed).into_iter().take(20usize.saturating_sub(state.gateways as usize)).map(Tag::Int).collect();
        let mut data = vec![
            ("needs_state_scanning", Tag::Byte(0)),
            ("dragon_killed", Tag::Byte(i8::from(state.killed && state.dragon.is_none()))),
            ("previously_killed", Tag::Byte(i8::from(state.before))),
            ("respawn_time", Tag::Int(0)),
            ("gateways", Tag::List(left)),
        ];
        if let Some(dragon) = &state.dragon {
            data.push(("dragon_uuid", id_tag(dragon.uuid)));
        }
        let data = Tag::Compound(data.into_iter().map(|(k, v)| (k.to_owned(), v)).collect());
        if let Err(err) = crate::nbt::save_data(&file, data) {
            tracing::warn!(%err, "could not save the dragon fight");
        }
    }

    /// The dragon and the crystals, as the game keeps them among its creatures: the chunk, and what they are.
    pub fn for_the_game(&self, shared: &Shared) -> Vec<((i32, i32), Tag)> {
        let state = self.state();
        let chunk = |p: V3| (p.0.floor() as i32 >> 4, p.2.floor() as i32 >> 4);
        state.dragons().map(|d| (chunk(d.pos), tag(shared, d))).chain(state.crystals.iter().map(|c| (chunk(c.pos), tag(shared, c)))).collect()
    }

    /// Writes where the dragon and the crystals are, if that is not what was last written.
    pub fn save_bodies(&self, shared: &Shared, dir: &std::path::Path) -> std::io::Result<()> {
        let data = {
            let state = self.state();
            let file = dir.join(BODIES);
            if !state.woken || state.dragons().next().is_none() && state.crystals.is_empty() && !file.exists() {
                return Ok(());
            }
            let crystals = state.crystals.iter().map(|c| tag(shared, c)).collect();
            let mut data = vec![("respawn".to_owned(), Tag::Int(state.respawn as i32)), ("crystals".to_owned(), Tag::List(crystals))];
            data.extend(state.dragon.as_ref().map(|d| ("dragon".to_owned(), tag(shared, d))));
            if !state.loose.is_empty() {
                data.push(("loose".to_owned(), Tag::List(state.loose.iter().map(|d| tag(shared, d)).collect())));
            }
            Tag::Compound(data)
        };
        let bytes = crate::nbt::write_root(&data);
        let mut written = self.written.lock().unwrap_or_else(|e| e.into_inner());
        if *written != bytes {
            crate::nbt::save_data(&dir.join(BODIES), data)?;
            *written = bytes;
        }
        Ok(())
    }

    /// Brings back the dragon and the crystals that were here when the server stopped (or, in a
    /// world from the game or Paper, that are among its creatures).
    fn wake(&self, shared: &Shared, state: &mut State) {
        if state.woken {
            return;
        }
        state.woken = true;
        let Some(dir) = shared.folder() else { return };
        let (mut found, mut loose) = (Vec::new(), Vec::new());
        if let Some(data) = crate::nbt::read_data(&dir.join(BODIES)) {
            state.respawn = data.get("respawn").and_then(Tag::as_int).map_or(0, |n| n.clamp(0, 200) as u32);
            found.extend(data.get("dragon").cloned());
            loose.extend(data.get("loose").and_then(Tag::as_list).unwrap_or(&[]).iter().cloned());
            found.extend(data.get("crystals").and_then(Tag::as_list).unwrap_or(&[]).iter().cloned());
        } else if !dir.join("creatures.txt").exists() {
            for entry in std::fs::read_dir(crate::layout::land(&dir).join("entities")).into_iter().flatten().flatten() {
                if !entry.file_name().to_string_lossy().ends_with(".mca") {
                    continue;
                }
                let Ok(bytes) = std::fs::read(entry.path()) else { continue };
                for chunk in crate::anvil::decode_tag_region(&bytes) {
                    found.extend(chunk.get("Entities").and_then(Tag::as_list).unwrap_or(&[]).iter().filter(|t| t.get("id").and_then(Tag::as_str).is_some_and(|id| matches!(id, "minecraft:ender_dragon" | "minecraft:end_crystal"))).cloned());
                }
            }
        }
        for t in &found {
            if t.get("Pos").and_then(Tag::as_list).is_none_or(|p| p.len() != 3) {
                continue;
            }
            if t.get("id").and_then(Tag::as_str) == Some("minecraft:end_crystal") {
                let mut c = Crystal::new(shared, (0.0, 0.0, 0.0));
                things::made_of(shared, &mut c, t);
                shared.players.broadcast(shown(&c));
                state.crystals.push(c);
            } else if shared.dim == 2 && !state.killed && state.dragon.is_none() {
                let mut d = Dragon::new(shared, (0.0, 0.0, 0.0));
                things::made_of(shared, &mut d, t);
                rises(shared, &d);
                state.dragon = Some(d);
            } else {
                loose.push(t.clone());
            }
        }
        for t in &loose {
            let mut d = Dragon { fights: false, ..Dragon::new(shared, (0.0, 0.0, 0.0)) };
            things::made_of(shared, &mut d, t);
            rises(shared, &d);
            state.loose.push(d);
        }
    }

    /// What a player arriving in the end is shown: the dragon, its bar and the crystals.
    pub fn join_packets(&self, out: &mut Vec<u8>) -> Result<(), titan_protocol::ProtocolError> {
        let state = self.state();
        for d in state.dragons() {
            d.show(out);
            if d.fights {
                titan_protocol::encode_typed(out, &bar_add(d.health))?;
            }
        }
        for c in &state.crystals {
            c.show(out);
        }
        Ok(())
    }

    /// The bar is taken down for a player leaving the end.
    pub fn leave_packet() -> BossEvent {
        BossEvent { id: BAR, change: BossChange::Remove }
    }

    /// An end crystal put on obsidian or bedrock (with room over it). In the
    /// end, four on the rim of the exit portal, one each side, call the
    /// dragon back once it has been beaten. Returns whether it was put down.
    pub fn place_crystal(&self, shared: &Shared, on: (i32, i32, i32)) -> bool {
        let blocks = shared.world.blocks();
        let name = |p: (i32, i32, i32)| shared.world.block_at(p.0, p.1, p.2).map_or("", |s| blocks.name_of(s));
        if !matches!(name(on), "obsidian" | "bedrock") || !matches!(name((on.0, on.1 + 1, on.2)), "air" | "cave_air") || !matches!(name((on.0, on.1 + 2, on.2)), "air" | "cave_air") {
            return false;
        }
        let pos = (f64::from(on.0) + 0.5, f64::from(on.1 + 1), f64::from(on.2) + 0.5);
        let mut state = self.state();
        self.load(&mut state);
        if state.crystals.iter().any(|c| (c.pos.0 - pos.0).abs() < 1.0 && (c.pos.1 - pos.1).abs() < 1.0 && (c.pos.2 - pos.2).abs() < 1.0) {
            return false;
        }
        let c = Crystal::new(shared, pos);
        shared.players.broadcast(shown(&c));
        state.crystals.push(c);
        if shared.dim == 2 && state.killed && state.dragon.is_none() && state.respawn == 0 {
            if let Some(top) = podium_top(shared) {
                if callers(&state.crystals, top).is_some() {
                    // Called back: in ten seconds the crystals go, the way home shuts and the dragon rises.
                    state.respawn = 200;
                }
            }
        }
        true
    }

    /// `/kill` of a dragon or a crystal. (The one the fight is about is beaten with that.)
    pub fn slay(&self, shared: &Shared, id: i32) -> bool {
        let mut state = self.state();
        if state.dragon.as_ref().is_some_and(|d| d.id == id) {
            if let Some(d) = state.dragon.as_mut() {
                d.rests(shared);
            }
            finish(shared, &mut state, false);
            self.save(&state);
            return true;
        }
        if let Some(i) = state.crystals.iter().position(|c| c.id == id) {
            let crystal = state.crystals.remove(i);
            mourn(shared, &mut state, &crystal, None);
            return true;
        }
        drop(state);
        things::dismiss(shared, id)
    }

    pub fn tick(&self, shared: &Shared, ticks: i64) {
        let players = shared.players.positions();
        if shared.dim != 2 {
            // (Crystals stand in the other dimensions too, and dragons may be made there.)
            let mut state = self.state();
            self.load(&mut state);
            self.wake(shared, &mut state);
            if !players.is_empty() {
                loose(shared, &mut state, ticks);
            }
            return;
        }
        let mut state = self.state();
        self.load(&mut state);
        self.wake(shared, &mut state);
        if players.is_empty() {
            return;
        }
        // One of the four crystals that call it back is broken: it does not come.
        let four = if state.respawn > 0 { podium_top(shared).map(|top| callers(&state.crystals, top)) } else { None };
        if four.as_ref().is_some_and(Option::is_none) {
            state.respawn = 0;
        }
        if state.respawn > 0 {
            state.respawn -= 1;
            if state.respawn == 0 {
                // The four go, and those of the spikes, which are lit anew.
                let four = four.flatten().unwrap_or_default();
                let spikes = titan_worldgen::feature::end_spikes(shared.world.seed() as i64);
                let on_spike = |c: &Crystal| spikes.iter().any(|s| (c.pos.0 - f64::from(s.x)).abs() < 11.0 && (c.pos.2 - f64::from(s.z)).abs() < 11.0 && (c.pos.1 - f64::from(s.height)).abs() < 11.0);
                let (gone, left): (Vec<Crystal>, Vec<Crystal>) = std::mem::take(&mut state.crystals).into_iter().partition(|c| four.contains(&c.id) || on_spike(c));
                state.crystals = left;
                let gone: Vec<i32> = gone.into_iter().map(|c| c.id).collect();
                shared.players.broadcast(frame(&RemoveEntities { entity_ids: gone }));
                if let Some(top) = podium_top(shared) {
                    let floor = top - 3;
                    let edits: Vec<_> = (-2..=2i32).flat_map(|x| (-2..=2i32).map(move |z| (x, z))).filter(|&(x, z)| x * x + z * z < 7 && (x, z) != (0, 0)).map(|(x, z)| ((x, floor, z), 0u16)).collect();
                    shared.edit_many(&edits);
                    crate::explosion::explode(shared, (0.5, f64::from(top), 0.5), 0.0, crate::explosion::By::Block);
                }
                state.killed = false;
                begin(shared, &mut state);
                self.save(&state);
            }
        }
        if !state.killed && state.dragon.is_none() {
            // (Any dragon that is about already will do.)
            if state.loose.is_empty() {
                begin(shared, &mut state);
            } else {
                let mut d = state.loose.remove(0);
                d.fights = true;
                shared.players.broadcast(frame(&bar_add(d.health)));
                state.dragon = Some(d);
            }
        }
        loose(shared, &mut state, ticks);
        let State { dragon, crystals, rng, .. } = &mut *state;
        let Some(d) = dragon.as_mut() else { return };
        let targets = shared.players.targets();
        let perch = podium_top(shared).map(|top| (0.5, f64::from(top) + 1.0, 0.5));
        if d.turn(shared, crystals, &targets, perch, rng, ticks) {
            finish(shared, &mut state, true);
            self.save(&state);
        }
    }

    /// The bodies of the dragon's parts and the crystals, for what flies about to hit: their
    /// entity ids, where they are, and how wide and high.
    pub fn boxes(&self) -> Vec<(i32, V3, f64, f64)> {
        let state = self.state();
        let parts = state.dragons().filter(|d| d.phase != Phase::Dying).flat_map(|d| d.parts().map(|p| (d.id + p.0, p.1, p.2, p.3)));
        parts.chain(state.crystals.iter().map(|c| (c.id, c.pos, 2.0, 2.0))).collect()
    }

    /// Whether this is the dragon.
    pub fn is(&self, entity_id: i32) -> bool {
        entity_id != 0 && self.state().dragons().any(|d| d.id == entity_id)
    }

    /// Whether this is a dragon that is not yet dying, or a part of one.
    pub fn is_of_dragon(&self, id: i32) -> bool {
        self.state().dragons().any(|d| d.phase != Phase::Dying && (d.id..=d.id + PARTS).contains(&id))
    }

    /// Something hit one of [`Self::boxes`]. `None` if it is none of them, else whether it was hurt.
    pub fn shot(&self, shared: &Shared, entity_id: i32, by: Option<(Uuid, i32)>, damage: f32, arrow: bool) -> Option<bool> {
        let mut state = self.state();
        if let Some(i) = state.crystals.iter().position(|c| c.id == entity_id) {
            // A crystal that is hit blows up, wherever it is.
            let crystal = state.crystals.remove(i);
            mourn(shared, &mut state, &crystal, by);
            drop(state);
            crate::explosion::explode_by(shared, crystal.pos, 6.0, crate::explosion::By::Block, by);
            return Some(true);
        }
        let d = state.dragons_mut().find(|d| (d.id..=d.id + PARTS).contains(&entity_id) && d.phase != Phase::Dying)?;
        if d.flag("Invulnerable") {
            return Some(false);
        }
        // Arrows do nothing to it while it sits; and only players hurt it.
        if (arrow && d.phase.sits()) || by.is_none() {
            return Some(false);
        }
        Some(wound(shared, d, by, matches!(entity_id - d.id, 1 | 2), damage))
    }

    /// An explosion: `caught` says how hard it is on a body.
    pub fn blast(&self, shared: &Shared, caught: &dyn Fn(V3, f64, f64, f64) -> Option<f32>, by: Option<(Uuid, i32)>) {
        let mut state = self.state();
        // (Those it blows away do not go off themselves.)
        while let Some(i) = state.crystals.iter().position(|c| caught(c.pos, 1.7, 2.0, 2.0).is_some()) {
            let crystal = state.crystals.remove(i);
            mourn(shared, &mut state, &crystal, by);
        }
        for d in state.dragons_mut().filter(|d| d.phase != Phase::Dying && !d.flag("Invulnerable")) {
        let most = d.parts().into_iter().filter_map(|(part, at, width, height)| Some((part, caught(at, height * 0.85, width, height)?))).max_by(|a, b| a.1.total_cmp(&b.1));
        if let Some((part, damage)) = most {
            wound(shared, d, by, matches!(part, 1 | 2), damage);
        }
        }
    }

    /// A player hit `entity_id` (with `damage`, from `from`). Returns whether it
    /// was the dragon (any part of it) or a crystal.
    pub fn attack(&self, shared: &Shared, by: (Uuid, i32), from: V3, entity_id: i32, damage: f32) -> bool {
        let far = self.state().dragons().any(|d| (d.id..=d.id + PARTS).contains(&entity_id) && away2(d.pos, from) > 14.0 * 14.0);
        far || self.shot(shared, entity_id, Some(by), damage, false).is_some()
    }
}

/// What it does this tick (`doServerTick` of its phases).
fn think(shared: &Shared, d: &mut Dragon, crystals: usize, targets: &[(Uuid, V3)], perch: Option<V3>, rng: &mut u64) {
    d.clock += 1;
    let middle = perch.unwrap_or((0.5, 70.0, 0.5));
    let nearest = |to: V3| targets.iter().min_by(|a, b| away2(a.1, to).total_cmp(&away2(b.1, to)));
    let there = d.goal.map(|g| away2(g, d.pos));
    let arrived = there.is_none_or(|far| !(100.0..=22500.0).contains(&far));
    match d.phase {
        Phase::Holding if arrived => {
            if d.goal.is_some() {
                if perch.is_some() && roll(rng) * (crystals as f64 + 3.0) < 1.0 {
                    return d.turn_to(shared, Phase::Approach);
                }
                if let Some((who, at)) = nearest(middle)
                    && (roll(rng) * (away2(*at, middle) / 512.0 + 2.0).floor() < 1.0 || roll(rng) * (crystals as f64 + 2.0) < 1.0)
                {
                    return d.turn_to(shared, Phase::Strafing(*who));
                }
            }
            d.goal = Some(d.next_point(shared, crystals, rng));
        }
        Phase::Holding => {}
        Phase::Hovering => d.goal = d.goal.or(Some(d.pos)),
        Phase::Strafing(who) => {
            let Some((_, at)) = targets.iter().find(|t| t.0 == who) else { return d.turn_to(shared, Phase::Holding) };
            let far = (at.0 - d.pos.0).hypot(at.2 - d.pos.2);
            if d.clock == 1 || !arrived {
                d.goal = Some((at.0, at.1 + (0.4 + far / 80.0 - 1.0).min(10.0), at.2));
            } else {
                // Past them: round again.
                d.goal = Some(d.next_point(shared, crystals, rng));
            }
            let seen = away2(*at, d.pos) < 4096.0 && crate::mobs::in_sight(shared, (d.pos.0, d.pos.1 + 6.8, d.pos.2), (at.0, at.1 + 1.62, at.2));
            d.ready = if seen { d.ready + 1 } else { d.ready.saturating_sub(1) };
            let ahead = d.ahead();
            let off = ((ahead.0 * (at.0 - d.pos.0) + ahead.1 * (at.2 - d.pos.2)) / far.max(1.0e-6)).clamp(-1.0, 1.0).acos().to_degrees() + 0.5;
            if seen && d.ready >= 5 && off < 10.0 {
                let head = d.parts()[0].1;
                let from = (head.0 + ahead.0, head.1 + 1.0, head.2 + ahead.1);
                shared.players.broadcast_near(frame(&titan_protocol::packets::play::LevelEvent { event: 1017, pos: cell(d.pos), data: 0 }), cell(d.pos).0, cell(d.pos).2);
                shared.shots.fire(shared, crate::shots::Kind::Breath, d.id, from, (at.0, at.1 + 0.9, at.2), None);
                d.turn_to(shared, Phase::Holding);
            }
        }
        Phase::Approach => {
            // Over one of the near points first, then down.
            if d.goal.is_none() {
                let flat = d.pos.0.hypot(d.pos.2).max(0.1);
                d.goal = Some((d.pos.0 / flat * 20.0, middle.1 + 15.0 + roll(rng) * 10.0, d.pos.2 / flat * 20.0));
            } else if arrived {
                d.turn_to(shared, Phase::Landing);
            }
        }
        Phase::Landing => {
            d.goal = Some(middle);
            if away2(middle, d.pos) < 1.0 {
                (d.flames, d.vel) = (0, (0.0, 0.0, 0.0));
                d.turn_to(shared, Phase::Scanning);
            }
        }
        Phase::Takeoff => {
            if d.goal.is_none() {
                d.goal = Some(d.next_point(shared, crystals, rng));
            } else if away2(middle, d.pos) > 100.0 {
                d.turn_to(shared, Phase::Holding);
            }
        }
        Phase::Scanning => {
            let near = targets.iter().filter(|t| away2(t.1, d.pos) < 400.0 && (t.1.1 - d.pos.1).abs() <= 10.0).min_by(|a, b| away2(a.1, d.pos).total_cmp(&away2(b.1, d.pos)));
            if let Some((_, at)) = near {
                if d.clock > 25 {
                    return d.turn_to(shared, Phase::Roaring);
                }
                let head = d.parts()[0].1;
                let to = (at.0 - head.0, at.2 - head.2);
                let off = wrap(180.0 - to.0.atan2(to.1).to_degrees() as f32 - d.rot.0).clamp(-100.0, 100.0);
                let far = to.0.hypot(to.1) as f32 + 1.0;
                d.turn = d.turn * 0.8 + off * (0.7 / far.min(40.0) / far);
                d.rot.0 = wrap(d.rot.0 + d.turn);
            } else if d.clock >= 100 {
                match nearest(d.pos).filter(|t| away2(t.1, d.pos) < 22500.0) {
                    Some((_, at)) => {
                        d.turn_to(shared, Phase::Charging);
                        d.goal = Some(*at);
                    }
                    None => d.turn_to(shared, Phase::Takeoff),
                }
            }
        }
        Phase::Roaring => {
            if d.clock > 40 {
                d.turn_to(shared, Phase::Flaming);
                d.flames += 1;
            }
        }
        Phase::Flaming => {
            if d.clock >= 200 {
                d.turn_to(shared, if d.flames >= 4 { Phase::Takeoff } else { Phase::Scanning });
            } else if d.clock == 10 {
                // Its breath settles on the ground in front of its head.
                let (head, ahead) = (d.parts()[0].1, d.ahead());
                let at = (head.0 + ahead.0 * 2.5, head.1 + 0.5, head.2 + ahead.1 * 2.5);
                let c = cell(at);
                let open = |y: i32| shared.world.block_at_resident(c.0, y, c.2).is_none_or(|s| shared.world.blocks().is_air(s));
                let y = (0..=c.1).rev().find(|y| !open(*y)).unwrap_or(c.1);
                d.breath = Some(shared.clouds.breathe(shared, (at.0, f64::from(y + 1), at.2), d.id));
            }
        }
        Phase::Charging => {
            let gone = there.is_none_or(|far| !(100.0..=22500.0).contains(&far));
            if d.ready > 0 {
                d.ready += 1;
                if d.ready > 10 {
                    d.turn_to(shared, Phase::Holding);
                }
            } else if gone {
                d.ready = 1;
            }
        }
        Phase::Dying => {
            // It makes for the portal, and only there is it over.
            if d.fading == 0 {
                d.goal = Some(middle);
                let far = away2(middle, d.pos);
                if !(100.0..=22500.0).contains(&far) || d.clock > 1200 {
                    d.fading = 1;
                    d.health = 0.0;
                    show_health(shared, d);
                    shared.players.global_event(&shared.rules, 1028, cell(d.pos));
                }
            }
        }
    }
}

fn cell(p: V3) -> (i32, i32, i32) {
    (p.0.floor() as i32, p.1.floor() as i32, p.2.floor() as i32)
}

/// Its head bites and its wings throw whoever they touch (`EnderDragon.hurt`, `knockBack`).
fn batter(shared: &Shared, d: &Dragon, targets: &[(Uuid, V3)]) {
    let parts = d.parts();
    let touches = |(_, at, width, height): (i32, V3, f64, f64), more: (f64, f64), up: f64, p: V3| {
        let half = width / 2.0 + more.0 + 0.3;
        (p.0 - at.0).abs() < half && (p.2 - at.2).abs() < half && p.1 < at.1 + up + height + more.1 && p.1 + 1.8 > at.1 + up - more.1
    };
    for (who, p) in targets {
        if touches(parts[6], (4.0, 2.0), -2.0, *p) || touches(parts[7], (4.0, 2.0), -2.0, *p) {
            let (x, z) = (p.0 - parts[2].1.0, p.2 - parts[2].1.2);
            let far = (x * x + z * z).max(0.1);
            shared.players.fling(*who, (x / far * 4.0, 0.2, z / far * 4.0));
            if !d.phase.sits() {
                shared.players.hit_player(*who, shared.rules.monster_damage(5.0), d.id, (0.0, 0.0));
            }
        }
        if touches(parts[0], (1.0, 1.0), 0.0, *p) || touches(parts[1], (1.0, 1.0), 0.0, *p) {
            shared.players.hit_player(*who, shared.rules.monster_damage(10.0), d.id, (0.0, 0.0));
        }
    }
}

/// It goes through most of what is in its way, and leaves nothing of it
/// (`EnderDragon.checkWalls`). Returns whether something held.
fn breaks_through(shared: &Shared, d: &Dragon, rng: &mut u64) -> bool {
    let blocks = shared.world.blocks();
    let griefing = shared.rules.on(crate::gamerules::rule::MOB_GRIEFING);
    let (mut held, mut gone) = (false, Vec::new());
    for (_, at, width, height) in &d.parts()[..3] {
        let (low, high) = (cell((at.0 - width / 2.0, at.1, at.2 - width / 2.0)), cell((at.0 + width / 2.0, at.1 + height, at.2 + width / 2.0)));
        for x in low.0..=high.0 {
            for z in low.2..=high.2 {
                for y in low.1..=high.1 {
                    let Some(state) = shared.world.block_at_resident(x, y, z).filter(|s| !blocks.is_air(*s)) else { continue };
                    let name = blocks.name_of(state);
                    if crate::script::packs::in_tag("block", "dragon_transparent", name) {
                        continue;
                    }
                    if griefing && !crate::script::packs::in_tag("block", "dragon_immune", name) {
                        gone.push(((x, y, z), 0u16));
                    } else {
                        held = true;
                    }
                }
            }
        }
    }
    if !gone.is_empty() {
        gone.sort_unstable();
        gone.dedup();
        let at = gone[(roll(rng) * gone.len() as f64) as usize % gone.len()].0;
        shared.edit_many(&gone);
        shared.players.broadcast_near(frame(&titan_protocol::packets::play::LevelEvent { event: 2008, pos: at, data: 0 }), at.0, at.2);
    }
    held
}

/// Hurts the dragon: the head and neck take it all, the rest a quarter and a point.
fn wound(shared: &Shared, d: &mut Dragon, by: Option<(Uuid, i32)>, head: bool, damage: f32) -> bool {
    let damage = if head { damage } else { damage / 4.0 + damage.min(1.0) };
    if damage < 0.01 {
        return false;
    }
    d.health -= damage;
    d.sore = 10;
    let kind = crate::config_data::registry_entry_id("damage_type", if by.is_some() { "player_attack" } else { "explosion" }).unwrap_or(0);
    shared.players.broadcast(frame(&DamageEvent { entity_id: d.id, kind, attacker: by.map(|b| b.1) }));
    shared.players.broadcast(frame(&HurtAnimation { entity_id: d.id, yaw: 0.0 }));
    if d.health <= 0.0 {
        d.health = 1.0;
        d.turn_to(shared, Phase::Dying);
    } else if d.phase.sits() {
        // Hurt enough while it sits, it takes off.
        d.sat_through += damage;
        if d.sat_through > MAX_HEALTH / 4.0 {
            d.sat_through = 0.0;
            d.turn_to(shared, Phase::Takeoff);
        }
    }
    show_health(shared, d);
    true
}

/// A crystal is gone: it hurts the dragon it was healing, and a dragon that was only flying
/// round goes for whoever did it, or is nearest.
fn mourn(shared: &Shared, state: &mut State, crystal: &Crystal, by: Option<(Uuid, i32)>) {
    shared.players.broadcast(frame(&RemoveEntities { entity_ids: vec![crystal.id] }));
    let Some(d) = state.dragon.as_mut().filter(|d| d.phase != Phase::Dying) else { return };
    if d.crystal == Some(crystal.id) {
        d.crystal = None;
        wound(shared, d, by, true, 10.0);
    }
    let targets = shared.players.targets();
    let near = targets.iter().filter(|t| away2(t.1, crystal.pos) < 4096.0).min_by(|a, b| away2(a.1, crystal.pos).total_cmp(&away2(b.1, crystal.pos)));
    if d.phase == Phase::Holding
        && let Some(who) = by.map(|b| b.0).filter(|b| targets.iter().any(|t| t.0 == *b)).or(near.map(|t| t.0))
    {
        d.turn_to(shared, Phase::Strafing(who));
    }
}

/// The highest block over a spot.
fn top_at(shared: &Shared, x: i32, z: i32) -> Option<i32> {
    (0..128).rev().find(|&y| shared.world.block_at_resident(x, y, z).is_some_and(|s| !shared.world.blocks().is_air(s)))
}

fn bar_add(health: f32) -> BossEvent {
    BossEvent { id: BAR, change: BossChange::Add { title: Title::Key("entity.minecraft.ender_dragon".to_owned()), progress: health / MAX_HEALTH, color: 5, notches: 0, flags: 2 | 4 } }
}

fn shown(t: &dyn Thing) -> crate::players::Frame {
    let mut out = Vec::new();
    t.show(&mut out);
    out.into()
}

fn show_health(shared: &Shared, d: &Dragon) {
    shared.players.broadcast(frame(&SetEntityData { entity_id: d.id, entries: vec![DataEntry::Float(HEALTH, d.health)] }));
    if d.fights {
        shared.players.broadcast(frame(&BossEvent { id: BAR, change: BossChange::Progress(d.health / MAX_HEALTH) }));
    }
}

/// The top of the exit portal's pillar, if it is built.
fn podium_top(shared: &Shared) -> Option<i32> {
    (1..128).rev().find(|&y| shared.world.block_at_resident(0, y, 0).is_some_and(|s| shared.world.blocks().name_of(s) == "bedrock"))
}

/// Shows a dragon to everybody.
fn rises(shared: &Shared, d: &Dragon) {
    shared.players.broadcast(shown(d));
    if d.fights {
        shared.players.broadcast(frame(&bar_add(d.health)));
    }
}

/// The dragon rises over the island; the crystals light on the spikes.
fn begin(shared: &Shared, state: &mut State) {
    let d = Dragon::new(shared, (0.0, 128.0, 0.0));
    rises(shared, &d);
    state.dragon = Some(d);
    for spike in titan_worldgen::feature::end_spikes(shared.world.seed() as i64) {
        let pos = (f64::from(spike.x) + 0.5, f64::from(spike.height + 1), f64::from(spike.z) + 0.5);
        if !state.crystals.iter().any(|c| away2(c.pos, pos) < 4.0) {
            let c = Crystal::new(shared, pos);
            shared.players.broadcast(shown(&c));
            state.crystals.push(c);
        }
    }
}

/// The dragon is dead: it goes, the portal opens, the egg and a gateway appear,
/// and everyone near is given its experience (none if a command did it: `falls`).
fn finish(shared: &Shared, state: &mut State, falls: bool) {
    let Some(d) = state.dragon.take() else { return };
    shared.players.broadcast(frame(&EntityEvent { entity_id: d.id, event: 3 }));
    shared.players.broadcast(frame(&RemoveEntities { entity_ids: vec![d.id] }));
    shared.players.broadcast(frame(&BossEvent { id: BAR, change: BossChange::Remove }));
    let first = !state.before;
    // Its experience falls as orbs where it died.
    if falls {
        shared.orbs.drop_xp(shared, d.pos, if first { 12_000 } else { 500 });
    }
    (state.killed, state.before) = (true, true);
    let blocks = shared.world.blocks();
    if let Some(top) = podium_top(shared) {
        // The portal round the pillar's foot, and the egg on top.
        let floor = top - 3;
        let portal = blocks.state_of("end_portal").unwrap_or(0);
        let mut edits = Vec::new();
        for x in -2..=2i32 {
            for z in -2..=2i32 {
                if x * x + z * z < 7 && (x, z) != (0, 0) {
                    edits.push(((x, floor, z), portal));
                }
            }
        }
        if first {
            edits.push(((0, top + 1, 0), blocks.state_of("dragon_egg").unwrap_or(0)));
        }
        shared.edit_many(&edits);
    }
    // A gateway to the outer islands, at the next of the twenty places round the island.
    let spot = gateway_spot(shared.world.seed() as i64, state.gateways);
    state.gateways += 1;
    if let Some((x, y, z)) = spot {
        let (gateway, bedrock) = (blocks.state_of("end_gateway").unwrap_or(0), blocks.state_of("bedrock").unwrap_or(0));
        let mut edits = Vec::new();
        for dy in -2..=2i32 {
            for dx in -1..=1i32 {
                for dz in -1..=1i32 {
                    let block = match (dx, dy, dz) {
                        (0, 0, 0) => gateway,
                        (_, 0, _) => 0,
                        (0, -2 | 2, 0) => bedrock,
                        _ if dx != 0 && dz != 0 || dy.abs() == 2 => 0,
                        _ => bedrock,
                    };
                    edits.push(((x + dx, y + dy, z + dz), block));
                }
            }
        }
        shared.edit_many(&edits);
    }
}

/// Where the `n`th gateway forms: one of twenty places round the island, in
/// an order shuffled by the world's seed, as the game picks them.
/// The twenty gateways in the order the game keeps them for a world: the last is opened first.
fn gateway_order(seed: i64) -> Vec<i32> {
    let mut random = titan_worldgen::random::LegacyRandom::new(seed);
    let mut order: Vec<i32> = (0..20).collect();
    for i in (2..=order.len()).rev() {
        let swap_to = random.next_int_bounded(i as i32) as usize;
        order.swap(i - 1, swap_to);
    }
    order
}

pub fn gateway_spot(seed: i64, n: u32) -> Option<(i32, i32, i32)> {
    let order = gateway_order(seed);
    let index = *order.get(order.len().checked_sub(1 + n as usize)?)?;
    let angle = 2.0 * (-std::f64::consts::PI + 0.157_079_632_679_489_66 * f64::from(index));
    Some(((96.0 * angle.cos()).floor() as i32, 75, (96.0 * angle.sin()).floor() as i32))
}

/// Where an end gateway takes a player: from near the middle, out to the land
/// about a thousand blocks further the same way; from the outer islands, back
/// to the platform. Generates what it must, so it is for a blocking thread.
pub fn gateway_destination(end: &Shared, from: (f64, f64, f64)) -> (f64, f64, f64) {
    if let Some(told) = crate::portal::gateway_exit(end, from) {
        return told;
    }
    let flat = from.0.hypot(from.2);
    if flat > 500.0 {
        return crate::portal::end_arrival(end);
    }
    let (dx, dz) = if flat < 0.01 { (1.0, 0.0) } else { (from.0 / flat, from.2 / flat) };
    let blocks = end.world.blocks();
    let solid = |x: i32, y: i32, z: i32| end.world.block_at(x, y, z).is_some_and(|s| blocks.name_of(s) == "end_stone");
    for step in 0..16 {
        let reach = 1024.0 + f64::from(step) * 16.0;
        let (cx, cz) = ((dx * reach).floor() as i32, (dz * reach).floor() as i32);
        // The highest end stone round there with room over it.
        let mut best: Option<(i32, i32, i32)> = None;
        for x in cx - 5..=cx + 5 {
            for z in cz - 5..=cz + 5 {
                if let Some(y) = (1..120).rev().find(|&y| solid(x, y, z)) {
                    if best.is_none_or(|b| y > b.1) {
                        best = Some((x, y, z));
                    }
                }
            }
        }
        if let Some((x, y, z)) = best {
            return (f64::from(x) + 0.5, f64::from(y + 1), f64::from(z) + 0.5);
        }
    }
    // No land out there: a small island is made to stand on.
    let (x, z) = ((dx * 1024.0).floor() as i32, (dz * 1024.0).floor() as i32);
    let stone = blocks.state_of("end_stone").unwrap_or(0);
    let edits: Vec<_> = (-2..=2).flat_map(|a| (-2..=2).map(move |b| ((x + a, 74, z + b), stone))).collect();
    end.edit_many(&edits);
    (f64::from(x) + 0.5, 75.0, f64::from(z) + 0.5)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The gateways go round the island in the order the game picks.
#[test]
    fn the_fight_is_kept_as_the_game_keeps_it() {
        let dir = std::env::temp_dir().join(format!("titan-fight-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // One kept Titan's older way is read, written the game's way, and the old file taken away.
        std::fs::write(dir.join("dragon.txt"), "killed = true\ngateways = 3\n").unwrap();
        let fight = Fight::default();
        fight.set_folder(dir.clone(), 1234);
        assert!(fight.beaten());
        assert_eq!(fight.state().gateways, 3);
        assert!(dir.join(FILE).exists() && !dir.join("dragon.txt").exists());
        let data = crate::nbt::read_data(&dir.join(FILE)).unwrap();
        let flag = |key: &str| data.get(key).and_then(crate::nbt::Tag::as_number);
        assert_eq!((flag("previously_killed"), flag("dragon_killed"), flag("needs_state_scanning")), (Some(1.0), Some(1.0), Some(0.0)));
        // The seventeen gateways left, in the game's order for the seed: the next to open is the last of them.
        let left: Vec<i32> = data.get("gateways").and_then(crate::nbt::Tag::as_list).unwrap().iter().filter_map(crate::nbt::Tag::as_int).collect();
        assert_eq!(left, gateway_order(1234)[..17]);
        // Read again by a server just started.
        let again = Fight::default();
        again.set_folder(dir.clone(), 1234);
        assert!(again.beaten());
        assert_eq!(again.state().gateways, 3);
        // (With `TITAN_KEEP_SAVED` set to a folder, the file is copied there for the game's own code to read back.)
        if let Some(to) = std::env::var_os("TITAN_KEEP_SAVED") {
            let _ = std::fs::copy(dir.join(FILE), std::path::Path::new(&to).join("ender_dragon_fight.dat"));
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

        #[test]
    fn gateways_take_the_twenty_places_in_turn() {
        let spots: Vec<_> = (0..20).map(|n| gateway_spot(1, n).unwrap()).collect();
        let mut unique = spots.clone();
        unique.sort();
        unique.dedup();
        assert_eq!(unique.len(), 20);
        assert!(spots.iter().all(|&(x, y, z)| y == 75 && (x * x + z * z - 96 * 96).abs() < 200));
        assert_eq!(gateway_spot(1, 20), None);
    }

    /// The exit portal stays shut until the dragon dies; its death opens it,
    /// leaves the egg on top and makes a gateway.
    #[test]
    fn beating_the_dragon_opens_the_way_home() {
        // A seed of its own: the island round the exit portal is the same every time.
        let config = crate::config::Config { world_dir: PathBuf::new(), world_type: "flat".to_owned(), online_mode: false, seed: 7, ..Default::default() };
        let overworld = Shared::new(config, Default::default()).unwrap().with_nether().unwrap();
        let end = overworld.dimension(2);
        crate::portal::end_arrival(&end);
        let name = |pos: (i32, i32, i32)| end.world.blocks().name_of(end.world.block_at(pos.0, pos.1, pos.2).unwrap()).to_owned();
        let top = podium_top(&end).expect("the podium");
        assert_eq!(name((2, top - 3, 0)), "air", "shut before the fight");
        assert!(!end.fight.beaten());
        let id = {
            let mut state = end.fight.state();
            end.fight.load(&mut state);
            begin(&end, &mut state);
            assert_eq!(state.crystals.len(), 10);
            state.dragon.as_ref().unwrap().id
        };
        // A wing takes a quarter and a point; the head takes it all.
        assert!(end.fight.attack(&end, (Uuid::nil(), 0), (0.0, 128.0, 0.0), id + 3, 8.0));
        assert_eq!(end.fight.state().dragon.as_ref().unwrap().health, MAX_HEALTH - 3.0);
        assert!(end.fight.attack(&end, (Uuid::nil(), 0), (0.0, 128.0, 0.0), id + 1, 500.0));
        assert!(end.fight.state().dragon.as_ref().unwrap().phase == Phase::Dying);
        assert!(!end.fight.attack(&end, (Uuid::nil(), 0), (0.0, 128.0, 0.0), id + 1, 5.0), "no more hits while dying");
        finish(&end, &mut end.fight.state(), true);
        assert!(end.fight.beaten());
        assert_eq!(name((2, top - 3, 0)), "end_portal");
        assert_eq!(name((0, top + 1, 0)), "dragon_egg");
        let (x, y, z) = gateway_spot(end.world.seed() as i64, 0).unwrap();
        assert_eq!(name((x, y, z)), "end_gateway");
        assert!(crate::portal::in_gateway(&end, (f64::from(x) + 0.5, f64::from(y) - 1.0, f64::from(z) + 0.5)));
        // Four crystals on the rim, one each side, call it back.
        let rim = top - 3;
        for (i, (cx, cz)) in [(3, 0), (-3, 0), (0, 3), (0, -3)].into_iter().enumerate() {
            assert_eq!(end.fight.state().respawn, 0, "not before the fourth");
            assert!(end.fight.place_crystal(&end, (cx, rim, cz)), "crystal {i}");
        }
        assert_eq!(end.fight.state().respawn, 200);
        assert!(!end.fight.place_crystal(&end, (0, rim + 50, 0)), "only on obsidian or bedrock");
        // The second one beaten leaves no egg, and what gave 12000 gives 500.
        end.edit_block((0, top + 1, 0), 0).unwrap();
        {
            let mut state = end.fight.state();
            state.killed = false;
            begin(&end, &mut state);
            finish(&end, &mut state, true);
        }
        assert_eq!(name((0, top + 1, 0)), "air");
    }

    /// The dragon and the crystals are where they were after a restart, and in a world that is
    /// only the game's.
    #[test]
    fn a_fight_goes_on_after_a_restart() {
        let dir = std::env::temp_dir().join(format!("titan-dragon-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let config = || crate::config::Config { world_dir: dir.clone(), world_type: "flat".to_owned(), online_mode: false, plugins: false, seed: 7, ..Default::default() };
        let start = || {
            let overworld = Shared::new(config(), Default::default()).unwrap().with_nether().unwrap();
            let end = overworld.dimension(2);
            for dim in [&overworld, &end] {
                dim.fight.tick(dim, 1);
            }
            (overworld, end)
        };
        let (overworld, end) = start();
        assert!(crate::things::summon(&overworld, "end_crystal", (4.5, 70.0, 4.5), &Tag::Compound(Vec::new())).is_some());
        let uuid = {
            let mut state = end.fight.state();
            begin(&end, &mut state);
            state.crystals.truncate(3);
            let d = state.dragon.as_mut().unwrap();
            (d.health, d.pos, d.rot.0) = (77.0, (20.0, 90.0, -30.0), 45.0);
            d.uuid
        };
        let save = |dim: &Shared| {
            let folder = dim.folder().unwrap();
            dim.fight.save_bodies(dim, &folder).unwrap();
            dim.mobs.save_for_the_game(&folder, dim.fight.for_the_game(dim)).unwrap();
        };
        save(&overworld);
        save(&end);
        let ends = dir.join(crate::layout::END);
        drop((overworld, end));
        for only_the_games in [false, true] {
            if only_the_games {
                for folder in [&dir, &ends] {
                    std::fs::remove_file(folder.join(BODIES)).unwrap();
                }
            }
            let (overworld, end) = start();
            assert_eq!(overworld.fight.state().crystals.iter().map(|c| c.pos).collect::<Vec<_>>(), [(4.5, 70.0, 4.5)]);
            let state = end.fight.state();
            assert_eq!(state.crystals.len(), 3, "those broken stay broken");
            let d = state.dragon.as_ref().unwrap();
            assert_eq!((d.uuid, d.health, d.pos, d.rot.0), (uuid, 77.0, (20.0, 90.0, -30.0), 45.0));
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Left to itself it flies round, lands on the portal, breathes and takes off again, and
    /// arrows set off the crystals but do nothing to it while it sits.
    #[test]
    fn it_flies_lands_and_breathes() {
        let config = crate::config::Config { world_dir: PathBuf::new(), world_type: "flat".to_owned(), online_mode: false, seed: 7, ..Default::default() };
        let overworld = Shared::new(config, Default::default()).unwrap().with_nether().unwrap();
        let end = overworld.dimension(2);
        crate::portal::end_arrival(&end);
        let mut state = end.fight.state();
        begin(&end, &mut state);
        drop(state);
        let who = (Uuid::from_u128(5), 77);
        let perch = (0.5, f64::from(podium_top(&end).unwrap()) + 1.0, 0.5);
        let near = [(who.0, (8.0, perch.1 - 3.0, 0.5))];
        let mut rng = 12345;
        let mut been: Vec<i32> = Vec::new();
        let mut breath = None;
        for _ in 0..20_000 {
            let mut state = end.fight.state();
            let d = state.dragon.as_mut().unwrap();
            think(&end, d, 0, &near, Some(perch), &mut rng);
            d.fly(false);
            assert!(d.pos.0.hypot(d.pos.2) < 200.0 && (0.0..250.0).contains(&d.pos.1), "{:?} {:?}", d.phase, d.pos);
            if been.last() != Some(&d.phase.number()) {
                been.push(d.phase.number());
            }
            if d.breath.is_some() && breath.is_none() {
                breath = d.breath;
                let id = d.id;
                drop(state);
                assert!(crate::things::seen(&end).iter().any(|t| Some(t.id) == breath && t.kind == "area_effect_cloud"));
                assert_eq!(end.fight.shot(&end, id + 1, Some(who), 8.0, true), Some(false), "arrows bounce off");
                assert!(end.fight.attack(&end, who, perch, id + 1, 8.0));
            }
        }
        let after = |a: &[i32]| been.windows(a.len()).any(|w| w == a);
        assert!(after(&[0, 1, 0]) && after(&[2, 3, 6, 7, 5, 6]) && after(&[5, 4, 0]), "{been:?}");
        assert!(!crate::things::seen(&end).iter().any(|t| Some(t.id) == breath), "its breath goes with it");
        let crystal = end.fight.state().crystals[0].id;
        assert_eq!(end.fight.shot(&end, crystal, Some(who), 0.0, true), Some(true));
        assert_eq!(end.fight.state().crystals.len(), 9);
        assert_eq!(end.fight.shot(&end, crystal, Some(who), 0.0, true), None);
    }
}
