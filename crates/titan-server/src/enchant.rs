//! Enchantments, from the game's own data (`data/enchantments.txt`, made by
//! `titan-datagen`): which go on what, which cannot go together, and how an
//! enchanting table, a loot chest or a villager picks them, as the game's
//! `EnchantmentHelper` does.

use std::collections::HashMap;
use std::sync::OnceLock;

use crate::menu::Stack;

/// The `minecraft:enchantments` and `minecraft:stored_enchantments` data components.
pub const ENCHANTMENTS: u32 = 13;
pub const STORED_ENCHANTMENTS: u32 = 46;
const DAMAGE: u32 = 3;
const CUSTOM_NAME: u32 = 6;
const REPAIR_COST: u32 = 19;

/// One enchantment.
#[derive(Debug, Clone)]
pub struct Enchantment {
    /// Its id in the `minecraft:enchantment` registry.
    pub id: i32,
    pub name: String,
    pub max_level: i32,
    pub weight: u32,
    min_cost: (i32, i32),
    max_cost: (i32, i32),
    pub anvil_cost: i32,
    supported: Vec<i32>,
    primary: Option<Vec<i32>>,
    exclusive: Vec<i32>,
}

impl Enchantment {
    pub fn min_cost(&self, level: i32) -> i32 {
        self.min_cost.0 + self.min_cost.1 * (level - 1)
    }

    pub fn max_cost(&self, level: i32) -> i32 {
        self.max_cost.0 + self.max_cost.1 * (level - 1)
    }

    /// Whether it can go on this item at all.
    pub fn supports(&self, item: i32) -> bool {
        self.supported.contains(&item)
    }

    /// Whether an enchanting table offers it for this item.
    fn primary_for(&self, item: i32) -> bool {
        self.primary.as_ref().unwrap_or(&self.supported).contains(&item)
    }

    /// `Enchantment.areCompatible`.
    pub fn compatible(&self, other: &Enchantment) -> bool {
        self.id != other.id && !self.exclusive.contains(&other.id) && !other.exclusive.contains(&self.id)
    }
}

struct Table {
    list: Vec<Enchantment>,
    tags: HashMap<String, Vec<i32>>,
    /// How well each item takes enchanting (`minecraft:enchantable`).
    values: HashMap<i32, i32>,
}

fn table() -> &'static Table {
    static TABLE: OnceLock<Table> = OnceLock::new();
    TABLE.get_or_init(|| {
        let mut list: Vec<Enchantment> = Vec::new();
        let (mut tags, mut values) = (HashMap::new(), HashMap::new());
        let ids = |s: &str| -> Vec<i32> { s.split(',').filter_map(|v| v.parse().ok()).collect() };
        for line in include_str!("../data/enchantments.txt").lines() {
            let p: Vec<&str> = line.split_whitespace().collect();
            let num = |i: usize| p.get(i).and_then(|v| v.parse::<i32>().ok()).unwrap_or(0);
            match p.first() {
                Some(&"E") => list.push(Enchantment { id: num(1), name: p.get(2).copied().unwrap_or("").to_owned(), max_level: num(3), weight: num(4).max(0) as u32, min_cost: (num(5), num(6)), max_cost: (num(7), num(8)), anvil_cost: num(9), supported: Vec::new(), primary: None, exclusive: Vec::new() }),
                Some(&"S") | Some(&"P") | Some(&"X") => {
                    if let Some(e) = list.iter_mut().find(|e| e.id == num(1)) {
                        let values = ids(p.get(2).copied().unwrap_or(""));
                        match p[0] {
                            "S" => e.supported = values,
                            "P" => e.primary = Some(values),
                            _ => e.exclusive = values,
                        }
                    }
                }
                Some(&"G") => {
                    tags.insert(p.get(1).copied().unwrap_or("").to_owned(), ids(p.get(2).copied().unwrap_or("")));
                }
                Some(&"V") => {
                    values.insert(num(1), num(2));
                }
                _ => {}
            }
        }
        Table { list, tags, values }
    })
}

pub fn get(id: i32) -> Option<&'static Enchantment> {
    table().list.iter().find(|e| e.id == id)
}

pub fn named(name: &str) -> Option<&'static Enchantment> {
    let name = name.trim_start_matches("minecraft:");
    table().list.iter().find(|e| e.name == name)
}

/// The enchantments an option list names: `#tag` or names joined by `+`.
pub fn options(spec: &str) -> Vec<i32> {
    match spec.strip_prefix('#') {
        Some(tag) => table().tags.get(tag.trim_start_matches("minecraft:")).cloned().unwrap_or_default(),
        None => spec.split('+').filter_map(named).map(|e| e.id).collect(),
    }
}

/// Whether an enchantment is in one of the game's enchantment tags.
pub fn in_tag(id: i32, tag: &str) -> bool {
    table().tags.get(tag).is_some_and(|t| t.contains(&id))
}

/// How well an item takes enchanting; `None` if it cannot be enchanted at a table.
pub fn enchantability(item: i32) -> Option<i32> {
    table().values.get(&item).copied()
}

/// Random numbers, as the enchanting code asks for them.
pub trait Dice {
    /// From 0 up to, not including, `bound`.
    fn below(&mut self, bound: u32) -> u32;
    /// From 0 up to 1.
    fn unit(&mut self) -> f32;
}

fn is_book(item: i32) -> bool {
    crate::drops::item_name(item) == Some("book")
}

/// `EnchantmentHelper.selectEnchantment`: what an item enchanted with `cost`
/// levels gets, from `options`.
pub fn select(dice: &mut dyn Dice, item: i32, cost: i32, options: &[i32]) -> Vec<(i32, i32)> {
    let mut chosen: Vec<(i32, i32)> = Vec::new();
    let Some(value) = enchantability(item) else { return chosen };
    let value = value.max(0) as u32;
    let mut cost = cost + 1 + dice.below(value / 4 + 1) as i32 + dice.below(value / 4 + 1) as i32;
    let deviation = (dice.unit() + dice.unit() - 1.0) * 0.15;
    cost = ((cost as f32 + cost as f32 * deviation).round() as i32).max(1);
    // `getAvailableEnchantmentResults`: the highest level of each that the cost reaches.
    let book = is_book(item);
    let mut available: Vec<(i32, i32, u32)> = options
        .iter()
        .filter_map(|id| get(*id))
        .filter(|e| book || e.primary_for(item))
        .filter_map(|e| (1..=e.max_level).rev().find(|&level| cost >= e.min_cost(level) && cost <= e.max_cost(level)).map(|level| (e.id, level, e.weight)))
        .collect();
    let pick = |available: &Vec<(i32, i32, u32)>, dice: &mut dyn Dice| -> Option<(i32, i32)> {
        let total: u32 = available.iter().map(|a| a.2).sum();
        if total == 0 {
            return None;
        }
        let mut roll = dice.below(total);
        available.iter().find(|a| {
            if roll < a.2 {
                true
            } else {
                roll -= a.2;
                false
            }
        }).map(|a| (a.0, a.1))
    };
    if available.is_empty() {
        return chosen;
    }
    chosen.extend(pick(&available, dice));
    while dice.below(50) as i32 <= cost {
        if let Some(last) = chosen.last().and_then(|(id, _)| get(*id)) {
            available.retain(|(id, _, _)| get(*id).is_some_and(|e| e.compatible(last)));
        }
        if available.is_empty() {
            break;
        }
        chosen.extend(pick(&available, dice));
        cost /= 2;
    }
    chosen
}

/// `EnchantRandomlyFunction`: one enchantment of the options that suits the
/// item (any, for a book), at a random level.
pub fn random_one(dice: &mut dyn Dice, item: i32, options: &[i32]) -> Option<(i32, i32)> {
    let book = is_book(item);
    let suitable: Vec<&Enchantment> = options.iter().filter_map(|id| get(*id)).filter(|e| book || e.supports(item)).collect();
    if suitable.is_empty() {
        return None;
    }
    let e = suitable[dice.below(suitable.len() as u32) as usize];
    Some((e.id, 1 + dice.below(e.max_level.max(1) as u32) as i32))
}

fn write_varint(out: &mut Vec<u8>, mut v: u32) {
    while v >= 0x80 {
        out.push((v & 0x7F) as u8 | 0x80);
        v >>= 7;
    }
    out.push(v as u8);
}

fn read_varint(bytes: &[u8], at: &mut usize) -> Option<u32> {
    let (mut value, mut shift) = (0u32, 0);
    loop {
        let b = *bytes.get(*at)?;
        *at += 1;
        value |= u32::from(b & 0x7F) << shift;
        if b & 0x80 == 0 {
            return Some(value);
        }
        shift += 7;
        if shift > 28 {
            return None;
        }
    }
}

/// The components of a stack's data that Titan understands, each with its
/// raw value; `None` if it holds one it does not.
fn components(stack: &Stack) -> Option<Vec<(u32, Vec<u8>)>> {
    let data = &stack.data;
    let mut at = 0;
    let added = read_varint(data, &mut at)?;
    let removed = read_varint(data, &mut at)?;
    if removed != 0 {
        return None;
    }
    let mut out = Vec::new();
    for _ in 0..added {
        let kind = read_varint(data, &mut at)?;
        let start = at;
        match kind {
            DAMAGE | REPAIR_COST => {
                read_varint(data, &mut at)?;
            }
            CUSTOM_NAME => {
                // A plain text name: a string tag.
                if *data.get(at)? != 8 {
                    return None;
                }
                let len = usize::from(u16::from_be_bytes([*data.get(at + 1)?, *data.get(at + 2)?]));
                at += 3 + len;
            }
            ENCHANTMENTS | STORED_ENCHANTMENTS => {
                let n = read_varint(data, &mut at)?;
                for _ in 0..2 * n {
                    read_varint(data, &mut at)?;
                }
            }
            _ => return None,
        }
        out.push((kind, data.get(start..at)?.to_vec()));
    }
    (at == data.len()).then_some(out)
}

fn with_components(item: i32, count: i32, list: &[(u32, Vec<u8>)]) -> Stack {
    let mut data = Vec::new();
    write_varint(&mut data, list.len() as u32);
    data.push(0);
    for (kind, value) in list {
        write_varint(&mut data, *kind);
        data.extend_from_slice(value);
    }
    Stack { item, count, data }
}

/// The enchantments on a stack (or stored in an enchanted book), with their levels.
pub fn of(stack: &Stack) -> Vec<(i32, i32)> {
    let Some(list) = components(stack) else { return Vec::new() };
    let mut out = Vec::new();
    for (kind, value) in list.iter().filter(|(k, _)| *k == ENCHANTMENTS || *k == STORED_ENCHANTMENTS) {
        let _ = kind;
        let mut at = 0;
        let n = read_varint(value, &mut at).unwrap_or(0);
        for _ in 0..n {
            if let (Some(id), Some(level)) = (read_varint(value, &mut at), read_varint(value, &mut at)) {
                out.push((id as i32, level as i32));
            }
        }
    }
    out
}

/// The level of one enchantment on a stack, 0 if it has none.
pub fn level(stack: &Stack, name: &str) -> i32 {
    let Some(e) = named(name) else { return 0 };
    of(stack).iter().find(|(id, _)| *id == e.id).map_or(0, |(_, level)| *level)
}

/// The stack with these enchantments added (a book becomes an enchanted book
/// that stores them). Other data it has is kept where Titan understands it.
pub fn apply(stack: &Stack, add: &[(i32, i32)]) -> Stack {
    if add.is_empty() {
        return stack.clone();
    }
    let book = is_book(stack.item) || crate::drops::item_name(stack.item) == Some("enchanted_book");
    let item = if is_book(stack.item) { crate::drops::item_named("enchanted_book").unwrap_or(stack.item) } else { stack.item };
    let kind = if book { STORED_ENCHANTMENTS } else { ENCHANTMENTS };
    let mut list = components(stack).unwrap_or_default();
    let mut all: Vec<(i32, i32)> = of(stack);
    for (id, level) in add {
        match all.iter_mut().find(|(i, _)| i == id) {
            Some(existing) => existing.1 = existing.1.max(*level),
            None => all.push((*id, *level)),
        }
    }
    list.retain(|(k, _)| *k != ENCHANTMENTS && *k != STORED_ENCHANTMENTS);
    let mut value = Vec::new();
    write_varint(&mut value, all.len() as u32);
    for (id, level) in &all {
        write_varint(&mut value, *id as u32);
        write_varint(&mut value, *level as u32);
    }
    list.push((kind, value));
    with_components(item, stack.count, &list)
}

/// The stack with its enchantments set to exactly these (none removes them).
pub fn replace(stack: &Stack, all: &[(i32, i32)]) -> Stack {
    let mut list = components(stack).unwrap_or_default();
    list.retain(|(k, _)| *k != ENCHANTMENTS && *k != STORED_ENCHANTMENTS);
    let bare = with_components(stack.item, stack.count, &list);
    apply(&bare, all)
}

/// The anvil's repair cost on a stack (`minecraft:repair_cost`).
pub fn repair_cost(stack: &Stack) -> i32 {
    components(stack).unwrap_or_default().iter().find(|(k, _)| *k == REPAIR_COST).and_then(|(_, v)| read_varint(v, &mut 0)).map_or(0, |v| v as i32)
}

/// The stack with its anvil repair cost set.
pub fn with_repair_cost(stack: &Stack, cost: i32) -> Stack {
    let mut list = components(stack).unwrap_or_default();
    list.retain(|(k, _)| *k != REPAIR_COST);
    if cost > 0 {
        let mut value = Vec::new();
        write_varint(&mut value, cost as u32);
        list.push((REPAIR_COST, value));
    }
    with_components(stack.item, stack.count, &list)
}

/// A number from 0 up to, not including, `bound`, for chances in play.
pub fn chance(bound: u32) -> u32 {
    use std::sync::atomic::{AtomicU64, Ordering};
    static STATE: AtomicU64 = AtomicU64::new(0x2545_F491_4F6C_DD1D);
    let mut x = STATE.load(Ordering::Relaxed);
    x ^= x << 13;
    x ^= x >> 7;
    x ^= x << 17;
    STATE.store(x, Ordering::Relaxed);
    (x % u64::from(bound.max(1))) as u32
}

/// How much less damage protection lets through: `points` of enchantment
/// protection (at most 20) take 4% each, as the game's damage protection does.
pub fn after_protection(damage: f32, points: i32) -> f32 {
    damage * (1.0 - points.clamp(0, 20) as f32 / 25.0)
}

/// The damage on a stack (`minecraft:damage`).
pub fn damage(stack: &Stack) -> u32 {
    components(stack).unwrap_or_default().iter().find(|(k, _)| *k == DAMAGE).and_then(|(_, v)| read_varint(v, &mut 0)).unwrap_or(0)
}

/// The stack with this much damage.
pub fn with_damage(stack: &Stack, value: u32) -> Stack {
    let mut list = components(stack).unwrap_or_default();
    list.retain(|(k, _)| *k != DAMAGE);
    if value > 0 {
        let mut raw = Vec::new();
        write_varint(&mut raw, value);
        list.push((DAMAGE, raw));
    }
    with_components(stack.item, stack.count, &list)
}

/// The name given to a stack at an anvil.
pub fn name(stack: &Stack) -> Option<String> {
    let list = components(stack)?;
    let (_, raw) = list.iter().find(|(k, _)| *k == CUSTOM_NAME)?;
    String::from_utf8(raw.get(3..)?.to_vec()).ok()
}

/// The stack with this name, or none.
pub fn with_name(stack: &Stack, name: Option<&str>) -> Stack {
    let mut list = components(stack).unwrap_or_default();
    list.retain(|(k, _)| *k != CUSTOM_NAME);
    if let Some(name) = name {
        let mut raw = vec![8];
        raw.extend_from_slice(&(name.len() as u16).to_be_bytes());
        raw.extend_from_slice(name.as_bytes());
        list.push((CUSTOM_NAME, raw));
    }
    with_components(stack.item, stack.count, &list)
}

/// Whether Titan understands all the data on a stack (and so can change it).
pub fn understood(stack: &Stack) -> bool {
    components(stack).is_some()
}

/// Enchants a stack as a loot table's `R:…`, `L:min:max:…` or `S:name:level` asks.
pub fn by_spec(dice: &mut dyn Dice, stack: &Stack, spec: &str) -> Stack {
    let mut parts = spec.split(':');
    match parts.next() {
        Some("R") => {
            let options = options(parts.next().unwrap_or("#on_random_loot"));
            match random_one(dice, stack.item, &options) {
                Some(one) => apply(stack, &[one]),
                None => stack.clone(),
            }
        }
        Some("L") => {
            let min: i32 = parts.next().and_then(|v| v.parse().ok()).unwrap_or(1);
            let max: i32 = parts.next().and_then(|v| v.parse().ok()).unwrap_or(min);
            let options = options(parts.next().unwrap_or("#on_random_loot"));
            let levels = min + dice.below((max - min + 1).max(1) as u32) as i32;
            let chosen = select(dice, stack.item, levels, &options);
            apply(stack, &chosen)
        }
        Some("S") => {
            let e = parts.next().and_then(named);
            let level: i32 = parts.next().and_then(|v| v.parse().ok()).unwrap_or(1);
            e.map_or_else(|| stack.clone(), |e| apply(stack, &[(e.id, level)]))
        }
        _ => stack.clone(),
    }
}

/// Enchants a villager's offer as its trade asks (`R:…` or `L:…`, with
/// `:cost` if the enchantment raises the price, `:any` if it need not suit
/// the item, `:double` if some enchantments cost twice as much). Returns the
/// item and the emeralds added to the price.
pub fn for_trade(dice: &mut dyn Dice, stack: &Stack, spec: &str) -> (Stack, i32) {
    let flags: Vec<&str> = spec.split(':').collect();
    let costs = flags.contains(&"cost");
    let any = flags.contains(&"any");
    let double = flags.contains(&"double");
    match flags.first() {
        Some(&"R") => {
            let options = options(flags.get(1).copied().unwrap_or("#tradeable"));
            let book = any || is_book(stack.item) || crate::drops::item_name(stack.item) == Some("enchanted_book");
            let suitable: Vec<&Enchantment> = options.iter().filter_map(|id| get(*id)).filter(|e| book || e.supports(stack.item)).collect();
            if suitable.is_empty() {
                return (stack.clone(), 0);
            }
            let e = suitable[dice.below(suitable.len() as u32) as usize];
            let level = 1 + dice.below(e.max_level.max(1) as u32) as i32;
            // `EnchantRandomlyFunction`: a price that rises with the level, twice as much for some.
            let mut extra = if costs { 2 + dice.below((5 + level * 10) as u32) as i32 + 3 * level } else { 0 };
            if double && in_tag(e.id, "double_trade_price") {
                extra *= 2;
            }
            (apply(stack, &[(e.id, level)]), extra)
        }
        Some(&"L") => {
            let min: i32 = flags.get(1).and_then(|v| v.parse().ok()).unwrap_or(1);
            let max: i32 = flags.get(2).and_then(|v| v.parse().ok()).unwrap_or(min);
            let options = options(flags.get(3).copied().unwrap_or("#on_traded_equipment"));
            let levels = min + dice.below((max - min + 1).max(1) as u32) as i32;
            (apply(stack, &select(dice, stack.item, levels, &options)), if costs { levels } else { 0 })
        }
        _ => (stack.clone(), 0),
    }
}

/// What an enchanting table offers for an item: for each of its three
/// buttons the cost in levels (0 for none), the enchantment it hints at and
/// that one's level.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TableOffers {
    pub costs: [i32; 3],
    pub hints: [i32; 3],
    pub levels: [i32; 3],
}

impl Dice for titan_worldgen::random::LegacyRandom {
    fn below(&mut self, bound: u32) -> u32 {
        self.next_int_bounded(bound.max(1) as i32) as u32
    }
    fn unit(&mut self) -> f32 {
        self.next_float()
    }
}

/// Whether an enchanting table takes this item: it can be enchanted and is not yet.
pub fn table_takes(stack: &Stack) -> bool {
    !stack.is_empty() && stack.count == 1 && enchantability(stack.item).is_some() && of(stack).is_empty()
}

/// `EnchantmentHelper.getEnchantmentCost`.
fn table_cost(dice: &mut dyn Dice, slot: i32, shelves: i32, item: i32) -> i32 {
    if enchantability(item).unwrap_or(0) <= 0 {
        return 0;
    }
    let shelves = shelves.min(15);
    let selected = dice.below(8) as i32 + 1 + (shelves >> 1) + dice.below(shelves as u32 + 1) as i32;
    match slot {
        0 => (selected / 3).max(1),
        1 => selected * 2 / 3 + 1,
        _ => selected.max(shelves * 2),
    }
}

/// `EnchantmentMenu.getEnchantmentList`: what button `slot` puts on the item.
pub fn table_list(seed: i32, stack: &Stack, slot: i32, cost: i32) -> Vec<(i32, i32)> {
    table_list_and_random(seed, stack, slot, cost).0
}

/// The same, and the table's random as it is left: the game picks the hint with it.
fn table_list_and_random(seed: i32, stack: &Stack, slot: i32, cost: i32) -> (Vec<(i32, i32)>, titan_worldgen::random::LegacyRandom) {
    let mut dice = titan_worldgen::random::LegacyRandom::new(i64::from(seed) + i64::from(slot));
    let mut list = select(&mut dice, stack.item, cost, &options("#in_enchanting_table"));
    if is_book(stack.item) && list.len() > 1 {
        list.remove(dice.below(list.len() as u32) as usize);
    }
    (list, dice)
}

/// `EnchantmentMenu.slotsChanged`: the three offers for an item with `shelves` bookshelves round the table.
pub fn table_offers(seed: i32, stack: &Stack, shelves: i32) -> TableOffers {
    let mut offers = TableOffers { hints: [-1; 3], levels: [-1; 3], ..Default::default() };
    if !table_takes(stack) {
        return offers;
    }
    let mut dice = titan_worldgen::random::LegacyRandom::new(i64::from(seed));
    for i in 0..3 {
        let cost = table_cost(&mut dice, i as i32, shelves, stack.item);
        offers.costs[i] = if cost < i as i32 + 1 { 0 } else { cost };
    }
    for i in 0..3 {
        if offers.costs[i] > 0 {
            let (list, mut dice) = table_list_and_random(seed, stack, i as i32, offers.costs[i]);
            if !list.is_empty() {
                let (id, level) = list[dice.below(list.len() as u32) as usize];
                offers.hints[i] = id;
                offers.levels[i] = level;
            }
        }
    }
    offers
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fixed(u64);
    impl Dice for Fixed {
        fn below(&mut self, bound: u32) -> u32 {
            self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            ((self.0 >> 33) % u64::from(bound.max(1))) as u32
        }
        fn unit(&mut self) -> f32 {
            self.below(1 << 24) as f32 / (1 << 24) as f32
        }
    }

    #[test]
    fn an_enchanting_table_offers_more_with_more_bookshelves() {
        let sword = Stack::new(crate::drops::item_named("diamond_sword").unwrap(), 1);
        let bare = table_offers(12345, &sword, 0);
        let full = table_offers(12345, &sword, 15);
        assert!(bare.costs[2] >= 1 && bare.costs[2] <= 8 && full.costs[2] == 30, "{bare:?} {full:?}");
        assert!(full.hints.iter().all(|h| *h >= 0));
        // The same seed always shows the same offers, and gives what it hints at.
        assert_eq!(full, table_offers(12345, &sword, 15));
        assert!(table_list(12345, &sword, 2, full.costs[2]).contains(&(full.hints[2], full.levels[2])));
        let done = apply(&sword, &table_list(12345, &sword, 2, full.costs[2]));
        assert!(!table_takes(&done));
    }

    #[test]
    fn enchantments_come_from_the_game_data() {
        let sharpness = named("sharpness").unwrap();
        assert_eq!((sharpness.max_level, sharpness.min_cost(1), sharpness.max_cost(5)), (5, 1, 65));
        let sword = crate::drops::item_named("diamond_sword").unwrap();
        assert!(sharpness.supports(sword) && enchantability(sword) == Some(10));
        assert!(!sharpness.compatible(named("smite").unwrap()) && sharpness.compatible(named("unbreaking").unwrap()));
        assert!(options("#on_random_loot").contains(&named("mending").unwrap().id));
    }

    #[test]
    fn a_table_enchants_with_what_suits_and_a_book_stores_it() {
        let sword = crate::drops::item_named("diamond_sword").unwrap();
        let table = options("#in_enchanting_table");
        let mut dice = Fixed(3);
        for _ in 0..50 {
            let chosen = select(&mut dice, sword, 30, &table);
            assert!(!chosen.is_empty());
            for (id, level) in &chosen {
                let e = get(*id).unwrap();
                assert!(e.supports(sword) && *level <= e.max_level, "{}", e.name);
            }
            // Nothing that cannot go together.
            for a in &chosen {
                assert_eq!(chosen.iter().filter(|b| !get(a.0).unwrap().compatible(get(b.0).unwrap())).count(), 1);
            }
        }
        let sword_stack = apply(&Stack::new(sword, 1), &[(named("sharpness").unwrap().id, 3)]);
        assert_eq!(level(&sword_stack, "sharpness"), 3);
        let book = crate::drops::item_named("book").unwrap();
        let stored = by_spec(&mut dice, &Stack::new(book, 1), "R:#on_random_loot");
        assert_eq!(crate::drops::item_name(stored.item), Some("enchanted_book"));
        assert_eq!(of(&stored).len(), 1);
    }
}
