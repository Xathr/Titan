//! Furnace data: what burns and for how long, and what cooks into what.
//! Both come from the game's own data (`fuel.txt`, `smelting.txt`).

use std::collections::HashMap;
use std::sync::OnceLock;

struct Data {
    fuel: HashMap<i32, u32>,
    /// Item to (result item, cooking ticks), for a furnace, a blast furnace and a smoker.
    cook: [HashMap<i32, (i32, u32)>; 3],
}

fn data() -> &'static Data {
    static DATA: OnceLock<Data> = OnceLock::new();
    DATA.get_or_init(|| {
        let ids: HashMap<&str, i32> = include_str!("../data/items.txt").lines().enumerate().map(|(i, n)| (n, i as i32)).collect();
        let fuel = include_str!("../data/fuel.txt")
            .lines()
            .filter_map(|l| {
                let (name, ticks) = l.split_once(' ')?;
                Some((*ids.get(name)?, ticks.parse().ok()?))
            })
            .collect();
        let mut cook = [HashMap::new(), HashMap::new(), HashMap::new()];
        for line in include_str!("../data/smelting.txt").lines() {
            // A line starting "b" is a blast furnace recipe, "s" a smoker one.
            let (kind, line) = match line.split_once(' ') {
                Some(("b", rest)) => (1, rest),
                Some(("s", rest)) => (2, rest),
                _ => (0, line),
            };
            let Some((from, to)) = line.split_once(" | ") else { continue };
            let Some((result, ticks)) = to.split_once(' ') else { continue };
            let (Ok(result), Ok(ticks)) = (result.parse::<i32>(), ticks.parse::<u32>()) else { continue };
            for item in from.split(',').filter_map(|i| i.parse::<i32>().ok()) {
                cook[kind].entry(item).or_insert((result, ticks));
            }
        }
        Data { fuel, cook }
    })
}

/// Every item a furnace (0), blast furnace (1) or smoker (2) can cook.
pub fn inputs(kind: usize) -> Vec<i32> {
    data().cook.get(kind).map(|m| m.keys().copied().collect()).unwrap_or_default()
}

/// The recipes of data packs, by kind of furnace and item: what it makes, in how many ticks.
static PACK: std::sync::RwLock<Vec<(usize, i32, i32, u32)>> = std::sync::RwLock::new(Vec::new());

pub fn set_pack_recipes(list: Vec<(usize, i32, i32, u32)>) {
    if !list.is_empty() || !PACK.read().unwrap_or_else(|e| e.into_inner()).is_empty() {
        *PACK.write().unwrap_or_else(|e| e.into_inner()) = list;
    }
}

/// How many ticks an item burns for, if it is fuel.
pub fn burn_time(item: i32) -> Option<u32> {
    data().fuel.get(&item).copied()
}

/// What a furnace makes of an item and how long that takes.
pub fn smelts_to(item: i32, kind: u8) -> Option<(i32, u32)> {
    if let Some((_, _, result, ticks)) = PACK.read().unwrap_or_else(|e| e.into_inner()).iter().find(|r| r.0 == usize::from(kind) && r.1 == item) {
        return Some((*result, *ticks));
    }
    // Blast furnaces and smokers cook twice as fast (the game's "fast cooking").
    let (result, ticks) = data().cook.get(usize::from(kind))?.get(&item).copied()?;
    Some((result, if kind == 0 { ticks } else { ticks.div_ceil(2) }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(name: &str) -> i32 {
        include_str!("../data/items.txt").lines().position(|n| n == name).unwrap() as i32
    }

    #[test]
    fn fuel_and_recipes_come_from_the_game() {
        assert_eq!(burn_time(id("coal")), Some(1600));
        assert_eq!(burn_time(id("oak_planks")), Some(300));
        assert_eq!(burn_time(id("stone")), None);
        assert_eq!(smelts_to(id("raw_iron"), 0), Some((id("iron_ingot"), 200)));
        assert_eq!(smelts_to(id("cobblestone"), 0), Some((id("stone"), 200)));
        assert_eq!(smelts_to(id("oak_log"), 0), Some((id("charcoal"), 200)));
        assert_eq!(smelts_to(id("dirt"), 0), None);
        // A blast furnace does ores twice as fast and nothing else; a smoker does food.
        assert_eq!(smelts_to(id("raw_iron"), 1), Some((id("iron_ingot"), 100)));
        assert_eq!(smelts_to(id("cobblestone"), 1), None);
        assert_eq!(smelts_to(id("beef"), 2), Some((id("cooked_beef"), 100)));
        assert_eq!(smelts_to(id("raw_iron"), 2), None);
    }
}
