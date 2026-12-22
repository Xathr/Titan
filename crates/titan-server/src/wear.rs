//! Tools wearing out. A tool's damage travels in its stack as the `damage`
//! component, next to its name and enchantments; a stack carrying data the
//! server does not read is left alone.

use crate::iteminfo::durability;
use crate::state::Shared;

/// What using a tool did to it.
#[derive(Debug, PartialEq, Eq)]
pub enum Wear {
    /// Not something that wears out (or carries data the server leaves alone).
    Same,
    /// The tool, a little more worn.
    Worn(Vec<u8>),
    /// That was its last use.
    Broken,
}

/// Wears a stack by `amount` uses, less those its enchantments (unbreaking) spare it.
pub fn wear(shared: &Shared, stack: &[u8], amount: u32) -> Wear {
    let stack = crate::menu::Stack::from_raw(stack);
    if stack.is_empty() || !crate::enchant::understood(&stack) {
        return Wear::Same;
    }
    let Some(max) = durability(stack.item) else { return Wear::Same };
    let used = crate::powers::of_item(shared, &stack, "item_damage", f64::from(amount), None).max(0.0) as u32;
    if used == 0 {
        return Wear::Same;
    }
    let damage = crate::enchant::damage(&stack) + used;
    if damage >= max {
        return Wear::Broken;
    }
    Wear::Worn(crate::enchant::with_damage(&stack, damage).to_raw())
}

/// Wears what is in one of a player's slots (or mends it, for less than nothing), and shows them
/// the result; if it breaks, everyone sees that. Nothing wears in creative.
pub fn change(shared: &Shared, who: uuid::Uuid, key: u8, by: i32) -> Wear {
    use titan_protocol::packets::play::EntityEvent;
    if by == 0 || shared.players.in_creative(who) {
        return Wear::Same;
    }
    let Some(was) = shared.players.slot_of(who, key) else { return Wear::Same };
    let done = if by > 0 {
        wear(shared, &was, by as u32)
    } else {
        let stack = crate::menu::Stack::from_raw(&was);
        Wear::Worn(crate::enchant::with_damage(&stack, crate::enchant::damage(&stack).saturating_sub(by.unsigned_abs())).to_raw())
    };
    match &done {
        Wear::Same => {}
        Wear::Worn(stack) => shared.players.set_worn(who, key, stack),
        Wear::Broken => {
            shared.players.set_worn(who, key, &[0]);
            shared.statistics.item(who, crate::statistics::kind::BROKEN, crate::container::item_of(&was), 1);
            // Which thing broke: the one in hand, the off hand's, or a piece of armour.
            let event = match key {
                5..=8 => 44 + key,
                45 => 48,
                _ => 47,
            };
            if let Some(entity_id) = shared.players.entity_id_of(who) {
                shared.players.broadcast(crate::players::frame(&EntityEvent { entity_id, event }));
            }
        }
    }
    done
}

/// How many uses a block break costs the tool in hand: weapons take two, tools one.
pub fn cost_of_breaking(item_name: &str) -> u32 {
    if item_name.ends_with("_sword") || matches!(item_name, "trident" | "mace") {
        2
    } else if ["_pickaxe", "_axe", "_shovel", "_hoe"].iter().any(|t| item_name.ends_with(t)) || item_name == "shears" {
        1
    } else {
        0
    }
}

/// What hitting something costs the tool in hand: weapons one, tools two.
pub fn cost_of_hitting(item_name: &str) -> u32 {
    if item_name.ends_with("_sword") || item_name.ends_with("_spear") || matches!(item_name, "trident" | "mace") {
        1
    } else if ["_pickaxe", "_axe", "_shovel", "_hoe"].iter().any(|t| item_name.ends_with(t)) {
        2
    } else {
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drops::{item_named, stack_of};

    fn varint(out: &mut Vec<u8>, mut v: u32) {
        while v >= 0x80 {
            out.push((v & 0x7F) as u8 | 0x80);
            v >>= 7;
        }
        out.push(v as u8);
    }

    #[test]
    fn a_new_tool_gains_damage_and_breaks_on_its_last_use() {
        let shared = crate::script::tests::flat(None);
        let sword = item_named("wooden_sword").unwrap(); // 59 uses
        let Wear::Worn(first) = wear(&shared, &stack_of(sword, 1), 1) else { panic!("worn") };
        let expected = |damage: u8| {
            let mut v = vec![1];
            varint(&mut v, sword as u32);
            v.extend_from_slice(&[1, 0, 3, damage]);
            v
        };
        assert_eq!(first, expected(1));
        let Wear::Worn(second) = wear(&shared, &first, 2) else { panic!("worn") };
        assert_eq!(second, expected(3));
        let mut tool = second;
        let mut uses = 3;
        loop {
            match wear(&shared, &tool, 1) {
                Wear::Worn(next) => {
                    tool = next;
                    uses += 1;
                }
                Wear::Broken => break,
                Wear::Same => panic!("still wearing"),
            }
        }
        assert_eq!(uses, 58, "damage 58 is the last point before it breaks at 59");
    }

    #[test]
    fn other_items_and_stacks_with_extra_data_are_left_alone() {
        let shared = crate::script::tests::flat(None);
        assert_eq!(wear(&shared, &stack_of(item_named("stone").unwrap(), 5), 1), Wear::Same);
        let pick = item_named("diamond_pickaxe").unwrap();
        let mut odd = vec![1];
        varint(&mut odd, pick as u32);
        odd.extend_from_slice(&[1, 0, 23, 1, 2]);
        assert_eq!(wear(&shared, &odd, 1), Wear::Same, "data the server does not read is left alone");
        assert_eq!(wear(&shared, &[0], 1), Wear::Same);
    }

    #[test]
    fn an_enchanted_tool_wears_and_unbreaking_spares_it() {
        let shared = crate::script::tests::flat(None);
        let pick = crate::menu::Stack::new(item_named("diamond_pickaxe").unwrap(), 1);
        let plain = crate::enchant::apply(&pick, &[(crate::enchant::named("efficiency").unwrap().id, 2)]);
        let Wear::Worn(worn) = wear(&shared, &plain.to_raw(), 1) else { panic!("worn") };
        let worn = crate::menu::Stack::from_raw(&worn);
        assert_eq!((crate::enchant::damage(&worn), crate::enchant::level(&worn, "efficiency")), (1, 2));
        let tough = crate::enchant::apply(&pick, &[(crate::enchant::named("unbreaking").unwrap().id, 3)]);
        let mut raw = tough.to_raw();
        for _ in 0..400 {
            if let Wear::Worn(next) = wear(&shared, &raw, 1) {
                raw = next;
            }
        }
        let damage = crate::enchant::damage(&crate::menu::Stack::from_raw(&raw));
        assert!((50..=160).contains(&damage), "about a quarter of 400 uses wear it: {damage}");
    }

    #[test]
    fn costs_follow_the_kind_of_tool() {
        assert_eq!((cost_of_breaking("iron_sword"), cost_of_breaking("iron_pickaxe"), cost_of_breaking("dirt")), (2, 1, 0));
        assert_eq!((cost_of_hitting("iron_sword"), cost_of_hitting("iron_axe"), cost_of_hitting("stick")), (1, 2, 0));
    }
}
