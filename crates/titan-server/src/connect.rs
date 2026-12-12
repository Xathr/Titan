//! Fences, panes, iron bars and walls join the blocks next to them.
//!
//! The server has no per-face shape data, so "something to join" is
//! approximated: a block of the same family, a gate (for fences and walls), a
//! glass block, or any fully opaque block.

use crate::blockdef::BlockDef;
use crate::state::Shared;
use crate::world::WorldBlocks;

#[derive(PartialEq, Eq, Clone, Copy)]
enum Kind {
    Fence { nether: bool },
    Pane,
    Wall,
}

fn kind(def: &BlockDef) -> Option<Kind> {
    let n = def.name.as_str();
    let four = ["north", "east", "south", "west"].iter().all(|p| def.has(p));
    if !four {
        None
    } else if n.ends_with("fence") {
        Some(Kind::Fence { nether: n.contains("nether") })
    } else if n.ends_with("_pane") || n.ends_with("bars") {
        Some(Kind::Pane)
    } else if n.ends_with("_wall") {
        Some(Kind::Wall)
    } else {
        None
    }
}

fn joins(blocks: &WorldBlocks, me: Kind, other: Option<u16>) -> bool {
    let Some(state) = other else { return false };
    if let Some(def) = blocks.def_of(state) {
        let name = def.name.as_str();
        if let Some(k) = kind(def) {
            return match (me, k) {
                (Kind::Fence { nether: a }, Kind::Fence { nether: b }) => a == b,
                (Kind::Fence { .. }, _) | (_, Kind::Fence { .. }) => false,
                _ => true,
            };
        }
        if name.ends_with("fence_gate") {
            return !matches!(me, Kind::Pane);
        }
        if name.contains("glass") {
            return true;
        }
    }
    blocks.dampening(state) >= 15 && !blocks.is_air(state)
}

/// The state `state` should have given what is north, east, south and west of it.
pub fn desired(blocks: &WorldBlocks, state: u16, around: [Option<u16>; 4]) -> u16 {
    let Some(def) = blocks.def_of(state) else { return state };
    let Some(me) = kind(def) else { return state };
    let names = ["north", "east", "south", "west"];
    let on: Vec<bool> = around.iter().map(|o| joins(blocks, me, *o)).collect();
    let mut changes: Vec<(&str, &str)> = Vec::new();
    for (i, name) in names.iter().enumerate() {
        let value = match (me, on[i]) {
            (Kind::Wall, true) => "low",
            (Kind::Wall, false) => "none",
            (_, true) => "true",
            (_, false) => "false",
        };
        changes.push((name, value));
    }
    if me == Kind::Wall {
        let straight = (on[0] && on[2] && !on[1] && !on[3]) || (on[1] && on[3] && !on[0] && !on[2]);
        changes.push(("up", if straight { "false" } else { "true" }));
    }
    def.with(state, &changes)
}

const AROUND: [(i32, i32); 4] = [(0, -1), (1, 0), (0, 1), (-1, 0)];

/// Re-evaluates the block at `pos` and the four beside it after a change.
pub fn refresh(shared: &Shared, pos: (i32, i32, i32)) {
    let (x, y, z) = pos;
    let cells = std::iter::once((0, 0)).chain(AROUND);
    for (dx, dz) in cells {
        let (px, pz) = (x + dx, z + dz);
        let Some(state) = shared.world.block_at(px, y, pz) else { continue };
        let around = AROUND.map(|(ax, az)| shared.world.block_at(px + ax, y, pz + az));
        let wanted = desired(shared.world.blocks(), state, around);
        if wanted != state {
            let _ = shared.edit_block((px, y, pz), wanted);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(b: &WorldBlocks, name: &str) -> u16 {
        b.def_named(name).unwrap().default_state()
    }

    fn get(b: &WorldBlocks, s: u16, p: &str) -> String {
        b.def_of(s).unwrap().get(s, p).unwrap().to_owned()
    }

    #[test]
    fn fences_join_fences_gates_and_solid_blocks() {
        let b = WorldBlocks::load();
        let fence = state(&b, "oak_fence");
        let s = desired(&b, fence, [Some(fence), Some(1), None, Some(state(&b, "oak_fence_gate"))]);
        assert_eq!(
            ["north", "east", "south", "west"].map(|p| get(&b, s, p)),
            ["true", "true", "false", "true"]
        );
        let nether = state(&b, "nether_brick_fence");
        let s = desired(&b, fence, [Some(nether), None, None, None]);
        assert_eq!(get(&b, s, "north"), "false", "wood and nether brick fences do not join");
    }

    #[test]
    fn panes_join_glass_but_not_gates() {
        let b = WorldBlocks::load();
        let pane = state(&b, "glass_pane");
        let s = desired(&b, pane, [Some(state(&b, "glass_pane")), Some(state(&b, "glass")), Some(state(&b, "oak_fence_gate")), None]);
        assert_eq!(["north", "east", "south"].map(|p| get(&b, s, p)), ["true", "true", "false"]);
    }

    #[test]
    fn walls_get_a_post_unless_straight() {
        let b = WorldBlocks::load();
        let wall = state(&b, "cobblestone_wall");
        let line = desired(&b, wall, [Some(wall), None, Some(wall), None]);
        assert_eq!((get(&b, line, "north"), get(&b, line, "up")), ("low".to_owned(), "false".to_owned()));
        let corner = desired(&b, wall, [Some(wall), Some(wall), None, None]);
        assert_eq!(get(&b, corner, "up"), "true");
        let alone = desired(&b, wall, [None; 4]);
        assert_eq!((get(&b, alone, "north"), get(&b, alone, "up")), ("none".to_owned(), "true".to_owned()));
    }

    #[test]
    fn other_blocks_are_untouched() {
        let b = WorldBlocks::load();
        assert_eq!(desired(&b, 1, [Some(1); 4]), 1);
        let torch = state(&b, "torch");
        assert_eq!(desired(&b, torch, [Some(1); 4]), torch);
    }
}
