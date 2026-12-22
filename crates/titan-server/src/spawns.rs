//! What each biome brings to life, by category (monsters, animals, water
//! creatures, bats...), from the game's biome data (made into
//! `data/spawns.txt` by titan-datagen): each creature with its weight and how
//! many come together.

use std::collections::HashMap;
use std::sync::OnceLock;

/// One creature a biome may bring: its name, weight, and fewest and most in a group.
pub type Spawn = (&'static str, u32, u32, u32);

/// By biome, then category.
type Table = HashMap<&'static str, HashMap<&'static str, Vec<Spawn>>>;

fn table() -> &'static Table {
    static TABLE: OnceLock<Table> = OnceLock::new();
    TABLE.get_or_init(|| {
        let mut table: Table = HashMap::new();
        for line in include_str!("../data/spawns.txt").lines().filter(|l| !l.starts_with('#')) {
            let p: Vec<&'static str> = line.split(' ').collect();
            if let [biome, category, name, weight, least, most] = p[..] {
                let n = |v: &str| v.parse::<u32>().unwrap_or(1);
                table.entry(biome).or_default().entry(category).or_default().push((name, n(weight), n(least), n(most).max(n(least))));
            }
        }
        // Data packs' biomes, and the game's they write over.
        for (biome, json) in crate::extras::of("worldgen/biome") {
            let own = table.entry(biome).or_default();
            own.clear();
            for (category, list) in json["attributes"]["minecraft:gameplay/natural_mob_spawns"]["argument"]["spawns_by_category"].as_object().into_iter().flatten() {
                for entry in list.as_array().into_iter().flatten() {
                    let n = |v: &serde_json::Value| v.as_u64().map(|n| n.min(64) as u32);
                    let count = &entry["count"];
                    let (least, most) = n(count).map_or_else(|| (n(&count["min_inclusive"]).unwrap_or(1), n(&count["max_inclusive"]).unwrap_or(1)), |n| (n, n));
                    if let Some(name) = entry["type"].as_str() {
                        own.entry(category).or_default().push((crate::script::bare(name), entry["weight"].as_u64().unwrap_or(1).min(1 << 20) as u32, least, most.max(least)));
                    }
                }
            }
        }
        table
    })
}

/// The creatures of a category in a biome (both by the game's names, the biome without `minecraft:`).
pub fn of(biome: &str, category: &str) -> &'static [Spawn] {
    let biome = biome.trim_start_matches("minecraft:");
    table().get(biome).and_then(|c| c.get(category)).map_or(&[], Vec::as_slice)
}

/// One creature of a category in a biome, picked by weight with `r` (any
/// number), and how many come with `r2`.
pub fn pick(biome: &str, category: &str, r: u64, r2: u64) -> Option<(&'static str, u32)> {
    let list = of(biome, category);
    let total: u64 = list.iter().map(|s| u64::from(s.1)).sum();
    if total == 0 {
        return None;
    }
    let mut at = r % total;
    let &(name, _, least, most) = list.iter().find(|s| {
        let hit = at < u64::from(s.1);
        at = at.saturating_sub(u64::from(s.1));
        hit
    })?;
    Some((name, least + (r2 % u64::from(most - least + 1)) as u32))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn biomes_bring_their_creatures() {
        assert!(of("plains", "monster").iter().any(|s| s.0 == "zombie" && s.1 == 90));
        assert!(of("minecraft:desert", "monster").iter().any(|s| s.0 == "husk"));
        assert!(of("snowy_plains", "monster").iter().any(|s| s.0 == "stray"));
        assert!(of("ocean", "water_creature").iter().any(|s| s.0 == "squid"));
        assert!(of("plains", "ambient").iter().any(|s| s.0 == "bat"));
        assert!(of("plains", "no_such_category").is_empty());
        let picks: Vec<_> = (0..1000u64).filter_map(|i| pick("plains", "creature", i * 7919, i)).collect();
        assert!(picks.iter().any(|p| p.0 == "sheep") && picks.iter().any(|p| p.0 == "horse"));
        assert!(picks.iter().filter(|p| p.0 == "horse").all(|p| (2..=6).contains(&p.1)));
    }
}
