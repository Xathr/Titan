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
/// Ticks until a dropped item vanishes (five minutes).
const LIFETIME: u32 = 6000;
/// How close a player has to be, sideways and up and down.
const REACH_XZ: f64 = 1.2;
const REACH_Y: (f64, f64) = (-1.0, 2.0);

fn table() -> &'static HashMap<&'static str, &'static str> {
    static TABLE: OnceLock<HashMap<&'static str, &'static str>> = OnceLock::new();
    TABLE.get_or_init(|| include_str!("../data/drops.txt").lines().filter_map(|l| l.split_once(' ')).collect())
}

fn item_ids() -> &'static HashMap<&'static str, i32> {
    static IDS: OnceLock<HashMap<&'static str, i32>> = OnceLock::new();
    IDS.get_or_init(|| include_str!("../data/items.txt").lines().enumerate().map(|(i, n)| (n, i as i32)).collect())
}

/// The item id a block drops when broken by hand, if it drops anything.
pub fn item_for_block(block: &str) -> Option<i32> {
    let item = table().get(block)?;
    item_ids().get(item).copied()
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
pub fn item_name(id: i32) -> Option<&'static str> {
    static NAMES: OnceLock<Vec<&'static str>> = OnceLock::new();
    NAMES.get_or_init(|| include_str!("../data/items.txt").lines().collect()).get(usize::try_from(id).ok()?).copied()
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
}

/// Every dropped item in the world.
#[derive(Default)]
pub struct Drops {
    list: Mutex<Vec<Drop>>,
}

impl Drops {
    fn list(&self) -> std::sync::MutexGuard<'_, Vec<Drop>> {
        self.list.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Puts a stack on the ground at `pos` and shows it to everyone.
    pub fn spawn(&self, players: &Players, id: i32, pos: (f64, f64, f64), stack: Vec<u8>) {
        self.spawn_delayed(players, id, pos, stack, PICKUP_DELAY);
    }

    /// Like [`Drops::spawn`], with a longer wait before anyone can pick it up
    /// (for items a player threw down themselves).
    pub fn spawn_delayed(&self, players: &Players, id: i32, pos: (f64, f64, f64), stack: Vec<u8>, delay: u32) {
        let uuid = Uuid::new_v4();
        players.broadcast(frame(&SpawnItem { entity_id: id, uuid, x: pos.0, y: pos.1, z: pos.2 }));
        players.broadcast(frame(&ItemEntityData { entity_id: id, stack: stack.clone() }));
        self.list().push(Drop { id, uuid, pos, stack, age: 0, delay });
    }

    /// The packets that show every item already on the ground to a new arrival.
    pub fn join_packets(&self, out: &mut Vec<u8>) -> Result<(), titan_protocol::ProtocolError> {
        for d in self.list().iter() {
            titan_protocol::encode_typed(out, &SpawnItem { entity_id: d.id, uuid: d.uuid, x: d.pos.0, y: d.pos.1, z: d.pos.2 })?;
            titan_protocol::encode_typed(out, &ItemEntityData { entity_id: d.id, stack: d.stack.clone() })?;
        }
        Ok(())
    }

    /// One tick: players pick up what they stand near, old items vanish.
    pub fn tick(&self, players: &Players) {
        let mut list = self.list();
        if list.is_empty() {
            return;
        }
        let mut gone = Vec::new();
        list.retain_mut(|d| {
            d.age += 1;
            if d.age >= LIFETIME {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_drop_what_the_loot_tables_say() {
        let item = |b: &str| item_for_block(b).map(|i| include_str!("../data/items.txt").lines().nth(i as usize).unwrap());
        assert_eq!(item("stone"), Some("cobblestone"));
        assert_eq!(item("grass_block"), Some("dirt"));
        assert_eq!(item("oak_log"), Some("oak_log"));
        assert_eq!(item("glass"), None, "glass needs silk touch");
        assert_eq!(item("bedrock"), None);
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
