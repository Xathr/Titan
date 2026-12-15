//! Creatures: pigs, cows, sheep and chickens that appear on grass near players,
//! wander about, run when hit and drop meat when they die; and zombies, which
//! appear in the dark (underground, or outside at night), chase players and hit them.
//!
//! Mobs stand on whole-block heights and walk between block cells; there is no
//! real physics. Nothing is saved: animals appear again as players explore.

use std::sync::Mutex;

use titan_protocol::packets::play::{DamageEvent, EntityEvent, EntityPositionSync, HurtAnimation, RemoveEntities, SpawnMob};
use uuid::Uuid;

use crate::players::frame;
use crate::state::Shared;

/// Most animals around any one player.
const PER_PLAYER: usize = 12;
/// Ticks between spawn attempts.
const SPAWN_EVERY: i64 = 60;
/// Animals farther than this from every player are removed.
const DESPAWN_DISTANCE: f64 = 96.0;
/// How far from a player animals appear.
const SPAWN_RING: (f64, f64) = (16.0, 40.0);
/// Blocks per tick when strolling and when fleeing.
const WALK: f64 = 0.05;
const RUN: f64 = 0.12;
/// How fast a zombie closes in, how far it notices a player, how close it must be to hit, and the damage.
const CHASE: f64 = 0.1;
const NOTICE: f64 = 24.0;
const HIT_RANGE: f64 = 1.3;
const HIT_DAMAGE: f32 = 3.0;
const HIT_EVERY: u32 = 20;
/// Most zombies around any one player.
const ZOMBIES_PER_PLAYER: usize = 5;
/// Ticks a dead animal lies there before vanishing.
const DEATH_TICKS: u32 = 20;
/// Furthest a player can hit from.
pub const ATTACK_REACH: f64 = 6.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Pig,
    Cow,
    Sheep,
    Chicken,
    Zombie,
}

impl Kind {
    const ANIMALS: [Kind; 4] = [Kind::Pig, Kind::Cow, Kind::Sheep, Kind::Chicken];

    fn hostile(self) -> bool {
        self == Kind::Zombie
    }

    /// The id in the entity type registry.
    fn entity_type(self) -> i32 {
        match self {
            Kind::Pig => 103,
            Kind::Cow => 30,
            Kind::Sheep => 116,
            Kind::Chicken => 26,
            Kind::Zombie => 156,
        }
    }

    /// Experience for killing it: animals give a little, zombies five.
    fn experience(self) -> u32 {
        match self {
            Kind::Zombie => 5,
            _ => 2,
        }
    }

    fn health(self) -> f32 {
        match self {
            Kind::Pig | Kind::Cow => 10.0,
            Kind::Sheep => 8.0,
            Kind::Chicken => 4.0,
            Kind::Zombie => 20.0,
        }
    }

    /// What it drops: item names, one of each.
    fn drops(self) -> &'static [&'static str] {
        match self {
            Kind::Pig => &["porkchop"],
            Kind::Cow => &["beef", "leather"],
            Kind::Sheep => &["mutton", "white_wool"],
            Kind::Chicken => &["chicken", "feather"],
            Kind::Zombie => &["rotten_flesh"],
        }
    }
}

struct Mob {
    id: i32,
    uuid: Uuid,
    kind: Kind,
    pos: (f64, i32, f64),
    yaw: f32,
    health: f32,
    target: Option<(f64, f64)>,
    wait: u32,
    panic: u32,
    /// Ticks since death; 0 while alive.
    dead: u32,
    dirty: bool,
    /// Ticks until a zombie can hit again.
    cooldown: u32,
    /// Chasing a player right now.
    hunting: bool,
}

/// A small random number generator; mobs only need something unpredictable-looking.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn unit(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }
    fn range(&mut self, lo: f64, hi: f64) -> f64 {
        lo + (hi - lo) * self.unit()
    }
}

struct State {
    list: Vec<Mob>,
    rng: Rng,
}

pub struct Mobs {
    state: Mutex<State>,
}

impl Default for Mobs {
    fn default() -> Self {
        let seed = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |d| d.as_nanos() as u64) | 1;
        Self { state: Mutex::new(State { list: Vec::new(), rng: Rng(seed) }) }
    }
}

/// Whether an animal can walk through the block (air and small plants).
fn passable(shared: &Shared, x: i32, y: i32, z: i32) -> bool {
    let Some(state) = shared.world.block_at_resident(x, y, z) else { return false };
    let blocks = shared.world.blocks();
    if blocks.is_air(state) {
        return true;
    }
    blocks.fluid_of(state).is_none() && blocks.def_of(state).is_some_and(|d| {
        let n = d.name.as_str();
        ["grass", "flower", "fern", "dandelion", "poppy", "tulip", "sapling", "snow", "azalea_bush"].iter().any(|p| n.contains(p)) && !n.ends_with("_block")
    })
}

/// Whether the block can be stood on.
fn firm(shared: &Shared, x: i32, y: i32, z: i32) -> bool {
    let Some(state) = shared.world.block_at_resident(x, y, z) else { return false };
    let blocks = shared.world.blocks();
    !blocks.is_air(state) && blocks.fluid_of(state).is_none() && !passable(shared, x, y, z)
}

fn cell(v: f64) -> i32 {
    v.floor() as i32
}

/// What a player's attack does, by the item in hand.
pub fn attack_damage(item: Option<&str>) -> f32 {
    let Some(name) = item else { return 1.0 };
    let tier = |wood: f32, stone: f32, iron: f32, gold: f32, diamond: f32, netherite: f32| {
        let first = name.split('_').next().unwrap_or("");
        match first {
            "wooden" => wood,
            "stone" => stone,
            "iron" => iron,
            "golden" => gold,
            "diamond" => diamond,
            "netherite" => netherite,
            _ => 1.0,
        }
    };
    if name.ends_with("_sword") {
        tier(4.0, 5.0, 6.0, 4.0, 7.0, 8.0)
    } else if name.ends_with("_axe") {
        tier(7.0, 9.0, 9.0, 7.0, 9.0, 10.0)
    } else if name.ends_with("_pickaxe") {
        tier(2.0, 3.0, 4.0, 2.0, 5.0, 6.0)
    } else if name.ends_with("_shovel") {
        tier(2.5, 3.5, 4.5, 2.5, 5.5, 6.5)
    } else {
        1.0
    }
}

impl Mobs {
    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The packets that show every animal to a new arrival.
    pub fn join_packets(&self, out: &mut Vec<u8>) -> Result<(), titan_protocol::ProtocolError> {
        for m in self.state().list.iter().filter(|m| m.dead == 0) {
            titan_protocol::encode_typed(out, &SpawnMob { entity_id: m.id, uuid: m.uuid, kind: m.kind.entity_type(), x: m.pos.0, y: f64::from(m.pos.1), z: m.pos.2, yaw: m.yaw })?;
        }
        Ok(())
    }

    /// A player hit the animal. Returns true if it was one of ours.
    pub fn attack(&self, shared: &Shared, from: (f64, f64, f64), by: (Uuid, i32), entity_id: i32, damage: f32) -> bool {
        let mut state = self.state();
        let mut drops: Vec<(f64, i32, f64, &'static str)> = Vec::new();
        let mut found = false;
        let mut reward = 0;
        if let Some(m) = state.list.iter_mut().find(|m| m.id == entity_id && m.dead == 0) {
            found = true;
            let (dx, dz) = (m.pos.0 - from.0, m.pos.2 - from.2);
            if (dx * dx + (f64::from(m.pos.1) - from.1).powi(2) + dz * dz).sqrt() > ATTACK_REACH {
                return true;
            }
            m.health -= damage;
            let away = dz.atan2(dx);
            let yaw_hit = (-dx).atan2(dz).to_degrees() as f32;
            shared.players.broadcast(frame(&HurtAnimation { entity_id, yaw: yaw_hit }));
            let kind = crate::config_data::registry_entry_id("damage_type", "player_attack").unwrap_or(0);
            shared.players.broadcast(frame(&DamageEvent { entity_id, kind, attacker: Some(by.1) }));
            // Knocked back half a block, if there is room.
            let reach = (dx * dx + dz * dz).sqrt().max(0.01);
            let (kx, kz) = (m.pos.0 + dx / reach * 0.6, m.pos.2 + dz / reach * 0.6);
            if passable(shared, cell(kx), m.pos.1, cell(kz)) && firm(shared, cell(kx), m.pos.1 - 1, cell(kz)) {
                m.pos.0 = kx;
                m.pos.2 = kz;
                m.dirty = true;
            }
            if m.health <= 0.0 {
                m.dead = 1;
                reward = m.kind.experience();
                m.target = None;
                shared.players.broadcast(frame(&EntityEvent { entity_id, event: 3 }));
                for item in m.kind.drops() {
                    drops.push((m.pos.0, m.pos.1, m.pos.2, item));
                }
            } else {
                m.panic = 60;
                m.target = Some((m.pos.0 + away.cos() * 12.0, m.pos.2 + away.sin() * 12.0));
                m.wait = 0;
            }
        }
        drop(state);
        if reward > 0 {
            shared.players.award_xp(by.0, reward);
        }
        for (x, y, z, name) in drops {
            if let Some(item) = crate::drops::item_named(name) {
                shared.drops.spawn(&shared.players, shared.next_entity_id(), (x, f64::from(y), z), crate::drops::stack_of(item, 1));
            }
        }
        found
    }

    /// One tick: animals walk about, new ones appear, far ones go.
    /// Returns a chunk it would like loaded (somewhere it wanted to put a creature).
    pub fn tick(&self, shared: &Shared, ticks: i64) -> Option<(i32, i32)> {
        let players = shared.players.positions();
        let targets = shared.players.targets();
        let dark_sky = {
            let t = shared.day_time();
            (13_000..23_000).contains(&t)
        };
        let mut state = self.state();
        if players.is_empty() {
            if !state.list.is_empty() {
                let gone: Vec<i32> = state.list.drain(..).map(|m| m.id).collect();
                shared.players.broadcast(frame(&RemoveEntities { entity_ids: gone }));
            }
            return None;
        }
        let State { list, rng } = &mut *state;
        let mut gone = Vec::new();
        for m in list.iter_mut() {
            if m.dead > 0 {
                m.dead += 1;
                if m.dead > DEATH_TICKS {
                    gone.push(m.id);
                }
                continue;
            }
            let near = players.iter().any(|p| ((p.0 - m.pos.0).powi(2) + (p.2 - m.pos.2).powi(2)).sqrt() < DESPAWN_DISTANCE);
            if !near {
                gone.push(m.id);
                continue;
            }
            if !shared.world.is_resident(cell(m.pos.0) >> 4, cell(m.pos.2) >> 4) {
                continue;
            }
            if m.kind.hostile() {
                if m.cooldown > 0 {
                    m.cooldown -= 1;
                }
                // Sunlight burns zombies away.
                if !dark_sky && ticks % 20 == 0 && open_sky(shared, cell(m.pos.0), m.pos.1, cell(m.pos.2)) {
                    gone.push(m.id);
                    continue;
                }
                let prey = targets.iter().map(|(id, p)| (*id, *p, (p.0 - m.pos.0).powi(2) + (p.2 - m.pos.2).powi(2))).filter(|t| t.2 < NOTICE * NOTICE).min_by(|a, b| a.2.total_cmp(&b.2));
                m.hunting = prey.is_some();
                if let Some((id, p, d2)) = prey {
                    m.target = Some((p.0, p.2));
                    m.panic = 0;
                    if d2 < HIT_RANGE * HIT_RANGE && (p.1 - f64::from(m.pos.1)).abs() < 1.6 && m.cooldown == 0 {
                        m.cooldown = HIT_EVERY;
                        let far = d2.sqrt().max(0.01);
                        shared.players.hit_player(id, HIT_DAMAGE, m.id, ((p.0 - m.pos.0) / far, (p.2 - m.pos.2) / far));
                    }
                }
            }
            step(shared, m, rng);
            if m.dirty {
                m.dirty = false;
                shared.players.broadcast(frame(&EntityPositionSync { entity_id: m.id, x: m.pos.0, y: f64::from(m.pos.1), z: m.pos.2, yaw: m.yaw, pitch: 0.0, head_yaw: m.yaw, on_ground: true }));
            }
        }
        if !gone.is_empty() {
            list.retain(|m| !gone.contains(&m.id));
            shared.players.broadcast(frame(&RemoveEntities { entity_ids: gone }));
        }
        let zombies = list.iter().filter(|m| m.kind.hostile()).count();
        let animals = list.len() - zombies;
        let mut wanted = None;
        if ticks % SPAWN_EVERY == 0 && animals < PER_PLAYER * players.len() {
            wanted = spawn_pack(shared, &players, list, rng);
        }
        if ticks % SPAWN_EVERY == 30 && zombies < ZOMBIES_PER_PLAYER * targets.len() && rng.unit() < 0.5 {
            wanted = spawn_zombie(shared, &players, dark_sky, list, rng);
        }
        wanted
    }
}

/// One tick of one animal's life.
fn step(shared: &Shared, m: &mut Mob, rng: &mut Rng) {
    if m.panic > 0 {
        m.panic -= 1;
    }
    let Some((tx, tz)) = m.target else {
        if m.wait > 0 {
            m.wait -= 1;
        } else if rng.unit() < 0.5 {
            let (angle, dist) = (rng.range(0.0, std::f64::consts::TAU), rng.range(3.0, 8.0));
            m.target = Some((m.pos.0 + angle.cos() * dist, m.pos.2 + angle.sin() * dist));
        } else {
            m.wait = rng.range(20.0, 100.0) as u32;
        }
        return;
    };
    let (dx, dz) = (tx - m.pos.0, tz - m.pos.2);
    let dist = (dx * dx + dz * dz).sqrt();
    if dist < if m.kind.hostile() { 0.9 } else { 0.3 } {
        if m.kind.hostile() {
            return; // close enough: stay and hit
        }
        m.target = None;
        m.wait = rng.range(30.0, 160.0) as u32;
        return;
    }
    let speed = if m.panic > 0 { RUN } else if m.hunting { CHASE } else { WALK }.min(dist);
    let (nx, nz) = (m.pos.0 + dx / dist * speed, m.pos.2 + dz / dist * speed);
    let (cx, cz) = (cell(nx), cell(nz));
    let y = m.pos.1;
    // Same height, one up, or one down: whatever is open and has floor under it.
    let fits = |h: i32| passable(shared, cx, h, cz) && passable(shared, cx, h + 1, cz);
    let new_y = if fits(y) && firm(shared, cx, y - 1, cz) {
        Some(y)
    } else if fits(y + 1) && firm(shared, cx, y, cz) && passable(shared, cell(m.pos.0), y + 2, cell(m.pos.2)) {
        Some(y + 1)
    } else if fits(y) && fits(y - 1) && firm(shared, cx, y - 2, cz) {
        Some(y - 1)
    } else {
        None
    };
    match new_y {
        Some(h) => {
            m.pos = (nx, h, nz);
            m.yaw = (-dx).atan2(dz).to_degrees() as f32;
            m.dirty = true;
        }
        None => {
            m.target = None;
            m.wait = rng.range(10.0, 40.0) as u32;
        }
    }
}

/// Whether nothing solid is overhead for a good way up.
fn open_sky(shared: &Shared, x: i32, y: i32, z: i32) -> bool {
    (y + 2..y + 48).all(|h| passable(shared, x, h, z) || shared.world.block_at_resident(x, h, z).is_none())
}

/// A zombie in the dark near a player: below ground at any hour, outside at night.
fn spawn_zombie(shared: &Shared, players: &[(f64, f64, f64)], night: bool, list: &mut Vec<Mob>, rng: &mut Rng) -> Option<(i32, i32)> {
    let origin = players[(rng.next() % players.len() as u64) as usize];
    let (angle, dist) = (rng.range(0.0, std::f64::consts::TAU), rng.range(SPAWN_RING.0, SPAWN_RING.1));
    let (x, z) = (cell(origin.0 + angle.cos() * dist), cell(origin.2 + angle.sin() * dist));
    if !shared.world.is_resident(x >> 4, z >> 4) {
        return Some((x >> 4, z >> 4));
    }
    let base = cell(origin.1);
    let y = (base - 12..=base + 12).rev().find(|&y| passable(shared, x, y, z) && passable(shared, x, y + 1, z) && firm(shared, x, y - 1, z))?;
    if !night && open_sky(shared, x, y, z) {
        return None;
    }
    let kind = Kind::Zombie;
    let m = Mob { id: shared.next_entity_id(), uuid: Uuid::new_v4(), kind, pos: (f64::from(x) + 0.5, y, f64::from(z) + 0.5), yaw: rng.range(0.0, 360.0) as f32, health: kind.health(), target: None, wait: 0, panic: 0, dead: 0, dirty: false, cooldown: HIT_EVERY, hunting: false };
    shared.players.broadcast(frame(&SpawnMob { entity_id: m.id, uuid: m.uuid, kind: kind.entity_type(), x: m.pos.0, y: f64::from(y), z: m.pos.2, yaw: m.yaw }));
    list.push(m);
    None
}

fn spawn_pack(shared: &Shared, players: &[(f64, f64, f64)], list: &mut Vec<Mob>, rng: &mut Rng) -> Option<(i32, i32)> {
    let origin = players[(rng.next() % players.len() as u64) as usize];
    let (angle, dist) = (rng.range(0.0, std::f64::consts::TAU), rng.range(SPAWN_RING.0, SPAWN_RING.1));
    let centre = (origin.0 + angle.cos() * dist, origin.2 + angle.sin() * dist);
    let kind = Kind::ANIMALS[(rng.next() % 4) as usize];
    let blocks = shared.world.blocks();
    for _ in 0..(2 + rng.next() % 3) {
        let (x, z) = (cell(centre.0 + rng.range(-3.0, 3.0)), cell(centre.1 + rng.range(-3.0, 3.0)));
        if !shared.world.is_resident(x >> 4, z >> 4) {
            return Some((x >> 4, z >> 4));
        }
        // The first grass block below the player's height with room above.
        let top = cell(origin.1) + 16;
        let ground = (cell(origin.1) - 24..=top).rev().find(|&y| {
            shared.world.block_at_resident(x, y, z).and_then(|s| blocks.def_of(s)).is_some_and(|d| d.name == "grass_block")
        });
        let Some(ground) = ground else { continue };
        let y = ground + 1;
        if !(passable(shared, x, y, z) && passable(shared, x, y + 1, z)) {
            continue;
        }
        list.push(Mob { id: shared.next_entity_id(), uuid: Uuid::new_v4(), kind, pos: (f64::from(x) + 0.5, y, f64::from(z) + 0.5), yaw: rng.range(0.0, 360.0) as f32, health: kind.health(), target: None, wait: rng.range(0.0, 60.0) as u32, panic: 0, dead: 0, dirty: false, cooldown: 0, hunting: false });
        let m = list.last().expect("just pushed");
        shared.players.broadcast(frame(&SpawnMob { entity_id: m.id, uuid: m.uuid, kind: kind.entity_type(), x: m.pos.0, y: f64::from(y), z: m.pos.2, yaw: m.yaw }));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn weapons_hurt_more_than_fists() {
        assert_eq!(attack_damage(None), 1.0);
        assert_eq!(attack_damage(Some("diamond_sword")), 7.0);
        assert_eq!(attack_damage(Some("stone_axe")), 9.0);
        assert_eq!(attack_damage(Some("dirt")), 1.0);
    }

    #[test]
    fn the_random_numbers_spread_over_their_range() {
        let mut rng = Rng(88172645463325252);
        let samples: Vec<f64> = (0..1000).map(|_| rng.range(3.0, 8.0)).collect();
        assert!(samples.iter().all(|v| (3.0..8.0).contains(v)));
        let mean = samples.iter().sum::<f64>() / 1000.0;
        assert!((mean - 5.5).abs() < 0.3);
    }

    #[test]
    fn entity_types_match_the_game() {
        assert_eq!(Kind::ANIMALS.map(Kind::entity_type), [103, 30, 116, 26]);
        assert_eq!(Kind::Zombie.entity_type(), 156);
    }
}
