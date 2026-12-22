//! Hoppers: every few ticks each one passes an item on to what it points at,
//! and takes one from the container above it, or an item lying on top.

use crate::blockentity::EMPTY;
use crate::container::item_of;
use crate::drops::{merged, one_less, with_count_one};
use crate::state::Shared;

type Pos = (i32, i32, i32);

/// Ticks between a hopper's moves, as in the game.
pub const EVERY: i64 = 8;

/// Puts `stack` into the first slot of `slots` that takes it whole. True if it went in.
fn insert(slots: &mut [Vec<u8>], stack: &[u8]) -> bool {
    // Onto a stack of the same thing first, then into an empty slot.
    for slot in slots.iter_mut() {
        if item_of(slot).is_some() {
            if let Some(joined) = merged(slot, stack) {
                *slot = joined;
                return true;
            }
        }
    }
    match slots.iter_mut().find(|s| item_of(s).is_none()) {
        Some(slot) => {
            *slot = stack.to_vec();
            true
        }
        None => false,
    }
}

/// Puts `stack` into a container's slots, as a hopper or dropper does. True if it went in.
pub fn put(slots: &mut [Vec<u8>], stack: &[u8]) -> bool {
    insert(slots, stack)
}

/// Moves one item from `from` into `into`. True if one moved.
fn move_one(from: &mut [Vec<u8>], into: &mut [Vec<u8>]) -> bool {
    move_where(from, into, |_| true)
}

/// As [`move_one`], but only of what `takes` says yes to.
fn move_where(from: &mut [Vec<u8>], into: &mut [Vec<u8>], takes: impl Fn(&[u8]) -> bool) -> bool {
    for slot in from.iter_mut() {
        let Some(one) = with_count_one(slot).filter(|one| takes(one)) else { continue };
        if insert(into, &one) {
            *slot = one_less(slot).flatten().unwrap_or_else(|| EMPTY.to_vec());
            return true;
        }
    }
    false
}

fn offset(facing: &str) -> Pos {
    match facing {
        "north" => (0, 0, -1),
        "south" => (0, 0, 1),
        "west" => (-1, 0, 0),
        "east" => (1, 0, 0),
        _ => (0, -1, 0),
    }
}

/// One round for every hopper in a loaded chunk, and every hopper minecart.
pub fn tick(shared: &Shared) {
    let entities = shared.world.entities();
    // A hopper minecart takes in from the container above it and the items lying where it is.
    for (at, store) in shared.vehicles.hopper_carts() {
        let Some(mut own) = entities.chest(store) else { continue };
        let before = own.clone();
        let cell = (at.0.floor() as i32, at.1.floor() as i32, at.2.floor() as i32);
        let above = (cell.0, cell.1 + 1, cell.2);
        if let Some(mut theirs) = entities.chest(above) {
            if move_one(&mut theirs, &mut own) {
                crate::blockuse::store_changed(shared, above, theirs);
            }
        } else {
            shared.drops.take_into(&shared.players, cell, |stack| insert(&mut own, stack));
        }
        if own != before {
            entities.set_chest(store, own);
        }
    }
    for pos in entities.boxes_of(5) {
        if !shared.world.is_resident(pos.0 >> 4, pos.2 >> 4) {
            continue;
        }
        let blocks = shared.world.blocks();
        let Some(state) = shared.world.block_at(pos.0, pos.1, pos.2) else { continue };
        let Some(def) = blocks.def_of(state).filter(|d| d.name == "hopper") else { continue };
        // A hopper given a redstone signal is locked: it neither takes nor passes on.
        if def.get(state, "enabled") == Some("false") {
            continue;
        }
        let Some(mut own) = entities.chest(pos) else { continue };
        let before = own.clone();

        // Pass one on to what the spout points at.
        let facing = def.get(state, "facing").unwrap_or("down");
        let d = offset(facing);
        let target = (pos.0 + d.0, pos.1 + d.1, pos.2 + d.2);
        // (Or a chest minecart or boat there.)
        let target = shared.vehicles.store_at(target).unwrap_or(target);
        if own.iter().any(|s| item_of(s).is_some()) {
            if let Some(mut theirs) = entities.chest(target) {
                if move_where(&mut own, &mut theirs, |one| crate::blockuse::takes(shared, target, one)) {
                    crate::blockuse::store_changed(shared, target, theirs);
                }
            } else if let Some(mut furnace) = entities.furnace(target) {
                // From above into what cooks; from the side into the fuel.
                let slot = if facing == "down" { 0 } else { 1 };
                let fits = |stack: &[u8]| slot == 0 || item_of(stack).is_some_and(|i| crate::smelting::burn_time(i).is_some());
                let source = own.iter_mut().find(|s| with_count_one(s).is_some_and(|one| fits(&one)));
                if let Some(source) = source {
                    if let Some(one) = with_count_one(source) {
                        if insert(&mut furnace.items[slot..=slot], &one) {
                            *source = one_less(source).flatten().unwrap_or_else(|| EMPTY.to_vec());
                            entities.set_furnace_items(target, furnace.items);
                        }
                    }
                }
            }
        }

        // Take one from what is above: a container, a chest minecart on a rail there,
        // a furnace's result, or an item lying there.
        let above = (pos.0, pos.1 + 1, pos.2);
        let above = shared.vehicles.store_at(above).unwrap_or(above);
        if let Some(mut theirs) = entities.chest(above) {
            if move_one(&mut theirs, &mut own) {
                crate::blockuse::store_changed(shared, above, theirs);
            }
        } else if let Some(mut furnace) = entities.furnace(above) {
            if move_one(&mut furnace.items[2..=2], &mut own) {
                entities.set_furnace_items(above, furnace.items);
            }
        } else {
            shared.drops.take_into(&shared.players, above, |stack| insert(&mut own, stack));
        }
        if own != before {
            entities.set_chest(pos, own);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drops::stack_of;

    #[test]
    fn items_move_one_at_a_time_onto_like_stacks_first() {
        let mut from = vec![stack_of(1, 3), EMPTY.to_vec()];
        let mut into = vec![EMPTY.to_vec(), stack_of(1, 5)];
        assert!(move_one(&mut from, &mut into));
        assert_eq!((from[0].clone(), into[1].clone(), item_of(&into[0])), (stack_of(1, 2), stack_of(1, 6), None));
        // A full container takes nothing.
        let mut full = vec![stack_of(2, 64)];
        assert!(!move_one(&mut from, &mut full));
        assert_eq!(from[0], stack_of(1, 2));
        // The last one leaves the slot empty.
        let mut last = vec![stack_of(1, 1)];
        assert!(move_one(&mut last, &mut into));
        assert_eq!(item_of(&last[0]), None);
    }
}
