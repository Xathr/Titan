//! Hoppers: every few ticks each one passes an item on to what it points at,
//! and takes one from the container above it, or an item lying on top.

use std::collections::{HashMap, HashSet};
use std::sync::Mutex;

use crate::blockentity::EMPTY;
use crate::container::item_of;
use crate::drops::{count_of, merged, one_less, with_count, with_count_one};
use crate::state::Shared;
use crate::store::{Side, Store};

type Pos = (i32, i32, i32);

/// Ticks between a hopper's moves, as in the game.
pub const EVERY: i64 = 8;

/// Puts as much of `stack` into `slots` as goes, each in its turn: an empty one takes all of
/// it, one with the same in it as much as fits (`HopperBlockEntity.addItem`). What is left.
fn insert(slots: &mut [Vec<u8>], stack: &[u8]) -> u32 {
    let most = crate::iteminfo::most(&crate::menu::Stack::from_raw(stack));
    let mut left = count_of(stack);
    for slot in slots.iter_mut() {
        if left == 0 {
            break;
        }
        if item_of(slot).is_none() {
            *slot = with_count(stack, left).unwrap_or_else(|| stack.to_vec());
            return 0;
        }
        let more = most.saturating_sub(count_of(slot)).min(left);
        if let Some(joined) = with_count(stack, more).filter(|_| more > 0).and_then(|some| merged(slot, &some)) {
            *slot = joined;
            left -= more;
        }
    }
    left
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

/// When each hopper that has just moved something may do so again.
#[derive(Default)]
pub struct Hoppers {
    next: Mutex<HashMap<Pos, i64>>,
}

/// Whether what lies on a block can fall into a hopper under it: not through a whole block,
/// unless it is a hive.
fn open_above(shared: &Shared, above: Pos) -> bool {
    shared.world.block_at_resident(above.0, above.1, above.2).is_none_or(|s| {
        crate::physics::boxes_of(s) != [[0, 0, 0, 64, 64, 64]] || crate::script::packs::in_tag("block", "does_not_block_hoppers", shared.world.blocks().name_of(s))
    })
}

/// Takes one thing out of the container over a place, or all of one thing lying there (or as
/// much as there is room for, which does not count as a move). Whether it moved something, and
/// whether anything changed.
fn suck_in(shared: &Shared, own: &mut [Vec<u8>], above: Pos, lying: &HashSet<Pos>) -> (bool, bool) {
    if let Some(mut store) = Store::at(shared, above) {
        let took = !store.is_empty() && store.take(|one| insert(own, one) == 0);
        store.save();
        return (took, took);
    }
    let (mut took, mut changed) = (false, false);
    let inside = (above.0, above.1 - 1, above.2);
    if (lying.contains(&above) || lying.contains(&inside)) && open_above(shared, above) {
        // What a plugin would have it leave. (Asked before what lies about is held.)
        let mut left_be = Vec::new();
        if crate::happen::wanted(crate::happen::Of::HopperPick) {
            let mut there = Vec::new();
            for cell in [inside, above] {
                shared.drops.take_part(&shared.players, cell, |id, stack| {
                    there.push((id, stack.to_vec()));
                    count_of(stack)
                });
            }
            left_be.extend(there.into_iter().filter(|(id, stack)| crate::happen::tell(crate::happen::Of::HopperPick, || about![shared.dim, above.0, above.1 - 1, above.2, id, crate::java::looks::item(stack)]).no()).map(|t| t.0));
        }
        for cell in [inside, above] {
            shared.drops.take_part(&shared.players, cell, |id, stack| {
                if took || left_be.contains(&id) {
                    return count_of(stack);
                }
                let left = insert(own, stack);
                took = left == 0;
                changed |= left < count_of(stack);
                left
            });
        }
    }
    (took, changed)
}

/// One tick for every hopper in a loaded chunk, and every hopper minecart.
pub fn tick(shared: &Shared, now: i64) {
    let entities = shared.world.entities();
    let blocks = shared.world.blocks();
    let carts = shared.vehicles.hopper_carts();
    let hoppers: Vec<(Pos, u16)> = {
        let mut next = shared.hoppers.next.lock().unwrap_or_else(|e| e.into_inner());
        next.retain(|_, at| *at > now);
        entities.boxes_of(5).into_iter().filter(|p| !next.contains_key(p)).filter_map(|p| Some((p, shared.world.block_at_resident(p.0, p.1, p.2)?))).filter(|(_, s)| blocks.name_of(*s) == "hopper").collect()
    };
    if carts.is_empty() && hoppers.is_empty() {
        return;
    }
    let lying = shared.drops.cells();
    // A hopper minecart takes in from the container above it and the items lying where it is.
    for (at, store) in carts {
        let _held = entities.hold(&[store]);
        let Some(mut own) = entities.chest(store) else { continue };
        let above = (at.0.floor() as i32, at.1.floor() as i32 + 1, at.2.floor() as i32);
        if suck_in(shared, &mut own, above, &lying).1 {
            entities.set_chest(store, own);
        }
    }
    let mut waits: Vec<(Pos, i64)> = Vec::new();
    for (pos, state) in hoppers {
        // A hopper given a redstone signal is locked: it neither takes nor passes on. One filled
        // this very tick waits its turn.
        if blocks.property(state, "enabled") == Some("false") || waits.iter().any(|w| w.0 == pos) {
            continue;
        }
        let _held = entities.hold(&[pos]);
        let Some(mut own) = entities.chest(pos) else { continue };
        let mut moved = false;
        // Pass one on to what the spout points at.
        if own.iter().any(|s| item_of(s).is_some()) {
            let facing = blocks.property(state, "facing").unwrap_or("down");
            let d = offset(facing);
            let target = (pos.0 + d.0, pos.1 + d.1, pos.2 + d.2);
            if let Some(mut theirs) = Store::at(shared, target) {
                if crate::happen::wanted(crate::happen::Of::Hopper) {
                    let next = own.iter().find_map(|s| with_count_one(s));
                    if crate::happen::tell(crate::happen::Of::Hopper, || about![shared.dim, pos.0, pos.1, pos.2, target.0, target.1, target.2, crate::java::looks::item(&next.unwrap_or_default())]).no() {
                        continue;
                    }
                }
                let was_empty = theirs.is_empty();
                let side = if facing == "down" { Side::Top } else { Side::Flank };
                for slot in own.iter_mut() {
                    let Some(one) = with_count_one(slot) else { continue };
                    if theirs.put(&one, Some(side)) {
                        *slot = one_less(slot).flatten().unwrap_or_else(|| EMPTY.to_vec());
                        moved = true;
                        break;
                    }
                }
                theirs.save();
                // An empty hopper that got something from another waits before it passes it on.
                if moved && was_empty && shared.world.block_at_resident(target.0, target.1, target.2).is_some_and(|s| blocks.name_of(s) == "hopper") {
                    waits.push((target, now + EVERY - 1));
                }
            }
        }
        // Take one from what is above: a container, a chest minecart on a rail there,
        // a furnace's result, or an item lying there.
        let (took, changed) = suck_in(shared, &mut own, (pos.0, pos.1 + 1, pos.2), &lying);
        if moved || changed {
            entities.set_chest(pos, own);
            shared.redstone.changed(pos);
        }
        if moved || took {
            waits.push((pos, now + EVERY));
        }
    }
    shared.hoppers.next.lock().unwrap_or_else(|e| e.into_inner()).extend(waits);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drops::stack_of;

    #[test]
    fn a_hopper_passes_one_on_every_eight_ticks_and_takes_what_lies_on_it() {
        let config = crate::config::Config { world_dir: std::path::PathBuf::new(), world_type: "flat".to_owned(), online_mode: false, ..Default::default() };
        let shared = std::sync::Arc::new(Shared::new(config, Default::default()).unwrap());
        let put = |at: Pos, spec: &str| {
            let state = shared.world.blocks().parse_state(spec).unwrap();
            shared.edit_block(at, state).unwrap();
            crate::building::furnish(&shared, at, state);
        };
        put((3, -50, 3), "chest[facing=north]");
        put((3, -51, 3), "hopper[facing=down,enabled=true]");
        put((3, -52, 3), "hopper[facing=east,enabled=true]");
        put((4, -52, 3), "barrel");
        let kept = shared.world.entities();
        let mut full = vec![EMPTY.to_vec(); 27];
        full[4] = stack_of(1, 10);
        kept.set_chest((3, -50, 3), full);
        let count = |p: Pos| kept.chest(p).unwrap().iter().filter(|s| item_of(s).is_some()).map(|s| crate::drops::count_of(s)).sum::<u32>();
        for t in 1..=20 {
            tick(&shared, t);
        }
        // Taken at 1, 9 and 17; passed on from the second.
        assert_eq!(count((3, -50, 3)), 7);
        assert_eq!(count((3, -50, 3)) + count((3, -51, 3)) + count((3, -52, 3)) + count((4, -52, 3)), 10);
        for t in 21..=200 {
            tick(&shared, t);
        }
        assert_eq!(count((4, -52, 3)), 10);
    }

    #[test]
    fn an_empty_hopper_handed_something_waits_and_one_with_something_does_not() {
        let stone = crate::drops::item_named("stone").unwrap();
        let diamond = crate::drops::item_named("diamond").unwrap();
        for empty in [true, false] {
            let config = crate::config::Config { world_dir: std::path::PathBuf::new(), world_type: "flat".to_owned(), online_mode: false, ..Default::default() };
            let shared = std::sync::Arc::new(Shared::new(config, Default::default()).unwrap());
            let put = |at: Pos, spec: &str| {
                let state = shared.world.blocks().parse_state(spec).unwrap();
                shared.edit_block(at, state).unwrap();
                crate::building::furnish(&shared, at, state);
            };
            put((3, -51, 3), "hopper[facing=east,enabled=true]");
            put((4, -51, 3), "hopper[facing=east,enabled=true]");
            put((5, -51, 3), "barrel");
            let kept = shared.world.entities();
            let mut first = vec![EMPTY.to_vec(); 5];
            first[0] = stack_of(diamond, 1);
            kept.set_chest((3, -51, 3), first);
            if !empty {
                let mut second = vec![EMPTY.to_vec(); 5];
                second[4] = stack_of(stone, 1);
                kept.set_chest((4, -51, 3), second);
            }
            // The first is seen to before the second, which then has the diamond in its first place.
            let there = || item_of(&kept.chest((5, -51, 3)).unwrap()[0]);
            let came = (1..=20).find(|t| {
                tick(&shared, *t);
                there().is_some()
            });
            assert_eq!((came, there()), (Some(if empty { 8 } else { 1 }), Some(diamond)));
        }
    }

    #[test]
    fn it_fills_its_places_in_turn_and_takes_part_of_what_it_cannot_hold() {
        let empty = || EMPTY.to_vec();
        // An empty place comes before a stack of the same further on.
        let mut slots = vec![empty(), stack_of(1, 5)];
        assert_eq!(insert(&mut slots, &stack_of(1, 1)), 0);
        assert_eq!((count_of(&slots[0]), count_of(&slots[1])), (1, 5));
        let mut slots = vec![stack_of(1, 60), stack_of(2, 64), stack_of(1, 63)];
        assert_eq!(insert(&mut slots, &stack_of(1, 10)), 5);
        assert_eq!((count_of(&slots[0]), count_of(&slots[2])), (64, 64));
    }
}
