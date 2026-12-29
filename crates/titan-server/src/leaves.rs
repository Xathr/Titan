//! Leaves that lose their tree wither away. When a log goes, the leaves
//! around it that no longer reach any log (through other leaves, within six
//! blocks) are marked, and each disappears a little later, dropping what
//! leaves drop.

use std::collections::{HashSet, VecDeque};

use crate::state::Shared;

type Pos = (i32, i32, i32);

/// A leaf that will go: when, and where it is.
pub type Decaying = (i64, Pos);

/// How far a leaf may be from a log, counted through leaves.
const REACH: i32 = 6;

pub fn is_log(name: &str) -> bool {
    name.ends_with("_log")
        || name.ends_with("_wood")
        || name.ends_with("_stem")
        || name.ends_with("_hyphae")
        || name == "mangrove_roots"
}

/// A log at `pos` was removed: marks the leaves it leaves stranded.
pub fn log_removed(shared: &Shared, pos: Pos) {
    let blocks = shared.world.blocks();
    // Far enough that every log a nearby leaf could hang on is seen.
    let span = REACH * 2;
    let (mut leaves, mut logs) = (HashSet::new(), Vec::new());
    for dx in -span..=span {
        for dz in -span..=span {
            let (x, z) = (pos.0 + dx, pos.2 + dz);
            if !shared.world.is_resident(x >> 4, z >> 4) {
                continue;
            }
            for dy in -span..=span {
                let Some(state) = shared.world.block_at(x, pos.1 + dy, z) else { continue };
                if blocks.is_air(state) {
                    continue;
                }
                let name = blocks.name_of(state);
                if is_log(name) {
                    logs.push((x, pos.1 + dy, z));
                } else if name.ends_with("_leaves") {
                    // Leaves a player put down stay for good.
                    let kept = blocks.property(state, "persistent") == Some("true");
                    if !kept {
                        leaves.insert((x, pos.1 + dy, z));
                    }
                }
            }
        }
    }
    // Outwards from every log, through leaves, as far as leaves reach.
    let mut held: HashSet<Pos> = HashSet::new();
    let mut queue: VecDeque<(Pos, i32)> = logs.into_iter().map(|p| (p, 0)).collect();
    while let Some((p, distance)) = queue.pop_front() {
        if distance >= REACH {
            continue;
        }
        for d in [(1, 0, 0), (-1, 0, 0), (0, 1, 0), (0, -1, 0), (0, 0, 1), (0, 0, -1)] {
            let next = (p.0 + d.0, p.1 + d.1, p.2 + d.2);
            if leaves.contains(&next) && held.insert(next) {
                queue.push_back((next, distance + 1));
            }
        }
    }
    // Only the leaves near the lost log are judged: those further out may hang on a log outside the area looked at.
    let now = shared.world_ticks();
    let mut decaying = shared.decaying.lock().unwrap_or_else(|e| e.into_inner());
    for leaf in leaves.difference(&held) {
        let inside = (leaf.0 - pos.0).abs().max((leaf.1 - pos.1).abs()).max((leaf.2 - pos.2).abs()) <= span - REACH;
        if inside {
            // A few at a time over the next ten seconds or so, not all at once.
            let wait = 20 + (shared.drops.roll() * 200.0) as i64;
            decaying.push((now + wait, *leaf));
        }
    }
}

/// Removes the leaves whose time has come.
pub fn tick(shared: &Shared, now: i64) {
    let due: Vec<Pos> = {
        let mut decaying = shared.decaying.lock().unwrap_or_else(|e| e.into_inner());
        if decaying.is_empty() {
            return;
        }
        let (done, still): (Vec<_>, Vec<_>) = decaying.drain(..).partition(|d| d.0 <= now);
        *decaying = still;
        done.into_iter().map(|d| d.1).collect()
    };
    let blocks = shared.world.blocks();
    for pos in due {
        if !shared.world.is_resident(pos.0 >> 4, pos.2 >> 4) {
            continue;
        }
        let Some(state) = shared.world.block_at(pos.0, pos.1, pos.2) else { continue };
        let name = blocks.name_of(state);
        if !name.ends_with("_leaves") {
            continue;
        }
        if !crate::java::heard::decays(shared, pos) && shared.take_block(pos).is_ok() {
            crate::building::let_fall(shared, pos, state);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn logs_are_told_from_other_wood() {
        assert!(is_log("oak_log") && is_log("stripped_birch_log") && is_log("spruce_wood") && is_log("mangrove_roots"));
        assert!(is_log("crimson_stem") && is_log("stripped_crimson_stem") && is_log("crimson_hyphae") && is_log("stripped_warped_hyphae"));
        assert!(!is_log("oak_planks") && !is_log("oak_leaves") && !is_log("stone"));
    }

    #[test]
    fn nether_stems_hold_leaves_when_a_log_is_removed() {
        let shared = crate::script::tests::flat(None);
        let blocks = shared.world.blocks();
        let put = |p: Pos, name: &str| shared.edit_block(p, blocks.parse_state(name).unwrap()).unwrap();
        put((0, -59, 0), "crimson_stem");
        put((0, -60, 0), "oak_leaves[persistent=false]");
        put((3, -60, 0), "oak_log");
        shared.edit_block((3, -60, 0), 0).unwrap();
        assert!(shared.decaying.lock().unwrap().is_empty(), "the stem still holds the leaf");
    }
}
