//! Experience orbs (`ExperienceOrb`): what killing creatures, mining ores,
//! trading, fishing and bottles o' enchanting give drops as small glowing
//! orbs. Each drifts to the nearest player within eight blocks, faster the
//! nearer it is, and is taken when it reaches them (mending gear first).
//! Left alone they go after five minutes.

use std::collections::HashMap;
use std::sync::Mutex;

use titan_protocol::packets::play::{DataEntry, EntityPositionSync, RemoveEntities, SetEntityData, SpawnObject, TakeItemEntity};
use uuid::Uuid;

use crate::players::frame;
use crate::state::Shared;

/// The experience orb in the entity type registry, and where its value is in its entity data.
const ORB: i32 = 50;
const VALUE: u8 = 8;
/// Ticks an orb lasts, how far it notices a player, and ticks between orbs a player takes.
const LASTS: u32 = 6000;
const NOTICES: f64 = 8.0;
const TAKE_DELAY: i64 = 2;
/// The most orbs kept at once; past this, new ones join the nearest.
const MOST: usize = 500;

/// The sizes the game splits experience into, largest first (`ExperienceOrb.getExperienceValue`).
const SIZES: [u32; 11] = [2477, 1237, 617, 307, 149, 73, 37, 17, 7, 3, 1];

/// The orbs `points` of experience make.
pub fn split(mut points: u32) -> Vec<u32> {
    let mut out = Vec::new();
    while points > 0 {
        let size = SIZES.iter().copied().find(|s| *s <= points).unwrap_or(1);
        out.push(size);
        points -= size;
    }
    out
}

struct Orb {
    id: i32,
    pos: (f64, f64, f64),
    vel: (f64, f64, f64),
    value: u32,
    age: u32,
    sent: (f64, f64, f64),
}

#[derive(Default)]
pub struct Orbs {
    list: Mutex<Vec<Orb>>,
    /// When each player last took an orb (in this dimension's ticks).
    taken: Mutex<HashMap<Uuid, i64>>,
    seed: std::sync::atomic::AtomicU64,
}

impl Orbs {
    fn roll(&self) -> f64 {
        let x = self.seed.fetch_add(0x9E37_79B9_7F4A_7C15, std::sync::atomic::Ordering::Relaxed);
        let mut z = x ^ (x >> 30);
        z = z.wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z ^= z >> 27;
        (z >> 11) as f64 / (1u64 << 53) as f64
    }

    /// Drops `points` of experience at a spot, as orbs that scatter a little.
    pub fn drop_xp(&self, shared: &Shared, at: (f64, f64, f64), points: u32) {
        if points == 0 {
            return;
        }
        let mut list = self.list.lock().unwrap_or_else(|e| e.into_inner());
        for value in split(points) {
            // Too many about: it joins the nearest one instead.
            if list.len() >= MOST {
                if let Some(near) = list.iter_mut().min_by(|a, b| dist2(a.pos, at).total_cmp(&dist2(b.pos, at))) {
                    near.value += value;
                    shared.players.broadcast_near(frame(&SetEntityData { entity_id: near.id, entries: vec![DataEntry::Int(VALUE, near.value as i32)] }), near.pos.0.floor() as i32, near.pos.2.floor() as i32);
                }
                continue;
            }
            let id = shared.next_entity_id();
            let vel = ((self.roll() * 0.2 - 0.1) * 2.0, self.roll() * 0.2 * 2.0, (self.roll() * 0.2 - 0.1) * 2.0);
            shared.players.broadcast(frame(&SpawnObject { entity_id: id, uuid: Uuid::new_v4(), kind: ORB, x: at.0, y: at.1, z: at.2, data: 0, velocity: vel, yaw: 0.0, pitch: 0.0 }));
            shared.players.broadcast(frame(&SetEntityData { entity_id: id, entries: vec![DataEntry::Int(VALUE, value as i32)] }));
            list.push(Orb { id, pos: at, vel, value, age: 0, sent: at });
        }
    }

    /// One tick: orbs fall, drift to a player near, are taken, or go.
    pub fn tick(&self, shared: &Shared, now: i64) {
        let mut list = self.list.lock().unwrap_or_else(|e| e.into_inner());
        if list.is_empty() {
            return;
        }
        let players = shared.players.collectors();
        let mut taken = self.taken.lock().unwrap_or_else(|e| e.into_inner());
        let mut gone = Vec::new();
        let mut gains: Vec<(Uuid, u32)> = Vec::new();
        for orb in list.iter_mut() {
            orb.age += 1;
            if orb.age >= LASTS {
                gone.push(orb.id);
                continue;
            }
            // Toward the nearest player within eight blocks (aiming at their middle).
            let target = players.iter().map(|p| (p, dist2(orb.pos, (p.2 .0, p.2 .1 + 0.9, p.2 .2)))).filter(|(_, d)| *d < NOTICES * NOTICES).min_by(|a, b| a.1.total_cmp(&b.1));
            if let Some(((uuid, entity, at), d2)) = target {
                let mid = (at.0, at.1 + 0.9, at.2);
                // Close enough to touch: taken, two ticks after the last one this player took.
                let touching = (orb.pos.0 - at.0).abs() < 1.3 && (orb.pos.2 - at.2).abs() < 1.3 && orb.pos.1 > at.1 - 0.75 && orb.pos.1 < at.1 + 2.3;
                if touching && taken.get(uuid).is_none_or(|t| now - t >= TAKE_DELAY) {
                    taken.insert(*uuid, now);
                    shared.players.broadcast_near(frame(&TakeItemEntity { item: orb.id, collector: *entity, count: 1 }), at.0.floor() as i32, at.2.floor() as i32);
                    gains.push((*uuid, orb.value));
                    gone.push(orb.id);
                    continue;
                }
                let d = d2.sqrt().max(0.01);
                let power = (1.0 - d / NOTICES).powi(2) * 0.1;
                orb.vel.0 += (mid.0 - orb.pos.0) / d * power;
                orb.vel.1 += (mid.1 - orb.pos.1) / d * power;
                orb.vel.2 += (mid.2 - orb.pos.2) / d * power;
            }
            // Falls, slows, and comes to rest on the ground.
            orb.vel.1 -= 0.03;
            let next = (orb.pos.0 + orb.vel.0, orb.pos.1 + orb.vel.1, orb.pos.2 + orb.vel.2);
            let below = (next.0.floor() as i32, (next.1 - 0.01).floor() as i32, next.2.floor() as i32);
            if orb.vel.1 < 0.0 && crate::mobs::firm(shared, below.0, below.1, below.2) {
                // On the ground it slides (the ground's grip) and, landing hard, bounces a little.
                let bounce = if orb.vel.1 < -0.06 { -orb.vel.1 * 0.4 } else { 0.0 };
                orb.pos = (next.0, f64::from(below.1 + 1), next.2);
                orb.vel = (orb.vel.0 * 0.588, bounce, orb.vel.2 * 0.588);
            } else if !crate::mobs::passable(shared, next.0.floor() as i32, next.1.floor() as i32, next.2.floor() as i32) {
                orb.vel = (0.0, orb.vel.1.min(0.0), 0.0);
            } else {
                orb.pos = next;
                orb.vel = (orb.vel.0 * 0.98, orb.vel.1 * 0.98, orb.vel.2 * 0.98);
            }
            // Players' games are told where it is when it has moved (they move it themselves in between).
            if dist2(orb.pos, orb.sent) > 0.0025 && (now % 2 == 0 || target.is_some()) {
                orb.sent = orb.pos;
                shared.players.broadcast_near(frame(&EntityPositionSync { entity_id: orb.id, x: orb.pos.0, y: orb.pos.1, z: orb.pos.2, yaw: 0.0, pitch: 0.0, head_yaw: 0.0, on_ground: orb.vel.1 == 0.0 }), orb.pos.0.floor() as i32, orb.pos.2.floor() as i32);
            }
        }
        if !gone.is_empty() {
            list.retain(|o| !gone.contains(&o.id));
            shared.players.broadcast(frame(&RemoveEntities { entity_ids: gone }));
        }
        drop(list);
        drop(taken);
        for (uuid, value) in gains {
            crate::powers::award_xp(shared, uuid, value);
        }
    }

    pub fn join_packets(&self, out: &mut Vec<u8>) {
        for orb in self.list.lock().unwrap_or_else(|e| e.into_inner()).iter() {
            let _ = titan_protocol::encode_typed(out, &SpawnObject { entity_id: orb.id, uuid: Uuid::new_v4(), kind: ORB, x: orb.pos.0, y: orb.pos.1, z: orb.pos.2, data: 0, velocity: (0.0, 0.0, 0.0), yaw: 0.0, pitch: 0.0 });
            let _ = titan_protocol::encode_typed(out, &SetEntityData { entity_id: orb.id, entries: vec![DataEntry::Int(VALUE, orb.value as i32)] });
        }
    }

    #[cfg(test)]
    pub fn values(&self) -> Vec<u32> {
        self.list.lock().unwrap().iter().map(|o| o.value).collect()
    }
}

fn dist2(a: (f64, f64, f64), b: (f64, f64, f64)) -> f64 {
    (a.0 - b.0).powi(2) + (a.1 - b.1).powi(2) + (a.2 - b.2).powi(2)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn experience_splits_as_in_the_game_and_orbs_fly_to_a_player() {
        assert_eq!(split(5), vec![3, 1, 1]);
        assert_eq!(split(10), vec![7, 3]);
        assert_eq!(split(2500), vec![2477, 17, 3, 3]);
        let config = crate::config::Config { world_dir: std::path::PathBuf::new(), world_type: "flat".to_owned(), online_mode: false, spawn_monsters: false, spawn_animals: false, plugins: false, ..Default::default() };
        let shared = Shared::new(config, Default::default()).unwrap();
        let slot = shared.players.reserve(Uuid::from_u128(1), "Amy", 99).unwrap();
        let _ = slot.announce();
        slot.apply_move(&titan_protocol::packets::play::PlayerMove { position: Some((0.5, -60.0, 0.5)), rotation: None, on_ground: true });
        // Three blocks off: they come, and are taken one every two ticks. (Near the
        // edge of the eight blocks the pull is faint, as in the game.)
        shared.orbs.drop_xp(&shared, (3.5, -59.0, 0.5), 10);
        assert_eq!(shared.orbs.values(), vec![7, 3]);
        for t in 0..200 {
            shared.orbs.tick(&shared, t);
        }
        assert!(shared.orbs.values().is_empty(), "all taken");
        assert_eq!(slot.xp(), 10);
        // Twenty blocks off nobody notices them.
        shared.orbs.drop_xp(&shared, (20.5, -60.0, 0.5), 3);
        for t in 200..300 {
            shared.orbs.tick(&shared, t);
        }
        assert_eq!(shared.orbs.values(), vec![3]);
        std::mem::forget(slot);
    }
}
