//! Loot: what the chests, barrels and dispensers of generated structures
//! hold. A container is filled the first time it is opened or broken, from
//! the loot table world generation gave it and a roll that follows from the
//! world's seed and where it stands, so it holds the same things whenever
//! that happens. Items the game enchants come enchanted, as its loot
//! functions do it (see [`crate::enchant`]).

use std::collections::HashMap;
use std::sync::OnceLock;

enum Entry {
    Item { item: i32, min: u32, max: u32, enchant: Option<&'static str> },
    Nothing,
    Table(&'static str),
}

struct Pool {
    rolls: (u32, u32),
    entries: Vec<(u32, Entry)>,
    total: u32,
}

fn tables() -> &'static HashMap<&'static str, Vec<Pool>> {
    static TABLES: OnceLock<HashMap<&'static str, Vec<Pool>>> = OnceLock::new();
    TABLES.get_or_init(|| {
        let mut tables: HashMap<&'static str, Vec<Pool>> = HashMap::new();
        let mut current = "";
        for line in include_str!("../data/loot.txt").lines() {
            let mut parts = line.split(' ');
            let kind = parts.next().unwrap_or("");
            let number = |parts: &mut std::str::Split<'static, char>| parts.next().and_then(|p| p.parse::<u32>().ok()).unwrap_or(1);
            match kind {
                "T" => {
                    current = parts.next().unwrap_or("");
                    tables.entry(current).or_default();
                }
                "P" => {
                    let rolls = (number(&mut parts), number(&mut parts));
                    tables.entry(current).or_default().push(Pool { rolls, entries: Vec::new(), total: 0 });
                }
                "I" | "N" | "R" => {
                    let weight = number(&mut parts);
                    let entry = match kind {
                        "I" => {
                            let name = parts.next().unwrap_or("");
                            let (min, max) = (number(&mut parts), number(&mut parts));
                            let enchant = parts.next();
                            match crate::drops::item_named(name) {
                                Some(item) => Entry::Item { item, min, max: max.max(min), enchant },
                                None => Entry::Nothing,
                            }
                        }
                        "R" => Entry::Table(parts.next().unwrap_or("")),
                        _ => Entry::Nothing,
                    };
                    if let Some(pool) = tables.get_mut(current).and_then(|t| t.last_mut()) {
                        pool.total += weight;
                        pool.entries.push((weight, entry));
                    }
                }
                _ => {}
            }
        }
        tables
    })
}

/// A small generator of numbers that follow from a seed (SplitMix64).
struct Roll(u64);

impl Roll {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// A number from `min` to `max`, both included.
    fn between(&mut self, min: u32, max: u32) -> u32 {
        min + (self.next() % u64::from(max - min + 1)) as u32
    }
}

impl crate::enchant::Dice for Roll {
    fn below(&mut self, bound: u32) -> u32 {
        (self.next() % u64::from(bound.max(1))) as u32
    }
    fn unit(&mut self) -> f32 {
        (self.next() >> 40) as f32 / (1u64 << 24) as f32
    }
}

/// What draws the maps loot gives (shipwrecks' treasure maps, camps' maps).
pub type Draw<'a> = &'a mut dyn FnMut(&crate::trades::MapSpec<'_>) -> Option<crate::menu::Stack>;

fn roll_table(name: &str, roll: &mut Roll, out: &mut Vec<crate::menu::Stack>, depth: u8, draw: Draw<'_>) {
    let Some(pools) = tables().get(name) else { return };
    for pool in pools.iter().filter(|p| p.total > 0) {
        for _ in 0..roll.between(pool.rolls.0, pool.rolls.1.max(pool.rolls.0)) {
            let mut pick = roll.between(0, pool.total - 1);
            let Some((_, entry)) = pool.entries.iter().find(|(weight, _)| {
                if pick < *weight {
                    true
                } else {
                    pick -= weight;
                    false
                }
            }) else {
                continue;
            };
            match entry {
                // A map of a structure, if there is one to draw; with none, no map (as the game discards it).
                Entry::Item { item, enchant: Some(spec), .. } if spec.starts_with("map:") => {
                    if let Some(map) = crate::trades::draw_map(spec, *item, draw) {
                        out.push(map);
                    }
                }
                Entry::Item { item, min, max, enchant } => {
                    let stack = crate::menu::Stack::new(*item, roll.between(*min, *max) as i32);
                    out.push(match enchant {
                        Some(spec) => crate::enchant::by_spec(roll, &stack, spec),
                        None => stack,
                    });
                }
                Entry::Table(other) if depth < 4 => roll_table(other, roll, out, depth + 1, draw),
                _ => {}
            }
        }
    }
}

/// Whether a loot table of this name is known.
#[cfg(test)]
pub fn known(table: &str) -> bool {
    tables().contains_key(table)
}

/// The stacks of a container of `slots` slots filled from a loot table, each
/// as the client writes it: the table's items scattered over the slots.
pub fn fill(table: &str, seed: u64, pos: (i32, i32, i32), slots: usize, draw: Draw<'_>) -> Vec<Vec<u8>> {
    let mut roll = Roll(seed ^ (pos.0 as u64).wrapping_mul(0x9E37_79B9) ^ ((pos.1 as u64) << 40) ^ (pos.2 as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F));
    let mut items = Vec::new();
    roll_table(table, &mut roll, &mut items, 0, draw);
    let mut stacks = vec![crate::blockentity::EMPTY.to_vec(); slots];
    let mut free: Vec<usize> = (0..slots).collect();
    for stack in items {
        if free.is_empty() || stack.count <= 0 {
            break;
        }
        let slot = free.swap_remove((roll.next() % free.len() as u64) as usize);
        stacks[slot] = crate::menu::Stack { count: stack.count.min(64), ..stack }.to_raw();
    }
    stacks
}

/// What one roll of a loot table gives, as stacks the client reads (a trial
/// spawner's reward, say). `seed` makes it differ each time.
pub fn roll(table: &str, seed: u64) -> Vec<Vec<u8>> {
    let mut roll = Roll(seed | 1);
    let mut items = Vec::new();
    roll_table(table, &mut roll, &mut items, 0, &mut |_| None);
    items.into_iter().filter(|s| s.count > 0).map(|s| crate::menu::Stack { count: s.count.min(64), ..s }.to_raw()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_desert_pyramid_chest_holds_loot_and_the_same_every_time() {
        let first = fill("chests/desert_pyramid", 42, (10, 50, -3), 27, &mut |_| None);
        assert_eq!(first.len(), 27);
        let filled = first.iter().filter(|s| s.as_slice() != crate::blockentity::EMPTY).count();
        // Two to four rolls of one pool, a fixed four of another and three of a third; some rolls give nothing.
        assert!((2..=12).contains(&filled), "{filled} stacks");
        assert_eq!(first, fill("chests/desert_pyramid", 42, (10, 50, -3), 27, &mut |_| None));
        assert_ne!(first, fill("chests/desert_pyramid", 42, (11, 50, -3), 27, &mut |_| None));
    }

    #[test]
    fn chests_hold_enchanted_books_and_gear() {
        let book = crate::drops::item_named("enchanted_book").unwrap();
        let found = (0..200).flat_map(|i| fill("chests/simple_dungeon", 7, (i, 30, 0), 27, &mut |_| None)).map(|raw| crate::menu::Stack::from_raw(&raw)).filter(|s| s.item == book).collect::<Vec<_>>();
        assert!(!found.is_empty() && found.iter().all(|s| crate::enchant::of(s).len() == 1));
    }

    #[test]
    fn every_table_named_by_another_exists_and_every_item_is_known() {
        for (name, pools) in tables() {
            for pool in pools {
                for (_, entry) in &pool.entries {
                    if let Entry::Table(other) = entry {
                        assert!(known(other), "{name} names {other}");
                    }
                }
            }
        }
        // The game's item names all resolve: none was turned into nothing by a wrong name.
        let named = include_str!("../data/loot.txt").lines().filter(|l| l.starts_with("I ")).filter(|l| crate::drops::item_named(l.split(' ').nth(2).unwrap_or("")).is_none()).count();
        assert_eq!(named, 0);
    }

    #[test]
    fn treasure_and_camp_maps_are_drawn_and_left_out_with_nothing_to_draw() {
        let mut asked = Vec::new();
        let filled = fill("chests/shipwreck_map", 1, (0, 0, 0), 27, &mut |map| {
            asked.push((map.decoration.to_owned(), map.structures.join("+"), map.zoom, map.skip, map.name.map(str::to_owned)));
            Some(crate::menu::Stack::new(map.item, 1))
        });
        assert_eq!(asked, [("red_x".to_owned(), "buried_treasure".to_owned(), 1, false, None)]);
        let treasure = crate::drops::item_named("buried_treasure_map").unwrap();
        assert!(filled.iter().any(|s| crate::container::item_of(s) == Some(treasure)));
        // With nothing to draw, the chest has no map at all.
        let empty = fill("chests/shipwreck_map", 1, (0, 0, 0), 27, &mut |_| None);
        assert!(!empty.iter().any(|s| crate::container::item_of(s) == Some(treasure)));
        // A camp's map is named for the camp it leads to.
        let mut names = Vec::new();
        for seed in 0..200 {
            fill("chests/abandoned_camp_common_chest", seed, (0, 0, 0), 27, &mut |map| {
                names.push(map.name.unwrap_or("").to_owned());
                None
            });
        }
        assert!(names.iter().any(|n| n == "filled_map.swamp_camp_map"), "{names:?}");
    }
}
