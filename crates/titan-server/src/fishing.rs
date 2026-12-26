//! Fishing, as the game's `FishingHook` does it.
//!
//! A cast throws the bobber out on its line; in water it floats, and after a
//! wait (5 to 30 seconds, less with lure) a fish bites: the bobber dips with a
//! splash. Reeling in then lands a catch from the game's fishing loot (fish
//! mostly, sometimes junk or treasure, more treasure with luck of the sea),
//! flung towards the player with a little experience. Reeling in at any
//! other time just brings the bobber back.

use std::sync::Mutex;

use titan_protocol::packets::play::{DataEntry, EntityPositionSync, RemoveEntities, SetEntityData, SpawnObject};
use uuid::Uuid;

use crate::players::frame;
use crate::state::Shared;

const BOBBER: i32 = 162;
/// Where the bobber's "a fish is on" flag is in its entity data.
const BITING: u8 = 9;

struct Bobber {
    id: i32,
    owner: Uuid,
    pos: (f64, f64, f64),
    vel: (f64, f64, f64),
    /// Ticks until a fish bites (counting down once it floats), and how long one stays on.
    wait: i32,
    biting: i32,
    /// How many ticks sooner they bite.
    lure: i32,
    luck: f64,
    age: u32,
}

#[derive(Default)]
pub struct Fishing {
    bobbers: Mutex<Vec<Bobber>>,
}

fn roll() -> f64 {
    static SEED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0x2545_F491_4F6C_DD1D);
    let mut x = SEED.load(std::sync::atomic::Ordering::Relaxed);
    x ^= x << 13;
    x ^= x >> 7;
    x ^= x << 17;
    SEED.store(x, std::sync::atomic::Ordering::Relaxed);
    (x >> 11) as f64 / (1u64 << 53) as f64
}

impl Fishing {
    fn list(&self) -> std::sync::MutexGuard<'_, Vec<Bobber>> {
        self.bobbers.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The player used a fishing rod: casts if they have no line out, else
    /// reels in. Returns the experience a catch gave (0 if none) and whether
    /// the rod was worn (a reel-in wears it).
    pub fn use_rod(&self, shared: &Shared, owner: (Uuid, i32), eyes: (f64, f64, f64), yaw: f32, pitch: f32, rod: &crate::menu::Stack) -> (u32, bool) {
        let mut list = self.list();
        if let Some(i) = list.iter().position(|b| b.owner == owner.0) {
            let b = list.remove(i);
            drop(list);
            shared.players.broadcast(frame(&RemoveEntities { entity_ids: vec![b.id] }));
            sound(shared, "entity.fishing_bobber.retrieve", eyes);
            if b.biting > 0 {
                return (catch(shared, &b, eyes), true);
            }
            return (0, true);
        }
        let (yr, pr) = (f64::from(yaw).to_radians(), f64::from(pitch).to_radians());
        let dir = (-yr.sin() * pr.cos(), -pr.sin(), yr.cos() * pr.cos());
        let speed = 0.6 + (roll() - roll()) * 0.01;
        let vel = (dir.0 * speed, dir.1 * speed, dir.2 * speed);
        let pos = (eyes.0 - yr.sin() * 0.3, eyes.1 - 0.1, eyes.2 + yr.cos() * 0.3);
        let id = shared.next_entity_id();
        shared.players.broadcast(frame(&SpawnObject { entity_id: id, uuid: Uuid::new_v4(), kind: BOBBER, x: pos.0, y: pos.1, z: pos.2, data: owner.1, velocity: vel, yaw: 0.0, pitch: 0.0 }));
        sound(shared, "entity.fishing_bobber.throw", eyes);
        shared.statistics.item(owner.0, crate::statistics::kind::USED, Some(rod.item), 1);
        // (Lure is told in seconds, and luck of the sea adds to the player's own luck.)
        let lure = (crate::powers::of_item(shared, rod, "fishing_time_reduction", 0.0, None) * 20.0).max(0.0) as i32;
        let luck = crate::powers::of_item(shared, rod, "fishing_luck_bonus", 0.0, None).max(0.0).trunc() + shared.players.attribute(owner.0, "luck");
        list.push(Bobber { id, owner: owner.0, pos, vel, wait: -1, biting: 0, lure, luck, age: 0 });
        (0, false)
    }

    /// The bobber of a player who left, died or changed what they hold.
    pub fn reel_away(&self, shared: &Shared, owner: Uuid) {
        let mut list = self.list();
        if let Some(i) = list.iter().position(|b| b.owner == owner) {
            let b = list.remove(i);
            shared.players.broadcast(frame(&RemoveEntities { entity_ids: vec![b.id] }));
        }
    }

    /// Whether this player has a line out.
    pub fn has_line(&self, owner: Uuid) -> bool {
        self.list().iter().any(|b| b.owner == owner)
    }

    /// One tick: bobbers fly, float, wait and bite.
    pub fn tick(&self, shared: &Shared) {
        let mut list = self.list();
        if list.is_empty() {
            return;
        }
        let blocks = shared.world.blocks();
        let players = shared.players.targets_all();
        let mut gone = Vec::new();
        for b in list.iter_mut() {
            b.age += 1;
            // Too far from its fisher (or the fisher gone): the line snaps.
            let owner = players.iter().find(|(id, _)| *id == b.owner).map(|p| p.1);
            if owner.is_none_or(|p| (p.0 - b.pos.0).powi(2) + (p.1 - b.pos.1).powi(2) + (p.2 - b.pos.2).powi(2) > 32.0 * 32.0) || b.age > 6000 {
                gone.push(b.id);
                continue;
            }
            let cell = (b.pos.0.floor() as i32, b.pos.1.floor() as i32, b.pos.2.floor() as i32);
            let state = shared.world.block_at_resident(cell.0, cell.1, cell.2);
            let water = state.and_then(|s| blocks.fluid_of(s)).is_some_and(|f| f.0 == crate::fluid::Fluid::Water);
            if water {
                // Floating: pulled up to the surface and held there.
                let surface = f64::from(cell.1) + 0.9;
                b.vel.1 = if b.pos.1 < surface - 0.1 { 0.04 } else { (surface - b.pos.1) * 0.1 };
                b.vel.0 *= 0.9;
                b.vel.2 *= 0.9;
                if b.wait < 0 {
                    // 5 to 30 seconds, five less for each level of lure.
                    b.wait = (100.0 + roll() * 500.0) as i32 - b.lure;
                    b.wait = b.wait.max(20);
                }
                if b.biting > 0 {
                    b.biting -= 1;
                    if b.biting == 0 {
                        shared.players.broadcast(frame(&SetEntityData { entity_id: b.id, entries: vec![DataEntry::Bool(BITING, false)] }));
                        b.wait = (100.0 + roll() * 500.0) as i32 - b.lure;
                    }
                } else if b.wait > 0 {
                    b.wait -= 1;
                    if b.wait == 0 {
                        // A bite: the bobber dips and splashes; reel in within a second or so.
                        b.biting = 20 + (roll() * 20.0) as i32;
                        b.vel.1 = -0.2;
                        shared.players.broadcast(frame(&SetEntityData { entity_id: b.id, entries: vec![DataEntry::Bool(BITING, true)] }));
                        sound(shared, "entity.fishing_bobber.splash", b.pos);
                    }
                }
            } else if state.is_some_and(|s| !blocks.is_air(s) && blocks.liquid_of(s).is_none() && !crate::mobs::walk_through(blocks.name_of(s))) {
                // Caught on a block: it stays there.
                b.vel = (0.0, 0.0, 0.0);
            } else {
                b.vel.1 -= 0.03;
                b.vel = (b.vel.0 * 0.92, b.vel.1 * 0.92, b.vel.2 * 0.92);
            }
            b.pos = (b.pos.0 + b.vel.0, b.pos.1 + b.vel.1, b.pos.2 + b.vel.2);
            shared.players.broadcast(frame(&EntityPositionSync { entity_id: b.id, x: b.pos.0, y: b.pos.1, z: b.pos.2, yaw: 0.0, pitch: 0.0, head_yaw: 0.0, on_ground: false }));
        }
        list.retain(|b| !gone.contains(&b.id));
        drop(list);
        if !gone.is_empty() {
            shared.players.broadcast(frame(&RemoveEntities { entity_ids: gone }));
        }
    }
}

/// A fish (or junk, or treasure) is landed: it flies to the fisher. Returns its experience.
fn catch(shared: &Shared, b: &Bobber, to: (f64, f64, f64)) -> u32 {
    // The game's weights, moved by luck of the sea: junk 10, treasure 5, fish 85.
    let (junk, treasure, fish) = ((10.0 - 2.0 * b.luck).floor().max(0.0), (5.0 + 2.0 * b.luck).floor().max(0.0), (85.0 - b.luck).floor().max(0.0));
    let pick = roll() * (junk + treasure + fish);
    let table = if pick < junk {
        "gameplay/fishing/junk"
    } else if pick < junk + treasure {
        "gameplay/fishing/treasure"
    } else {
        "gameplay/fishing/fish"
    };
    let (dx, dy, dz) = (to.0 - b.pos.0, to.1 - b.pos.1, to.2 - b.pos.2);
    let far = (dx * dx + dy * dy + dz * dz).sqrt();
    let vel = (dx * 0.1, dy * 0.1 + far.sqrt() * 0.08, dz * 0.1);
    shared.statistics.one(b.owner, "fish_caught");
    for stack in crate::script::loot::gift(shared, table, b.pos) {
        let caught = crate::drops::item_name(crate::menu::Stack::from_raw(&stack).item);
        crate::advancements::award(shared, b.owner, "fishing_rod_hooked", &crate::advancements::Event { item: caught, ..Default::default() });
        shared.drops.spawn_moving(&shared.players, shared.next_entity_id(), b.pos, vel, stack, 0);
    }
    1 + (roll() * 6.0) as u32
}

fn sound(shared: &Shared, name: &str, at: (f64, f64, f64)) {
    if let Some(sound) = crate::sounds::id(name) {
        shared.players.broadcast_near(frame(&titan_protocol::packets::play::Sound { sound, source: titan_protocol::packets::play::sound_source::NEUTRAL, pos: at, volume: 0.5, pitch: 0.4 }), at.0.floor() as i32, at.2.floor() as i32);
    }
}

#[cfg(test)]
mod tests {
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
