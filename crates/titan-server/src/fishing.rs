//! Fishing, as the game's `FishingHook` does it.
//!
//! A cast throws the bobber out on its line, with the rod's lure and luck. In water it bobs
//! while a fish is lured (5 to 30 seconds, sooner in the rain and slower under a roof), then
//! swims up to it, leaving a trail, and bites: the bobber dips with a splash. Reeling in then
//! lands a catch from the game's fishing loot. A bobber that meets a creature, a player or a
//! dropped item holds on to it, and reeling in pulls it along.

use crate::happen::{self, Of};
use std::sync::Mutex;

use titan_protocol::packets::play::{DataEntry, EntityEvent, RemoveEntities, SetEntityData, SpawnObject, sound_source};
use uuid::Uuid;

use crate::players::frame;
use crate::state::Shared;
use crate::nbt::Tag;
use crate::things::{Core, Fields, Keeper, Names, Thing, V3};

/// Where the bobber's "a fish is on" flag is in its entity data.
const BITING: u8 = 9;
/// Where a bobber's entity data says what it is hooked in (its entity id and one; 0 for nothing).
const HOOKED: u8 = 8;
const SIZE: (f64, f64) = (0.25, 0.25);
/// Ticks it lies on the ground before it goes.
const LIES: u32 = 1200;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Doing {
    Flying,
    Hooked(i32),
    Bobbing,
}

struct Bobber {
    core: Core,
    owner: (Uuid, i32),
    doing: Doing,
    age: u32,
    lying: u32,
    /// Ticks until a fish is lured, until the one lured gets here, and that it stays on.
    lured: i32,
    comes: i32,
    biting: i32,
    /// The way the fish comes from, in degrees.
    angle: f64,
    /// Whether it has been in open water all along, and ticks it has been out of the water.
    open: bool,
    dry: i32,
    /// How many ticks sooner they are lured.
    lure: i32,
    luck: f64,
}

/// What reeling in did: how much it wears the rod.
#[derive(Debug, PartialEq, Eq)]
pub enum Used {
    Cast,
    Reeled(u32),
}

#[derive(Default)]
pub struct Fishing {
    bobbers: Mutex<Vec<Bobber>>,
}

impl Fishing {
    fn list(&self) -> std::sync::MutexGuard<'_, Vec<Bobber>> {
        self.bobbers.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The player used a fishing rod: casts if they have no line out, else reels in.
    pub fn use_rod(&self, shared: &Shared, owner: (Uuid, i32), eyes: V3, (yaw, pitch): (f32, f32), rod: &crate::menu::Stack) -> Used {
        let mut list = self.list();
        let roll = || shared.drops.roll();
        let pitched = 0.4 / (roll() as f32 * 0.4 + 0.8);
        if let Some(i) = list.iter().position(|b| b.owner.0 == owner.0) {
            let b = list.remove(i);
            drop(list);
            if happen::wanted(Of::Fish) {
                let (state, hooked) = match b.doing {
                    Doing::Hooked(id) => ("hooked", id),
                    _ if b.biting > 0 => ("caught", -1),
                    _ if b.core.on_ground => ("ground", -1),
                    _ => ("in", -1),
                };
                // (What is caught is told of as it comes: see `retrieve`.)
                if state != "caught" && happen::tell(Of::Fish, || about![owner.0, state, if hooked < 0 { b.core.id } else { hooked }, "-"]).no() {
                    self.list().push(b);
                    return Used::Reeled(0);
                }
            }
            let worn = retrieve(shared, &b, rod);
            shared.players.broadcast(frame(&RemoveEntities { entity_ids: vec![b.core.id] }));
            crate::sounds::play(shared, "entity.fishing_bobber.retrieve", sound_source::NEUTRAL, eyes, 1.0, pitched);
            return Used::Reeled(worn);
        }
        let (yaw, pitch) = (f64::from(yaw).to_radians(), f64::from(pitch).to_radians());
        let dir = (-yaw.sin(), (-pitch.tan()).clamp(-5.0, 5.0), yaw.cos());
        let far = (dir.0 * dir.0 + dir.1 * dir.1 + dir.2 * dir.2).sqrt();
        let speed = || 0.6 / far + 0.5 + (roll() - roll()) * 0.010_336_5;
        let vel = (dir.0 * speed(), dir.1 * speed(), dir.2 * speed());
        let pos = (eyes.0 - yaw.sin() * 0.3, eyes.1, eyes.2 + yaw.cos() * 0.3);
        let core = Core::new(shared, pos, vel);
        let id = core.id;
        shared.players.broadcast(frame(&SpawnObject { entity_id: core.id, uuid: core.uuid, kind: crate::things::BOBBER, x: pos.0, y: pos.1, z: pos.2, data: owner.1, velocity: vel, yaw: 0.0, pitch: 0.0 }));
        crate::sounds::play(shared, "entity.fishing_bobber.throw", sound_source::NEUTRAL, eyes, 0.5, pitched);
        shared.statistics.item(owner.0, crate::statistics::kind::USED, Some(rod.item), 1);
        // (Lure is told in seconds.)
        let lure = (crate::powers::of_item(shared, rod, "fishing_time_reduction", 0.0, None) * 20.0).max(0.0) as i32;
        let luck = crate::powers::of_item(shared, rod, "fishing_luck_bonus", 0.0, None).max(0.0).trunc();
        list.push(Bobber { core, owner, doing: Doing::Flying, age: 0, lying: 0, lured: 0, comes: 0, biting: 0, angle: 0.0, open: true, dry: 0, lure, luck });
        drop(list);
        if happen::tell(Of::Fish, || about![owner.0, "cast", id, "-"]).no() {
            self.reel_away(shared, owner.0);
        }
        Used::Cast
    }

    /// The bobber of a player who left, died or changed what they hold.
    pub fn reel_away(&self, shared: &Shared, owner: Uuid) {
        let mut list = self.list();
        if let Some(i) = list.iter().position(|b| b.owner.0 == owner) {
            let b = list.remove(i);
            shared.players.broadcast(frame(&RemoveEntities { entity_ids: vec![b.core.id] }));
        }
    }

    /// Whether this player has a line out.
    pub fn has_line(&self, owner: Uuid) -> bool {
        self.list().iter().any(|b| b.owner.0 == owner)
    }

    /// One tick: bobbers fly, float, wait and bite.
    pub fn tick(&self, shared: &Shared) {
        let mut list = self.list();
        if list.is_empty() {
            return;
        }
        let players = shared.players.solid_bodies();
        let bodies = if list.iter().any(|b| b.doing == Doing::Flying) { crate::arrows::everything(shared) } else { Vec::new() };
        let mut gone = Vec::new();
        list.retain_mut(|b| {
            // Too far from its fisher, or the fisher gone or dead: the line snaps.
            let near = players.iter().find(|p| p.0 == b.owner.0).is_some_and(|p| (p.1.0 - b.core.pos.0).powi(2) + (p.1.1 - b.core.pos.1).powi(2) + (p.1.2 - b.core.pos.2).powi(2) <= 32.0 * 32.0);
            let stays = near && !b.core.lost(shared) && (!b.core.awake(shared) || b.tick(shared, &bodies));
            if !stays {
                gone.push(b.core.id);
            }
            stays
        });
        drop(list);
        if !gone.is_empty() {
            shared.players.broadcast(frame(&RemoveEntities { entity_ids: gone }));
        }
    }
}

/// Where what a bobber hangs on is, and how tall: a creature, a player or a dropped item.
fn held(shared: &Shared, id: i32) -> Option<(V3, f64)> {
    if let Some((at, _, height)) = shared.mobs.body_of(id) {
        return Some((at, height));
    }
    if let Some(at) = shared.drops.place(id) {
        return Some((at, 0.25));
    }
    let who = shared.players.uuid_of_entity(id)?;
    shared.players.solid_bodies().into_iter().find(|p| p.0 == who).map(|p| (p.1, if p.2 { 1.5 } else { 1.8 }))
}

impl Thing for Bobber {
    fn core(&self) -> &Core {
        &self.core
    }

    fn core_mut(&mut self) -> &mut Core {
        &mut self.core
    }

    fn kind(&self) -> &'static str {
        "fishing_bobber"
    }

    fn size(&self) -> (f64, f64) {
        SIZE
    }

    fn owner(&self) -> (i32, Option<Uuid>) {
        (self.owner.1, Some(self.owner.0))
    }

    // (The game writes nothing of its own either: a bobber is never saved.)
    fn write(&self, _: &Shared, _: &Names, _: &mut Fields) {}

    fn read(&mut self, _: &Shared, _: &Names, _: &Tag) {}

    fn detail(&self) -> i32 {
        self.owner.1
    }

    fn looks(&self, _: &mut Vec<DataEntry>) -> u8 {
        0
    }
}

/// Bobbers, for commands. (None is made but by casting.)
impl Keeper for Fishing {
    fn each(&self, f: &mut dyn FnMut(&mut dyn Thing) -> bool) {
        let _ = self.list().iter_mut().all(|t| f(t));
    }

    fn take(&self, _: &Shared, id: i32) -> bool {
        let mut list = self.list();
        list.iter().position(|b| b.core.id == id).map(|i| list.remove(i)).is_some()
    }

    fn make(&self, _: &Shared, _: &'static str, _: Core, _: &mut dyn FnMut(&mut dyn Thing) -> bool) -> bool {
        false
    }
}

impl Bobber {
    fn say(&self, shared: &Shared, entry: DataEntry) {
        let c = self.core.cell();
        shared.players.broadcast_near(frame(&SetEntityData { entity_id: self.core.id, entries: vec![entry] }), c.0, c.2);
    }

    /// Whether it is still there (`FishingHook.tick`).
    fn tick(&mut self, shared: &Shared, bodies: &[crate::arrows::Body]) -> bool {
        self.age += 1;
        self.lying = if self.core.on_ground { self.lying + 1 } else { 0 };
        if self.lying >= LIES {
            return false;
        }
        let blocks = shared.world.blocks();
        let cell = self.core.cell();
        let water = |at: (i32, i32, i32)| shared.world.block_at_resident(at.0, at.1, at.2).and_then(|s| blocks.fluid_of(s)).filter(|f| f.0 == crate::fluid::Fluid::Water).map(|f| f.1);
        let level = water(cell);
        // (A source is eight ninths of a block high, flowing water less, and full with more above.)
        let deep = match level {
            None => 0.0,
            Some(_) if water((cell.0, cell.1 + 1, cell.2)).is_some() => 1.0,
            Some(l) if l == 0 || l >= 8 => 8.0 / 9.0,
            Some(l) => f64::from(8 - l) / 9.0,
        };
        match self.doing {
            Doing::Hooked(id) => {
                match held(shared, id) {
                    // (Their own games keep it on what it holds.)
                    Some((at, height)) => self.core.pos = (at.0, at.1 + height * 0.8, at.2),
                    None => {
                        self.doing = Doing::Flying;
                        self.say(shared, DataEntry::Int(HOOKED, 0));
                        self.sync(shared);
                    }
                }
                return true;
            }
            Doing::Flying if level.is_some() => {
                let v = self.core.vel;
                self.core.vel = (v.0 * 0.3, v.1 * 0.2, v.2 * 0.3);
                self.doing = Doing::Bobbing;
                self.sync(shared);
                return true;
            }
            Doing::Flying => {
                if let Some(id) = self.meets(shared, bodies) {
                    self.doing = Doing::Hooked(id);
                    self.core.vel = (0.0, 0.0, 0.0);
                    self.say(shared, DataEntry::Int(HOOKED, id + 1));
                    return true;
                }
            }
            Doing::Bobbing => {
                let v = self.core.vel;
                let mut force = self.core.pos.1 + v.1 - f64::from(cell.1) - deep;
                if force.abs() < 0.01 {
                    force += force.signum() * 0.1;
                }
                self.core.vel = (v.0 * 0.9, v.1 - force * shared.drops.roll() * 0.2, v.2 * 0.9);
                self.open = if self.biting > 0 || self.comes > 0 { self.open && self.dry < 10 && open_water(shared, cell) } else { true };
                if level.is_some() {
                    self.dry = (self.dry - 1).max(0);
                    if self.biting > 0 {
                        self.core.vel.1 -= 0.1 * shared.drops.roll() * shared.drops.roll();
                    }
                    self.wait(shared, cell);
                } else {
                    self.dry = (self.dry + 1).min(10);
                }
            }
        }
        if level.is_none() && !self.core.on_ground {
            self.core.vel.1 -= 0.03;
        }
        self.core.slide_among(shared, SIZE, 0.0, &[]);
        if let Some((down, _)) = self.core.bubbles(shared) {
            self.core.vel.1 += if down { -0.03 } else { 0.1 };
        }
        if self.doing == Doing::Flying && (self.core.on_ground || self.core.bumped) {
            self.core.vel = (0.0, 0.0, 0.0);
        }
        let v = self.core.vel;
        self.core.vel = (v.0 * 0.92, v.1 * 0.92, v.2 * 0.92);
        if self.age % 5 == 0 {
            self.sync(shared);
        }
        true
    }

    /// Tells players near where it is; their games move it in between.
    fn sync(&mut self, shared: &Shared) {
        self.core.tell(shared);
    }

    /// The first creature, player or dropped item in its way.
    fn meets(&self, shared: &Shared, bodies: &[crate::arrows::Body]) -> Option<i32> {
        let mine = self.owner.1;
        let ridden = shared.mount_of(self.owner.0).map_or(mine, |m| m.0);
        let (from, d) = (self.core.pos, self.core.vel);
        let met = crate::arrows::first_met(shared, from, d, self.age, bodies, &[mine, ridden]);
        let far = |p: V3| (p.0 - from.0).powi(2) + (p.1 - from.1).powi(2) + (p.2 - from.2).powi(2);
        let reach = met.map_or(f64::INFINITY, |m| far(m.1));
        let item = shared.drops.crossed(from, d).filter(|i| far(i.1) < reach);
        match (item, met) {
            (Some((id, _)), _) => Some(id),
            // (Boats and the like cannot be told of here; it only stops at them.)
            (None, Some((crate::arrows::Met::Body(id, _), _))) => held(shared, id).map(|_| id),
            _ => None,
        }
    }

    /// The fish: lured, on its way, and on the hook (`FishingHook.catchingFish`).
    fn wait(&mut self, shared: &Shared, cell: (i32, i32, i32)) {
        let roll = || shared.drops.roll();
        let between = |lo: f64, hi: f64| lo + roll() * (hi - lo);
        let above = (cell.0, cell.1 + 1, cell.2);
        let mut speed = 1;
        if roll() < 0.25 && crate::weather::rain_on(shared, above) {
            speed += 1;
        }
        if roll() < 0.5 && !crate::weather::open_from(shared, above.0, above.2).is_some_and(|top| top <= above.1) {
            speed -= 1;
        }
        let pos = self.core.pos;
        let surface = pos.1.floor() + 1.0;
        let blocks = shared.world.blocks();
        let in_water = |x: f64, z: f64| shared.world.block_at_resident(x.floor() as i32, (surface - 1.0).floor() as i32, z.floor() as i32).is_some_and(|s| blocks.fluid_of(s) == Some((crate::fluid::Fluid::Water, 0)));
        if self.biting > 0 {
            self.biting -= 1;
            if self.biting == 0 {
                (self.lured, self.comes) = (0, 0);
                self.say(shared, DataEntry::Bool(BITING, false));
            }
        } else if self.comes > 0 {
            self.comes -= speed;
            if self.comes > 0 {
                self.angle += (roll() - roll()) * 9.188;
                let (sin, cos) = self.angle.to_radians().sin_cos();
                let (x, z) = (pos.0 + sin * f64::from(self.comes) * 0.1, pos.2 + cos * f64::from(self.comes) * 0.1);
                if in_water(x, z) {
                    if roll() < 0.15 {
                        crate::particles::show(shared, "bubble", (x, surface - 0.1, z), (sin as f32, 0.1, cos as f32), 0.0, 1);
                    }
                    let (dx, dz) = (sin as f32 * 0.04, cos as f32 * 0.04);
                    crate::particles::show(shared, "fishing", (x, surface, z), (dz, 0.01, -dx), 1.0, 0);
                    crate::particles::show(shared, "fishing", (x, surface, z), (-dz, 0.01, dx), 1.0, 0);
                }
            } else {
                // A bite: the bobber dips with a splash.
                crate::sounds::play(shared, "entity.fishing_bobber.splash", sound_source::NEUTRAL, pos, 0.25, 1.0 + ((roll() - roll()) * 0.4) as f32);
                for kind in ["bubble", "fishing"] {
                    crate::particles::show(shared, kind, (pos.0, pos.1 + 0.5, pos.2), (0.25, 0.0, 0.25), 0.2, 6);
                }
                self.biting = between(20.0, 41.0) as i32;
                self.core.vel.1 = -0.4 * between(0.6, 1.0);
                self.say(shared, DataEntry::Bool(BITING, true));
            }
        } else if self.lured > 0 {
            self.lured -= speed;
            let tease = 0.15 + match self.lured {
                ..20 => f64::from(20 - self.lured) * 0.05,
                20..40 => f64::from(40 - self.lured) * 0.02,
                40..60 => f64::from(60 - self.lured) * 0.01,
                _ => 0.0,
            };
            if roll() < tease {
                let ((sin, cos), far) = (between(0.0, std::f64::consts::TAU).sin_cos(), between(2.5, 6.0));
                let (x, z) = (pos.0 + sin * far, pos.2 + cos * far);
                if in_water(x, z) {
                    crate::particles::show(shared, "splash", (x, surface, z), (0.1, 0.0, 0.1), 0.0, 2 + i32::from(roll() < 0.5));
                }
            }
            if self.lured <= 0 {
                self.angle = between(0.0, 360.0);
                self.comes = between(20.0, 81.0) as i32;
            }
        } else {
            self.lured = between(100.0, 601.0) as i32 - self.lure;
        }
    }
}

/// Whether a bobber floats in open water (`FishingHook.calculateOpenWater`): for two blocks
/// every way round it, the layer under it is all water, and from there up each layer is all
/// water or all air (lily pads count as air), with no water over air.
fn open_water(shared: &Shared, at: (i32, i32, i32)) -> bool {
    let blocks = shared.world.blocks();
    // 0 air, 1 water, 2 neither or mixed.
    let kind = |x: i32, y: i32, z: i32| match shared.world.block_at_resident(x, y, z) {
        Some(s) if blocks.is_air(s) || blocks.name_of(s) == "lily_pad" => 0,
        // (Kelp and bubble columns are water too; a waterlogged slab is not.)
        Some(s) if blocks.fluid_of(s).is_some_and(|f| f.0 == crate::fluid::Fluid::Water && f.1 == 0) && crate::physics::boxes_of(s).is_empty() => 1,
        _ => 2,
    };
    let mut below = 2;
    for y in at.1 - 1..=at.1 + 2 {
        let first = kind(at.0 - 2, y, at.2 - 2);
        let layer = if (-2..=2).all(|dx| (-2..=2).all(|dz| kind(at.0 + dx, y, at.2 + dz) == first)) { first } else { 2 };
        if layer == 2 || layer == 0 && below == 2 || layer == 1 && below == 0 {
            return false;
        }
        below = layer;
    }
    true
}

/// The line is reeled in (`FishingHook.retrieve`): what is on it comes along. Returns how much
/// that wears the rod: nothing, for an empty line.
fn retrieve(shared: &Shared, b: &Bobber, rod: &crate::menu::Stack) -> u32 {
    let Some(to) = shared.players.solid_bodies().into_iter().find(|p| p.0 == b.owner.0).map(|p| p.1) else { return 0 };
    let pos = b.core.pos;
    let d = (to.0 - pos.0, to.1 - pos.1, to.2 - pos.2);
    let mut worn = 0;
    if let Doing::Hooked(id) = b.doing {
        let pull = (d.0 * 0.1, d.1 * 0.1, d.2 * 0.1);
        let item = shared.drops.nudge(&shared.players, id, pull);
        if !item {
            shared.mobs.fling(id, pull);
        }
        // (A player's own game pulls them.)
        shared.players.broadcast_near(frame(&EntityEvent { entity_id: b.core.id, event: 31 }), pos.0.floor() as i32, pos.2.floor() as i32);
        crate::advancements::award(shared, b.owner.0, "fishing_rod_hooked", &Default::default());
        worn = if item { 3 } else { 5 };
    } else if b.biting > 0 {
        // The game's own fishing table decides, with luck of the sea moving the weights and
        // open water gating the treasure.
        let mut case = crate::script::loot::Case::at(shared, pos);
        case.luck = b.luck + shared.players.attribute(b.owner.0, "luck");
        case.open_water = b.open;
        case.tool = Some(rod.to_raw());
        let far = (d.0 * d.0 + d.1 * d.1 + d.2 * d.2).sqrt();
        let vel = (d.0 * 0.1, d.1 * 0.1 + far.sqrt() * 0.08, d.2 * 0.1);
        for stack in crate::script::loot::named("gameplay/fishing", &case).unwrap_or_default() {
            let caught = crate::drops::item_name(crate::menu::Stack::from_raw(&stack).item);
            crate::advancements::award(shared, b.owner.0, "fishing_rod_hooked", &crate::advancements::Event { item: caught, ..Default::default() });
            let (id, named) = (shared.next_entity_id(), if happen::wanted(Of::Fish) { crate::java::looks::item(&stack) } else { String::new() });
            shared.drops.spawn_moving(&shared.players, id, pos, vel, stack, 0);
            if happen::tell(Of::Fish, || about![b.owner.0, "caught", id, named]).no() {
                crate::things::remove(shared, id);
                continue;
            }
            shared.orbs.drop_xp(shared, (to.0, to.1 + 0.5, to.2 + 0.5), 1 + (shared.drops.roll() * 6.0) as u32);
            if caught.is_some_and(|n| crate::script::packs::in_tag("item", "fishes", n)) {
                shared.statistics.one(b.owner.0, "fish_caught");
            }
        }
        worn = 1;
    }
    if b.core.on_ground { 2 } else { worn }
}

#[cfg(test)]
mod tests {
    #[test]
    fn treasure_wants_open_water() {
        let shared = crate::mobs::tests::flat_with_a_player();
        let water = shared.world.blocks().state_of("water").unwrap();
        // A pond five by five and two deep, open to the sky: the bobber floats in its top layer.
        for x in 28..=32 {
            for z in 28..=32 {
                for y in [-62, -61] {
                    shared.edit_block((x, y, z), water).unwrap();
                }
            }
        }
        assert!(super::open_water(&shared, (30, -61, 30)));
        assert!(!super::open_water(&shared, (31, -61, 30)), "too near the bank");
        // A lily pad on it does no harm; a block in it does.
        shared.edit_block((31, -60, 31), shared.world.blocks().state_of("lily_pad").unwrap()).unwrap();
        assert!(super::open_water(&shared, (30, -61, 30)));
        shared.edit_block((29, -61, 29), shared.world.blocks().state_of("stone").unwrap()).unwrap();
        assert!(!super::open_water(&shared, (30, -61, 30)));
    }

    #[test]
    fn a_creature_is_hooked_and_pulled_in() {
        use super::{Doing, Used};
        let shared = crate::mobs::tests::flat_with_a_player();
        let me = (uuid::Uuid::from_u128(1), 99);
        let feet = shared.players.solid_bodies()[0].1;
        shared.mobs.summon(&shared, "cow", (feet.0, feet.1, feet.2 + 3.5));
        let cow = shared.mobs.state_ids_for_tests()[0];
        let rod = crate::menu::Stack::new(crate::drops::item_named("fishing_rod").unwrap(), 1);
        let eyes = (feet.0, feet.1 + 1.62, feet.2);
        assert_eq!(shared.fishing.use_rod(&shared, me, eyes, (0.0, 5.0), &rod), Used::Cast);
        for _ in 0..20 {
            shared.fishing.tick(&shared);
        }
        assert_eq!(shared.fishing.list()[0].doing, Doing::Hooked(cow), "the line is in the cow");
        // Wherever the cow is, the bobber is on it.
        let at = shared.mobs.body_of(cow).unwrap().0;
        assert!((shared.fishing.list()[0].core.pos.0 - at.0).abs() < 0.01 && (shared.fishing.list()[0].core.pos.2 - at.2).abs() < 0.01);
        // Reeled in: the cow is jerked towards the fisher, and the rod wears by five.
        assert_eq!(shared.fishing.use_rod(&shared, me, eyes, (0.0, 5.0), &rod), Used::Reeled(5));
        assert!(!shared.fishing.has_line(me.0));
        let pulled = shared.mobs.velocity_for_tests(cow);
        assert!(pulled.2 < -0.1 && pulled.0.abs() < 0.05, "{pulled:?}");
    }

    #[test]
    fn a_fish_bites_and_an_empty_line_wears_nothing() {
        use super::{Doing, Used};
        let shared = crate::mobs::tests::flat_with_a_player();
        let me = (uuid::Uuid::from_u128(1), 99);
        let feet = shared.players.solid_bodies()[0].1;
        let rod = crate::menu::Stack::new(crate::drops::item_named("fishing_rod").unwrap(), 1);
        let eyes = (feet.0, feet.1 + 1.62, feet.2);
        // Onto dry land: it comes to rest there, and drags on the rod a little.
        let cast = || assert_eq!(shared.fishing.use_rod(&shared, me, eyes, (0.0, 0.0), &rod), Used::Cast);
        cast();
        let first = shared.fishing.list()[0].core.vel;
        assert!((first.2 - 1.1).abs() < 0.02, "{first:?}");
        assert_eq!(shared.fishing.use_rod(&shared, me, eyes, (0.0, 0.0), &rod), Used::Reeled(0), "still in the air");
        // Into a pond.
        let water = shared.world.blocks().state_of("water").unwrap();
        let c = (feet.0.floor() as i32, feet.2.floor() as i32);
        for x in -6..=6 {
            for z in 3..=20 {
                for y in [-62, -61] {
                    shared.edit_block((c.0 + x, y, c.1 + z), water).unwrap();
                }
            }
        }
        cast();
        let mut waited = 0;
        while shared.fishing.list()[0].biting == 0 {
            shared.fishing.tick(&shared);
            waited += 1;
            assert!(waited < 2000, "no bite: {:?}", shared.fishing.list()[0].core.pos);
        }
        let b = shared.fishing.list()[0].core.pos;
        assert_eq!(shared.fishing.list()[0].doing, Doing::Bobbing);
        assert!(waited > 120 && (b.1 + 60.1).abs() < 0.6, "{waited} {b:?}");
        let before = shared.drops.positions().len();
        assert_eq!(shared.fishing.use_rod(&shared, me, eyes, (0.0, 0.0), &rod), Used::Reeled(1));
        assert_eq!(shared.drops.positions().len(), before + 1);
        // A dropped item is hooked too, and wears the rod by three.
        shared.drops.spawn_moving(&shared.players, 7000, (feet.0, eyes.1 - 0.2, feet.2 + 3.0), (0.0, 0.0, 0.0), crate::drops::stack_of(1, 1), 0);
        cast();
        for _ in 0..4 {
            shared.fishing.tick(&shared);
        }
        assert_eq!(shared.fishing.list()[0].doing, Doing::Hooked(7000));
        assert_eq!(shared.fishing.use_rod(&shared, me, eyes, (0.0, 0.0), &rod), Used::Reeled(3));
    }

    #[test]
    fn every_kind_of_catch_comes_from_the_game_s_tables() {
        let shared = crate::script::tests::flat(None);
        let gift = |table: &str| crate::script::loot::gift(&shared, table, (0.0, -60.0, 0.0));
        for table in ["gameplay/fishing/fish", "gameplay/fishing/junk", "gameplay/fishing/treasure"] {
            assert!((0..50).any(|_| !gift(table).is_empty()), "{table} gave nothing");
        }
        let fish: Vec<&str> = (0..200).flat_map(|_| gift("gameplay/fishing/fish")).filter_map(|s| crate::container::item_of(&s)).filter_map(crate::drops::item_name).collect();
        assert!(fish.contains(&"cod") && fish.contains(&"salmon"), "{fish:?}");
    }
}
