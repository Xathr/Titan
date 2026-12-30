//! What burns, and for how long and how fast, by what an item says (`cooking_fuel`). What
//! cooks into what is with the other recipes (see [`crate::crafting`]).

use serde_json::Value;

use crate::menu::Stack;
use crate::script::loot::{Case, number};
use crate::script::packs::{to_json, usual_number};

/// How many ticks a kind of item burns for in a furnace, if it is fuel.
pub fn burn_time(item: i32) -> Option<u32> {
    let time = crate::iteminfo::born_with(item, "cooking_fuel")?;
    let time = usual_number(true, crate::script::bare(time.get("burn_time")?.as_str()?))?;
    // (`left` is for a furnace; blast furnaces and smokers have it halved.)
    time["left"].as_u64().map(|t| t as u32)
}

/// Whether a stack is fuel at all.
pub fn is_fuel(stack: &Stack) -> bool {
    crate::iteminfo::has(stack, "cooking_fuel")
}

/// How long a stack burns, and how many times as fast things cook over it.
pub fn fuel(stack: &Stack, case: &Case<'_>) -> (u32, f32) {
    let Some(says) = crate::iteminfo::component(stack, "cooking_fuel") else { return (0, 1.0) };
    let of = |key: &str| says.get(key).map_or(Value::Null, to_json);
    let speed = of("speed_multiplier");
    (number(&of("burn_time"), case, true).max(0.0) as u32, if speed.is_null() { 1.0 } else { number(&speed, case, false) as f32 })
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
