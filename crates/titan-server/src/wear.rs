//! Tools wearing out. A tool's damage travels in its stack as the `damage`
//! component, next to its name and enchantments; a stack carrying data the
//! server does not read is left alone.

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
    wear_of(shared, stack, amount, None)
}

/// The same for what is in a slot of a player's, which plugins hear of.
pub fn wear_of(shared: &Shared, stack: &[u8], amount: u32, who: Option<(uuid::Uuid, u8)>) -> Wear {
    let stack = crate::menu::Stack::from_raw(stack);
    if stack.is_empty() || !crate::enchant::understood(&stack) {
        return Wear::Same;
    }
    let Some(max) = crate::iteminfo::uses(&stack) else { return Wear::Same };
    let used = crate::powers::of_item(shared, &stack, "item_damage", f64::from(amount), None).max(0.0) as u32;
    let used = match who {
        Some((who, key)) if used > 0 => crate::happen::tell(crate::happen::Of::ItemDamage, || about![who, key, used, crate::java::looks::item(&stack.to_raw())]).number(used).unwrap_or(0),
        _ => used,
    };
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
        wear_of(shared, &was, by as u32, Some((who, key)))
    } else {
        let stack = crate::menu::Stack::from_raw(&was);
        Wear::Worn(crate::enchant::with_damage(&stack, crate::enchant::damage(&stack).saturating_sub(by.unsigned_abs())).to_raw())
    };
    match &done {
        Wear::Same => {}
        Wear::Worn(stack) => shared.players.set_worn(who, key, stack),
        Wear::Broken => {
            crate::happen::tell(crate::happen::Of::ItemBreak, || about![who, key, crate::java::looks::item(&was)]);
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
            // (Only now: their games look at what is there for the sound and the bits of it.)
            shared.players.set_worn(who, key, &[0]);
        }
    }
    done
}

/// How many uses a block break costs what is in hand: weapons take two, tools one.
pub fn cost_of_breaking(stack: &crate::menu::Stack) -> u32 {
    cost(stack, "tool", "damage_per_block")
}

/// What hitting something costs what is in hand: weapons one, tools two.
pub fn cost_of_hitting(stack: &crate::menu::Stack) -> u32 {
    cost(stack, "weapon", "item_damage_per_attack")
}

fn cost(stack: &crate::menu::Stack, what: &str, each: &str) -> u32 {
    crate::uses::says(stack, what).map_or(0, |t| t.get(each).and_then(crate::script::snbt::number).map_or(1, |n| n as u32))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drops::{item_named, stack_of};
    use crate::menu::Stack;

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
        assert_eq!((cost_of_breaking(&Stack::new(item_named("iron_sword").unwrap(), 1)), cost_of_breaking(&Stack::new(item_named("iron_pickaxe").unwrap(), 1)), cost_of_breaking(&Stack::new(item_named("dirt").unwrap(), 1))), (2, 1, 0));
        assert_eq!((cost_of_hitting(&Stack::new(item_named("iron_sword").unwrap(), 1)), cost_of_hitting(&Stack::new(item_named("iron_axe").unwrap(), 1)), cost_of_hitting(&Stack::new(item_named("stick").unwrap(), 1))), (1, 2, 0));
    }
}
