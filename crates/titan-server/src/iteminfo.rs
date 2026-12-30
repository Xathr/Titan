//! What items are worth: how much food they give and how many stack together,
//! from the game's own item data (`item_info.txt`).

use std::collections::HashMap;
use std::sync::OnceLock;

use crate::menu::Stack;
use crate::nbt::Tag;
use crate::script::snbt::number;

/// What eating an item gives.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Food {
    pub nutrition: i32,
    pub saturation: f32,
    /// Can be eaten with a full stomach, like a golden apple.
    pub always: bool,
}

/// What some items have of a component from the start: what it is (as JSON, `%` for the item's
/// own name), and the items, as runs of their numbers.
struct Usual {
    what: &'static str,
    items: Vec<(u16, u16)>,
    read: OnceLock<Option<Tag>>,
}

/// All of them by the component's name, as the game's own report of its items has them
/// (`item_defaults.txt`).
fn usual(item: i32, name: &str) -> Option<&'static Usual> {
    static USUAL: OnceLock<HashMap<&'static str, Vec<Usual>>> = OnceLock::new();
    let all = USUAL.get_or_init(|| {
        let run = |r: &str| {
            let (a, b) = r.split_once('-').unwrap_or((r, r));
            Some((a.parse().ok()?, b.parse().ok()?))
        };
        let mut all: HashMap<&'static str, Vec<Usual>> = HashMap::new();
        for line in include_str!("../data/item_defaults.txt").lines() {
            let mut p = line.splitn(3, '\t');
            let (Some(items), Some(name), Some(what)) = (p.next(), p.next(), p.next()) else { continue };
            all.entry(name).or_default().push(Usual { what, items: items.split(',').filter_map(run).collect(), read: OnceLock::new() });
        }
        all
    });
    let of = u16::try_from(item).ok()?;
    all.get(name)?.iter().find(|u| u.items.iter().any(|(a, b)| (*a..=*b).contains(&of)))
}

/// What every item of a kind has of a component to begin with.
pub fn born_with(item: i32, name: &str) -> Option<Tag> {
    let read = |text: &str| serde_json::from_str(text).ok().map(|v| crate::script::packs::from_json(&v));
    let found = usual(item, name)?;
    if found.what.contains('%') {
        return read(&found.what.replace('%', crate::drops::item_name(item)?));
    }
    found.read.get_or_init(|| read(found.what)).clone()
}

/// What a stack has of a component: its own, or else what all of its kind have.
pub fn component(stack: &Stack, name: &str) -> Option<Tag> {
    let name = name.trim_start_matches("minecraft:");
    crate::components::own(&stack.data, name).unwrap_or_else(|| born_with(stack.item, name))
}

/// Whether a stack has a component at all.
pub fn has(stack: &Stack, name: &str) -> bool {
    match crate::components::own(&stack.data, name) {
        Some(own) => own.is_some(),
        None => !stack.is_empty() && usual(stack.item, name).is_some(),
    }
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

/// What eating a stack gives, by its own data where it has any.
pub fn food(stack: &Stack) -> Option<Food> {
    if stack.is_empty() {
        return None;
    }
    let Some(own) = crate::components::own(&stack.data, "food") else { return food_of(stack.item) };
    let own = own?;
    let n = |key: &str| own.get(key).and_then(number);
    Some(Food { nutrition: n("nutrition")? as i32, saturation: n("saturation")? as f32, always: n("can_always_eat").is_some_and(|a| a != 0.0) })
}

/// How many uses a stack has before it breaks, if it wears out.
pub fn uses(stack: &Stack) -> Option<u32> {
    use crate::components::own;
    if stack.is_empty() {
        return None;
    }
    let usual = durability(stack.item);
    let most = match own(&stack.data, "max_damage") {
        Some(own) => own.as_ref().and_then(number).map(|n| n as u32),
        None => usual,
    }?;
    let wears = own(&stack.data, "damage").map_or(usual.is_some(), |d| d.is_some());
    (wears && !own(&stack.data, "unbreakable").is_some_and(|u| u.is_some())).then_some(most)
}

/// How many of a stack fit in one slot.
pub fn most(stack: &Stack) -> u32 {
    match crate::components::own(&stack.data, "max_stack_size") {
        Some(own) => own.as_ref().and_then(number).map_or(1, |n| (n as u32).clamp(1, 99)),
        None => max_stack(stack.item),
    }
}

/// Whether an anvil can mend a stack with another.
pub fn mended_by(stack: &Stack, with: &Stack) -> bool {
    match crate::components::own(&stack.data, "repairable") {
        Some(own) => own.is_some_and(|t| t.get("items").is_some_and(|set| crate::uses::among(set, "item", crate::drops::item_name(with.item).unwrap_or("")))),
        None => mends(stack.item, with.item),
    }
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
