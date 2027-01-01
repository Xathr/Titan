//! Arrows and tridents in flight (`AbstractArrow`). Each client moves the ones it is
//! shown; the server follows the same path to see what they hit. One that hits a block
//! stays in it for a minute, for whoever may to pick up; a loyal trident flies back.

use titan_protocol::packets::play::{DataEntry, EntityPositionSync, GameEvent, RemoveEntities, SetEntityData, SetEntityMotion, TakeItemEntity, sound_source};
use uuid::Uuid;

use crate::menu::Stack;
use crate::nbt::Tag;
use crate::mobs::{Hurt, Wound};
use crate::players::{Blow, frame};
use crate::script::Being;
use crate::state::Shared;
use crate::things::{self, Core, Fields, Keeper, Names, Thing};

pub type Vec3 = (f64, f64, f64);

/// Ticks before one lying about is taken away.
const LIFETIME: u32 = 1200;
/// Metadata: its flags (critical, not stopped by blocks), how many it goes through, whether it
/// is in a block, then an arrow's colour or a trident's loyalty and glint.
const FLAGS: u8 = 8;
const PIERCES: u8 = 9;
const IN_GROUND: u8 = 10;
const COLOUR: u8 = 11;
const LOYALTY: u8 = 11;
const GLINT: u8 = 12;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Arrow,
    Spectral,
    Trident,
}

impl Kind {
    fn name(self) -> &'static str {
        match self {
            Kind::Arrow => "arrow",
            Kind::Spectral => "spectral_arrow",
            Kind::Trident => "trident",
        }
    }

    /// The kind an item flies as.
    pub fn of(stack: &Stack) -> Self {
        match crate::drops::item_name(stack.item) {
            Some("trident") => Kind::Trident,
            Some("spectral_arrow") => Kind::Spectral,
            _ => Kind::Arrow,
        }
    }

    fn named(name: &str) -> Option<Self> {
        [Kind::Arrow, Kind::Spectral, Kind::Trident].into_iter().find(|k| k.name() == name)
    }
}

/// Who may pick one up.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pickup {
    Nobody,
    Anyone,
    Creative,
}

/// Something about to be let fly.
pub struct Launch {
    /// The arrow or trident as an item.
    pub stack: Stack,
    /// What it was shot from, if that matters.
    pub weapon: Stack,
    pub from: Vec3,
    pub vel: Vec3,
    pub base: f64,
    pub critical: bool,
    pub pickup: Pickup,
    /// The entity that shot it (0: none).
    pub owner: i32,
    /// The player, if it was one.
    pub by: Option<(Uuid, i32)>,
    /// What it does to whoever it hits, besides what the arrow itself has (a stray's slows them).
    pub effect: Option<crate::effects::Effect>,
    /// From a crossbow, which has a sound of its own.
    pub bolt: bool,
}

impl Launch {
    pub fn of(stack: Stack, from: Vec3, vel: Vec3) -> Self {
        Self { stack, weapon: Stack::EMPTY, from, vel, base: 2.0, critical: false, pickup: Pickup::Nobody, owner: 0, by: None, effect: None, bolt: false }
    }
}

pub struct Arrow {
    core: Core,
    kind: Kind,
    what: Launch,
    pub(crate) owner: i32,
    /// Whoever shot it, by their id for good, where they were not about when it was read back.
    owned: Option<Uuid>,
    age: u32,
    /// The block it is in, how long it has been, and for how long it has lain about.
    stuck: Option<u16>,
    rested: u32,
    /// Ticks it shakes, when nobody can take it.
    shakes: u8,
    /// How many it goes through, and those it has been through.
    pierces: i32,
    been: Vec<i32>,
    /// Ticks it still burns.
    lit: u32,
    /// Whether it has got clear of whoever shot it.
    clear: bool,
    loyalty: i32,
    /// A trident that has hit something hits nothing more.
    spent: bool,
    /// On its way back.
    returning: bool,
    /// How long one of a spectral arrow lets its light be seen.
    glow: i32,
    /// The kinds of creature this one has killed (for crossbow advancements).
    kills: Vec<&'static str>,
}

crate::things::has_core!(Arrow);

fn length(v: Vec3) -> f64 {
    (v.0 * v.0 + v.1 * v.1 + v.2 * v.2).sqrt()
}

/// The bound of a critical arrow's extra damage: `damage / 2 + 2` (`AbstractArrow.onHitEntity`).
fn critical_bound(damage: f64) -> u32 {
    (damage.floor() as i32 / 2 + 2).max(1) as u32
}

/// What a critical arrow adds: a whole number from zero up to `damage / 2 + 1`, evenly.
fn critical_bonus(damage: f64, draw: u32) -> f64 {
    f64::from(draw % critical_bound(damage))
}

fn turned(vel: Vec3) -> (f32, f32) {
    (vel.0.atan2(vel.2).to_degrees() as f32, vel.1.atan2(vel.0.hypot(vel.2)).to_degrees() as f32)
}

fn near(shared: &Shared, at: Vec3, packet: crate::players::Frame) {
    shared.players.broadcast_near(packet, at.0.floor() as i32, at.2.floor() as i32);
}

/// Where the line from `from` along `d` first meets a box, as a share of the line.
pub fn meets(from: Vec3, d: Vec3, lo: Vec3, hi: Vec3) -> Option<f64> {
    let (mut near, mut far) = (0.0f64, 1.0f64);
    for (f, d, lo, hi) in [(from.0, d.0, lo.0, hi.0), (from.1, d.1, lo.1, hi.1), (from.2, d.2, lo.2, hi.2)] {
        if d.abs() < 1e-12 {
            if f < lo || f > hi {
                return None;
            }
            continue;
        }
        let (a, b) = ((lo - f) / d, (hi - f) / d);
        near = near.max(a.min(b));
        far = far.min(a.max(b));
    }
    (near <= far).then_some(near)
}

/// The first block in the way from `from` along `d`: how far along, which block and its state.
pub fn blocked(shared: &Shared, from: Vec3, d: Vec3) -> Option<(f64, (i32, i32, i32), u16)> {
    let start = (from.0.floor() as i32, from.1.floor() as i32, from.2.floor() as i32);
    let axis = |f: f64, d: f64| {
        let step = if d > 0.0 { 1 } else { -1 };
        let first = if d == 0.0 { f64::INFINITY } else { (if d > 0.0 { f.floor() + 1.0 - f } else { f - f.floor() }) / d.abs() };
        (step, first, if d == 0.0 { f64::INFINITY } else { 1.0 / d.abs() })
    };
    let (mut x, mut y, mut z) = (axis(from.0, d.0), axis(from.1, d.1), axis(from.2, d.2));
    let mut cell = start;
    loop {
        // (A fence is taller than its block: the one below is looked at as well.)
        let mut best: Option<(f64, (i32, i32, i32), u16)> = None;
        for c in [cell, (cell.0, cell.1 - 1, cell.2)] {
            let Some(state) = shared.world.block_at_resident(c.0, c.1, c.2) else { continue };
            for b in crate::physics::boxes_of(state) {
                if c != cell && b[4] <= 64 {
                    continue;
                }
                let corner = |i: usize| (f64::from(c.0) + f64::from(b[i]) / 64.0, f64::from(c.1) + f64::from(b[i + 1]) / 64.0, f64::from(c.2) + f64::from(b[i + 2]) / 64.0);
                if let Some(t) = meets(from, d, corner(0), corner(3)).filter(|t| best.is_none_or(|b| *t < b.0)) {
                    best = Some((t, c, state));
                }
            }
        }
        if best.is_some() {
            return best;
        }
        // On to the next block the line goes into.
        let next = if x.1 <= y.1 && x.1 <= z.1 {
            cell.0 += x.0;
            &mut x
        } else if y.1 <= z.1 {
            cell.1 += y.0;
            &mut y
        } else {
            cell.2 += z.0;
            &mut z
        };
        if next.1 > 1.0 {
            return None;
        }
        next.1 += next.2;
    }
}

/// A speed towards `dir`, a little off as every shot is (`Projectile.getMovementToShoot`).
pub fn scattered(shared: &Shared, dir: Vec3, power: f64, off: f64) -> Vec3 {
    let l = length(dir).max(1e-9);
    let stray = || (shared.drops.roll() - shared.drops.roll()) * 0.017_227_5 * off;
    ((dir.0 / l + stray()) * power, (dir.1 / l + stray()) * power, (dir.2 / l + stray()) * power)
}

/// Lets an arrow or trident fly.
pub fn send(shared: &Shared, mut what: Launch) {
    // (One that is not really there is no use to anyone but in creative.)
    if let (Some(_), real) = crate::components::without(&what.stack, "intangible_projectile") {
        what.stack = real;
        if what.owner != 0 {
            what.pickup = Pickup::Creative;
        }
    }
    let core = Core::new(shared, what.from, what.vel).facing(turned(what.vel));
    let id = core.id;
    let kind = Kind::of(&what.stack);
    let flying = Being::flying(kind.name(), id, what.from, shared.dim);
    let by = (what.owner != 0).then_some(what.owner);
    let weapon = if kind == Kind::Trident { &what.stack } else { &what.weapon };
    // (Asked only for enchanted weapons.)
    let plain = crate::enchant::on(weapon).is_empty();
    let pierces = if plain { 0 } else { crate::powers::of_item(shared, weapon, "projectile_piercing", 0.0, Some(&what.stack)).max(0.0) as i32 };
    let loyalty = if plain { 0 } else { crate::powers::of_item(shared, weapon, "trident_return_acceleration", 0.0, None).clamp(0.0, 127.0) as i32 };
    let lit = !plain && crate::powers::sent(shared, weapon, by, &flying);
    let mut arrow = Arrow { core, kind, owner: what.owner, owned: None, glow: 200, age: 0, stuck: None, rested: 0, shakes: 0, pierces, been: Vec::new(), lit: if lit { 2000 } else { 0 }, clear: false, loyalty, spent: false, returning: false, kills: Vec::new(), what };
    things::born(shared, &mut arrow);
    shared.arrows.lock().unwrap_or_else(|e| e.into_inner()).push(arrow);
}

/// The velocity that sends an arrow from `from` towards `at`, the way a skeleton aims.
pub fn aim(from: Vec3, at: Vec3, speed: f64) -> Vec3 {
    let (dx, dz) = (at.0 - from.0, at.2 - from.2);
    let flat = (dx * dx + dz * dz).sqrt();
    // A little high, the further the more, to allow for the drop.
    let dy = at.1 - from.1 + flat * 0.2;
    let length = (dx * dx + dy * dy + dz * dz).sqrt().max(0.001);
    (dx / length * speed, dy / length * speed, dz / length * speed)
}

/// What something thrown came upon.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Met {
    Block((i32, i32, i32)),
    /// An entity, and which player it is if it is one.
    Body(i32, Option<Uuid>),
}

/// Everybody and everything something thrown can come upon.
pub fn everything(shared: &Shared) -> Vec<Body> {
    let players = shared.players.solid_bodies().into_iter().filter_map(|(uuid, pos, low)| Some(Body { id: shared.players.entity_id_of(uuid)?, player: Some(uuid), pos, width: 0.6, height: if low { 1.5 } else { 1.8 }, thing: false }));
    let body = |thing: bool| move |(id, pos, width, height)| Body { id, player: None, pos, width, height, thing };
    players.chain(shared.mobs.boxes().into_iter().map(body(false))).chain(shared.vehicles.boxes().into_iter().chain(shared.fight.boxes()).map(body(true))).collect()
}

/// The first thing in the way of something thrown (`ProjectileUtil.getHitResultOnMoveVector`): what
/// it is, and where it is met. The longer it has flown the wider bodies are taken to be, and
/// whoever `spared` names is missed.
pub fn first_met(shared: &Shared, from: Vec3, d: Vec3, age: u32, bodies: &[Body], spared: &[i32]) -> Option<(Met, Vec3)> {
    let margin = ((f64::from(age) - 2.0) / 20.0).clamp(0.0, 0.3);
    let block = blocked(shared, from, d).map(|(t, cell, _)| (t, Met::Block(cell)));
    let body = bodies.iter().filter(|b| !spared.contains(&b.id)).filter_map(|b| Some((b.met(from, d, margin)?, Met::Body(b.id, b.player)))).min_by(|a, b| a.0.total_cmp(&b.0));
    let (t, what) = match (block, body) {
        (Some(a), Some(b)) => if b.0 <= a.0 { b } else { a },
        (a, b) => a.or(b)?,
    };
    Some((what, (from.0 + d.0 * t, from.1 + d.1 * t, from.2 + d.2 * t)))
}

/// Somebody or something an arrow might hit.
pub struct Body {
    pub id: i32,
    pub player: Option<Uuid>,
    pub pos: Vec3,
    width: f64,
    height: f64,
    /// A boat, a minecart, or part of the dragon's fight.
    thing: bool,
}

impl Body {
    /// Where the line from `from` along `d` meets them, given a margin round them.
    fn met(&self, from: Vec3, d: Vec3, margin: f64) -> Option<f64> {
        let half = self.width / 2.0 + margin;
        let p = self.pos;
        meets(from, d, (p.0 - half, p.1 - margin, p.2 - half), (p.0 + half, p.1 + self.height + margin, p.2 + half))
    }
}

/// One tick for every arrow and trident.
pub fn tick(shared: &Shared) {
    // (Taken out while they move: what they hit may well shoot back.)
    let _flying = shared.flight.lock().unwrap_or_else(|e| e.into_inner());
    let mut arrows = std::mem::take(&mut *shared.arrows.lock().unwrap_or_else(|e| e.into_inner()));
    if arrows.is_empty() {
        return;
    }
    let flying = arrows.iter().any(|a| a.stuck.is_none() && !a.returning);
    let bodies: Vec<Body> = if flying {
        let pvp = shared.rules.on(crate::gamerules::rule::PVP);
        let players = shared.players.targets().into_iter().filter_map(|(uuid, pos)| Some(Body { id: shared.players.entity_id_of(uuid)?, player: Some(uuid), pos, width: 0.6, height: 1.8, thing: false }));
        let players: Vec<Body> = if pvp || arrows.iter().any(|a| a.what.by.is_none()) { players.collect() } else { Vec::new() };
        let body = |thing: bool| move |(id, pos, width, height)| Body { id, player: None, pos, width, height, thing };
        players.into_iter().chain(shared.mobs.boxes().into_iter().map(body(false))).chain(shared.vehicles.boxes().into_iter().chain(shared.fight.boxes()).map(body(true))).collect()
    } else {
        Vec::new()
    };
    let mut gone = Vec::new();
    arrows.retain_mut(|a| {
        let stays = a.tick(shared, &bodies);
        if !stays {
            gone.push(a.id);
        }
        stays
    });
    shared.arrows.lock().unwrap_or_else(|e| e.into_inner()).append(&mut arrows);
    if !gone.is_empty() {
        shared.players.broadcast(frame(&RemoveEntities { entity_ids: gone }));
    }
}

impl Arrow {
    fn data(&self) -> Vec<DataEntry> {
        let mut all = vec![
            DataEntry::Byte(FLAGS, u8::from(self.what.critical) | if self.returning { 2 } else { 0 }),
            DataEntry::Byte(PIERCES, self.pierces as u8),
            DataEntry::Bool(IN_GROUND, self.stuck.is_some()),
        ];
        match self.kind {
            Kind::Trident => all.extend([DataEntry::Byte(LOYALTY, self.loyalty as u8), DataEntry::Bool(GLINT, !crate::enchant::on(&self.what.stack).is_empty())]),
            Kind::Arrow => {
                if let Some((_, potion)) = crate::effects::potion_of(&self.what.stack.to_raw()) {
                    all.push(DataEntry::Int(COLOUR, crate::effects::potion_colour(potion)));
                }
            }
            Kind::Spectral => {}
        }
        all
    }

    fn shows(&self, shared: &Shared, entries: Vec<DataEntry>) {
        near(shared, self.pos, frame(&SetEntityData { entity_id: self.id, entries }));
    }

    /// Tells those near where it is and where it is going, where their own guess would be off.
    fn sync(&self, shared: &Shared) {
        let (yaw, pitch) = self.rot;
        if self.stuck.is_none() {
            near(shared, self.pos, frame(&EntityPositionSync { entity_id: self.id, x: self.pos.0, y: self.pos.1, z: self.pos.2, yaw, pitch, head_yaw: 0.0, on_ground: false }));
        }
        near(shared, self.pos, frame(&SetEntityMotion { entity_id: self.id, velocity: self.vel }));
    }

    fn weapon(&self) -> &Stack {
        if self.kind == Kind::Trident { &self.what.stack } else { &self.what.weapon }
    }

    fn being(&self, shared: &Shared) -> Being {
        Being::flying(self.kind.name(), self.id, self.pos, shared.dim)
    }

    /// Leaves it lying there as an item, if anyone might have it.
    fn fall_as_item(&self, shared: &Shared) {
        if self.what.pickup == Pickup::Anyone {
            shared.drops.spawn(&shared.players, shared.next_entity_id(), (self.pos.0, self.pos.1 + 0.1, self.pos.2), self.what.stack.to_raw());
        }
    }

    fn free(&mut self, shared: &Shared) {
        let slow = |v: f64| v * shared.drops.roll() * 0.2;
        self.vel = (slow(self.vel.0), slow(self.vel.1), slow(self.vel.2));
        (self.stuck, self.age, self.rested) = (None, 0, 0);
        self.shows(shared, vec![DataEntry::Bool(IN_GROUND, false)]);
        self.sync(shared);
    }

    /// Its tick. Whether it is still there.
    fn tick(&mut self, shared: &Shared, bodies: &[Body]) -> bool {
        let cell = (self.pos.0.floor() as i32, self.pos.1.floor() as i32, self.pos.2.floor() as i32);
        if self.owner == 0 && self.owned.is_some() && self.age % 20 == 0 {
            self.known_again(shared);
        }
        // (Where the land is put away it waits; below the world it is lost.)
        if self.pos.1 < shared.void_y() {
            return false;
        }
        if !shared.world.is_resident(cell.0 >> 4, cell.2 >> 4) {
            return true;
        }
        let state = shared.world.block_at_resident(cell.0, cell.1, cell.2).unwrap_or(0);
        let blocks = shared.world.blocks();
        let water = blocks.fluid_of(state).is_some_and(|f| f.0 == crate::fluid::Fluid::Water);
        self.shakes = self.shakes.saturating_sub(1);
        if self.lit > 0 {
            self.lit = if water || crate::weather::rain_on(shared, cell) { 0 } else { self.lit - 1 };
            if self.lit == 0 {
                self.shows(shared, vec![DataEntry::Byte(0, self.flags(0))]);
            }
        }
        if self.kind == Kind::Trident {
            self.spent |= self.rested > 4;
            if self.loyalty > 0 && (self.spent || self.returning) {
                match self.come_back(shared) {
                    Some(true) => return self.picked_up(shared),
                    Some(false) => return false,
                    None => {}
                }
            }
        }
        if let Some(held_by) = self.stuck {
            if held_by != state && blocked(shared, (self.pos.0 - 0.06, self.pos.1 - 0.06, self.pos.2 - 0.06), (0.12, 0.12, 0.12)).is_none() {
                self.free(shared);
                return true;
            }
            self.rested += 1;
            if self.kind != Kind::Trident || self.what.pickup != Pickup::Anyone || self.loyalty == 0 {
                self.age += 1;
                if self.age >= LIFETIME {
                    return false;
                }
            }
            // A tipped arrow's potion wears off it after half a minute.
            if self.kind == Kind::Arrow && self.rested == 600 && crate::effects::potion_of(&self.what.stack.to_raw()).is_some() {
                near(shared, self.pos, frame(&titan_protocol::packets::play::EntityEvent { entity_id: self.id, event: 0 }));
                self.what.stack = Stack::new(crate::drops::item_named("arrow").unwrap_or(0), 1);
                self.shows(shared, vec![DataEntry::Int(COLOUR, -1)]);
            }
            return self.picked_up(shared);
        }
        self.age += 1;
        if self.age > LIFETIME {
            return false;
        }
        let drag = match (water, self.kind) {
            (true, Kind::Trident) => 0.99,
            (true, _) => 0.6,
            _ => 0.99,
        };
        if water {
            self.vel = (self.vel.0 * drag, self.vel.1 * drag, self.vel.2 * drag);
        }
        if !self.fly(shared, bodies) {
            return false;
        }
        if self.stuck.is_none() {
            if !water {
                self.vel = (self.vel.0 * drag, self.vel.1 * drag, self.vel.2 * drag);
            }
            if !self.floats() {
                self.vel.1 -= 0.05;
            }
        }
        true
    }

    /// A loyal trident on its way back to its owner. `Some`: it does no more this tick, and
    /// whether it is still there. (Their game moves it the same way.)
    fn come_back(&mut self, shared: &Shared) -> Option<bool> {
        let (who, _) = self.what.by?;
        let owner = crate::script::select::player_of(shared, who).filter(|p| p.dim == shared.dim)?;
        if owner.mode == 3 || !shared.players.is_alive(who) {
            self.fall_as_item(shared);
            return Some(false);
        }
        if !self.returning {
            self.returning = true;
            self.stuck = None;
            self.shows(shared, self.data());
            crate::sounds::play(shared, "item.trident.return", sound_source::NEUTRAL, self.pos, 10.0, 1.0);
        }
        let to = (owner.pos.0 - self.pos.0, owner.pos.1 + owner.eye - self.pos.1, owner.pos.2 - self.pos.2);
        let (far, pull) = (length(to).max(1e-6), 0.05 * f64::from(self.loyalty));
        self.pos.1 += to.1 * 0.015 * f64::from(self.loyalty);
        self.vel = (self.vel.0 * 0.95 + to.0 / far * pull, self.vel.1 * 0.95 + to.1 / far * pull, self.vel.2 * 0.95 + to.2 / far * pull);
        self.pos = (self.pos.0 + self.vel.0, self.pos.1 + self.vel.1, self.pos.2 + self.vel.2);
        self.vel = (self.vel.0 * 0.99, self.vel.1 * 0.99, self.vel.2 * 0.99);
        self.age += 1;
        if self.age % 5 == 0 {
            self.sync(shared);
        }
        Some(true)
    }

    /// A player near enough takes it. Whether it is still there.
    fn picked_up(&self, shared: &Shared) -> bool {
        if self.shakes > 0 {
            return true;
        }
        let Some((who, collector)) = shared.players.nearest_taker(self.pos, 1.55, (-0.75, 2.3)) else { return true };
        // (A trident is only for whoever threw it.)
        let whose = self.what.by.map(|b| b.0).or(self.owned);
        let theirs = whose == Some(who);
        if self.kind == Kind::Trident && whose.is_some() && !theirs {
            return true;
        }
        if self.what.pickup != Pickup::Nobody && crate::java::picked_up(who, self.id, &self.what.stack.to_raw(), self.pos, Some(self.kind.name())) {
            return true;
        }
        let taken = match self.what.pickup {
            Pickup::Anyone => shared.players.give(who, &self.what.stack.to_raw()),
            Pickup::Creative => shared.players.in_creative(who),
            Pickup::Nobody => false,
        } || self.returning && theirs && shared.players.give(who, &self.what.stack.to_raw());
        if taken {
            near(shared, self.pos, frame(&TakeItemEntity { item: self.id, collector, count: 1 }));
        }
        !taken
    }

    /// Moves it along, into whatever is in its way. Whether it is still there.
    fn fly(&mut self, shared: &Shared, bodies: &[Body]) -> bool {
        if length(self.vel) > 1.0e-6 {
            self.rot = turned(self.vel);
        }
        let mut left = self.vel;
        let wall = blocked(shared, self.pos, left);
        if let Some((t, ..)) = wall {
            left = (left.0 * t, left.1 * t, left.2 * t);
        }
        if !self.clear {
            let mine = shared.players.targets_all().into_iter().find(|t| self.what.by.is_some_and(|b| b.0 == t.0)).map(|t| Body { id: self.owner, player: None, pos: t.1, width: 0.6, height: 1.8, thing: false });
            let mine = mine.as_ref().or_else(|| bodies.iter().find(|b| b.id == self.owner));
            self.clear = mine.is_none_or(|b| b.met(self.pos, left, 1.0).is_none());
        }
        // The nearest first; one that pierces goes on to the next.
        let margin = ((f64::from(self.age) - 2.0) / 20.0).clamp(0.0, 0.3);
        let mut met: Vec<(f64, &Body)> = if self.spent {
            Vec::new()
        } else {
            bodies.iter().filter(|b| (b.id != self.owner || self.clear) && !self.been.contains(&b.id) && !(b.player.is_some() && self.what.by.is_some() && !self.may_hit(shared, b.player))).filter_map(|b| Some((b.met(self.pos, left, margin)?, b))).collect()
        };
        met.sort_by(|a, b| a.0.total_cmp(&b.0));
        let from = self.pos;
        for (t, body) in met {
            self.pos = (from.0 + left.0 * t, from.1 + left.1 * t, from.2 + left.2 * t);
            match self.hits(shared, body) {
                Some(stays) => return stays,
                None => continue,
            }
        }
        self.pos = (from.0 + left.0, from.1 + left.1, from.2 + left.2);
        let by = self.what.by.map(|b| shared.players.game_mode_of(b.0).unwrap_or(0));
        let cause = if self.kind == Kind::Trident { "trident" } else { "arrow" };
        if shared.props.struck(shared, self.pos, cause, (by.is_none() && self.owner != 0, by), |id| crate::java::shot(shared, (self.id, self.kind.name(), self.pos), self.owner, id, 1.0)) {
            return false;
        }
        if let Some((_, cell, state)) = wall {
            self.lands(shared, cell, state);
        }
        true
    }

    fn may_hit(&self, shared: &Shared, victim: Option<Uuid>) -> bool {
        let (Some(victim), Some(by)) = (victim, self.what.by) else { return true };
        if by.0 == victim {
            return true;
        }
        shared.rules.on(crate::gamerules::rule::PVP) && shared.players.name_of_uuid(by.0).zip(shared.players.name_of_uuid(victim)).is_none_or(|(a, b)| shared.scoreboard.may_hurt(&a, &b))
    }

    /// Hits somebody. `None`: it goes on; else whether it is still there.
    fn hits(&mut self, shared: &Shared, body: &Body) -> Option<bool> {
        if crate::java::heard::landed(shared, (self.id, self.kind.name(), self.pos), self.owner, Some(body.id), None) {
            return None;
        }
        // A breeze turns it back, at half its speed.
        if shared.mobs.turns_back(shared, body.id) {
            self.been.push(body.id);
            self.vel = (-self.vel.0 * 0.5, -self.vel.1 * 0.5, -self.vel.2 * 0.5);
            self.sync(shared);
            return Some(true);
        }
        let trident = self.kind == Kind::Trident;
        let cause = if trident { "trident" } else { "arrow" };
        let me = self.being(shared);
        let weapon = self.weapon().clone();
        let strike = if crate::enchant::on(&weapon).is_empty() { None } else { crate::powers::being(shared, body.id) }.map(|victim| crate::powers::Strike { cause, victim, by: crate::powers::being(shared, self.owner), direct: Some(me.clone()), weapon: &weapon });
        let base = if trident { 8.0 } else { self.what.base };
        let base = strike.as_ref().map_or(base, |s| s.weigh(shared, "damage", base));
        let speed = length(self.vel);
        let mut damage = if trident { base } else { (speed * base).max(0.0).ceil() };
        if self.pierces > 0 {
            if self.been.len() as i32 > self.pierces {
                return Some(false);
            }
            self.been.push(body.id);
        }
        if self.what.critical && !trident {
            // Up to half as much again, and one more, as `random.nextInt(damage / 2 + 2)`.
            damage += critical_bonus(damage, crate::enchant::chance(critical_bound(damage)));
        }
        if crate::java::shot(shared, (self.id, self.kind.name(), self.pos), self.owner, body.id, damage) {
            // It glances off, having done nothing.
            self.spent |= trident;
            self.vel = (-self.vel.0 * 0.1, -self.vel.1 * 0.1, -self.vel.2 * 0.1);
            self.sync(shared);
            return Some(true);
        }
        // (The dragon and its crystals, or a boat or minecart.)
        let dragon = if body.thing { shared.fight.shot(shared, body.id, self.what.by, damage as f32, true) } else { None };
        if body.thing && dragon.is_none() {
            shared.vehicles.hurt(shared, body.id, damage as f32, crate::vehicles::Hurt::Shot { burning: self.lit > 0, speed, by: self.what.by });
        }
        let push = strike.as_ref().map_or(0.0, |s| s.weigh(shared, "knockback", 0.0)) * 0.6;
        let flat = self.vel.0.hypot(self.vel.2).max(1e-6);
        let away = (self.vel.0 / flat, self.vel.2 / flat);
        self.spent |= trident;
        let raw = self.what.stack.to_raw();
        // (A tipped arrow's potion lasts an eighth of what a bottle's does.)
        let mut effects: Vec<crate::effects::Effect> = if trident { Vec::new() } else { crate::effects::effects_of_stack(&raw) };
        for e in &mut effects {
            if e.ticks > 1 {
                e.ticks = (e.ticks / 8).max(1);
            }
        }
        effects.extend(self.what.effect);
        if self.kind == Kind::Spectral {
            effects.push(crate::effects::Effect { id: crate::effects::id::GLOWING, amplifier: 0, ticks: self.glow, how: 0 });
        }
        let hurt = if let Some(who) = body.player {
            let amount = if self.what.by.is_none() && self.owner != 0 { shared.rules.monster_damage(damage as f32) } else { damage as f32 };
            let weapon = if strike.is_some() { weapon.to_raw() } else { Vec::new() };
            shared.players.strike(who, Blow { amount, cause, by: self.owner, direct: Some(self.kind.name()), push: Some(away), weapon, ..Blow::default() });
            if self.lit > 0 {
                shared.players.ignite(who, 5);
            }
            if push > 0.0 {
                let keeps = 1.0 - shared.players.attribute(who, "knockback_resistance");
                shared.players.fling(who, (away.0 * push * keeps, 0.1, away.1 * push * keeps));
            }
            for e in &effects {
                shared.players.give_effect(who, *e);
            }
            // Whoever shot it hears it land.
            if let Some(by) = self.what.by.filter(|b| b.0 != who && !trident) {
                shared.players.send_to(by.1, frame(&GameEvent { event: 6, value: 0.0 }));
            }
            true
        } else if body.thing {
            dragon.unwrap_or(true)
        } else {
            let from = (self.pos.0 - away.0, self.pos.1, self.pos.2 - away.1);
            let victim = shared.mobs.type_of(body.id).and_then(crate::mobs::entity_name_of);
            let hurt = !shared.mobs.arrow_proof(body.id) && shared.mobs.struck(shared, body.id, &Wound { from, by: self.what.by, cause, damage: damage as f32, reach: f64::MAX, push: 0.0, weapon: Some(&weapon), direct: Some(me), other: (self.owner != 0 && self.what.by.is_none()).then_some(self.owner) }) == Hurt::Yes;
            if hurt {
                if let Some((who, _)) = self.what.by.filter(|by| shared.players.name_of_uuid(by.0).is_some()) {
                    crate::advancements::award(shared, who, "player_hurt_entity", &crate::advancements::Event { entity: Some(self.kind.name()), ..Default::default() });
                }
                if self.lit > 0 {
                    shared.mobs.ignite(shared, body.id, 100);
                }
                if push > 0.0 {
                    shared.mobs.fling(body.id, (away.0 * push, 0.1, away.1 * push));
                }
                effects.iter().for_each(|e| shared.mobs.give_effect(shared, body.id, *e));
                // A crossbow bolt that killed: count the kinds (and the phantoms) it has killed.
                if let Some(kind) = victim.filter(|_| !shared.mobs.alive(body.id)) {
                    self.kills.push(kind);
                    if self.kind == Kind::Arrow && self.what.bolt && crate::drops::item_name(self.what.weapon.item) == Some("crossbow")
                        && let Some((who, _)) = self.what.by.filter(|by| shared.players.name_of_uuid(by.0).is_some())
                    {
                        let same = self.kills.iter().filter(|k| **k == kind).count() as f64;
                        crate::advancements::award(shared, who, "killed_by_arrow", &crate::advancements::Event { item: Some("crossbow"), entity: Some(kind), amount: Some(same), ..Default::default() });
                        let unique = self.kills.iter().copied().collect::<std::collections::HashSet<_>>().len() as f64;
                        crate::advancements::award(shared, who, "killed_by_arrow", &crate::advancements::Event { item: Some("crossbow"), amount: Some(unique), unique: true, ..Default::default() });
                    }
                }
            }
            hurt
        };
        // A trident with Channeling calls lightning down on what it hits in a
        // thunderstorm, under open sky.
        if trident && crate::enchant::level(&weapon, "channeling") > 0 && shared.dim == 0 && shared.weather() == 2 {
            let cell = (self.pos.0.floor() as i32, self.pos.1.floor() as i32, self.pos.2.floor() as i32);
            if crate::weather::open_from(shared, cell.0, cell.2).is_some_and(|top| top <= cell.1) {
                crate::weather::strike(shared, self.pos, false);
                if let Some(by) = self.what.by.filter(|b| shared.players.name_of_uuid(b.0).is_some()) {
                    let struck = if body.player.is_some() { Some("player") } else { shared.mobs.seen_one(body.id).map(|m| m.kind) };
                    crate::advancements::award(shared, by.0, "channeled_lightning", &crate::advancements::Event { entity: struck, ..Default::default() });
                }
            }
        }
        let pitch = 1.2 / (shared.drops.roll() as f32 * 0.2 + 0.9);
        if trident {
            crate::sounds::play(shared, "item.trident.hit", sound_source::NEUTRAL, self.pos, 1.0, 1.0);
            self.vel = (-self.vel.0 * 0.01, -self.vel.1 * 0.1, -self.vel.2 * 0.01);
            self.sync(shared);
            return Some(true);
        }
        if hurt {
            crate::sounds::play(shared, self.sound(), sound_source::NEUTRAL, self.pos, 1.0, pitch);
            return if self.pierces > 0 { None } else { Some(false) };
        }
        // It glances off.
        self.vel = (-self.vel.0 * 0.1, -self.vel.1 * 0.1, -self.vel.2 * 0.1);
        self.sync(shared);
        Some(true)
    }

    #[cfg(test)]
    pub fn burns(&self) -> bool {
        self.lit > 0
    }

    fn sound(&self) -> &'static str {
        match (self.kind, self.what.bolt) {
            (Kind::Trident, _) => "item.trident.hit_ground",
            (_, true) => "item.crossbow.hit",
            _ => "entity.arrow.hit",
        }
    }

    /// Lands in a block.
    fn lands(&mut self, shared: &Shared, cell: (i32, i32, i32), state: u16) {
        crate::java::heard::landed(shared, (self.id, self.kind.name(), self.pos), self.owner, None, Some(cell));
        // A target block gives a signal by how well it was hit; a pot goes to pieces.
        crate::building::hit_by_projectile(shared, cell, self.pos, self.what.by.map(|b| b.0));
        let blocks = shared.world.blocks();
        let name = blocks.name_of(state);
        // A trident thrown hard enough breaks dripstone and icicles.
        let speed = (self.vel.0.powi(2) + self.vel.1.powi(2) + self.vel.2.powi(2)).sqrt();
        if matches!(self.kind, Kind::Trident) && speed > 0.6 && matches!(name, "pointed_dripstone" | "icicle") && crate::building::projectile_breaks(shared, self.what.by.map(|b| b.0)) {
            crate::building::smash(shared, cell, state);
        }
        if self.lit > 0 {
            crate::building::hit_by_fire(shared, cell, (self.id, self.kind.name(), self.pos), self.what.by.map(|b| b.0), self.owner);
        }
        let weapon = self.weapon().clone();
        crate::powers::hit_block(shared, &weapon, (self.owner != 0).then_some(self.owner), &self.being(shared), self.pos, state);
        let back = |p: f64, v: f64| p - if v == 0.0 { 0.0 } else { v.signum() * 0.05 };
        self.pos = (back(self.pos.0, self.vel.0), back(self.pos.1, self.vel.1), back(self.pos.2, self.vel.2));
        crate::sounds::play(shared, self.sound(), sound_source::NEUTRAL, self.pos, 1.0, 1.2 / (shared.drops.roll() as f32 * 0.2 + 0.9));
        let held_by = shared.world.block_at_resident(self.pos.0.floor() as i32, self.pos.1.floor() as i32, self.pos.2.floor() as i32);
        // (A last word on where, before it stops: their game works out the rest.)
        self.sync(shared);
        self.vel = (0.0, 0.0, 0.0);
        (self.stuck, self.shakes, self.pierces, self.what.critical, self.what.bolt) = (held_by.or(Some(state)), 7, 0, false, false);
        (self.age, self.rested) = (0, 0);
        self.been.clear();
        self.shows(shared, vec![DataEntry::Byte(FLAGS, 0), DataEntry::Byte(PIERCES, 0), DataEntry::Bool(IN_GROUND, true)]);
    }
}

impl Arrow {
    /// Its owner, a player, has come back.
    fn known_again(&mut self, shared: &Shared) {
        if let Some((uuid, id)) = self.owned.and_then(|u| Some((u, shared.players.entity_id_of(u)?))) {
            (self.owner, self.what.owner, self.what.by) = (id, id, Some((uuid, id)));
        }
    }
}

impl Thing for Arrow {
    fn core(&self) -> &Core {
        &self.core
    }

    fn core_mut(&mut self) -> &mut Core {
        &mut self.core
    }

    fn kind(&self) -> &'static str {
        self.kind.name()
    }

    fn size(&self) -> (f64, f64) {
        (0.5, 0.5)
    }

    fn owner(&self) -> (i32, Option<Uuid>) {
        (self.owner, self.what.by.map(|b| b.0).or(self.owned))
    }

    fn detail(&self) -> i32 {
        self.owner
    }

    fn write(&self, _: &Shared, who: &Names, f: &mut Fields) {
        let yes = |b: bool| Tag::Byte(i8::from(b));
        f.push(("life".to_owned(), Tag::Short(self.age.min(1200) as i16)));
        f.extend(self.stuck.map(|s| ("inBlockState".to_owned(), crate::anvil::States::get().entry(s))));
        for (k, v) in [
            ("shake", Tag::Byte(self.shakes as i8)),
            ("inGround", yes(self.stuck.is_some())),
            ("pickup", Tag::Byte(match self.what.pickup {
                Pickup::Nobody => 0,
                Pickup::Anyone => 1,
                Pickup::Creative => 2,
            })),
            ("damage", Tag::Double(self.what.base)),
            ("crit", yes(self.what.critical)),
            ("PierceLevel", Tag::Byte(self.pierces as i8)),
            ("SoundEvent", Tag::String(format!("minecraft:{}", self.sound()))),
            ("LeftOwner", yes(self.clear)),
            ("HasBeenShot", yes(true)),
        ] {
            f.push((k.to_owned(), v));
        }
        things::item_field(f, "item", &self.what.stack.to_raw());
        things::item_field(f, "weapon", &self.what.weapon.to_raw());
        f.extend(self.owner().1.or_else(|| who.uuid(self.owner)).map(|u| ("Owner".to_owned(), crate::script::uuid_tag(u))));
        match self.kind {
            Kind::Trident => f.push(("DealtDamage".to_owned(), yes(self.spent))),
            Kind::Spectral => f.push(("Duration".to_owned(), Tag::Int(self.glow))),
            Kind::Arrow => {}
        }
        if self.lit > 0 {
            f.retain(|(k, _)| k != "Fire");
            f.push(("Fire".to_owned(), Tag::Short(self.lit.min(32_767) as i16)));
        }
        if let Some(e) = self.what.effect {
            f.push(("titan_effect".to_owned(), Tag::List(vec![Tag::Int(e.id.into()), Tag::Int(e.amplifier.into()), Tag::Int(e.ticks)])));
        }
    }

    fn read(&mut self, _: &Shared, who: &Names, t: &Tag) {
        let number = |k: &str| things::int(t, k).unwrap_or(0);
        self.age = number("life").max(0) as u32;
        self.stuck = things::yes(t, "inGround").then(|| t.get("inBlockState").map_or(0, |b| crate::anvil::States::get().lookup(b)));
        self.shakes = number("shake") as u8;
        self.what.pickup = match number("pickup") {
            1 => Pickup::Anyone,
            2 => Pickup::Creative,
            _ => Pickup::Nobody,
        };
        self.what.base = things::double(t, "damage").unwrap_or(2.0);
        self.what.critical = things::yes(t, "crit");
        self.pierces = number("PierceLevel").clamp(0, 127);
        self.what.bolt = t.get("SoundEvent").and_then(Tag::as_str).is_some_and(|s| s.ends_with("item.crossbow.hit"));
        self.clear = things::yes(t, "LeftOwner");
        let usual = || Stack::new(crate::drops::item_named(self.kind.name()).unwrap_or(0), 1);
        self.what.stack = things::item(t, "item").map_or_else(usual, |s| Stack::from_raw(&s));
        self.what.weapon = things::item(t, "weapon").map_or(Stack::EMPTY, |s| Stack::from_raw(&s));
        (self.owner, self.owned) = who.owner(t, "Owner");
        self.what.owner = self.owner;
        self.what.by = who.player(self.owner).map(|u| (u, self.owner));
        self.spent = things::yes(t, "DealtDamage");
        self.glow = things::int(t, "Duration").unwrap_or(200);
        self.lit = number("Fire").max(0) as u32;
        self.loyalty = if self.kind == Kind::Trident { crate::enchant::level(&self.what.stack, "loyalty") } else { 0 };
        self.what.effect = t.get("titan_effect").and_then(Tag::as_list).and_then(|l| match l.iter().filter_map(crate::script::snbt::number).map(|n| n as i32).collect::<Vec<_>>()[..] {
            [id, amplifier, ticks] => Some(crate::effects::Effect { id: id as u8, amplifier: amplifier as u8, ticks, how: 0 }),
            _ => None,
        });
        if self.core.rot == (0.0, 0.0) && length(self.core.vel) > 1.0e-6 {
            self.core.rot = turned(self.core.vel);
        }
    }

    fn looks(&self, out: &mut Vec<DataEntry>) -> u8 {
        out.append(&mut self.data());
        u8::from(self.lit > 0)
    }
}

impl Keeper for std::sync::Mutex<Vec<Arrow>> {
    fn each(&self, f: &mut dyn FnMut(&mut dyn Thing) -> bool) {
        let _ = self.lock().unwrap_or_else(|e| e.into_inner()).iter_mut().all(|t| f(t));
    }

    fn take(&self, _: &Shared, id: i32) -> bool {
        let mut list = self.lock().unwrap_or_else(|e| e.into_inner());
        list.iter().position(|t| t.id == id).map(|i| list.remove(i)).is_some()
    }

    fn make(&self, _: &Shared, kind: &'static str, core: Core, set: &mut dyn FnMut(&mut dyn Thing) -> bool) -> bool {
        let Some(kind) = Kind::named(kind) else { return false };
        let what = Launch::of(Stack::EMPTY, core.pos, core.vel);
        let mut t = Arrow { core, kind, owner: 0, owned: None, glow: 200, age: 0, stuck: None, rested: 0, shakes: 0, pierces: 0, been: Vec::new(), lit: 0, clear: false, loyalty: 0, spent: false, returning: false, kills: Vec::new(), what };
        if set(&mut t) {
            self.lock().unwrap_or_else(|e| e.into_inner()).push(t);
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(name: &str) -> Stack {
        Stack::new(crate::drops::item_named(name).unwrap(), 1)
    }

    #[test]
    fn an_arrow_kills_a_pig_and_one_that_misses_can_be_picked_up() {
        let shared = crate::script::tests::flat(None);
        let who = crate::script::tests::player(&shared, "Amy", (0.5, -60.0, 0.5));
        let by = (who, shared.players.entity_id_of(who).unwrap());
        shared.mobs.summon(&shared, "pig", (0.5, -60.0, 6.5));
        let pig = shared.mobs.bodies()[0].0;
        let full = shared.mobs.seen_health(pig);
        let shoot = |vel| send(&shared, Launch { by: Some(by), owner: by.1, pickup: Pickup::Anyone, ..Launch::of(item("arrow"), (0.5, -59.2, 0.5), vel) });
        shoot((0.0, 0.0, 3.0));
        for _ in 0..5 {
            tick(&shared);
        }
        assert_eq!(shared.mobs.seen_health(pig), full.map(|h| h - 6.0));
        assert!(shared.arrows.lock().unwrap().is_empty(), "it is in the pig");
        // One shot into the ground stays there, till it is taken.
        shoot((0.0, -1.0, 0.0));
        for _ in 0..4 {
            tick(&shared);
        }
        assert!(shared.arrows.lock().unwrap()[0].stuck.is_some());
        for _ in 0..8 {
            tick(&shared);
        }
        assert!(shared.arrows.lock().unwrap().is_empty() && shared.players.slot_of(who, 36).is_some_and(|s| crate::container::item_of(&s) == crate::drops::item_named("arrow")));
    }

    #[test]
    fn a_loyal_trident_comes_back() {
        let shared = crate::script::tests::flat(None);
        let who = crate::script::tests::player(&shared, "Amy", (0.5, -60.0, 0.5));
        let by = (who, shared.players.entity_id_of(who).unwrap());
        let stack = crate::enchant::replace(&item("trident"), &[(crate::enchant::named("loyalty").unwrap().id, 3)]);
        send(&shared, Launch { by: Some(by), owner: by.1, pickup: Pickup::Anyone, ..Launch::of(stack, (0.5, -58.4, 0.5), (0.0, 0.0, 2.5)) });
        for _ in 0..200 {
            tick(&shared);
        }
        assert!(shared.arrows.lock().unwrap().is_empty());
        let back = Stack::from_raw(&shared.players.slot_of(who, 36).unwrap());
        assert_eq!(crate::enchant::level(&back, "loyalty"), 3);
    }

    #[test]
    fn a_line_meets_boxes_and_blocks() {
        assert_eq!(meets((0.0, 0.5, 0.5), (10.0, 0.0, 0.0), (5.0, 0.0, 0.0), (6.0, 1.0, 1.0)), Some(0.5));
        assert_eq!(meets((0.0, 2.0, 0.5), (10.0, 0.0, 0.0), (5.0, 0.0, 0.0), (6.0, 1.0, 1.0)), None);
        let shared = crate::script::tests::flat(None);
        let (t, cell, _) = blocked(&shared, (0.5, -58.0, 0.5), (0.0, -4.0, 0.0)).unwrap();
        assert!((t - 0.5).abs() < 1e-9 && cell == (0, -61, 0));
        assert!(blocked(&shared, (0.5, -58.0, 0.5), (3.0, 0.0, 3.0)).is_none());
    }

    #[test]
    fn an_arrow_is_aimed_at_its_target_and_a_little_above() {
        let v = aim((0.0, 64.0, 0.0), (10.0, 64.0, 0.0), 1.6);
        assert!(v.0 > 1.5 && v.1 > 0.2 && v.2.abs() < 1e-9);
        assert!((length(v) - 1.6).abs() < 1e-9);
    }

    #[test]
    fn a_critical_arrow_adds_a_whole_number_up_to_half_plus_one() {
        assert_eq!((critical_bound(6.0), critical_bound(7.0), critical_bound(10.0)), (5, 5, 7));
        for draw in 0..5 {
            assert_eq!(critical_bonus(6.0, draw), f64::from(draw));
        }
        assert_eq!((critical_bonus(6.0, 5), critical_bonus(7.0, 4), critical_bonus(10.0, 6)), (0.0, 4.0, 6.0));
    }
}
