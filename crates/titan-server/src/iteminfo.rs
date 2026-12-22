//! What items are worth: how much food they give and how many stack together,
//! from the game's own item data (`item_info.txt`).

use std::collections::HashMap;
use std::sync::OnceLock;

/// What eating an item gives.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Food {
    pub nutrition: i32,
    pub saturation: f32,
    /// Can be eaten with a full stomach, like a golden apple.
    pub always: bool,
}

struct Info {
    food: HashMap<i32, Food>,
    stack: HashMap<i32, u32>,
    wear: HashMap<i32, u32>,
    /// What an anvil mends each item with.
    repair: HashMap<i32, Vec<i32>>,
}

fn info() -> &'static Info {
    static INFO: OnceLock<Info> = OnceLock::new();
    INFO.get_or_init(|| {
        let ids: HashMap<&str, i32> = include_str!("../data/items.txt").lines().enumerate().map(|(i, n)| (n, i as i32)).collect();
        let (mut food, mut stack, mut wear, mut repair) = (HashMap::new(), HashMap::new(), HashMap::new(), HashMap::new());
        for line in include_str!("../data/item_info.txt").lines() {
            let p: Vec<&str> = line.split(' ').collect();
            let Some(&id) = p.get(1).and_then(|n| ids.get(n)) else { continue };
            match p.as_slice() {
                ["f", _, n, s, a] => {
                    if let (Ok(nutrition), Ok(saturation)) = (n.parse(), s.parse()) {
                        food.insert(id, Food { nutrition, saturation, always: *a == "1" });
                    }
                }
                ["s", _, size] => {
                    if let Ok(size) = size.parse() {
                        stack.insert(id, size);
                    }
                }
                ["r", _, with] => {
                    repair.insert(id, with.split(',').filter_map(|i| i.parse().ok()).collect());
                }
                ["d", _, uses] => {
                    if let Ok(uses) = uses.parse() {
                        wear.insert(id, uses);
                    }
                }
                _ => {}
            }
        }
        Info { food, stack, wear, repair }
    })
}

/// Whether an anvil can mend `item` with `material`.
pub fn mends(item: i32, material: i32) -> bool {
    info().repair.get(&item).is_some_and(|with| with.contains(&material))
}

pub fn food_of(item: i32) -> Option<Food> {
    info().food.get(&item).copied()
}

/// How many uses a tool has before it breaks, if it wears out.
pub fn durability(item: i32) -> Option<u32> {
    info().wear.get(&item).copied()
}

/// How many of an item fit in one slot.
pub fn max_stack(item: i32) -> u32 {
    info().stack.get(&item).copied().unwrap_or(64)
}

/// Whether an item lying about comes through fire and lava.
pub fn fireproof(name: &str) -> bool {
    name.starts_with("netherite_") || name == "ancient_debris"
}

/// Whether an item lying about comes through explosions.
pub fn blastproof(name: &str) -> bool {
    name == "nether_star"
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(name: &str) -> i32 {
        include_str!("../data/items.txt").lines().position(|n| n == name).unwrap() as i32
    }

    #[test]
    fn food_and_stack_sizes_come_from_the_game() {
        assert_eq!(food_of(id("cooked_beef")), Some(Food { nutrition: 8, saturation: 12.8, always: false }));
        assert!(food_of(id("golden_apple")).is_some_and(|f| f.always));
        assert_eq!(food_of(id("stone")), None);
        assert_eq!((durability(id("diamond_pickaxe")), durability(id("wooden_sword")), durability(id("stone"))), (Some(1561), Some(59), None));
        assert_eq!((max_stack(id("stone")), max_stack(id("ender_pearl")), max_stack(id("diamond_sword"))), (64, 16, 1));
    }
}
