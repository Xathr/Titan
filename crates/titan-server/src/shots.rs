//! What monsters shoot that is seen in flight: a ghast's fireballs, a blaze's
//! small ones and a shulker's bullets. Fireballs fly straight and speed up
//! (`AbstractHurtingProjectile`); a hit turns one back the way the player
//! looks. Bullets home in on their player and lift them off the ground.

use std::sync::Mutex;

use titan_protocol::packets::play::{EntityPositionSync, RemoveEntities, SetEntityMotion, SpawnObject};
use uuid::Uuid;

use crate::players::frame;
use crate::state::Shared;

type Vec3 = (f64, f64, f64);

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
    /// The wither's: it bursts where it lands and withers whoever it hits.
    WitherSkull,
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
            Kind::WitherSkull => ("wither_skull", "wither_skull"),
        }
    }

    /// The id in the `minecraft:entity_type` registry.
    fn entity_type(self) -> i32 {
        match self {
            Kind::Fireball => 53,
            Kind::Small => 123,
            Kind::Bullet => 118,
            Kind::WindCharge => 18,
            Kind::PlayerWind => 149,
            Kind::WitherSkull => 153,
        }
    }
}

/// A fireball speeds up by this much each tick and keeps this much of its speed.
const PUSH: f64 = 0.1;
const DRAG: f64 = 0.95;
/// How fast a bullet flies.
const BULLET_SPEED: f64 = 0.2;
/// Ticks before something that hit nothing goes.
const LIFETIME: u32 = 200;

struct Shot {
    id: i32,
    kind: Kind,
    pos: Vec3,
    vel: Vec3,
    /// The creature that shot it, which it passes through.
    owner: i32,
    /// The player who turned it back, if one did: then it hits creatures.
    returned: Option<(Uuid, i32)>,
    /// A bullet's player.
    target: Option<Uuid>,
    age: u32,
}

/// A shot that landed: its kind, where, the player and creature it hit, who turned it back, who shot it.
type Landing = (Kind, Vec3, Option<Uuid>, Option<i32>, Option<(Uuid, i32)>, i32);

#[derive(Default)]
pub struct Shots(Mutex<Vec<Shot>>);

fn norm(v: Vec3) -> Vec3 {
    let l = (v.0 * v.0 + v.1 * v.1 + v.2 * v.2).sqrt().max(1e-6);
    (v.0 / l, v.1 / l, v.2 / l)
}

fn spawn_packet(s: &Shot) -> Vec<u8> {
    frame(&SpawnObject { entity_id: s.id, uuid: Uuid::from_u128(0x5407_0000_0000_0000_0000_0000_0000_0000 | s.id as u128), kind: s.kind.entity_type(), x: s.pos.0, y: s.pos.1, z: s.pos.2, data: s.owner, velocity: s.vel, yaw: 0.0, pitch: 0.0 }).to_vec()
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
            Kind::Bullet => (0.0, BULLET_SPEED, 0.0),
            Kind::WindCharge => (dir.0 * 0.7, dir.1 * 0.7, dir.2 * 0.7),
            _ => dir,
        };
        let s = Shot { id: shared.next_entity_id(), kind, pos: from, vel, owner, returned: None, target, age: 0 };
        shared.players.broadcast_near(spawn_packet(&s).into(), from.0.floor() as i32, from.2.floor() as i32);
        self.list().push(s);
    }

    /// A player throws a wind charge from `from`.
    pub fn throw(&self, shared: &Shared, by: (Uuid, i32), from: Vec3, vel: Vec3) {
        let s = Shot { id: shared.next_entity_id(), kind: Kind::PlayerWind, pos: from, vel, owner: by.1, returned: Some(by), target: None, age: 0 };
        shared.players.broadcast_near(spawn_packet(&s).into(), from.0.floor() as i32, from.2.floor() as i32);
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
        let speed = (s.vel.0 * s.vel.0 + s.vel.1 * s.vel.1 + s.vel.2 * s.vel.2).sqrt().max(1.0);
        let dir = norm((s.pos.0 - eye.0, s.pos.1 - eye.1, s.pos.2 - eye.2));
        s.vel = (dir.0 * speed, dir.1 * speed, dir.2 * speed);
        s.returned = Some(by);
        s.age = 0;
        let (id, pos, vel) = (s.id, s.pos, s.vel);
        drop(list);
        shared.players.broadcast_near(frame(&SetEntityMotion { entity_id: id, velocity: vel }), pos.0.floor() as i32, pos.2.floor() as i32);
        true
    }

    /// Everything in flight, for a player who joins.
    pub fn join_packets(&self, out: &mut Vec<u8>) {
        for s in self.list().iter() {
            out.extend_from_slice(&spawn_packet(s));
        }
    }

    pub fn tick(&self, shared: &Shared) {
        let mut list = self.list();
        if list.is_empty() {
            return;
        }
        let targets = shared.players.targets();
        let creatures = shared.mobs.bodies();
        // What landed: (shot, where, the player it hit, the creature it hit).
        let mut landed: Vec<Landing> = Vec::new();
        let mut gone = Vec::new();
        let ticks = shared.world_ticks();
        list.retain_mut(|s| {
            s.age += 1;
            match s.kind {
                Kind::Bullet => {
                    // It turns towards its player a little each tick.
                    if let Some(p) = s.target.and_then(|t| targets.iter().find(|(id, _)| *id == t)).map(|(_, p)| *p) {
                        let want = norm((p.0 - s.pos.0, p.1 + 0.9 - s.pos.1, p.2 - s.pos.2));
                        let v = norm((s.vel.0 * 0.8 + want.0 * 0.2, s.vel.1 * 0.8 + want.1 * 0.2, s.vel.2 * 0.8 + want.2 * 0.2));
                        s.vel = (v.0 * BULLET_SPEED, v.1 * BULLET_SPEED, v.2 * BULLET_SPEED);
                    }
                }
                // A gust keeps its speed.
                Kind::WindCharge | Kind::PlayerWind => {}
                _ => {
                    let d = norm(s.vel);
                    s.vel = ((s.vel.0 + d.0 * PUSH) * DRAG, (s.vel.1 + d.1 * PUSH) * DRAG, (s.vel.2 + d.2 * PUSH) * DRAG);
                }
            }
            let steps = ((s.vel.0.abs().max(s.vel.1.abs()).max(s.vel.2.abs()) / 0.4).ceil() as i32).max(1);
            for _ in 0..steps {
                s.pos = (s.pos.0 + s.vel.0 / f64::from(steps), s.pos.1 + s.vel.1 / f64::from(steps), s.pos.2 + s.vel.2 / f64::from(steps));
                let cell = (s.pos.0.floor() as i32, s.pos.1.floor() as i32, s.pos.2.floor() as i32);
                let size = if s.kind == Kind::Fireball { 0.8 } else { 0.5 };
                let player = targets.iter().find(|(id, p)| Some(*id) != s.returned.map(|r| r.0) && (p.0 - s.pos.0).abs() < size && (p.2 - s.pos.2).abs() < size && s.pos.1 >= p.1 - size * 0.5 && s.pos.1 <= p.1 + 1.8 + size * 0.5).map(|(id, _)| *id);
                // Creatures stand in the way of what a player turned back (and of other creatures' shots, but not their own).
                let creature = creatures.iter().find(|(id, p, h)| *id != s.owner && (s.returned.is_some() || s.kind == Kind::Fireball) && (p.0 - s.pos.0).abs() < size + 0.3 && (p.2 - s.pos.2).abs() < size + 0.3 && s.pos.1 >= p.1 - 0.3 && s.pos.1 <= p.1 + h).map(|(id, _, _)| *id);
                let resident = shared.world.is_resident(cell.0 >> 4, cell.2 >> 4);
                let blocked = resident && !crate::mobs::passable(shared, cell.0, cell.1, cell.2) && shared.world.block_at(cell.0, cell.1, cell.2).is_some_and(|b| shared.world.blocks().liquid_of(b).is_none());
                if player.is_some() || creature.is_some() || blocked || !resident || s.age > LIFETIME {
                    if s.age <= LIFETIME && resident {
                        landed.push((s.kind, s.pos, player, creature, s.returned, s.owner));
                    }
                    gone.push(s.id);
                    return false;
                }
            }
            // Bullets go where the server says; fireballs are told now and then, to keep clients in step.
            if s.kind == Kind::Bullet || (ticks + i64::from(s.id)) % 10 == 0 {
                let (x, z) = (s.pos.0.floor() as i32, s.pos.2.floor() as i32);
                shared.players.broadcast_near(frame(&EntityPositionSync { entity_id: s.id, x: s.pos.0, y: s.pos.1, z: s.pos.2, yaw: 0.0, pitch: 0.0, head_yaw: 0.0, on_ground: false }), x, z);
                shared.players.broadcast_near(frame(&SetEntityMotion { entity_id: s.id, velocity: s.vel }), x, z);
            }
            true
        });
        drop(list);
        if !gone.is_empty() {
            shared.players.broadcast(frame(&RemoveEntities { entity_ids: gone }));
        }
        let griefing = shared.rules.on(crate::gamerules::rule::MOB_GRIEFING);
        for (kind, at, player, creature, returned, owner) in landed {
            // (A shulker's bullet and a llama's spit break nothing.)
            if player.is_none() && creature.is_none() && kind != Kind::Bullet {
                crate::building::hit_by_projectile(shared, (at.0.floor() as i32, at.1.floor() as i32, at.2.floor() as i32), returned.map(|r| r.0));
            }
            let (cause, what) = kind.harm();
            // (What a player threw or turned back is as hard whatever the difficulty.)
            let hit = |p: Uuid, amount: f32| {
                let (amount, by) = returned.map_or((shared.rules.monster_damage(amount), owner), |r| (amount, r.1));
                shared.players.strike(p, crate::players::Blow { amount, cause, by, direct: Some(what), push: Some((0.0, 0.0)), ..Default::default() });
            };
            match kind {
                Kind::Fireball => {
                    if let Some(p) = player {
                        hit(p, 6.0);
                    }
                    if let Some(c) = creature {
                        shared.mobs.shot(shared, c, at, returned, 6.0, kind.harm());
                    }
                    crate::explosion::explode(shared, at, 1.0, crate::explosion::By::Monster);
                    // It leaves fires round where it went off.
                    if griefing {
                        let c = (at.0.floor() as i32, at.1.floor() as i32, at.2.floor() as i32);
                        for (i, d) in [(0, 0), (1, 0), (-1, 0), (0, 1), (0, -1)].into_iter().enumerate() {
                            if i == 0 || shared.drops.roll() < 0.3 {
                                for y in (c.1 - 2..=c.1 + 1).rev() {
                                    if crate::fire::light(shared, (c.0 + d.0, y, c.2 + d.1)) {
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
                        shared.mobs.shot(shared, c, at, returned, 5.0, kind.harm());
                    } else if griefing {
                        // Where it struck a block it lights fire, on the side it came from.
                        let c = (at.0.floor() as i32, at.1.floor() as i32, at.2.floor() as i32);
                        let _ = [(0, 1, 0), (1, 0, 0), (-1, 0, 0), (0, 0, 1), (0, 0, -1), (0, -1, 0)].iter().any(|d| crate::fire::light(shared, (c.0 + d.0, c.1 + d.1, c.2 + d.2)));
                    }
                }
                Kind::WitherSkull => {
                    if let Some(p) = player {
                        hit(p, 8.0);
                        // Withering: ten seconds on normal, forty on hard.
                        let ticks = match shared.rules.difficulty() {
                            2 => 200,
                            3 => 800,
                            _ => 0,
                        };
                        if ticks > 0 {
                            shared.players.give_effect(p, crate::effects::Effect { id: crate::effects::id::WITHER, amplifier: 1, ticks });
                        }
                    }
                    if let Some(c) = creature {
                        shared.mobs.shot(shared, c, at, returned, 8.0, kind.harm());
                    }
                    crate::explosion::explode(shared, at, 1.0, crate::explosion::By::Monster);
                }
                Kind::WindCharge | Kind::PlayerWind => {
                    if let Some(p) = player {
                        hit(p, 1.0);
                    }
                    if let Some(c) = creature {
                        shared.mobs.shot(shared, c, at, returned, 1.0, kind.harm());
                    }
                    let mine = kind == Kind::PlayerWind;
                    let (radius, push, sound) = if mine { (1.2, 1.22, "entity.wind_charge.wind_burst") } else { (3.0, 1.0, "entity.breeze.wind_burst") };
                    crate::explosion::burst(shared, at, radius, &crate::explosion::Burst { by: returned, soft: mine, ..crate::explosion::Burst::of_wind(push, sound) });
                }
                Kind::Bullet => {
                    if let Some(p) = player {
                        hit(p, 4.0);
                        shared.players.give_effect(p, crate::effects::Effect { id: crate::effects::id::LEVITATION, amplifier: 0, ticks: 200 });
                    } else if let Some(c) = creature {
                        shared.mobs.shot(shared, c, at, returned, 4.0, kind.harm());
                    }
                    sound(shared, "entity.shulker_bullet.hit", at);
                    crate::particles::show(shared, "explosion", at, (0.0, 0.0, 0.0), 0.0, 1);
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
