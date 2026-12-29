//! What monsters shoot that is seen in flight: a ghast's fireballs, a blaze's
//! small ones and a shulker's bullets. Fireballs fly straight and speed up
//! (`AbstractHurtingProjectile`); a hit turns one back the way the player
//! looks. Bullets home in on their player and lift them off the ground.

use std::sync::Mutex;

use titan_protocol::packets::play::{DataEntry, RemoveEntities, SetEntityMotion};
use uuid::Uuid;

use crate::nbt::Tag;
use crate::players::frame;
use crate::state::Shared;
use crate::things::{self, Core, Fields, Keeper, Names, Thing};

type Vec3 = (f64, f64, f64);
type Pos = (i32, i32, i32);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    /// A ghast's: it blows up where it lands, and sets fire round it.
    Fireball,
    /// A blaze's: it burns what it hits and lights fire where it lands.
    Small,
    /// A shulker's: it follows its player and makes them float.
    Bullet,
    /// A breeze's: a gust that bursts where it lands and throws players back.
    WindCharge,
    /// One a player threw.
    PlayerWind,
    /// The dragon's: it leaves a cloud of its breath where it lands.
    Breath,
    /// The wither's: it bursts where it lands and withers whoever it hits.
    WitherSkull,
    /// A llama's: it flies straight and hurts whoever it lands on.
    Spit,
}

impl Kind {
    /// The kind of harm it does, and its own name.
    fn harm(self) -> (&'static str, &'static str) {
        match self {
            Kind::Fireball => ("fireball", "fireball"),
            Kind::Small => ("fireball", "small_fireball"),
            Kind::Bullet => ("mob_projectile", "shulker_bullet"),
            Kind::WindCharge => ("wind_charge", "breeze_wind_charge"),
            Kind::PlayerWind => ("wind_charge", "wind_charge"),
            Kind::Breath => ("indirect_magic", "dragon_fireball"),
            Kind::WitherSkull => ("wither_skull", "wither_skull"),
            Kind::Spit => ("spit", "llama_spit"),
        }
    }

    fn named(name: &str) -> Option<Self> {
        [Kind::Fireball, Kind::Small, Kind::Bullet, Kind::WindCharge, Kind::PlayerWind, Kind::Breath, Kind::WitherSkull, Kind::Spit].into_iter().find(|k| k.harm().1 == name)
    }
}

/// A fireball speeds up by this much each tick and keeps this much of its speed.
const PUSH: f64 = 0.1;
const DRAG: f64 = 0.95;
/// How fast a bullet flies.
const BULLET_SPEED: f64 = 0.15;

struct Shot {
    core: Core,
    kind: Kind,
    /// The creature that shot it, which it passes through; and its id for good, where it is not about.
    owner: i32,
    owned: Option<Uuid>,
    /// The player who turned it back, if one did: then it hits creatures.
    returned: Option<(Uuid, i32)>,
    /// A bullet's player.
    target: Option<Uuid>,
    /// Which way a bullet goes now, for how many ticks more, and how fast it means to.
    way: Pos,
    steps: i32,
    aim: Vec3,
    /// How much a fireball speeds up by, how hard it goes off, and the item it looks like.
    push: f64,
    power: f32,
    stack: Vec<u8>,
    /// A blue skull: slower.
    dangerous: bool,
    /// It has been over land that is there: when it leaves it, it is gone.
    begun: bool,
}

crate::things::has_core!(Shot);

impl Shot {
    fn of(core: Core, kind: Kind, owner: i32) -> Self {
        Self { core, kind, owner, owned: None, returned: None, target: None, way: (0, 1, 0), steps: 0, aim: (0.0, 0.0, 0.0), push: PUSH, power: 1.0, stack: vec![0], dangerous: false, begun: false }
    }

    fn side(&self) -> f64 {
        if matches!(self.kind, Kind::Fireball | Kind::Breath) { 1.0 } else { 0.3125 }
    }

    /// A bullet goes along one axis at a time, turning towards whoever it is after
    /// (`ShulkerBullet.tick`); with nobody to follow it falls.
    fn homes(&mut self, shared: &Shared, players: &[(Uuid, Vec3)], creatures: &[(Uuid, Vec3, f64)]) {
        let target = self.target.and_then(|t| players.iter().find(|p| p.0 == t).map(|p| (p.1, 1.8)).or_else(|| creatures.iter().find(|c| c.0 == t).map(|c| (c.1, c.2))));
        let Some((at, height)) = target else {
            self.target = None;
            if !self.floats() {
                self.vel.1 -= 0.04;
            }
            return;
        };
        let more = |v: f64| (v * 1.025).clamp(-1.0, 1.0);
        self.aim = (more(self.aim.0), more(self.aim.1), more(self.aim.2));
        let (v, a) = (self.vel, self.aim);
        self.vel = (v.0 + (a.0 - v.0) * 0.2, v.1 + (a.1 - v.1) * 0.2, v.2 + (a.2 - v.2) * 0.2);
        let axis = |w: Pos| (w.0 != 0, w.1 != 0, w.2 != 0);
        if self.steps > 0 {
            self.steps -= 1;
            if self.steps == 0 {
                self.turns(shared, axis(self.way), at, height);
            }
        }
        let c = self.cell();
        let next = (c.0 + self.way.0, c.1 + self.way.1, c.2 + self.way.2);
        let there = (at.0.floor() as i32, at.1.floor() as i32, at.2.floor() as i32);
        let level = self.way.0 != 0 && c.0 == there.0 || self.way.1 != 0 && c.1 == there.1 || self.way.2 != 0 && c.2 == there.2;
        if level || shared.world.block_at_resident(next.0, next.1, next.2).is_some_and(|s| crate::physics::face_full(s, (0, 1, 0))) {
            self.turns(shared, axis(self.way), at, height);
        }
    }

    /// It picks another way to go, not along the axis it went.
    fn turns(&mut self, shared: &Shared, avoid: (bool, bool, bool), at: Vec3, height: f64) {
        let c = self.cell();
        let to = (at.0.floor() as i32, (at.1 + height * 0.5).floor() as i32, at.2.floor() as i32);
        let air = |d: Pos| shared.world.block_at_resident(c.0 + d.0, c.1 + d.1, c.2 + d.2).is_some_and(|s| shared.world.blocks().is_air(s));
        let mut goal = (f64::from(to.0) + 0.5, f64::from(to.1) + height * 0.5, f64::from(to.2) + 0.5);
        let mid = (f64::from(to.0) + 0.5 - self.pos.0, f64::from(to.1) + 0.5 - self.pos.1, f64::from(to.2) + 0.5 - self.pos.2);
        self.way = (0, 0, 0);
        if mid.0 * mid.0 + mid.1 * mid.1 + mid.2 * mid.2 >= 4.0 {
            let ways = [(!avoid.0, ((to.0 - c.0).signum(), 0, 0)), (!avoid.1, (0, (to.1 - c.1).signum(), 0)), (!avoid.2, (0, 0, (to.2 - c.2).signum()))];
            let ways: Vec<Pos> = ways.into_iter().filter(|w| w.0 && w.1 != (0, 0, 0) && air(w.1)).map(|w| w.1).collect();
            let any = || [(0, -1, 0), (0, 1, 0), (0, 0, -1), (0, 0, 1), (-1, 0, 0), (1, 0, 0)][crate::enchant::chance(6) as usize];
            self.way = if ways.is_empty() {
                let mut way = any();
                for _ in 0..5 {
                    if air(way) {
                        break;
                    }
                    way = any();
                }
                way
            } else {
                ways[crate::enchant::chance(ways.len() as u32) as usize]
            };
            goal = (self.pos.0 + f64::from(self.way.0), self.pos.1 + f64::from(self.way.1), self.pos.2 + f64::from(self.way.2));
        }
        let to = (goal.0 - self.pos.0, goal.1 - self.pos.1, goal.2 - self.pos.2);
        let to = if to.0.abs() + to.1.abs() + to.2.abs() < 1.0e-9 { to } else { norm(to) };
        self.aim = (to.0 * BULLET_SPEED, to.1 * BULLET_SPEED, to.2 * BULLET_SPEED);
        self.steps = 10 + crate::enchant::chance(5) as i32 * 10;
    }
}

impl Thing for Shot {
    fn core(&self) -> &Core {
        &self.core
    }

    fn core_mut(&mut self) -> &mut Core {
        &mut self.core
    }

    fn kind(&self) -> &'static str {
        self.kind.harm().1
    }

    fn size(&self) -> (f64, f64) {
        (self.side(), self.side())
    }

    fn owner(&self) -> (i32, Option<Uuid>) {
        (self.owner, self.returned.map(|r| r.0).filter(|u| !u.is_nil()).or(self.owned))
    }

    fn detail(&self) -> i32 {
        self.owner
    }

    fn write(&self, _: &Shared, who: &Names, f: &mut Fields) {
        f.extend(self.owner().1.or_else(|| who.uuid(self.owner)).map(|u| ("Owner".to_owned(), crate::script::uuid_tag(u))));
        f.push(("HasBeenShot".to_owned(), Tag::Byte(1)));
        if self.kind == Kind::Bullet {
            f.push(("Steps".to_owned(), Tag::Int(self.steps)));
            let way = [(0, -1, 0), (0, 1, 0), (0, 0, -1), (0, 0, 1), (-1, 0, 0), (1, 0, 0)].iter().position(|w| *w == self.way);
            f.extend(way.map(|w| ("Dir".to_owned(), Tag::Int(w as i32))));
            for (k, v) in [("TXD", self.aim.0), ("TYD", self.aim.1), ("TZD", self.aim.2)] {
                f.push((k.to_owned(), Tag::Double(v)));
            }
            f.extend(self.target.map(|u| ("Target".to_owned(), crate::script::uuid_tag(u))));
            return;
        }
        f.push(("acceleration_power".to_owned(), Tag::Double(self.push)));
        things::item_field(f, "Item", &self.stack);
        match self.kind {
            Kind::Fireball => f.push(("ExplosionPower".to_owned(), Tag::Byte(self.power as i8))),
            Kind::WitherSkull => f.push(("dangerous".to_owned(), Tag::Byte(i8::from(self.dangerous)))),
            _ => {}
        }
    }

    fn read(&mut self, _: &Shared, who: &Names, t: &Tag) {
        (self.owner, self.owned) = who.owner(t, "Owner");
        self.returned = who.player(self.owner).map(|u| (u, self.owner)).or((self.kind == Kind::PlayerWind).then_some((Uuid::nil(), 0)));
        self.push = things::double(t, "acceleration_power").unwrap_or(if matches!(self.kind, Kind::WindCharge | Kind::PlayerWind) { 0.0 } else { PUSH });
        self.power = things::int(t, "ExplosionPower").unwrap_or(1).clamp(0, 127) as f32;
        self.dangerous = things::yes(t, "dangerous");
        self.stack = things::item(t, "Item").unwrap_or_else(|| vec![0]);
        self.steps = things::int(t, "Steps").unwrap_or(0);
        let part = |k: &str| things::double(t, k).unwrap_or(0.0);
        self.aim = (part("TXD"), part("TYD"), part("TZD"));
        self.way = things::int(t, "Dir").and_then(|w| [(0, -1, 0), (0, 1, 0), (0, 0, -1), (0, 0, 1), (-1, 0, 0), (1, 0, 0)].get(w as usize).copied()).unwrap_or((0, 0, 0));
        self.target = t.get("Target").and_then(crate::script::uuid_of);
        self.begun = false;
    }

    fn looks(&self, out: &mut Vec<DataEntry>) -> u8 {
        match self.kind {
            Kind::Fireball | Kind::Small if self.stack.len() > 1 => out.push(DataEntry::Raw(8, things::serial::STACK, self.stack.clone())),
            Kind::WitherSkull if self.dangerous => out.push(DataEntry::Bool(8, true)),
            _ => {}
        }
        0
    }
}

impl Keeper for Shots {
    fn each(&self, f: &mut dyn FnMut(&mut dyn Thing) -> bool) {
        let _ = self.list().iter_mut().all(|t| f(t));
    }

    fn take(&self, _: &Shared, id: i32) -> bool {
        let mut list = self.list();
        list.iter().position(|t| t.id == id).map(|i| list.remove(i)).is_some()
    }

    fn make(&self, _: &Shared, kind: &'static str, core: Core, set: &mut dyn FnMut(&mut dyn Thing) -> bool) -> bool {
        let Some(kind) = Kind::named(kind) else { return false };
        let mut t = Shot::of(core, kind, 0);
        if set(&mut t) {
            self.list().push(t);
        }
        true
    }
}

/// A shot that landed: its kind, where, the player and creature it hit, who turned it back, who shot it.
type Landing = ((Kind, f32), Vec3, Option<Uuid>, Option<i32>, Option<(Uuid, i32)>, i32);

#[derive(Default)]
pub struct Shots(Mutex<Vec<Shot>>);

fn norm(v: Vec3) -> Vec3 {
    let l = (v.0 * v.0 + v.1 * v.1 + v.2 * v.2).sqrt().max(1e-6);
    (v.0 / l, v.1 / l, v.2 / l)
}

fn sound(shared: &Shared, name: &str, at: Vec3) {
    if let Some(sound) = crate::sounds::id(name) {
        shared.players.broadcast_near(frame(&titan_protocol::packets::play::Sound { sound, source: titan_protocol::packets::play::sound_source::HOSTILE, pos: at, volume: 1.0, pitch: 1.0 }), at.0.floor() as i32, at.2.floor() as i32);
    }
}

impl Shots {
    fn list(&self) -> std::sync::MutexGuard<'_, Vec<Shot>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// `owner` shoots from `from` towards `at` (a bullet after `target`).
    pub fn fire(&self, shared: &Shared, kind: Kind, owner: i32, from: Vec3, at: Vec3, target: Option<Uuid>) {
        let dir = norm((at.0 - from.0, at.1 - from.1, at.2 - from.2));
        let vel = match kind {
            Kind::Bullet => (0.0, 0.0, 0.0),
            Kind::WindCharge => (dir.0 * 0.7, dir.1 * 0.7, dir.2 * 0.7),
            _ => dir,
        };
        let mut s = Shot { target, ..Shot::of(Core::new(shared, from, vel), kind, owner) };
        if kind == Kind::Bullet {
            s.turns(shared, (false, true, false), (at.0, at.1 - 1.0, at.2), 1.8);
        }
        things::born(shared, &mut s);
        self.list().push(s);
    }

    /// A player throws a wind charge from `from`.
    pub fn throw(&self, shared: &Shared, by: (Uuid, i32), from: Vec3, vel: Vec3) {
        let mut s = Shot { returned: Some(by), ..Shot::of(Core::new(shared, from, vel), Kind::PlayerWind, by.1) };
        things::born(shared, &mut s);
        self.list().push(s);
    }

    /// Lets one fly that nobody threw.
    pub fn shoot(&self, shared: &Shared, kind: Kind, from: Vec3, vel: Vec3, stack: Vec<u8>) {
        let mut s = Shot { stack, ..Shot::of(Core::new(shared, from, vel), kind, 0) };
        things::born(shared, &mut s);
        self.list().push(s);
    }

    /// A player hit something: a fireball goes back the way they look (from
    /// `eye` through it), a bullet breaks. Returns whether it was one of these.
    pub fn attack(&self, shared: &Shared, eye: Vec3, by: (Uuid, i32), entity_id: i32) -> bool {
        let mut list = self.list();
        let Some(i) = list.iter().position(|s| s.id == entity_id) else { return false };
        let s = &mut list[i];
        if s.kind == Kind::Bullet {
            let s = list.remove(i);
            drop(list);
            sound(shared, "entity.shulker_bullet.hurt", s.pos);
            crate::particles::show(shared, "crit", s.pos, (0.2, 0.2, 0.2), 0.0, 10);
            shared.players.broadcast(frame(&RemoveEntities { entity_ids: vec![s.id] }));
            return true;
        }
        // (Only a ghast's and the gusts can be turned back.)
        if matches!(s.kind, Kind::Small | Kind::Breath | Kind::WitherSkull) {
            return true;
        }
        let speed = (s.vel.0 * s.vel.0 + s.vel.1 * s.vel.1 + s.vel.2 * s.vel.2).sqrt().max(1.0);
        let dir = norm((s.pos.0 - eye.0, s.pos.1 - eye.1, s.pos.2 - eye.2));
        s.vel = (dir.0 * speed, dir.1 * speed, dir.2 * speed);
        s.returned = Some(by);
        let (id, pos, vel, power) = (s.id, s.pos, s.vel, s.push);
        drop(list);
        let (x, z) = (pos.0.floor() as i32, pos.2.floor() as i32);
        shared.players.broadcast_near(frame(&SetEntityMotion { entity_id: id, velocity: vel }), x, z);
        shared.players.broadcast_near(frame(&titan_protocol::packets::play::ProjectilePower { entity_id: id, power }), x, z);
        true
    }

    pub fn tick(&self, shared: &Shared) {
        // (Who is about is asked before the shots are held: creatures shoot while they are held,
        // so waiting for them here could stop the server for good.)
        let after: Vec<Uuid> = {
            let list = self.list();
            if list.is_empty() {
                return;
            }
            list.iter().filter_map(|s| s.target).collect()
        };
        let targets = shared.players.targets();
        let creatures = shared.mobs.bodies();
        // What landed: (shot, where, the player it hit, the creature it hit).
        let mut landed: Vec<Landing> = Vec::new();
        let mut gone = Vec::new();
        let ticks = shared.world_ticks();
        let boxes: Vec<(Uuid, Vec3, f64)> = if after.iter().any(|t| !targets.iter().any(|p| p.0 == *t)) {
            shared.mobs.names_now().into_iter().filter_map(|(id, uuid)| creatures.iter().find(|c| c.0 == id).map(|c| (uuid, c.1, c.2))).collect()
        } else {
            Vec::new()
        };
        let mut list = self.list();
        list.retain_mut(|s| {
            if !s.awake(shared) && !s.begun {
                return true;
            }
            s.begun = true;
            match s.kind {
                Kind::Bullet => s.homes(shared, &targets, &boxes),
                // A gust keeps its speed.
                Kind::WindCharge | Kind::PlayerWind => {}
                _ => {
                    let d = norm(s.vel);
                    let drag = if s.dangerous { 0.73 } else { DRAG };
                    s.vel = ((s.vel.0 + d.0 * s.push) * drag, (s.vel.1 + d.1 * s.push) * drag, (s.vel.2 + d.2 * s.push) * drag);
                }
            }
            let steps = ((s.vel.0.abs().max(s.vel.1.abs()).max(s.vel.2.abs()) / 0.4).ceil() as i32).max(1);
            for _ in 0..steps {
                s.pos = (s.pos.0 + s.vel.0 / f64::from(steps), s.pos.1 + s.vel.1 / f64::from(steps), s.pos.2 + s.vel.2 / f64::from(steps));
                let cell = (s.pos.0.floor() as i32, s.pos.1.floor() as i32, s.pos.2.floor() as i32);
                let size = if matches!(s.kind, Kind::Fireball | Kind::Breath) { 0.8 } else { 0.5 };
                let player = targets.iter().find(|(id, p)| Some(*id) != s.returned.map(|r| r.0) && (p.0 - s.pos.0).abs() < size && (p.2 - s.pos.2).abs() < size && s.pos.1 >= p.1 - size * 0.5 && s.pos.1 <= p.1 + 1.8 + size * 0.5).map(|(id, _)| *id);
                // Creatures stand in the way of what a player turned back (and of other creatures' shots, but not their own).
                let creature = creatures.iter().find(|(id, p, h)| *id != s.owner && (p.0 - s.pos.0).abs() < size + 0.3 && (p.2 - s.pos.2).abs() < size + 0.3 && s.pos.1 >= p.1 - 0.3 && s.pos.1 <= p.1 + h).map(|(id, _, _)| *id);
                let resident = shared.world.is_resident(cell.0 >> 4, cell.2 >> 4);
                let blocked = resident && !crate::mobs::passable(shared, cell.0, cell.1, cell.2) && shared.world.block_at(cell.0, cell.1, cell.2).is_some_and(|b| shared.world.blocks().liquid_of(b).is_none());
                if player.is_some() || creature.is_some() || blocked || !resident || s.lost(shared) {
                    if resident && !s.lost(shared) {
                        landed.push(((s.kind, s.power), s.pos, player, creature, s.returned, s.owner));
                    }
                    gone.push(s.id);
                    return false;
                }
            }
            // Bullets go where the server says; fireballs are told now and then, to keep clients in step.
            if s.kind == Kind::Bullet || (ticks + i64::from(s.id)) % 10 == 0 {
                s.tell(shared);
            }
            true
        });
        drop(list);
        if !gone.is_empty() {
            shared.players.broadcast(frame(&RemoveEntities { entity_ids: gone }));
        }
        let griefing = shared.rules.on(crate::gamerules::rule::MOB_GRIEFING);
        for ((kind, power), at, player, creature, returned, owner) in landed {
            // (A shulker's bullet and a llama's spit break nothing.)
            if player.is_none() && creature.is_none() && !matches!(kind, Kind::Bullet | Kind::Spit) {
                let cell = (at.0.floor() as i32, at.1.floor() as i32, at.2.floor() as i32);
                crate::building::hit_by_projectile(shared, cell, at, returned.map(|r| r.0));
                // (Fireballs burn; skulls, gusts and a dragon's breath do not.)
                if matches!(kind, Kind::Fireball | Kind::Small) {
                    crate::building::hit_by_fire(shared, cell, (-1, "fireball", at), returned.map(|r| r.0), owner);
                }
            }
            let (cause, what) = match kind.harm() {
                // Nobody's: a dispenser's fireball, or a skull whose wither is not about.
                ("fireball", what) if returned.is_none() && owner == 0 => ("unattributed_fireball", what),
                ("wither_skull", what) if returned.is_none() && owner == 0 => ("magic", what),
                known => known,
            };
            let setter = returned.map_or(if owner == 0 { crate::explosion::Setter::Nobody } else { crate::explosion::Setter::Creature(owner) }, crate::explosion::Setter::Player);
            // (What a player threw or turned back is as hard whatever the difficulty, and so is nobody's.)
            let hit = |p: Uuid, amount: f32| {
                let (amount, by) = returned.map_or((if owner == 0 { amount } else { shared.rules.monster_damage(amount) }, owner), |r| (amount, r.1));
                shared.players.strike(p, crate::players::Blow { amount, cause, by, direct: Some(what), push: Some((0.0, 0.0)), ..Default::default() });
            };
            match kind {
                Kind::Fireball => {
                    if let Some(p) = player {
                        hit(p, 6.0);
                    }
                    if let Some(c) = creature {
                        shared.mobs.shot(shared, c, at, (returned, owner), 6.0, (cause, what));
                    }
                    crate::explosion::explode_as(shared, at, power, crate::explosion::By::Monster, setter, "fireball");
                    // It leaves fires round where it went off.
                    if griefing {
                        let c = (at.0.floor() as i32, at.1.floor() as i32, at.2.floor() as i32);
                        for (i, d) in [(0, 0), (1, 0), (-1, 0), (0, 1), (0, -1)].into_iter().enumerate() {
                            if i == 0 || shared.drops.roll() < 0.3 {
                                for y in (c.1 - 2..=c.1 + 1).rev() {
                                    if crate::fire::light(shared, (c.0 + d.0, y, c.2 + d.1), "FIREBALL", None) {
                                        break;
                                    }
                                }
                            }
                        }
                    }
                }
                Kind::Small => {
                    if let Some(p) = player {
                        hit(p, 5.0);
                        shared.players.ignite(p, 5);
                    } else if let Some(c) = creature {
                        shared.mobs.shot(shared, c, at, (returned, owner), 5.0, (cause, what));
                    } else if griefing {
                        // Where it struck a block it lights fire, on the side it came from.
                        let c = (at.0.floor() as i32, at.1.floor() as i32, at.2.floor() as i32);
                        let _ = [(0, 1, 0), (1, 0, 0), (-1, 0, 0), (0, 0, 1), (0, 0, -1), (0, -1, 0)].iter().any(|d| crate::fire::light(shared, (c.0 + d.0, c.1 + d.1, c.2 + d.2), "FIREBALL", None));
                    }
                }
                Kind::Breath => shared.clouds.burst(shared, at, owner),
                Kind::WitherSkull => {
                    let hard = if cause == "magic" { 5.0 } else { 8.0 };
                    if let Some(p) = player {
                        hit(p, hard);
                        // Withering: ten seconds on normal, forty on hard.
                        let ticks = match shared.rules.difficulty() {
                            2 => 200,
                            3 => 800,
                            _ => 0,
                        };
                        if ticks > 0 {
                            shared.players.give_effect(p, crate::effects::Effect { id: crate::effects::id::WITHER, amplifier: 1, ticks, how: 0 });
                        }
                    }
                    if let Some(c) = creature {
                        shared.mobs.shot(shared, c, at, (returned, owner), hard, (cause, what));
                    }
                    crate::explosion::explode_as(shared, at, 1.0, crate::explosion::By::Monster, setter, "wither_skull");
                }
                Kind::WindCharge | Kind::PlayerWind => {
                    if let Some(p) = player {
                        hit(p, 1.0);
                    }
                    if let Some(c) = creature {
                        shared.mobs.shot(shared, c, at, (returned, owner), 1.0, kind.harm());
                    }
                    let mine = kind == Kind::PlayerWind;
                    let (radius, push, sound) = if mine { (1.2, 1.22, "entity.wind_charge.wind_burst") } else { (3.0, 1.0, "entity.breeze.wind_burst") };
                    let cause = if mine { Some("wind_charge") } else { Some("breeze_wind_charge") };
                    crate::explosion::burst(shared, at, radius, &crate::explosion::Burst { by: returned, soft: mine, cause, ..crate::explosion::Burst::of_wind(push, sound) });
                }
                Kind::Bullet => {
                    if let Some(p) = player {
                        hit(p, 4.0);
                        shared.players.give_effect(p, crate::effects::Effect { id: crate::effects::id::LEVITATION, amplifier: 0, ticks: 200, how: 0 });
                    } else if let Some(c) = creature {
                        shared.mobs.shot(shared, c, at, (returned, owner), 4.0, kind.harm());
                    }
                    sound(shared, "entity.shulker_bullet.hit", at);
                    crate::particles::show(shared, "explosion", at, (0.0, 0.0, 0.0), 0.0, 1);
                }
                Kind::Spit => {
                    if let Some(p) = player {
                        hit(p, 1.0);
                    }
                    if let Some(c) = creature {
                        shared.mobs.shot(shared, c, at, (returned, owner), 1.0, kind.harm());
                    }
                }
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn count(&self) -> usize {
        self.list().len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flat() -> std::sync::Arc<Shared> {
        let config = crate::config::Config { world_dir: std::path::PathBuf::new(), world_type: "flat".to_owned(), online_mode: false, ..Default::default() };
        std::sync::Arc::new(Shared::new(config, Default::default()).unwrap())
    }

    #[test]
    fn a_fireball_speeds_up_and_goes_off_against_the_ground() {
        let shared = flat();
        shared.shots.fire(&shared, Kind::Fireball, -1, (8.0, -40.0, 8.0), (8.0, -100.0, 8.0), None);
        assert_eq!(shared.shots.count(), 1);
        for _ in 0..40 {
            shared.advance_world();
            shared.shots.tick(&shared);
        }
        assert_eq!(shared.shots.count(), 0, "it hit the ground");
        // The ground is broken where it went off.
        assert!(shared.world.block_at(8, -61, 8).is_some_and(|s| shared.world.blocks().is_air(s) || shared.world.blocks().name_of(s) == "fire"));
    }

    #[test]
    fn a_hit_turns_a_fireball_back_and_breaks_a_bullet() {
        let shared = flat();
        shared.shots.fire(&shared, Kind::Fireball, -1, (8.0, -40.0, 8.0), (20.0, -40.0, 8.0), None);
        let id = shared.shots.list()[0].id;
        assert!(shared.shots.attack(&shared, (6.0, -40.0, 8.0), (Uuid::nil(), 99), id));
        {
            let list = shared.shots.list();
            assert!(list[0].vel.0 > 0.9 && list[0].returned.is_some());
        }
        shared.shots.fire(&shared, Kind::Bullet, -1, (8.0, -40.0, 8.0), (20.0, -40.0, 8.0), None);
        let bullet = shared.shots.list()[1].id;
        assert!(shared.shots.attack(&shared, (6.0, -40.0, 8.0), (Uuid::nil(), 99), bullet));
        assert_eq!(shared.shots.count(), 1);
    }
}
