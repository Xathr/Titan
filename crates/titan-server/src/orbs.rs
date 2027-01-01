//! Experience orbs (`ExperienceOrb`): what killing creatures, mining ores,
//! trading, fishing and bottles o' enchanting give drops as small glowing
//! orbs. Each drifts to the nearest player within eight blocks, faster the
//! nearer it is, and is taken when it reaches them (mending gear first).
//! Left alone they go after five minutes.

use std::collections::HashMap;
use std::sync::Mutex;

use titan_protocol::packets::play::{DataEntry, RemoveEntities, TakeItemEntity};
use uuid::Uuid;

use crate::nbt::Tag;
use crate::players::frame;
use crate::state::Shared;
use crate::things::{self, Core, Fields, Keeper, Names, Thing};

const SIZE: (f64, f64) = (0.5, 0.5);
/// Where an orb's value is in its entity data.
const VALUE: u8 = 8;
/// Ticks an orb lasts, how far it notices a player, and ticks between orbs a player takes.
const LASTS: i32 = 6000;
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
    core: Core,
    value: i32,
    /// How many of the same it stands for.
    count: i32,
    age: i32,
    health: i32,
}

crate::things::has_core!(Orb);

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
        let mut list = self.list();
        for value in split(points) {
            let value = value as i32;
            // It may join one just like it that is there already.
            let kin = (self.roll() * 40.0) as i32;
            let close = |p: (f64, f64, f64)| (p.0 - at.0).abs() < 0.75 && (p.2 - at.2).abs() < 0.75 && p.1 < at.1 + 0.5 && p.1 + SIZE.1 > at.1 - 0.5;
            if let Some(o) = list.iter_mut().find(|o| o.value == value && o.id.wrapping_sub(kin) % 40 == 0 && close(o.pos)) {
                (o.count, o.age) = (o.count + 1, 0);
                continue;
            }
            // Too many about: it joins the nearest orb of the same value, as a
            // merge does (one more pickup of that value, never a bigger orb).
            if list.len() >= MOST {
                if let Some(near) = list.iter_mut().filter(|o| o.value == value).min_by(|a, b| dist2(a.pos, at).total_cmp(&dist2(b.pos, at))) {
                    (near.count, near.age) = (near.count + 1, 0);
                    continue;
                }
            }
            let vel = ((self.roll() * 0.2 - 0.1) * 2.0, self.roll() * 0.2 * 2.0, (self.roll() * 0.2 - 0.1) * 2.0);
            let mut orb = Orb { core: Core::new(shared, at, vel), value, count: 1, age: 0, health: 5 };
            things::born(shared, &mut orb);
            list.push(orb);
        }
    }

    fn list(&self) -> std::sync::MutexGuard<'_, Vec<Orb>> {
        self.list.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// One tick: orbs fall or float, drift to a player near, are taken, or go.
    pub fn tick(&self, shared: &Shared, now: i64) {
        let mut list = self.list();
        if list.is_empty() {
            return;
        }
        // A dead body is still in the world and not a spectator, but it must
        // neither draw nor take the experience it just dropped.
        let players: Vec<_> = shared.players.collectors().into_iter()
            .filter(|p| shared.players.health_of(p.0).is_some_and(|h| h > 0.0))
            .collect();
        let mut taken = self.taken.lock().unwrap_or_else(|e| e.into_inner());
        let mut gone = Vec::new();
        let mut gains: Vec<(Uuid, u32)> = Vec::new();
        let mut merges = Vec::new();
        for orb in list.iter_mut() {
            if !orb.awake(shared) {
                continue;
            }
            // Touched by a player, two ticks after the last one they took.
            let touching = |at: (f64, f64, f64)| (orb.pos.0 - at.0).abs() < 1.55 && (orb.pos.2 - at.2).abs() < 1.55 && orb.pos.1 > at.1 - 1.0 && orb.pos.1 < at.1 + 2.3;
            if let Some((uuid, entity, at)) = players.iter().find(|p| touching(p.2) && taken.get(&p.0).is_none_or(|t| now - t >= TAKE_DELAY)) {
                taken.insert(*uuid, now);
                shared.players.broadcast_near(frame(&TakeItemEntity { item: orb.id, collector: *entity, count: 1 }), at.0.floor() as i32, at.2.floor() as i32);
                gains.push((*uuid, orb.value.max(0) as u32));
                orb.count -= 1;
                if orb.count <= 0 {
                    gone.push(orb.id);
                    continue;
                }
            }
            orb.moves(shared, self, &players);
            orb.age += 1;
            if orb.age >= LASTS || orb.lost(shared) {
                gone.push(orb.id);
                continue;
            }
            if orb.age % 20 == 1 {
                merges.push(orb.id);
            }
            if orb.age % 20 == 0 {
                orb.tell(shared);
            }
        }
        // Those of one size lying together become one.
        for id in merges {
            let Some(me) = list.iter().position(|o| o.id == id && !gone.contains(&id)) else { continue };
            let (at, value) = (list[me].pos, list[me].value);
            let alike = |o: &Orb| o.id != id && (o.id - id) % 40 == 0 && o.value == value && (o.pos.0 - at.0).abs() < 1.0 && (o.pos.1 - at.1).abs() < 1.0 && (o.pos.2 - at.2).abs() < 1.0;
            let (mut count, mut age) = (0, i32::MAX);
            let mut merging = Vec::new();
            for o in list.iter().filter(|o| alike(o) && !gone.contains(&o.id)) {
                (count, age) = (count + o.count, age.min(o.age));
                merging.push(o.id);
            }
            if count > 0 {
                gone.extend(merging);
                (list[me].count, list[me].age) = (list[me].count + count, list[me].age.min(age));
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

    #[cfg(test)]
    pub fn values(&self) -> Vec<u32> {
        self.list.lock().unwrap().iter().flat_map(|o| vec![o.value as u32; o.count as usize]).collect()
    }
}

impl Orb {
    /// Its movement (`ExperienceOrb.tick`).
    fn moves(&mut self, shared: &Shared, orbs: &Orbs, players: &[(Uuid, i32, (f64, f64, f64))]) {
        let world = crate::physics::World { shared, on_lava: false };
        let ((water, lava), push) = world.current(&self.area(SIZE), self.vel);
        self.vel = (self.vel.0 + push.0, self.vel.1 + push.1, self.vel.2 + push.2);
        let stuck = world.collides(&self.area(SIZE));
        if water > SIZE.1 * 0.85 {
            self.vel = (self.vel.0 * 0.99, (self.vel.1 + 5.0e-4).min(0.06), self.vel.2 * 0.99);
        } else if !stuck && !self.floats() {
            self.vel.1 -= 0.03;
        }
        if lava > 0.0 {
            let stray = || (orbs.roll() - orbs.roll()) * 0.2;
            self.vel = (stray(), 0.2, stray());
            if !self.flag("Invulnerable") {
                self.health -= 4;
            }
        }
        // Toward the nearest player within eight blocks (aiming at their middle).
        if let Some((_, _, at)) = players.iter().filter(|p| dist2(self.pos, p.2) < NOTICES * NOTICES).min_by(|a, b| dist2(self.pos, a.2).total_cmp(&dist2(self.pos, b.2))) {
            let to = (at.0 - self.pos.0, at.1 + 0.81 - self.pos.1, at.2 - self.pos.2);
            let far = dist2(to, (0.0, 0.0, 0.0)).sqrt().max(1.0e-4);
            let power = (1.0 - far / NOTICES).powi(2) * 0.1;
            self.vel = (self.vel.0 + to.0 / far * power, self.vel.1 + to.1 / far * power, self.vel.2 + to.2 / far * power);
        } else if stuck {
            // Inside a block it works its way up and out.
            self.vel.1 = 0.2;
            self.pos.1 += 0.2;
        }
        let falling = self.vel.1;
        self.slide(shared, SIZE, 0.0);
        let slow = if self.on_ground { self.grip(shared) * 0.98 } else { 0.98 };
        self.vel = (self.vel.0 * slow, self.vel.1 * slow, self.vel.2 * slow);
        if self.on_ground && falling < -0.03 {
            self.vel.1 = -falling * 0.4;
        }
        if self.health <= 0 {
            self.age = LASTS;
        }
    }
}

impl Thing for Orb {
    fn core(&self) -> &Core {
        &self.core
    }

    fn core_mut(&mut self) -> &mut Core {
        &mut self.core
    }

    fn kind(&self) -> &'static str {
        "experience_orb"
    }

    fn size(&self) -> (f64, f64) {
        SIZE
    }

    fn write(&self, _: &Shared, _: &Names, f: &mut Fields) {
        for (k, v) in [("Health", self.health), ("Age", self.age), ("Value", self.value)] {
            f.push((k.to_owned(), Tag::Short(v.clamp(-32_768, 32_767) as i16)));
        }
        f.push(("Count".to_owned(), Tag::Int(self.count)));
    }

    fn read(&mut self, _: &Shared, _: &Names, t: &Tag) {
        let short = |k: &str, usual: i32| things::int(t, k).map_or(usual, |n| i32::from(n as i16));
        (self.health, self.age, self.value) = (short("Health", 5), short("Age", 0), short("Value", 0));
        self.count = things::int(t, "Count").filter(|n| *n > 0).unwrap_or(1);
    }

    fn breaks(&mut self, damage: f32) -> bool {
        self.health -= damage as i32;
        self.health <= 0
    }

    fn looks(&self, out: &mut Vec<DataEntry>) -> u8 {
        out.push(DataEntry::Int(VALUE, self.value));
        0
    }
}

impl Keeper for Orbs {
    fn each(&self, f: &mut dyn FnMut(&mut dyn Thing) -> bool) {
        let _ = self.list().iter_mut().all(|t| f(t));
    }

    fn take(&self, _: &Shared, id: i32) -> bool {
        let mut list = self.list();
        list.iter().position(|t| t.id == id).map(|i| list.remove(i)).is_some()
    }

    fn make(&self, _: &Shared, kind: &'static str, core: Core, set: &mut dyn FnMut(&mut dyn Thing) -> bool) -> bool {
        if kind != "experience_orb" {
            return false;
        }
        let mut t = Orb { core, value: 0, count: 1, age: 0, health: 5 };
        if set(&mut t) {
            self.list().push(t);
        }
        true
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
        assert_eq!((slot.xp().total, slot.xp().score), (10, 10));
        // Twenty blocks off nobody notices them.
        shared.orbs.drop_xp(&shared, (20.5, -60.0, 0.5), 3);
        for t in 200..300 {
            shared.orbs.tick(&shared, t);
        }
        assert_eq!(shared.orbs.values(), vec![3]);
        std::mem::forget(slot);
    }

    #[test]
    fn a_dead_body_leaves_the_experience_it_dropped_alone() {
        let config = crate::config::Config { world_dir: std::path::PathBuf::new(), world_type: "flat".to_owned(), online_mode: false, spawn_monsters: false, spawn_animals: false, plugins: false, ..Default::default() };
        let shared = Shared::new(config, Default::default()).unwrap();
        let slot = shared.players.reserve(Uuid::from_u128(2), "Bob", 99).unwrap();
        let _ = slot.announce();
        slot.apply_move(&titan_protocol::packets::play::PlayerMove { position: Some((0.5, -60.0, 0.5)), rotation: None, on_ground: true });
        slot.set_health(0.0);
        shared.orbs.drop_xp(&shared, (3.5, -59.0, 0.5), 10);
        for t in 0..200 {
            shared.orbs.tick(&shared, t);
        }
        assert_eq!(shared.orbs.values(), vec![7, 3], "a dead body neither draws nor takes orbs");
        assert_eq!((slot.xp().total, slot.xp().score), (0, 0));
        std::mem::forget(slot);
    }

    #[test]
    fn past_the_orb_cap_merges_add_a_pickup_not_value() {
        let config = crate::config::Config { world_dir: std::path::PathBuf::new(), world_type: "flat".to_owned(), online_mode: false, spawn_monsters: false, spawn_animals: false, plugins: false, ..Default::default() };
        let shared = Shared::new(config, Default::default()).unwrap();
        for i in 0..MOST {
            shared.orbs.drop_xp(&shared, (i as f64 * 2.0 + 0.5, -60.0, 0.5), 1);
        }
        assert_eq!(shared.orbs.values().len(), MOST);
        shared.orbs.drop_xp(&shared, (MOST as f64 * 2.0 + 0.5, -60.0, 0.5), 1);
        let values = shared.orbs.values();
        assert_eq!(values.len(), MOST + 1, "the extra orb joined one already there");
        assert!(values.iter().all(|&v| v == 1), "no higher-value orb was made");
    }
}
