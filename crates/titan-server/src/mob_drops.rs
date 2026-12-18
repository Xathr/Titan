//! What a creature drops when it dies, from the game's entity loot tables
//! (made into `data/mob_drops.txt` by titan-datagen): each pool has a
//! chance (raised by looting), may need a player's kill, and gives one of its
//! entries, a number of an item that looting can raise.

use std::collections::HashMap;
use std::sync::OnceLock;

enum Entry {
    Item { item: &'static str, min: i32, max: i32, looting: i32 },
    Table(&'static str),
}

struct Pool {
    chance: f64,
    bonus: f64,
    by_player: bool,
    /// The slime or magma cube size it needs; 0 for any.
    size: u8,
    entries: Vec<(u32, Entry)>,
}

fn tables() -> &'static HashMap<&'static str, Vec<Pool>> {
    static TABLES: OnceLock<HashMap<&'static str, Vec<Pool>>> = OnceLock::new();
    TABLES.get_or_init(|| {
        let mut tables: HashMap<&'static str, Vec<Pool>> = HashMap::new();
        let mut current = "";
        for line in include_str!("../data/mob_drops.txt").lines() {
            let parts: Vec<&'static str> = line.split(' ').collect();
            let num = |i: usize| parts.get(i).and_then(|v| v.parse::<f64>().ok()).unwrap_or(0.0);
            match parts.first().copied() {
                Some("E") => {
                    current = parts.get(1).copied().unwrap_or("");
                    tables.entry(current).or_default();
                }
                Some("P") => {
                    let pool = Pool { chance: num(1), bonus: num(2), by_player: num(3) != 0.0, size: num(4) as u8, entries: Vec::new() };
                    tables.entry(current).or_default().push(pool);
                }
                Some("I") => {
                    let entry = Entry::Item { item: parts.get(2).copied().unwrap_or(""), min: num(3) as i32, max: num(4) as i32, looting: num(5) as i32 };
                    if let Some(pool) = tables.get_mut(current).and_then(|t| t.last_mut()) {
                        pool.entries.push((num(1).max(1.0) as u32, entry));
                    }
                }
                Some("R") => {
                    let entry = Entry::Table(parts.get(2).copied().unwrap_or(""));
                    if let Some(pool) = tables.get_mut(current).and_then(|t| t.last_mut()) {
                        pool.entries.push((num(1).max(1.0) as u32, entry));
                    }
                }
                _ => {}
            }
        }
        tables
    })
}

/// Whether the game has a loot table for this creature.
pub fn known(name: &str) -> bool {
    tables().contains_key(name)
}

/// What a creature called `name` drops: (item name, count) pairs. `looting`
/// is the level on the weapon that killed it, `by_player` whether a player
/// did, `size` a slime's size; `random` gives numbers from 0 to 1.
pub fn roll(name: &str, looting: u32, by_player: bool, size: u8, random: &mut dyn FnMut() -> f64) -> Vec<(&'static str, u32)> {
    let mut out = Vec::new();
    roll_into(name, looting, by_player, size, random, &mut out, 0);
    out
}

fn roll_into(name: &str, looting: u32, by_player: bool, size: u8, random: &mut dyn FnMut() -> f64, out: &mut Vec<(&'static str, u32)>, depth: u32) {
    let Some(pools) = tables().get(name) else { return };
    for pool in pools {
        if (pool.by_player && !by_player) || (pool.size != 0 && pool.size != size) || pool.entries.is_empty() {
            continue;
        }
        let chance = pool.chance + pool.bonus * f64::from(looting);
        if chance < 1.0 && random() >= chance {
            continue;
        }
        let total: u32 = pool.entries.iter().map(|e| e.0).sum();
        let mut pick = (random() * f64::from(total)) as u32;
        let Some((_, entry)) = pool.entries.iter().find(|e| {
            let hit = pick < e.0;
            pick = pick.saturating_sub(e.0);
            hit
        }) else {
            continue;
        };
        match entry {
            Entry::Item { item, min, max, looting: per } => {
                let base = *min + (random() * f64::from(max - min + 1)).floor() as i32;
                // Each level of looting adds up to `per` more.
                let extra: i32 = (0..looting).map(|_| (random() * f64::from(per + 1)).floor() as i32).sum();
                let count = base + extra;
                if count > 0 {
                    out.push((item, count as u32));
                }
            }
            Entry::Table(other) if depth < 3 => roll_into(other, looting, by_player, size, random, out, depth + 1),
            Entry::Table(_) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rolls(name: &str, looting: u32, by_player: bool, size: u8, times: usize) -> HashMap<&'static str, u32> {
        let mut seed = 12345u64;
        let mut random = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed >> 11) as f64 / (1u64 << 53) as f64
        };
        let mut all = HashMap::new();
        for _ in 0..times {
            for (item, n) in roll(name, looting, by_player, size, &mut random) {
                *all.entry(item).or_default() += n;
            }
        }
        all
    }

    #[test]
    fn creatures_drop_what_their_tables_say() {
        let zombie = rolls("zombie", 0, true, 0, 1000);
        // Nought to two rotten flesh each: about a thousand in all.
        assert!((800..1200).contains(&zombie["rotten_flesh"]), "{zombie:?}");
        // Iron, carrots or potatoes, one time in forty, and only for a player's kill.
        let rare = zombie.get("iron_ingot").copied().unwrap_or(0) + zombie.get("carrot").copied().unwrap_or(0) + zombie.get("potato").copied().unwrap_or(0);
        assert!((10..45).contains(&rare), "{zombie:?}");
        assert!(!rolls("zombie", 0, false, 0, 1000).contains_key("iron_ingot"));
        // Looting brings more.
        assert!(rolls("zombie", 3, true, 0, 1000)["rotten_flesh"] > zombie["rotten_flesh"] + 800);
        // Only the smallest slimes drop slime balls.
        assert!(rolls("slime", 0, true, 1, 100).contains_key("slime_ball"));
        assert!(!rolls("slime", 0, true, 4, 100).contains_key("slime_ball"));
        assert!(rolls("cod", 0, false, 0, 10).contains_key("cod"));
        assert!(known("bat") && known("frostbite") && !known("no_such_creature"));
    }

    #[test]
    fn every_item_dropped_is_an_item() {
        for pools in tables().values() {
            for pool in pools {
                for (_, entry) in &pool.entries {
                    if let Entry::Item { item, .. } = entry {
                        assert!(crate::drops::item_named(item).is_some(), "{item}");
                    }
                }
            }
        }
    }
}
