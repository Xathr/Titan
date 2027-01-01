//! Dropped items: what breaking a block leaves behind, lying where it fell
//! until a player walks over it or five minutes pass.
//!
//! What a block drops comes from the game's loot tables: see `script/loot.rs`.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use titan_protocol::packets::play::{DataEntry, ItemEntityData, RemoveEntities, SpawnItem, TakeItemEntity};
use uuid::Uuid;

use crate::nbt::Tag;
use crate::players::{Players, frame};
use crate::state::Shared;
use crate::things::{self, Core, Fields, Keeper, Names, Thing};

/// Ticks until an item dropped by a block or creature can be picked up.
const PICKUP_DELAY: u32 = 10;
/// How close a player has to be, sideways and up and down.
const REACH_XZ: f64 = 1.425;
const REACH_Y: (f64, f64) = (-0.75, 2.3);

fn item_ids() -> &'static HashMap<&'static str, i32> {
    static IDS: OnceLock<HashMap<&'static str, i32>> = OnceLock::new();
    IDS.get_or_init(|| include_str!("../data/items.txt").lines().enumerate().map(|(i, n)| (n, i as i32)).collect())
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
    if a == 0 || b == 0 || tail_a != tail_b || a + b > crate::iteminfo::most(&crate::menu::Stack::from_raw(held)) {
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
    core: Core,
    stack: Vec<u8>,
    /// Ticks it has lain there; [`FOR_GOOD`] for one that is never taken away.
    age: i32,
    /// Ticks before it can be picked up; [`NEVER`] for one nobody can.
    delay: i32,
    health: i32,
    /// The player who threw it, and the only one who may have it, if there is one.
    thrower: Option<Uuid>,
    only: Option<Uuid>,
    /// The creature kind that threw it (an allay bringing items), for advancement triggers.
    from: Option<&'static str>,
}

crate::things::has_core!(Drop);

/// How the game marks an item that stays for good, and one that cannot be picked up.
const FOR_GOOD: i32 = -32_768;
const NEVER: i32 = 32_767;
const SIZE: (f64, f64) = (0.25, 0.25);

/// Every dropped item in the world.
#[derive(Default)]
pub struct Drops {
    list: Mutex<Vec<Drop>>,
    /// For the small random toss a dropped item gets.
    seed: std::sync::atomic::AtomicU64,
}

impl Drops {
    fn list(&self) -> std::sync::MutexGuard<'_, Vec<Drop>> {
        crate::stats::locked("the dropped items", &self.list)
    }

    /// Where every dropped item is.
    #[cfg(test)]
    pub fn positions(&self) -> Vec<(f64, f64, f64)> {
        self.list().iter().map(|d| d.pos).collect()
    }

    /// What lies where a block has come, with where each started and where it ends up.
    pub fn carried_by(&self, cell: (i32, i32, i32), dir: (i32, i32, i32)) -> crate::physics::Carry<i32> {
        self.list().iter().filter_map(|d| crate::physics::carried_out(d.pos, 0.25, 0.25, cell, dir).map(|to| (d.id, d.pos, to))).collect()
    }

    /// Moves one dropped item to a place while a piston carries it along.
    pub fn move_to(&self, id: i32, to: (f64, f64, f64)) {
        if let Some(d) = self.list().iter_mut().find(|d| d.id == id) {
            d.pos = to;
            d.on_ground = false;
        }
    }

    /// Throws up what lies in a column of so many blocks, till it rises as fast as `most`.
    pub fn lift(&self, from: (i32, i32, i32), high: i32, most: f64, by: f64) {
        for d in self.list().iter_mut() {
            if d.pos.0.floor() as i32 == from.0 && d.pos.2.floor() as i32 == from.2 && d.pos.1 >= f64::from(from.1) - 0.25 && d.pos.1 < f64::from(from.1 + high) && d.vel.1 < most {
                d.vel.1 += by;
                d.on_ground = false;
            }
        }
    }

    /// Everything there is on the ground, which is then gone.
    #[cfg(test)]
    pub fn swept(&self) -> Vec<Vec<u8>> {
        self.list().drain(..).map(|d| d.stack).collect()
    }

    #[cfg(test)]
    pub fn seen(&self) -> Vec<(i32, Uuid)> {
        self.list().iter().map(|d| (d.id, d.uuid)).collect()
    }

    /// What lies there under an entity id.
    pub fn stack(&self, id: i32) -> Option<Vec<u8>> {
        self.list().iter().find(|d| d.id == id).map(|d| d.stack.clone())
    }

    /// Puts another stack in a dropped item's place. False if it is gone.
    pub fn replace(&self, players: &Players, id: i32, stack: Vec<u8>) -> bool {
        let mut list = self.list();
        let Some(d) = list.iter_mut().find(|d| d.id == id) else { return false };
        d.stack.clone_from(&stack);
        players.broadcast(frame(&ItemEntityData { entity_id: id, stack }));
        true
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
        // (Half a second before it can be picked up: the game's `setDefaultPickUpDelay`.)
        self.spawn_moving(players, id, at, vel, stack, PICKUP_DELAY);
    }

    /// What somebody at `feet` drops as they die flies off every way from them
    /// (`LivingEntity.createItemStackToDrop`), and lies two seconds before it is picked up.
    pub fn scatter(&self, players: &Players, id: i32, feet: (f64, f64, f64), stack: Vec<u8>) {
        let (far, way) = (self.roll() * 0.5, self.roll() * std::f64::consts::TAU);
        self.spawn_moving(players, id, (feet.0, feet.1 + 1.32, feet.2), (-way.sin() * far, 0.2, way.cos() * far), stack, 40);
    }

    /// What the player held on the cursor falls with the rest of their inventory
    /// when they die (`Player.drop`); the caller then empties the cursor.
    pub fn scatter_carried(&self, players: &Players, id: i32, feet: (f64, f64, f64), stack: Vec<u8>) -> bool {
        if count_of(&stack) == 0 {
            return false;
        }
        self.scatter(players, id, feet, stack);
        true
    }

    /// Throws a stack from a player's hands the way they are looking.
    pub fn throw(&self, shared: &crate::state::Shared, slot: &crate::players::PlayerSlot<'_>, stack: Vec<u8>) {
        let (feet, (yaw, pitch), id) = (slot.position(), slot.rotation(), shared.next_entity_id());
        // Statistics: what was dropped, how many, and that something was.
        shared.statistics.item(slot.uuid(), crate::statistics::kind::DROPPED, crate::container::item_of(&stack), count_of(&stack) as i32);
        shared.statistics.one(slot.uuid(), "drop");
        let (yaw, pitch) = (f64::from(yaw).to_radians(), f64::from(pitch).to_radians());
        // (Never quite the same way twice: a little to the side, and up or down.)
        let (way, off) = (self.roll() * std::f64::consts::TAU, self.roll() * 0.02);
        let vel = (-yaw.sin() * pitch.cos() * 0.3 + way.cos() * off, -pitch.sin() * 0.3 + 0.1 + (self.roll() - self.roll()) * 0.1, yaw.cos() * pitch.cos() * 0.3 + way.sin() * off);
        self.spawn_moving(&shared.players, id, (feet.0, feet.1 + 1.32, feet.2), vel, stack, 40);
        if let Some(d) = self.list().iter_mut().find(|d| d.id == id) {
            d.thrower = Some(slot.uuid());
        }
    }

    /// [`spawn`](Self::spawn) for what lies twice as long as other things before it is gone (a
    /// wither's star: the game's `setExtendedLifetime`).
    pub fn spawn_lasting(&self, players: &Players, id: i32, pos: (f64, f64, f64), stack: Vec<u8>) {
        self.spawn(players, id, pos, stack);
        if let Some(d) = self.list().iter_mut().find(|d| d.core.id == id) {
            d.age = -6000;
        }
    }

    pub fn spawn_moving(&self, players: &Players, id: i32, pos: (f64, f64, f64), vel: (f64, f64, f64), stack: Vec<u8>, delay: u32) {
        crate::happen::later(crate::happen::Of::ItemSpawn, || about![id, crate::java::looks::item(&stack)]);
        let core = Core::with_id(id, pos, vel);
        players.broadcast(frame(&SpawnItem { entity_id: id, uuid: core.uuid, x: pos.0, y: pos.1, z: pos.2, velocity: vel }));
        players.broadcast(frame(&ItemEntityData { entity_id: id, stack: stack.clone() }));
        self.list().push(Drop { core, stack, age: 0, delay: delay as i32, health: 5, thrower: None, only: None, from: None });
    }

    /// Throws a stack from a creature (an allay): like [`Self::spawn_moving`], remembering the kind.
    #[allow(clippy::too_many_arguments)]
    pub fn spawn_thrown_by(
        &self,
        players: &Players,
        id: i32,
        pos: (f64, f64, f64),
        vel: (f64, f64, f64),
        stack: Vec<u8>,
        delay: u32,
        from: &'static str,
    ) {
        self.spawn_moving(players, id, pos, vel, stack, delay);
        if let Some(d) = self.list().iter_mut().find(|d| d.id == id) {
            d.from = Some(from);
        }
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

    /// The nearest stack `wanted` within `half` across and `tall` up or down of a spot (only one that
    /// may be picked up now, if `ready`): its id, where it is, and it.
    pub fn nearest_like(&self, pos: (f64, f64, f64), (half, tall): (f64, f64), ready: bool, wanted: impl Fn(&[u8]) -> bool) -> Option<(i32, crate::things::V3, Vec<u8>)> {
        let d2 = |p: (f64, f64, f64)| (p.0 - pos.0).powi(2) + (p.1 - pos.1).powi(2) + (p.2 - pos.2).powi(2);
        let near = |p: (f64, f64, f64)| (p.0 - pos.0).abs() <= half && (p.1 - pos.1).abs() <= tall && (p.2 - pos.2).abs() <= half;
        self.list()
            .iter()
            .filter(|d| (d.delay == 0 || !ready) && near(d.pos) && wanted(&d.stack))
            .min_by(|a, b| d2(a.pos).total_cmp(&d2(b.pos)))
            .map(|d| (d.id, d.pos, d.stack.clone()))
    }

    /// Takes up to `most` of a dropped stack for `collector`, whom everyone sees take it.
    pub fn take_some(&self, players: &Players, id: i32, collector: i32, most: u32) -> Option<Vec<u8>> {
        let mut list = self.list();
        let i = list.iter().position(|d| d.id == id)?;
        let has = count_of(&list[i].stack);
        let taken = has.min(most);
        let got = with_count(&list[i].stack, taken)?;
        players.broadcast(frame(&TakeItemEntity { item: id, collector, count: taken as i32 }));
        match with_count(&list[i].stack, has - taken).filter(|_| has > taken) {
            Some(rest) => {
                list[i].stack = rest.clone();
                players.broadcast(frame(&ItemEntityData { entity_id: id, stack: rest }));
            }
            None => {
                list.remove(i);
                players.broadcast(frame(&RemoveEntities { entity_ids: vec![id] }));
            }
        }
        Some(got)
    }

    /// What lies ready to be picked up beside a creature: within `half` of it across, and from its
    /// feet to `tall` above them.
    pub fn lying(&self, pos: (f64, f64, f64), half: f64, tall: f64) -> Vec<(i32, Vec<u8>, Option<Uuid>)> {
        self.list().iter().filter(|d| d.delay == 0 && (d.pos.0 - pos.0).abs() < half + 0.125 && (d.pos.2 - pos.2).abs() < half + 0.125 && d.pos.1 < pos.1 + tall && d.pos.1 + 0.25 > pos.1).map(|d| (d.id, d.stack.clone(), d.thrower)).collect()
    }

    /// Where a dropped item is.
    pub fn place(&self, id: i32) -> Option<crate::things::V3> {
        self.list().iter().find(|d| d.id == id).map(|d| d.pos)
    }

    /// The first dropped item the line from `from` along `d` goes through, and where that is.
    pub fn crossed(&self, from: crate::things::V3, d: crate::things::V3) -> Option<(i32, crate::things::V3)> {
        let list = self.list();
        let met = |p: crate::things::V3| crate::arrows::meets(from, d, (p.0 - 0.125, p.1, p.2 - 0.125), (p.0 + 0.125, p.1 + 0.25, p.2 + 0.125));
        list.iter().filter_map(|i| Some((met(i.pos)?, i.id))).min_by(|a, b| a.0.total_cmp(&b.0)).map(|(t, id)| (id, (from.0 + d.0 * t, from.1 + d.1 * t, from.2 + d.2 * t)))
    }

    /// Gives a dropped item a push; whether there is one of that id.
    pub fn nudge(&self, players: &Players, id: i32, by: crate::things::V3) -> bool {
        let mut list = self.list();
        let Some(d) = list.iter_mut().find(|d| d.id == id) else { return false };
        d.vel = (d.vel.0 + by.0, d.vel.1 + by.1, d.vel.2 + by.2);
        players.broadcast_near(frame(&titan_protocol::packets::play::SetEntityMotion { entity_id: id, velocity: d.vel }), d.pos.0.floor() as i32, d.pos.2.floor() as i32);
        true
    }

    /// Somebody took a dropped stack (one of it, if `one`, and the rest stays).
    pub fn taken_by(&self, players: &Players, id: i32, collector: i32, one: bool) {
        let mut list = self.list();
        let Some(i) = list.iter().position(|d| d.id == id) else { return };
        let taken = if one { 1 } else { count_of(&list[i].stack) as i32 };
        players.broadcast(frame(&TakeItemEntity { item: id, collector, count: taken }));
        match one_less(&list[i].stack).flatten().filter(|_| one) {
            Some(rest) => {
                list[i].stack = rest.clone();
                players.broadcast(frame(&ItemEntityData { entity_id: id, stack: rest }));
            }
            None => {
                list.remove(i);
                players.broadcast(frame(&RemoveEntities { entity_ids: vec![id] }));
            }
        }
    }

    /// Takes one item of a dropped stack off the ground (the rest stay): it, by itself.
    pub fn take_one(&self, players: &Players, id: i32) -> Option<Vec<u8>> {
        let mut list = self.list();
        let i = list.iter().position(|d| d.id == id)?;
        let one = with_count(&list[i].stack, 1)?;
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
        Some(one)
    }

    /// The blocks items lie in.
    pub fn cells(&self) -> std::collections::HashSet<(i32, i32, i32)> {
        self.list().iter().map(|d| (d.pos.0.floor() as i32, d.pos.1.floor() as i32, d.pos.2.floor() as i32)).collect()
    }

    /// Offers what lies in a block to `take`, which says how much of each it leaves.
    pub fn take_part(&self, players: &Players, cell: (i32, i32, i32), mut take: impl FnMut(i32, &[u8]) -> u32) {
        let mut gone = Vec::new();
        self.list().retain_mut(|d| {
            if (d.pos.0.floor() as i32, d.pos.1.floor() as i32, d.pos.2.floor() as i32) != cell {
                return true;
            }
            let left = take(d.id, &d.stack);
            if left == count_of(&d.stack) {
                return true;
            }
            let Some(rest) = with_count(&d.stack, left).filter(|_| left > 0) else {
                gone.push(d.id);
                return false;
            };
            d.stack = rest.clone();
            players.broadcast(frame(&ItemEntityData { entity_id: d.id, stack: rest }));
            true
        });
        if !gone.is_empty() {
            players.broadcast(frame(&RemoveEntities { entity_ids: gone }));
        }
    }

    /// One tick: items fly, float and settle, those alike and together become one, fire takes
    /// them, players pick up what they stand near, and old ones vanish.
    pub fn tick(&self, shared: &Shared) {
        let players = &shared.players;
        // What a plugin would not have picked up now. (Asked before the list is held, as a plugin
        // may well look at what lies about, or drop something more.)
        let mut kept = Vec::new();
        if crate::java::listens(crate::java::PICKUP) {
            let ready: Vec<_> = self.list().iter().filter(|d| d.delay == 0).map(|d| (d.id, d.pos, d.only, d.stack.clone())).collect();
            for (id, pos, only, stack) in ready {
                if let Some((who, _)) = players.nearest_taker(pos, REACH_XZ, REACH_Y)
                    && only.is_none_or(|o| o == who)
                    && crate::java::picked_up(who, id, &stack, pos, None)
                {
                    kept.push(id);
                }
            }
        }
        let mut list = self.list();
        if list.is_empty() {
            return;
        }
        let now = shared.world_ticks();
        let mut gone = Vec::new();
        let lifetime = shared.config.item_despawn_seconds.saturating_mul(20) as i32;
        let mut joins = Vec::new();
        list.retain_mut(|d| {
            if d.lost(shared) {
                gone.push(d.id);
                return false;
            }
            if !d.awake(shared) {
                return true;
            }
            if d.delay > 0 && d.delay != NEVER {
                d.delay -= 1;
            }
            let cell = d.cell();
            let still = d.fly(shared, now);
            if d.age != FOR_GOOD {
                d.age += 1;
            }
            if d.health <= 0 || (d.age != FOR_GOOD && d.age >= lifetime) {
                if d.health > 0 {
                    crate::happen::later(crate::happen::Of::ItemDespawn, || about![d.id, crate::java::looks::item(&d.stack)]);
                }
                gone.push(d.id);
                return false;
            }
            if !still || d.on_ground {
                d.told_now_and_then(shared, now);
            }
            // Now and then it looks for more of its kind to lie with.
            let every = if d.cell() == cell { 40 } else { 2 };
            if (now + i64::from(d.id)) % every == 0 && d.joins() {
                joins.push(d.id);
            }
            if d.delay != 0 || kept.contains(&d.id) {
                return true;
            }
            // Whoever is near and has room takes it, or as much of it as they have room for.
            let had = count_of(&d.stack);
            for (uuid, collector) in players.takers(d.pos, REACH_XZ, REACH_Y) {
                let Some(left) = (if d.only.is_none_or(|o| o == uuid) { players.take_in(uuid, &d.stack) } else { None }).filter(|left| *left < had) else { continue };
                players.broadcast(frame(&TakeItemEntity { item: d.id, collector, count: (had - left) as i32 }));
                shared.statistics.item(uuid, crate::statistics::kind::PICKED_UP, crate::container::item_of(&d.stack), had as i32);
                // A thrown item picked up by a player: the picker earns it, as the game gives it.
                if (d.thrower.is_some() || d.from.is_some())
                    && let Some(name) = crate::container::item_of(&d.stack).and_then(crate::drops::item_name)
                {
                    crate::advancements::award(shared, uuid, "thrown_item_picked_up_by_player", &crate::advancements::Event { item: Some(name), entity: d.from, ..Default::default() });
                }
                let Some(rest) = with_count(&d.stack, left).filter(|_| left > 0) else {
                    gone.push(d.id);
                    return false;
                };
                d.stack = rest.clone();
                players.broadcast(frame(&ItemEntityData { entity_id: d.id, stack: rest }));
                return true;
            }
            true
        });
        for id in joins {
            join(players, &mut list, id, &mut gone);
        }
        drop(list);
        if !gone.is_empty() {
            players.broadcast(frame(&RemoveEntities { entity_ids: gone }));
        }
    }
}

/// Puts the items round one together with it where they are alike and fit in one stack
/// (`ItemEntity.mergeWithNeighbours`): the fewer go to the more.
fn join(players: &Players, list: &mut Vec<Drop>, id: i32, gone: &mut Vec<i32>) {
    let Some(mut me) = list.iter().position(|d| d.id == id).filter(|i| list[*i].joins()) else { return };
    let at = list[me].pos;
    let mut other = 0;
    while other < list.len() {
        let near = |o: &Drop| (o.pos.0 - at.0).abs() < 0.75 && (o.pos.2 - at.2).abs() < 0.75 && (o.pos.1 - at.1).abs() < 0.25;
        if other == me || !near(&list[other]) || !list[other].joins() || list[me].only != list[other].only {
            other += 1;
            continue;
        }
        let Some(both) = merged(&list[me].stack, &list[other].stack) else {
            other += 1;
            continue;
        };
        let (to, from) = if count_of(&list[other].stack) < count_of(&list[me].stack) { (me, other) } else { (other, me) };
        let (delay, age) = (list[from].delay, list[from].age);
        let d = &mut list[to];
        (d.delay, d.age) = (d.delay.max(delay), d.age.min(age));
        d.stack.clone_from(&both);
        players.broadcast(frame(&ItemEntityData { entity_id: d.id, stack: both }));
        let kept = d.id;
        gone.push(list.remove(from).id);
        if kept != id {
            return;
        }
        // (What came after the one taken out has moved up.)
        if from < me {
            me -= 1;
        }
    }
}

impl Drop {
    /// Whether it may be put together with others.
    fn joins(&self) -> bool {
        self.delay != NEVER && self.age != FOR_GOOD && count_of(&self.stack) < crate::iteminfo::most(&crate::menu::Stack::from_raw(&self.stack))
    }

    /// Its movement (`ItemEntity.tick`). Whether it lies still.
    fn fly(&mut self, shared: &Shared, now: i64) -> bool {
        // Lying on something, it is looked at every fourth tick: what held it may be gone.
        let before = self.vel;
        let turn = (now + i64::from(self.id)) % 4 == 0;
        if self.on_ground && !turn && self.vel.0 * self.vel.0 + self.vel.2 * self.vel.2 <= 1.0e-5 {
            return true;
        }
        let world = crate::physics::World { shared, on_lava: false };
        let ((water, lava), push) = world.current(&self.area(SIZE), self.vel);
        let afloat = |v: (f64, f64, f64), slow: f64| (v.0 * slow, v.1 + if v.1 < 0.06 { 5.0e-4 } else { 0.0 }, v.2 * slow);
        self.vel = (self.vel.0 + push.0, self.vel.1 + push.1, self.vel.2 + push.2);
        if water > 0.1 {
            self.vel = afloat(self.vel, 0.99);
        } else if lava > 0.1 {
            self.vel = afloat(self.vel, 0.95);
        } else if !self.floats() {
            self.vel.1 -= 0.04;
        }
        if world.collides(&self.area((SIZE.0 - 2.0e-7, SIZE.1 - 1.0e-7))) {
            self.squeezed_out(shared);
        }
        self.slide(shared, SIZE, 0.0);
        let slow = if self.on_ground { self.grip(shared) * 0.98 } else { 0.98 };
        self.vel = (self.vel.0 * slow, self.vel.1 * 0.98, self.vel.2 * slow);
        if self.on_ground && self.vel.1 < 0.0 {
            self.vel.1 *= -0.5;
        }
        let c = self.cell();
        let lava = lava > 0.0 || shared.world.block_at_resident(c.0, c.1, c.2).is_some_and(|s| shared.world.blocks().name_of(s) == "lava_cauldron");
        self.burn(shared, lava);
        self.on_ground && (self.vel.0 - before.0).abs() + (self.vel.2 - before.2).abs() < 1.0e-4
    }

    /// Fire, lava and cactuses are the end of it, unless it is made of better stuff.
    fn burn(&mut self, shared: &Shared, in_lava: bool) {
        let c = self.cell();
        let blocks = shared.world.blocks();
        let harm = match shared.world.block_at_resident(c.0, c.1, c.2).map_or("", |s| blocks.name_of(s)) {
            "fire" => 1,
            "soul_fire" => 2,
            _ if in_lava => 4,
            _ => {
                let touches = [(0.14, 0.0), (-0.14, 0.0), (0.0, 0.14), (0.0, -0.14), (0.0, 0.0)].iter().any(|(x, z)| {
                    [0.0, -0.05].iter().any(|y| shared.world.block_at_resident((self.pos.0 + x).floor() as i32, (self.pos.1 + y).floor() as i32, (self.pos.2 + z).floor() as i32).is_some_and(|s| blocks.name_of(s) == "cactus"))
                });
                if touches && !self.flag("Invulnerable") {
                    self.health -= 1;
                }
                return;
            }
        };
        if self.flag("Invulnerable") || crate::uses::withstands(&crate::menu::Stack::from_raw(&self.stack), if in_lava { "lava" } else { "in_fire" }) {
            return;
        }
        self.health -= harm;
        if self.health <= 0 && in_lava {
            crate::sounds::play(shared, "entity.generic.burn", titan_protocol::packets::play::sound_source::NEUTRAL, self.pos, 0.4, 2.0 + shared.drops.toss() as f32 * 0.4);
        }
    }

    /// Inside a block it is pushed towards the nearest open side (`moveTowardsClosestSpace`).
    fn squeezed_out(&mut self, shared: &Shared) {
        let mid = (self.pos.0, self.pos.1 + SIZE.1 / 2.0, self.pos.2);
        let c = (mid.0.floor() as i32, mid.1.floor() as i32, mid.2.floor() as i32);
        let part = (mid.0 - f64::from(c.0), mid.1 - f64::from(c.1), mid.2 - f64::from(c.2));
        let full = |d: (i32, i32, i32)| shared.world.block_at_resident(c.0 + d.0, c.1 + d.1, c.2 + d.2).is_none_or(|s| crate::physics::boxes_of(s) == [[0, 0, 0, 64, 64, 64]]);
        let ways = [((0, 0, -1), part.2), ((0, 0, 1), 1.0 - part.2), ((-1, 0, 0), part.0), ((1, 0, 0), 1.0 - part.0), ((0, 1, 0), 1.0 - part.1)];
        let (mut way, mut far) = ((0, 1, 0), f64::MAX);
        for (d, f) in ways {
            if f < far && !full(d) {
                (way, far) = (d, f);
            }
        }
        let speed = shared.drops.roll() * 0.2 + 0.1;
        let v = (self.vel.0 * 0.75, self.vel.1 * 0.75, self.vel.2 * 0.75);
        self.vel = match way {
            (x, 0, 0) => (f64::from(x) * speed, v.1, v.2),
            (0, y, 0) => (v.0, f64::from(y) * speed, v.2),
            (_, _, z) => (v.0, v.1, f64::from(z) * speed),
        };
        // (Its game does not hold it back while it is inside.)
        self.pos = (self.pos.0 + self.vel.0, self.pos.1 + self.vel.1, self.pos.2 + self.vel.2);
    }

    /// Their games move it too: they are put right once a second, and when it comes to rest.
    fn told_now_and_then(&mut self, shared: &Shared, now: i64) {
        if (now + i64::from(self.id)) % 20 == 0 {
            self.tell(shared);
        }
    }
}

impl Thing for Drop {
    fn core(&self) -> &Core {
        &self.core
    }

    fn core_mut(&mut self) -> &mut Core {
        &mut self.core
    }

    fn kind(&self) -> &'static str {
        "item"
    }

    fn size(&self) -> (f64, f64) {
        SIZE
    }

    fn breaks(&mut self, damage: f32) -> bool {
        if !crate::uses::withstands(&crate::menu::Stack::from_raw(&self.stack), "explosion") {
            self.health -= damage as i32;
        }
        self.health <= 0
    }

    fn owner(&self) -> (i32, Option<Uuid>) {
        (0, self.thrower)
    }

    fn write(&self, _: &Shared, _: &Names, f: &mut Fields) {
        f.push(("Health".to_owned(), Tag::Short(self.health as i16)));
        f.push(("Age".to_owned(), Tag::Short(self.age.clamp(FOR_GOOD, NEVER) as i16)));
        f.push(("PickupDelay".to_owned(), Tag::Short(self.delay.clamp(0, NEVER) as i16)));
        for (k, who) in [("Thrower", self.thrower), ("Owner", self.only)] {
            f.extend(who.map(|w| (k.to_owned(), crate::script::uuid_tag(w))));
        }
        things::item_field(f, "Item", &self.stack);
    }

    fn read(&mut self, _: &Shared, _: &Names, t: &Tag) {
        let short = |k: &str, usual: i32| things::int(t, k).map_or(usual, |n| i32::from(n as i16));
        (self.health, self.age, self.delay) = (short("Health", 5), short("Age", 0), short("PickupDelay", 0));
        self.thrower = t.get("Thrower").and_then(crate::script::uuid_of);
        self.only = t.get("Owner").and_then(crate::script::uuid_of);
        if let Some(stack) = things::item(t, "Item") {
            self.stack = stack;
        }
    }

    fn looks(&self, out: &mut Vec<DataEntry>) -> u8 {
        out.push(DataEntry::Raw(8, things::serial::STACK, self.stack.clone()));
        0
    }
}

impl Keeper for Drops {
    fn each(&self, f: &mut dyn FnMut(&mut dyn Thing) -> bool) {
        let _ = self.list().iter_mut().all(|d| f(d));
    }

    fn take(&self, _: &Shared, id: i32) -> bool {
        let mut list = self.list();
        list.iter().position(|d| d.id == id).map(|i| list.remove(i)).is_some()
    }

    fn make(&self, _: &Shared, kind: &'static str, core: Core, set: &mut dyn FnMut(&mut dyn Thing) -> bool) -> bool {
        if kind != "item" {
            return false;
        }
        let mut d = Drop { core, stack: vec![0], age: 0, delay: 0, health: 5, thrower: None, only: None, from: None };
        if set(&mut d) {
            self.list().push(d);
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_the_dead_drop_flies_every_way() {
        let shared = crate::mobs::tests::flat_with_a_player();
        for id in 0..40 {
            shared.drops.scatter(&shared.players, 5000 + id, (0.5, -60.0, 0.5), stack_of(1, 1));
        }
        let ways: Vec<(f64, f64, f64)> = shared.drops.list().iter().map(|d| d.vel).collect();
        assert!(ways.iter().all(|v| v.0.hypot(v.2) <= 0.5 && v.1 == 0.2));
        assert!(ways.iter().any(|v| v.0.hypot(v.2) > 0.25), "some of it far");
        assert!([1.0, -1.0].iter().all(|s| ways.iter().any(|v| v.0 * s > 0.0) && ways.iter().any(|v| v.2 * s > 0.0)));
    }

    #[test]
    fn a_carried_stack_falls_with_the_rest_on_death() {
        let shared = crate::mobs::tests::flat_with_a_player();
        let mut cursor = stack_of(1, 3);
        assert!(shared.drops.scatter_carried(&shared.players, 5100, (0.5, -60.0, 0.5), cursor.clone()));
        // The cursor is emptied once its stack has fallen, like every other slot.
        cursor = vec![0];
        assert!(!shared.drops.scatter_carried(&shared.players, 5101, (0.5, -60.0, 0.5), cursor));
        let list = shared.drops.list();
        assert_eq!(list.len(), 1, "only what was on the cursor fell");
        assert_eq!(list[0].stack, stack_of(1, 3));
        assert_eq!(list[0].delay, 40, "death drops lie two seconds before pickup");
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
    fn an_allays_throw_is_marked_with_the_creature_kind() {
        let players = Players::new(1);
        let drops = Drops::default();
        drops.spawn_thrown_by(&players, 77, (0.0, 0.0, 0.0), (0.0, 0.1, 0.0), stack_of(1, 1), 10, "allay");
        let list = drops.list();
        assert_eq!(list.iter().find(|d| d.id == 77).and_then(|d| d.from), Some("allay"));
    }

    #[test]
    fn a_stack_reads_back_as_the_item_and_count() {
        assert_eq!(stack_of(1, 3), [3, 1, 0, 0]);
        assert_eq!(stack_of(200, 1), [1, 0xC8, 0x01, 0, 0]);
    }
}
