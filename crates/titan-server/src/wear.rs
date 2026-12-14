//! Tools wearing out. A tool's damage travels in its stack as the `damage`
//! component; only stacks that carry nothing else are worn, since the server
//! does not read other components.

use crate::container::item_of;
use crate::iteminfo::durability;

/// The `minecraft:damage` data component type.
const DAMAGE: u32 = 3;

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

fn varint(out: &mut Vec<u8>, mut v: u32) {
    while v >= 0x80 {
        out.push((v & 0x7F) as u8 | 0x80);
        v >>= 7;
    }
    out.push(v as u8);
}

fn read_varint(bytes: &[u8]) -> Option<(u32, usize)> {
    let (mut value, mut at) = (0u32, 0);
    loop {
        let b = *bytes.get(at)?;
        value |= u32::from(b & 0x7F) << (7 * at);
        at += 1;
        if b & 0x80 == 0 {
            return Some((value, at));
        }
        if at > 4 {
            return None;
        }
    }
}

/// Wears a stack by `amount` uses.
pub fn wear(stack: &[u8], amount: u32) -> Wear {
    let (Some(item), Some((count, a))) = (item_of(stack), read_varint(stack)) else { return Wear::Same };
    let Some(max) = durability(item) else { return Wear::Same };
    let Some((_, b)) = read_varint(&stack[a..]) else { return Wear::Same };
    let patch = &stack[a + b..];
    let before = match patch {
        [0, 0] => 0,
        [1, 0, tag, rest @ ..] if u32::from(*tag) == DAMAGE => match read_varint(rest) {
            Some((damage, used)) if used == rest.len() => damage,
            _ => return Wear::Same,
        },
        _ => return Wear::Same,
    };
    let damage = before + amount;
    if damage >= max {
        return Wear::Broken;
    }
    let mut out = Vec::new();
    varint(&mut out, count);
    varint(&mut out, item as u32);
    out.extend_from_slice(&[1, 0, DAMAGE as u8]);
    varint(&mut out, damage);
    Wear::Worn(out)
}

/// How many uses a block break costs the tool in hand: swords take two, other tools one.
pub fn cost_of_breaking(item_name: &str) -> u32 {
    if item_name.ends_with("_sword") {
        2
    } else if ["_pickaxe", "_axe", "_shovel", "_hoe"].iter().any(|t| item_name.ends_with(t)) || item_name == "shears" {
        1
    } else {
        0
    }
}

/// What hitting something costs the tool in hand: swords one, other tools two.
pub fn cost_of_hitting(item_name: &str) -> u32 {
    if item_name.ends_with("_sword") {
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

    #[test]
    fn a_new_tool_gains_damage_and_breaks_on_its_last_use() {
        let sword = item_named("wooden_sword").unwrap(); // 59 uses
        let Wear::Worn(first) = wear(&stack_of(sword, 1), 1) else { panic!("worn") };
        let expected = |damage: u8| {
            let mut v = vec![1];
            varint(&mut v, sword as u32);
            v.extend_from_slice(&[1, 0, 3, damage]);
            v
        };
        assert_eq!(first, expected(1));
        let Wear::Worn(second) = wear(&first, 2) else { panic!("worn") };
        assert_eq!(second, expected(3));
        let mut tool = second;
        let mut uses = 3;
        loop {
            match wear(&tool, 1) {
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
        assert_eq!(wear(&stack_of(item_named("stone").unwrap(), 5), 1), Wear::Same);
        let pick = item_named("diamond_pickaxe").unwrap();
        let mut odd = vec![1];
        varint(&mut odd, pick as u32);
        odd.extend_from_slice(&[1, 0, 9, 1, 2]);
        assert_eq!(wear(&odd, 1), Wear::Same, "an enchantment or name is not understood");
        assert_eq!(wear(&[0], 1), Wear::Same);
    }

    #[test]
    fn costs_follow_the_kind_of_tool() {
        assert_eq!((cost_of_breaking("iron_sword"), cost_of_breaking("iron_pickaxe"), cost_of_breaking("dirt")), (2, 1, 0));
        assert_eq!((cost_of_hitting("iron_sword"), cost_of_hitting("iron_axe"), cost_of_hitting("stick")), (1, 2, 0));
    }
}
