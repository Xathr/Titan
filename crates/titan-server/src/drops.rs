//! Dropped items: what breaking a block leaves behind, lying where it fell
//! until a player walks over it or five minutes pass.
//!
//! What a block drops comes from the game's loot tables (see `drops.txt`),
//! reduced to the first plain item: counts, chances and tool bonuses are not
//! modelled, and silk touch and shears are not needed or recognised.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use titan_protocol::packets::play::{ItemEntityData, RemoveEntities, SpawnItem, TakeItemEntity};
use uuid::Uuid;

use crate::players::{Players, frame};

/// Ticks until a dropped item can be picked up.
const PICKUP_DELAY: u32 = 10;
/// How close a player has to be, sideways and up and down.
const REACH_XZ: f64 = 1.2;
const REACH_Y: (f64, f64) = (-1.0, 2.0);

fn table() -> &'static HashMap<&'static str, &'static str> {
    static TABLE: OnceLock<HashMap<&'static str, &'static str>> = OnceLock::new();
    TABLE.get_or_init(|| include_str!("../data/drops.txt").lines().filter_map(|l| l.split_once('|')).collect())
}

fn item_ids() -> &'static HashMap<&'static str, i32> {
    static IDS: OnceLock<HashMap<&'static str, i32>> = OnceLock::new();
    IDS.get_or_init(|| include_str!("../data/items.txt").lines().enumerate().map(|(i, n)| (n, i as i32)).collect())
}

/// What a block drops when broken without silk touch or shears, by the game's
/// loot tables: `(item id, how many)`. `property` gives the block's state
/// (crops drop by age, snow by layers) and `roll` a number from 0 to 1 for
/// each chance (a leaf gives a sapling one time in twenty).
pub fn drops_for_block(block: &str, property: impl Fn(&str) -> Option<String>, mut roll: impl FnMut() -> f64) -> Vec<(i32, u32)> {
    let Some(pools) = table().get(block) else { return Vec::new() };
    let mut out = Vec::new();
    for pool in pools.split('|').filter(|p| !p.is_empty()) {
        // The first item of the pool whose state matches and whose chance comes up.
        for entry in pool.split(';') {
            let mut parts = entry.split(' ');
            let (Some(name), Some(least), Some(most), Some(permille)) = (parts.next(), parts.next().and_then(|n| n.parse::<u32>().ok()), parts.next().and_then(|n| n.parse::<u32>().ok()), parts.next().and_then(|n| n.parse::<u32>().ok())) else { continue };
            let fits = parts.next().is_none_or(|props| props.split(',').all(|p| p.split_once('=').is_some_and(|(k, v)| property(k).as_deref() == Some(v))));
            if !fits || (permille < 1000 && roll() * 1000.0 >= f64::from(permille)) {
                continue;
            }
            let count = least + ((roll() * f64::from(most.saturating_sub(least) + 1)) as u32).min(most.saturating_sub(least));
            if let (Some(&item), true) = (item_ids().get(name), count > 0) {
                out.push((item, count));
            }
            break;
        }
    }
    out
}

fn split(stack: &[u8]) -> Option<(u32, &[u8])> {
    let (mut count, mut at) = (0u32, 0);
    loop {
        let b = *stack.get(at)?;
        count |= u32::from(b & 0x7F) << (7 * at);
        at += 1;
        if b & 0x80 == 0 {
            return Some((count, &stack[at..]));
        }
        if at > 4 {
            return None;
        }
    }
}

/// How many items a stack holds.
pub fn count_of(stack: &[u8]) -> u32 {
    split(stack).map_or(0, |(count, _)| count)
}

/// A stack with one fewer item: `Some(None)` when that empties it.
pub fn one_less(stack: &[u8]) -> Option<Option<Vec<u8>>> {
    let (count, tail) = split(stack)?;
    if count == 0 {
        return None;
    }
    if count == 1 {
        return Some(None);
    }
    let mut out = Vec::new();
    let mut v = count - 1;
    while v >= 0x80 {
        out.push((v & 0x7F) as u8 | 0x80);
        v >>= 7;
    }
    out.push(v as u8);
    out.extend_from_slice(tail);
    Some(Some(out))
}

/// The stack with another count (above 0), the same item and data.
pub fn with_count(stack: &[u8], count: u32) -> Option<Vec<u8>> {
    let (_, tail) = split(stack)?;
    let mut out = Vec::new();
    let mut v = count;
    while v >= 0x80 {
        out.push((v & 0x7F) as u8 | 0x80);
        v >>= 7;
    }
    out.push(v as u8);
    out.extend_from_slice(tail);
    Some(out)
}

/// One item of the stack's kind, with the same data.
pub fn with_count_one(stack: &[u8]) -> Option<Vec<u8>> {
    let (count, tail) = split(stack)?;
    if count == 0 {
        return None;
    }
    let mut out = vec![1];
    out.extend_from_slice(tail);
    Some(out)
}

/// The two stacks as one, if they are the same item with the same data and fit in 64.
pub fn merged(held: &[u8], added: &[u8]) -> Option<Vec<u8>> {
    let ((a, tail_a), (b, tail_b)) = (split(held)?, split(added)?);
    let (item, _) = split(tail_a)?;
    if a == 0 || b == 0 || tail_a != tail_b || a + b > crate::iteminfo::max_stack(item as i32) {
        return None;
    }
    let mut out = Vec::new();
    let mut v = a + b;
    while v >= 0x80 {
        out.push((v & 0x7F) as u8 | 0x80);
        v >>= 7;
    }
    out.push(v as u8);
    out.extend_from_slice(tail_a);
    Some(out)
}

/// The name of an item by its id.
/// Whether silk touch keeps a block whole where it would drop something else (or nothing).
pub fn silk_touch_keeps(block: &str) -> bool {
    block.ends_with("_ore")
        || block.ends_with("glass")
        || block.ends_with("glass_pane")
        || block.ends_with("leaves")
        || block.ends_with("_coral")
        || block.ends_with("_coral_block")
        || block.ends_with("_coral_fan")
        || matches!(block, "stone" | "deepslate" | "grass_block" | "mycelium" | "podzol" | "dirt_path" | "ice" | "packed_ice" | "blue_ice" | "glowstone" | "sea_lantern" | "bookshelf" | "clay" | "gravel" | "melon" | "ancient_debris" | "amethyst_cluster" | "snow_block" | "turtle_egg" | "beehive" | "bee_nest" | "sculk" | "sculk_catalyst" | "sculk_shrieker" | "sculk_sensor" | "moss_block" | "crimson_nylium" | "warped_nylium" | "infested_stone" | "budding_amethyst" | "enchanting_table" | "ender_chest" | "large_fern" | "tall_grass" | "short_grass" | "fern" | "dead_bush" | "seagrass" | "nether_sprouts" | "cobweb" | "vine" | "brown_mushroom_block" | "red_mushroom_block" | "mushroom_stem" | "campfire" | "soul_campfire")
}

pub fn item_name(id: i32) -> Option<&'static str> {
    static NAMES: OnceLock<Vec<&'static str>> = OnceLock::new();
    NAMES.get_or_init(|| include_str!("../data/items.txt").lines().collect()).get(usize::try_from(id).ok()?).copied()
}

/// The item that places a block, for picking it with a middle click.
pub fn item_of_block(block: &str) -> Option<i32> {
    let ids = item_ids();
    // Most blocks have an item of the same name; a few are the wall or stem form of one.
    let plain = block.replace("wall_", "");
    let candidates = [block.to_owned(), plain.clone(), plain.trim_start_matches("attached_").trim_end_matches("_stem").to_owned() + "_seeds", block.trim_end_matches("_plant").to_owned(), block.trim_start_matches("potted_").to_owned()];
    let special = match block {
        "water" => Some("water_bucket"),
        "lava" => Some("lava_bucket"),
        "redstone_wire" => Some("redstone"),
        "tripwire" => Some("string"),
        "carrots" => Some("carrot"),
        "potatoes" => Some("potato"),
        "beetroots" => Some("beetroot_seeds"),
        "wheat" => Some("wheat_seeds"),
        "cocoa" => Some("cocoa_beans"),
        "sweet_berry_bush" => Some("sweet_berries"),
        "tall_seagrass" => Some("seagrass"),
        "bamboo_sapling" => Some("bamboo"),
        "air" | "cave_air" | "void_air" => return None,
        _ => None,
    };
    special.and_then(|name| ids.get(name).copied()).or_else(|| candidates.iter().find_map(|c| ids.get(c.as_str()).copied()))
}

/// The id of an item by its name.
pub fn item_named(name: &str) -> Option<i32> {
    item_ids().get(name).copied()
}

/// A stack of one item with no extra data, as the client writes it.
pub fn stack_of(item: i32, count: u32) -> Vec<u8> {
    let mut out = Vec::new();
    for mut v in [count, item as u32] {
        while v >= 0x80 {
            out.push((v & 0x7F) as u8 | 0x80);
            v >>= 7;
        }
        out.push(v as u8);
    }
    out.extend_from_slice(&[0, 0]);
    out
}

struct Drop {
    id: i32,
    uuid: Uuid,
    pos: (f64, f64, f64),
    stack: Vec<u8>,
    age: u32,
    /// Ticks before it can be picked up.
    delay: u32,
    /// Blocks per tick while it is still moving.
    vel: (f64, f64, f64),
    resting: bool,
}

/// Every dropped item in the world.
#[derive(Default)]
pub struct Drops {
    list: Mutex<Vec<Drop>>,
    /// For the small random toss a dropped item gets.
    seed: std::sync::atomic::AtomicU64,
}

impl Drops {
    fn list(&self) -> std::sync::MutexGuard<'_, Vec<Drop>> {
        self.list.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Where every dropped item is.
    pub fn positions(&self) -> Vec<(f64, f64, f64)> {
        self.list().iter().map(|d| d.pos).collect()
    }

    /// Every dropped item: its entity id, uuid and place.
    pub fn seen(&self) -> Vec<(i32, Uuid, (f64, f64, f64))> {
        self.list().iter().map(|d| (d.id, d.uuid, d.pos)).collect()
    }

    /// What lies there under an entity id.
    pub fn stack(&self, id: i32) -> Option<Vec<u8>> {
        self.list().iter().find(|d| d.id == id).map(|d| d.stack.clone())
    }

    /// Takes a dropped item away.
    pub fn remove(&self, players: &Players, id: i32) {
        self.list().retain(|d| d.id != id);
        players.broadcast(frame(&RemoveEntities { entity_ids: vec![id] }));
    }

    /// Puts another stack in a dropped item's place. False if it is gone.
    pub fn replace(&self, players: &Players, id: i32, stack: Vec<u8>) -> bool {
        let mut list = self.list();
        let Some(d) = list.iter_mut().find(|d| d.id == id) else { return false };
        d.stack.clone_from(&stack);
        players.broadcast(frame(&ItemEntityData { entity_id: id, stack }));
        true
    }

    /// Moves a dropped item.
    pub fn move_to(&self, players: &Players, id: i32, pos: (f64, f64, f64)) {
        if let Some(d) = self.list().iter_mut().find(|d| d.id == id) {
            (d.pos, d.vel, d.resting) = (pos, (0.0, 0.0, 0.0), false);
            players.broadcast(frame(&titan_protocol::packets::play::EntityPositionSync { entity_id: id, x: pos.0, y: pos.1, z: pos.2, yaw: 0.0, pitch: 0.0, head_yaw: 0.0, on_ground: false }));
        }
    }

    /// A number from 0 to 1, different each time.
    pub fn roll(&self) -> f64 {
        (self.toss() + 1.0) / 2.0
    }

    /// A number from -1 to 1, different each time.
    fn toss(&self) -> f64 {
        use std::sync::atomic::Ordering;
        let mut x = self.seed.load(Ordering::Relaxed) ^ 0x9E37_79B9_7F4A_7C15;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.seed.store(x, Ordering::Relaxed);
        (x >> 11) as f64 / (1u64 << 52) as f64 - 1.0
    }

    /// Drops a stack from where a block or creature was: it pops up and out a little, as in the game.
    pub fn spawn(&self, players: &Players, id: i32, pos: (f64, f64, f64), stack: Vec<u8>) {
        let at = (pos.0 + self.toss() * 0.25, pos.1 + 0.25, pos.2 + self.toss() * 0.25);
        let vel = (self.toss() * 0.1, 0.2, self.toss() * 0.1);
        self.spawn_moving(players, id, at, vel, stack, PICKUP_DELAY);
    }

    /// Throws a stack from a player's hands the way they are looking.
    pub fn throw(&self, players: &Players, id: i32, feet: (f64, f64, f64), yaw: f32, pitch: f32, stack: Vec<u8>) {
        let (yaw, pitch) = (f64::from(yaw).to_radians(), f64::from(pitch).to_radians());
        let vel = (-yaw.sin() * pitch.cos() * 0.3, -pitch.sin() * 0.3 + 0.1, yaw.cos() * pitch.cos() * 0.3);
        self.spawn_moving(players, id, (feet.0, feet.1 + 1.32, feet.2), vel, stack, 40);
    }

    pub fn spawn_moving(&self, players: &Players, id: i32, pos: (f64, f64, f64), vel: (f64, f64, f64), stack: Vec<u8>, delay: u32) {
        let uuid = Uuid::new_v4();
        players.broadcast(frame(&SpawnItem { entity_id: id, uuid, x: pos.0, y: pos.1, z: pos.2, velocity: vel }));
        players.broadcast(frame(&ItemEntityData { entity_id: id, stack: stack.clone() }));
        self.list().push(Drop { id, uuid, pos, stack, age: 0, delay, vel, resting: false });
    }

    /// The nearest item lying within `reach` of `pos` (and ready to be picked up)
    /// whose name `wanted` likes: its entity id and where it is.
    pub fn nearest_wanted(&self, pos: (f64, f64, f64), reach: f64, wanted: impl Fn(&str) -> bool) -> Option<(i32, (f64, f64, f64))> {
        let d2 = |p: (f64, f64, f64)| (p.0 - pos.0).powi(2) + (p.1 - pos.1).powi(2) + (p.2 - pos.2).powi(2);
        self.list()
            .iter()
            .filter(|d| d.delay == 0 && d2(d.pos) <= reach * reach && crate::container::item_of(&d.stack).and_then(item_name).is_some_and(&wanted))
            .min_by(|a, b| d2(a.pos).total_cmp(&d2(b.pos)))
            .map(|d| (d.id, d.pos))
    }

    /// Takes one item of a dropped stack off the ground (the rest stay); its name.
    pub fn take_one(&self, players: &Players, id: i32) -> Option<&'static str> {
        let mut list = self.list();
        let i = list.iter().position(|d| d.id == id)?;
        let name = crate::container::item_of(&list[i].stack).and_then(item_name)?;
        match one_less(&list[i].stack)? {
            Some(rest) => {
                list[i].stack = rest.clone();
                players.broadcast(frame(&ItemEntityData { entity_id: id, stack: rest }));
            }
            None => {
                list.remove(i);
                players.broadcast(frame(&RemoveEntities { entity_ids: vec![id] }));
            }
        }
        Some(name)
    }

    /// Offers each item lying in the block at `cell` to `take`; the ones it
    /// takes are gone from the ground.
    pub fn take_into(&self, players: &Players, cell: (i32, i32, i32), mut take: impl FnMut(&[u8]) -> bool) {
        let mut gone = Vec::new();
        self.list().retain(|d| {
            let here = (d.pos.0.floor() as i32, d.pos.1.floor() as i32, d.pos.2.floor() as i32) == cell;
            if here && take(&d.stack) {
                gone.push(d.id);
                return false;
            }
            true
        });
        if !gone.is_empty() {
            players.broadcast(frame(&RemoveEntities { entity_ids: gone }));
        }
    }

    /// The packets that show every item already on the ground to a new arrival.
    pub fn join_packets(&self, out: &mut Vec<u8>) -> Result<(), titan_protocol::ProtocolError> {
        for d in self.list().iter() {
            titan_protocol::encode_typed(out, &SpawnItem { entity_id: d.id, uuid: d.uuid, x: d.pos.0, y: d.pos.1, z: d.pos.2, velocity: d.vel })?;
            titan_protocol::encode_typed(out, &ItemEntityData { entity_id: d.id, stack: d.stack.clone() })?;
        }
        Ok(())
    }

    /// One tick: items fly and settle, players pick up what they stand near, old items vanish.
    pub fn tick(&self, shared: &crate::state::Shared) {
        let players = &shared.players;
        let mut list = self.list();
        if list.is_empty() {
            return;
        }
        let mut gone = Vec::new();
        let lifetime = shared.config.item_despawn_seconds.saturating_mul(20);
        list.retain_mut(|d| {
            d.age += 1;
            if !d.resting {
                fly(shared, d);
                if d.resting {
                    // Say where it came to rest, in case the client's own guess drifted.
                    players.broadcast(frame(&titan_protocol::packets::play::EntityPositionSync { entity_id: d.id, x: d.pos.0, y: d.pos.1, z: d.pos.2, yaw: 0.0, pitch: 0.0, head_yaw: 0.0, on_ground: true }));
                }
            }
            if d.age >= lifetime {
                gone.push(d.id);
                return false;
            }
            if d.age < d.delay {
                return true;
            }
            let Some((uuid, collector)) = players.nearest_taker(d.pos, REACH_XZ, REACH_Y) else { return true };
            if players.give(uuid, &d.stack) {
                players.broadcast(frame(&TakeItemEntity { item: d.id, collector, count: 1 }));
                gone.push(d.id);
                return false;
            }
            true
        });
        if !gone.is_empty() {
            players.broadcast(frame(&RemoveEntities { entity_ids: gone }));
        }
    }
}

/// One tick of a dropped item's flight, by the game's numbers: gravity 0.04,
/// drag 0.98, and friction on the ground until it stops.
fn fly(shared: &crate::state::Shared, d: &mut Drop) {
    use crate::mobs::{firm, passable};
    let cell = |v: f64| v.floor() as i32;
    d.vel.1 -= 0.04;
    // Sideways, one axis at a time, stopping at walls.
    let nx = d.pos.0 + d.vel.0;
    if passable(shared, cell(nx), cell(d.pos.1 + 0.1), cell(d.pos.2)) {
        d.pos.0 = nx;
    } else {
        d.vel.0 = 0.0;
    }
    let nz = d.pos.2 + d.vel.2;
    if passable(shared, cell(d.pos.0), cell(d.pos.1 + 0.1), cell(nz)) {
        d.pos.2 = nz;
    } else {
        d.vel.2 = 0.0;
    }
    let ny = d.pos.1 + d.vel.1;
    let mut on_ground = false;
    if d.vel.1 <= 0.0 && firm(shared, cell(d.pos.0), cell(ny), cell(d.pos.2)) {
        d.pos.1 = f64::from(cell(ny) + 1);
        d.vel.1 = 0.0;
        on_ground = true;
    } else if d.vel.1 > 0.0 && firm(shared, cell(d.pos.0), cell(ny + 0.25), cell(d.pos.2)) {
        d.vel.1 = 0.0;
    } else {
        d.pos.1 = ny;
    }
    let slow = if on_ground { 0.6 * 0.98 } else { 0.98 };
    d.vel.0 *= slow;
    d.vel.2 *= slow;
    d.vel.1 *= 0.98;
    // At rest, or fallen out of the loaded world: stop working it out.
    if (on_ground && d.vel.0.abs() < 0.003 && d.vel.2.abs() < 0.003) || d.pos.1 < -128.0 || shared.world.block_at_resident(cell(d.pos.0), cell(d.pos.1), cell(d.pos.2)).is_none() {
        d.vel = (0.0, 0.0, 0.0);
        d.resting = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_drop_what_the_loot_tables_say() {
        let name = |i: i32| include_str!("../data/items.txt").lines().nth(i as usize).unwrap();
        let always = |b: &str| drops_for_block(b, |_| None, || 0.0).into_iter().map(|(i, n)| (name(i), n)).collect::<Vec<_>>();
        let never = |b: &str| drops_for_block(b, |_| None, || 0.999).into_iter().map(|(i, n)| (name(i), n)).collect::<Vec<_>>();
        assert_eq!(always("stone"), [("cobblestone", 1)]);
        assert_eq!(always("grass_block"), [("dirt", 1)]);
        assert_eq!(always("bookshelf"), [("book", 3)]);
        assert!(always("glass").is_empty() && always("bedrock").is_empty(), "glass needs silk touch");
        // A leaf: a sapling one time in twenty, sticks one in fifty, usually nothing.
        assert!(never("oak_leaves").is_empty());
        assert_eq!(always("oak_leaves"), [("oak_sapling", 1), ("stick", 1), ("apple", 1)]);
        // Gravel: flint one time in ten, otherwise itself.
        assert_eq!((always("gravel"), never("gravel")), (vec![("flint", 1)], vec![("gravel", 1)]));
        // Redstone ore gives 4 or 5.
        assert_eq!((always("redstone_ore"), never("redstone_ore")), (vec![("redstone", 4)], vec![("redstone", 5)]));
    }

    #[test]
    fn crops_and_snow_drop_by_their_state() {
        let name = |i: i32| include_str!("../data/items.txt").lines().nth(i as usize).unwrap();
        let wheat = |age: &'static str| drops_for_block("wheat", move |p| (p == "age").then(|| age.to_owned()), || 0.5).into_iter().map(|(i, n)| (name(i), n)).collect::<Vec<_>>();
        assert_eq!(wheat("3"), [("wheat_seeds", 1)]);
        assert_eq!(wheat("7"), [("wheat", 1), ("wheat_seeds", 1)]);
        let snow = drops_for_block("snow", |p| (p == "layers").then(|| "3".to_owned()), || 0.5);
        assert_eq!(snow.iter().map(|(i, n)| (name(*i), *n)).collect::<Vec<_>>(), [("snowball", 3)]);
    }

    #[test]
    fn stacks_merge_only_when_alike_and_under_64() {
        assert_eq!(merged(&stack_of(1, 3), &stack_of(1, 4)), Some(stack_of(1, 7)));
        assert_eq!(merged(&stack_of(1, 60), &stack_of(1, 5)), None);
        assert_eq!(merged(&stack_of(1, 1), &stack_of(2, 1)), None);
        let pearl = include_str!("../data/items.txt").lines().position(|n| n == "ender_pearl").unwrap() as i32;
        assert_eq!(merged(&stack_of(pearl, 10), &stack_of(pearl, 7)), None, "pearls stack to 16");
        let sword = include_str!("../data/items.txt").lines().position(|n| n == "diamond_sword").unwrap() as i32;
        assert_eq!(merged(&stack_of(sword, 1), &stack_of(sword, 1)), None, "swords do not stack");
        assert_eq!(merged(&stack_of(1, 1), &[1, 1, 1, 9, 0]), None, "different data");
    }

    #[test]
    fn blocks_pick_as_their_items() {
        let name = |b: &str| item_of_block(b).and_then(item_name);
        assert_eq!(name("stone"), Some("stone"));
        assert_eq!(name("wall_torch"), Some("torch"));
        assert_eq!(name("oak_wall_sign"), Some("oak_sign"));
        assert_eq!(name("water"), Some("water_bucket"));
        assert_eq!(name("carrots"), Some("carrot"));
        assert_eq!(name("air"), None);
    }

    #[test]
    fn using_one_leaves_the_rest() {
        assert_eq!(one_less(&stack_of(1, 5)), Some(Some(stack_of(1, 4))));
        assert_eq!(one_less(&stack_of(1, 1)), Some(None));
        assert_eq!(one_less(&[0]), None);
    }

    #[test]
    fn a_stack_reads_back_as_the_item_and_count() {
        assert_eq!(stack_of(1, 3), [3, 1, 0, 0]);
        assert_eq!(stack_of(200, 1), [1, 0xC8, 0x01, 0, 0]);
    }
}
