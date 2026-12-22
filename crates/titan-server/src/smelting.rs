//! What burns, and for how long, from the game's own data (`fuel.txt`). What
//! cooks into what is with the other recipes (see [`crate::crafting`]).

use std::collections::HashMap;
use std::sync::OnceLock;

struct Data {
    fuel: HashMap<i32, u32>,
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
        Data { fuel }
    })
}

/// How many ticks an item burns for, if it is fuel.
pub fn burn_time(item: i32) -> Option<u32> {
    data().fuel.get(&item).copied()
}

/// Whether a furnace (0), blast furnace (1) or smoker (2) cooks an item.
pub fn cooks(item: i32, kind: u8) -> bool {
    crate::crafting::table().cook(item, kind).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(name: &str) -> i32 {
        include_str!("../data/items.txt").lines().position(|n| n == name).unwrap() as i32
    }

    /// What it makes, and in how many ticks.
    fn smelts_to(item: i32, kind: u8) -> Option<(i32, u32)> {
        crate::crafting::table().cook(item, kind).map(|r| (r.made.item.unwrap(), r.cook_ticks()))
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
