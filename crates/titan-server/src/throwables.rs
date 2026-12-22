//! Things players throw by hand (`ThrowableItemProjectile`): snowballs, eggs,
//! ender pearls and bottles o' enchanting. Each flies from the thrower's eyes
//! the way they look, falls a little each tick, and does its work where it
//! lands: a snowball knocks back (and stings a blaze), an egg may hatch a
//! chick, a pearl carries its thrower there, a bottle gives experience.

use std::sync::Mutex;

use uuid::Uuid;

use crate::players::frame;
use crate::state::Shared;

/// What was thrown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Snowball,
    Egg,
    Pearl,
    Bottle,
}

impl Kind {
    /// The thrown kind for an item's name.
    pub fn of_item(name: &str) -> Option<Self> {
        Some(match name {
            "snowball" => Kind::Snowball,
            "egg" | "blue_egg" | "brown_egg" => Kind::Egg,
            "ender_pearl" => Kind::Pearl,
            "experience_bottle" => Kind::Bottle,
            _ => return None,
        })
    }

    /// The id in the entity type registry.
    fn entity_type(self) -> i32 {
        match self {
            Kind::Snowball => 125,
            Kind::Egg => 40,
            Kind::Pearl => 45,
            Kind::Bottle => 49,
        }
    }

    fn sound(self) -> &'static str {
        match self {
            Kind::Snowball => "entity.snowball.throw",
            Kind::Egg => "entity.egg.throw",
            Kind::Pearl => "entity.ender_pearl.throw",
            Kind::Bottle => "entity.experience_bottle.throw",
        }
    }
}

/// The game's speeds: most are thrown at 1.5 blocks a tick, a bottle at 0.7 and a little upward.
fn launch(kind: Kind, yaw: f32, pitch: f32) -> (f64, f64, f64) {
    let (speed, lift) = if kind == Kind::Bottle { (0.7, -20.0) } else { (1.5, 0.0) };
    let (yaw, pitch) = (f64::from(yaw).to_radians(), f64::from(pitch + lift).to_radians());
    (-yaw.sin() * pitch.cos() * speed, -pitch.sin() * speed, yaw.cos() * pitch.cos() * speed)
}

struct Thrown {
    id: i32,
    kind: Kind,
    pos: (f64, f64, f64),
    vel: (f64, f64, f64),
    thrower: (Uuid, i32),
    stack: Vec<u8>,
    age: u32,
}

/// What a throw came down on.
enum Landed {
    Block,
    Player(Uuid),
    Creature(i32),
    Nothing,
}

#[derive(Default)]
pub struct Throwables {
    list: Mutex<Vec<Thrown>>,
}

impl Throwables {
    /// A player throws one of `stack` from `eyes`.
    pub fn throw(&self, shared: &Shared, kind: Kind, thrower: (Uuid, i32), eyes: (f64, f64, f64), (yaw, pitch): (f32, f32), stack: Vec<u8>) {
        let id = shared.next_entity_id();
        let vel = launch(kind, yaw, pitch);
        let pos = (eyes.0, eyes.1 - 0.1, eyes.2);
        shared.players.broadcast(frame(&titan_protocol::packets::play::SpawnObject { entity_id: id, uuid: Uuid::new_v4(), kind: kind.entity_type(), x: pos.0, y: pos.1, z: pos.2, data: thrower.1, velocity: vel, yaw, pitch }));
        shared.players.broadcast(frame(&titan_protocol::packets::play::ItemEntityData { entity_id: id, stack: stack.clone() }));
        if let Some(sound) = crate::sounds::id(kind.sound()) {
            shared.players.broadcast_near(frame(&titan_protocol::packets::play::Sound { sound, source: titan_protocol::packets::play::sound_source::NEUTRAL, pos: eyes, volume: 0.5, pitch: 0.4 }), eyes.0.floor() as i32, eyes.2.floor() as i32);
        }
        self.list.lock().unwrap_or_else(|e| e.into_inner()).push(Thrown { id, kind, pos, vel, thrower, stack, age: 0 });
    }

    /// One tick: throws fly and fall, and land on what is in their way.
    pub fn tick(&self, shared: &Shared) {
        let mut list = self.list.lock().unwrap_or_else(|e| e.into_inner());
        if list.is_empty() {
            return;
        }
        let blocks = shared.world.blocks();
        let players = shared.players.targets_all();
        let bodies = shared.mobs.bodies();
        let mut landed = Vec::new();
        // Pearls go with whoever threw them.
        if shared.rules.on(crate::gamerules::rule::PEARLS_VANISH) {
            let mut gone = Vec::new();
            list.retain(|t| {
                let stays = t.kind != Kind::Pearl || shared.players.entity_id_of(t.thrower.0).is_none() || shared.players.is_alive(t.thrower.0);
                if !stays {
                    gone.push(t.id);
                }
                stays
            });
            if !gone.is_empty() {
                shared.players.broadcast(frame(&titan_protocol::packets::play::RemoveEntities { entity_ids: gone }));
            }
        }
        for (i, t) in list.iter_mut().enumerate() {
            t.age += 1;
            // Along this tick's path in small steps, so nothing fast flies through a thin target.
            let steps = ((t.vel.0.powi(2) + t.vel.1.powi(2) + t.vel.2.powi(2)).sqrt() / 0.25).ceil().max(1.0) as i32;
            let mut hit = None;
            for s in 1..=steps {
                let f = f64::from(s) / f64::from(steps);
                let at = (t.pos.0 + t.vel.0 * f, t.pos.1 + t.vel.1 * f, t.pos.2 + t.vel.2 * f);
                let cell = (at.0.floor() as i32, at.1.floor() as i32, at.2.floor() as i32);
                let solid = shared.world.block_at_resident(cell.0, cell.1, cell.2).is_none_or(|st| !blocks.is_air(st) && blocks.liquid_of(st).is_none() && !crate::mobs::walk_through(blocks.name_of(st)));
                // A body is a box 0.6 across (more for big creatures); the thrower is missed for the first ticks.
                let inside = |p: (f64, f64, f64), half: f64, height: f64| (at.0 - p.0).abs() < half + 0.125 && (at.2 - p.2).abs() < half + 0.125 && at.1 > p.1 - 0.125 && at.1 < p.1 + height + 0.125;
                if let Some((uuid, _)) = players.iter().find(|(uuid, p)| (*uuid != t.thrower.0 || t.age > 4) && inside(*p, 0.3, 1.8)) {
                    hit = Some((Landed::Player(*uuid), at));
                } else if let Some(b) = bodies.iter().find(|b| inside(b.1, (b.2 / 2.0).clamp(0.2, 2.0), b.2)) {
                    hit = Some((Landed::Creature(b.0), at));
                } else if solid {
                    // It stops just short of the block.
                    let back = (at.0 - t.vel.0 / f64::from(steps), at.1 - t.vel.1 / f64::from(steps), at.2 - t.vel.2 / f64::from(steps));
                    hit = Some((Landed::Block, back));
                }
                if hit.is_some() {
                    break;
                }
            }
            if hit.is_none() && t.age > 1200 {
                hit = Some((Landed::Nothing, t.pos));
            }
            match hit {
                Some((what, at)) => {
                    t.pos = at;
                    landed.push((i, what));
                }
                None => {
                    t.pos = (t.pos.0 + t.vel.0, t.pos.1 + t.vel.1, t.pos.2 + t.vel.2);
                    let cell = (t.pos.0.floor() as i32, t.pos.1.floor() as i32, t.pos.2.floor() as i32);
                    let wet = shared.world.block_at_resident(cell.0, cell.1, cell.2).is_some_and(|st| blocks.fluid_of(st).is_some());
                    let drag = if wet { 0.8 } else { 0.99 };
                    // A bottle falls faster than the rest.
                    let gravity = if t.kind == Kind::Bottle { 0.07 } else { 0.03 };
                    t.vel = (t.vel.0 * drag, t.vel.1 * drag - gravity, t.vel.2 * drag);
                }
            }
        }
        let mut done: Vec<(Thrown, Landed)> = Vec::new();
        for (i, what) in landed.into_iter().rev() {
            done.push((list.swap_remove(i), what));
        }
        drop(list);
        for (t, what) in done {
            land(shared, &t, &what);
        }
    }

    pub fn join_packets(&self, out: &mut Vec<u8>) {
        for t in self.list.lock().unwrap_or_else(|e| e.into_inner()).iter() {
            let _ = titan_protocol::encode_typed(out, &titan_protocol::packets::play::SpawnObject { entity_id: t.id, uuid: Uuid::new_v4(), kind: t.kind.entity_type(), x: t.pos.0, y: t.pos.1, z: t.pos.2, data: t.thrower.1, velocity: t.vel, yaw: 0.0, pitch: 0.0 });
            let _ = titan_protocol::encode_typed(out, &titan_protocol::packets::play::ItemEntityData { entity_id: t.id, stack: t.stack.clone() });
        }
    }
}

/// A throw lands: what it does there, then it is gone.
fn land(shared: &Shared, t: &Thrown, what: &Landed) {
    use titan_protocol::packets::play::{EntityEvent, RemoveEntities};
    let (x, z) = (t.pos.0.floor() as i32, t.pos.2.floor() as i32);
    // The bits it breaks into (the client knows them by kind).
    if matches!(t.kind, Kind::Snowball | Kind::Egg) {
        shared.players.broadcast_near(frame(&EntityEvent { entity_id: t.id, event: 3 }), x, z);
    }
    shared.players.broadcast(frame(&RemoveEntities { entity_ids: vec![t.id] }));
    let push = (t.vel.0, t.vel.2);
    let far = push.0.hypot(push.1).max(0.01);
    let push = (push.0 / far, push.1 / far);
    match t.kind {
        Kind::Snowball | Kind::Egg => match what {
            // A snowball or egg does no harm (but to a blaze, which a snowball stings for 3); it knocks back.
            Landed::Player(uuid) => shared.players.strike(*uuid, crate::players::Blow { cause: "thrown", by: t.thrower.1, direct: Some(if t.kind == Kind::Snowball { "snowball" } else { "egg" }), push: Some(push), ..Default::default() }),
            Landed::Creature(id) => {
                let blaze = shared.mobs.type_of(*id) == Some(14);
                let damage = if t.kind == Kind::Snowball && blaze { 3.0 } else { 0.0 };
                shared.mobs.shot(shared, *id, t.pos, Some(t.thrower), damage, ("thrown", if t.kind == Kind::Snowball { "snowball" } else { "egg" }));
            }
            _ => {}
        },
        _ => {}
    }
    if matches!((t.kind, what), (Kind::Snowball | Kind::Egg, Landed::Block)) {
        // (It stopped just short of what it hit.)
        let speed = (t.vel.0.powi(2) + t.vel.1.powi(2) + t.vel.2.powi(2)).sqrt().max(0.01);
        let on = |v: f64, d: f64| (v + d / speed * 0.3).floor() as i32;
        crate::building::hit_by_projectile(shared, (on(t.pos.0, t.vel.0), on(t.pos.1, t.vel.1), on(t.pos.2, t.vel.2)), Some(t.thrower.0));
    }
    match t.kind {
        // One egg in eight hatches a chick, and one of those in thirty-two four of them.
        Kind::Egg => {
            let roll = rand_u32(t.id);
            if roll % 8 == 0 {
                let chicks = if (roll / 8) % 32 == 0 { 4 } else { 1 };
                for _ in 0..chicks {
                    shared.mobs.summon_baby(shared, "chicken", (t.pos.0, t.pos.1, t.pos.2));
                }
            }
        }
        Kind::Pearl => pearl_lands(shared, t),
        Kind::Bottle => {
            // It breaks with a sparkle, and gives 3 to 11 experience to the nearest player within eight blocks.
            shared.players.broadcast_near(frame(&titan_protocol::packets::play::LevelEvent { event: 2002, pos: (x, t.pos.1.floor() as i32, z), data: 0x38_5D_C6 }), x, z);
            let roll = rand_u32(t.id);
            let xp = 3 + roll % 5 + (roll / 5) % 5;
            shared.orbs.drop_xp(shared, t.pos, xp);
        }
        Kind::Snowball => {}
    }
}

/// A pearl lands: its thrower, if still about, is there (looking the way they
/// looked), and takes five points of harm; one time in twenty an endermite
/// comes out where they were.
fn pearl_lands(shared: &Shared, t: &Thrown) {
    let Some((name, was)) = shared.players.name_of(t.thrower.1).and_then(|n| shared.players.position_of(&n)) else { return };
    let to = t.pos;
    for at in [was, to] {
        crate::particles::show(shared, "portal", (at.0, at.1 + 0.5, at.2), (0.5, 1.0, 0.5), 0.3, 32);
    }
    shared.players.teleport(&name, to);
    if let Some(sound) = crate::sounds::id("entity.player.teleport") {
        shared.players.broadcast_near(frame(&titan_protocol::packets::play::Sound { sound, source: titan_protocol::packets::play::sound_source::PLAYERS, pos: to, volume: 1.0, pitch: 1.0 }), to.0.floor() as i32, to.2.floor() as i32);
    }
    shared.players.harm_player(t.thrower.0, 5.0, "ender_pearl");
    if rand_u32(t.id ^ 0x5bd1) % 20 == 0 && shared.rules.difficulty() > 0 && shared.rules.on(crate::gamerules::rule::SPAWN_MOBS) {
        shared.mobs.summon(shared, "endermite", was);
    }
}

/// A number that looks random, from a seed (good enough for an egg's luck).
fn rand_u32(seed: i32) -> u32 {
    let mut x = (seed as u32).wrapping_mul(0x9E37_79B9) ^ std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.subsec_nanos());
    x ^= x >> 16;
    x = x.wrapping_mul(0x7feb_352d);
    x ^= x >> 15;
    x
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pearl_carries_its_thrower_and_a_snowball_falls_as_in_the_game() {
        let config = crate::config::Config { world_dir: std::path::PathBuf::new(), world_type: "flat".to_owned(), online_mode: false, spawn_monsters: false, spawn_animals: false, ..Default::default() };
        let shared = Shared::new(config, Default::default()).unwrap();
        let slot = shared.players.reserve(Uuid::from_u128(1), "Thrower", 99).unwrap();
        let _ = slot.announce();
        slot.apply_move(&titan_protocol::packets::play::PlayerMove { position: Some((0.5, -60.0, 0.5)), rotation: None, on_ground: true });
        let pearl = crate::drops::stack_of(crate::drops::item_named("ender_pearl").unwrap(), 1);
        // Thrown level, due south (+z): it flies about 20 blocks before coming down on the flat ground.
        shared.throws.throw(&shared, Kind::Pearl, (slot.uuid(), slot.entity_id()), (0.5, -58.38, 0.5), (0.0, 0.0), pearl);
        for _ in 0..200 {
            shared.throws.tick(&shared);
        }
        let (x, y, z) = slot.position();
        assert!(x.abs() < 1.0 && (15.0..35.0).contains(&z) && (-61.0..-59.0).contains(&y), "landed at {x} {y} {z}");
        assert_eq!(slot.take_harm(), Some((5.0, "ender_pearl")));
        assert!(launch(Kind::Bottle, 0.0, 0.0).1 > 0.2, "a bottle goes up a little");
        // A dead player's pearl is gone, unless the rule says otherwise.
        let throw = || shared.throws.throw(&shared, Kind::Pearl, (slot.uuid(), slot.entity_id()), (0.5, -58.38, 0.5), (0.0, 0.0), crate::drops::stack_of(1, 1));
        let left = || shared.throws.list.lock().unwrap().len();
        slot.set_health(0.0);
        shared.rules.set("ender_pearls_vanish_on_death", "false").unwrap();
        throw();
        shared.throws.tick(&shared);
        assert_eq!(left(), 1);
        shared.rules.set("ender_pearls_vanish_on_death", "true").unwrap();
        shared.throws.tick(&shared);
        assert_eq!(left(), 0);
        // A snowball breaks a decorated pot, if it may.
        let blocks = shared.world.blocks();
        for (rule, breaks) in [("false", false), ("true", true)] {
            shared.rules.set("projectiles_can_break_blocks", rule).unwrap();
            shared.edit_block((0, -59, 4), blocks.state_of("decorated_pot").unwrap()).unwrap();
            shared.throws.throw(&shared, Kind::Snowball, (slot.uuid(), slot.entity_id()), (0.5, -58.38, 0.5), (0.0, 0.0), crate::drops::stack_of(1, 1));
            for _ in 0..10 {
                shared.throws.tick(&shared);
            }
            assert_eq!(shared.world.block_at(0, -59, 4) == Some(0), breaks);
        }
        std::mem::forget(slot);
    }
}
