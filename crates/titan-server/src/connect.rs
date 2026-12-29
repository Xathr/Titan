//! Fences, panes, iron bars and walls join the blocks next to them.
//!
//! What there is to join: a block of the same family, a gate (for fences and walls), or any
//! block that shows them a whole side.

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

/// Whether one of these joins what is beside it, `toward` that way (0 north, 1 east, 2 south, 3
/// west): what shows it a whole side (but for leaves, pumpkins and the like), a gate that runs
/// across, and its own kind.
fn joins(blocks: &WorldBlocks, me: Kind, other: Option<u16>, toward: usize) -> bool {
    let Some(state) = other.filter(|s| !blocks.is_air(*s)) else { return false };
    let name = blocks.name_of(state);
    let kin = match (me, blocks.def_of(state).and_then(kind)) {
        (Kind::Fence { nether: a }, Some(Kind::Fence { nether: b })) => a == b,
        (Kind::Pane | Kind::Wall, Some(Kind::Pane | Kind::Wall)) => true,
        _ => false,
    };
    // (A gate runs across the way it faces.)
    let gate = me != Kind::Pane && name.ends_with("_fence_gate") && matches!(blocks.property(state, "facing"), Some("north" | "south")) == (toward % 2 == 1);
    let apart = name.ends_with("_leaves") || name.ends_with("shulker_box") || matches!(name, "barrier" | "carved_pumpkin" | "jack_o_lantern" | "melon" | "pumpkin");
    let back = [(0, 0, 1), (-1, 0, 0), (0, 0, -1), (1, 0, 0)][toward];
    kin || gate || !apart && crate::support::sturdy(state, back)
}

/// The state `state` should have given what is north, east, south and west of it.
/// `above` is the block over it, which a wall rises to meet.
pub fn desired(blocks: &WorldBlocks, state: u16, around: [Option<u16>; 4], above: Option<u16>) -> u16 {
    let Some(def) = blocks.def_of(state) else { return state };
    if def.has("shape") && def.has("half") && def.has("facing") && def.name.ends_with("stairs") {
        return stair_shape(blocks, def, state, around);
    }
    let Some(me) = kind(def) else { return state };
    let names = ["north", "east", "south", "west"];
    let on: Vec<bool> = around.iter().enumerate().map(|(toward, o)| joins(blocks, me, *o, toward)).collect();
    let mut changes: Vec<(&str, &str)> = Vec::new();
    // Under a block with a whole underside, or a wall that runs the same way, a wall's sides stand tall.
    let covered = above.is_some_and(|a| crate::support::sturdy(a, (0, -1, 0)));
    let wall_above = above.and_then(|a| blocks.def_of(a).filter(|d| kind(d) == Some(Kind::Wall)).map(|d| (d, a)));
    let tall = |side: &str| covered || wall_above.is_some_and(|(d, a)| d.get(a, side).is_some_and(|v| v != "none"));
    for (i, name) in names.iter().enumerate() {
        let value = match (me, on[i]) {
            (Kind::Wall, true) if tall(name) => "tall",
            (Kind::Wall, true) => "low",
            (Kind::Wall, false) => "none",
            (_, true) => "true",
            (_, false) => "false",
        };
        changes.push((name, value));
    }
    if me == Kind::Wall {
        // Its post (`WallBlock.shouldRaisePost`): always at an end, a corner or alone; in a
        // straight run or a crossing only where a post stands on it or something sits on its middle.
        let uneven = !on.iter().any(|o| *o) || on[0] != on[2] || on[1] != on[3];
        let post_above = wall_above.is_some_and(|(d, a)| d.get(a, "up") == Some("true"));
        let both_tall = (on[0] && on[2] && tall("north") && tall("south")) || (on[1] && on[3] && tall("east") && tall("west"));
        let sat_on = above.is_some_and(|a| crate::script::packs::in_tag("block", "wall_post_override", blocks.name_of(a)) || blocks.def_of(a).is_some_and(|d| kind(d).is_some()));
        let post = post_above || uneven || !both_tall && (sat_on || covered);
        changes.push(("up", if post { "true" } else { "false" }));
    }
    def.with(state, &changes)
}

const COMPASS: [&str; 4] = ["north", "east", "south", "west"];

/// Stairs bend into a corner when a stair beside them runs across them.
fn stair_shape(blocks: &WorldBlocks, def: &BlockDef, state: u16, around: [Option<u16>; 4]) -> u16 {
    let facing = def.get(state, "facing").and_then(|f| COMPASS.iter().position(|c| *c == f));
    let half = def.get(state, "half");
    let Some(f) = facing else { return state };
    // A neighbouring stair's facing (as a compass index) if it matches our half.
    let stair_at = |i: usize| -> Option<usize> {
        let s = around[i]?;
        let d = blocks.def_of(s).filter(|d| d.name.ends_with("stairs") && d.has("shape"))?;
        if d.get(s, "half") != half {
            return None;
        }
        d.get(s, "facing").and_then(|f| COMPASS.iter().position(|c| *c == f))
    };
    // No stair beside us with the same facing and half, in direction `i`.
    let free = |i: usize| stair_at(i) != Some(f);
    let left = (f + 3) % 4; // counter-clockwise seen from above
    let across = |other: usize| other % 2 != f % 2;
    let shape = if let Some(o) = stair_at(f).filter(|o| across(*o)).filter(|o| free((o + 2) % 4)) {
        if o == left { "outer_left" } else { "outer_right" }
    } else if let Some(o) = stair_at((f + 2) % 4).filter(|o| across(*o)).filter(|o| free(*o)) {
        if o == left { "inner_left" } else { "inner_right" }
    } else {
        "straight"
    };
    def.with(state, &[("shape", shape)])
}

/// North, east, south and west, as `desired` is told of them.
pub const AROUND: [(i32, i32); 4] = [(0, -1), (1, 0), (0, 1), (-1, 0)];

/// Re-evaluates the block at `pos` and the four beside it after a change.
pub fn refresh(shared: &Shared, pos: (i32, i32, i32)) {
    let (x, y, z) = pos;
    // The place itself and the four beside it, then what is under it (a wall rises to meet what is put on it).
    let cells = std::iter::once((0, 0, 0)).chain(AROUND.map(|(dx, dz)| (dx, 0, dz))).chain([(0, -1, 0)]);
    for (dx, dy, dz) in cells {
        let (px, py, pz) = (x + dx, y + dy, z + dz);
        let Some(state) = shared.world.block_at(px, py, pz) else { continue };
        let around = AROUND.map(|(ax, az)| shared.world.block_at(px + ax, py, pz + az));
        let wanted = desired(shared.world.blocks(), state, around, shared.world.block_at(px, py + 1, pz));
        if wanted != state {
            let _ = shared.edit_block((px, py, pz), wanted);
        }
    }
    let blocks = shared.world.blocks();
    // Chorus plants join each other, their flowers and the end stone under them.
    for (dx, dy, dz) in [(0, 0, 0), (0, 1, 0), (0, -1, 0), (1, 0, 0), (-1, 0, 0), (0, 0, 1), (0, 0, -1)] {
        let at = (x + dx, y + dy, z + dz);
        let Some(state) = shared.world.block_at_resident(at.0, at.1, at.2).filter(|s| blocks.name_of(*s) == "chorus_plant") else { continue };
        let joins = |d: (i32, i32, i32)| {
            shared.world.block_at_resident(at.0 + d.0, at.1 + d.1, at.2 + d.2).is_some_and(|s| {
                let name = blocks.name_of(s);
                matches!(name, "chorus_plant" | "chorus_flower") || d.1 < 0 && crate::script::packs::in_tag("block", "supports_chorus_plant", name)
            })
        };
        let sides = [("down", (0, -1, 0)), ("up", (0, 1, 0)), ("north", (0, 0, -1)), ("south", (0, 0, 1)), ("west", (-1, 0, 0)), ("east", (1, 0, 0))].map(|(side, d)| (side, if joins(d) { "true" } else { "false" }));
        let wanted = blocks.changed(state, &sides);
        if wanted != state {
            let _ = shared.edit_block(at, wanted);
        }
    }
    // The smoke of a campfire rises higher over hay.
    for up in [y, y + 1] {
        let Some(state) = shared.world.block_at(x, up, z).filter(|s| blocks.name_of(*s).ends_with("campfire")) else { continue };
        let hay = shared.world.block_at(x, up - 1, z).is_some_and(|s| blocks.name_of(s) == "hay_block");
        let wanted = blocks.changed(state, &[("signal_fire", if hay { "true" } else { "false" })]);
        if wanted != state {
            let _ = shared.edit_block((x, up, z), wanted);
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
        let s = desired(&b, fence, [Some(fence), Some(1), None, Some(state(&b, "oak_fence_gate"))], None);
        assert_eq!(
            ["north", "east", "south", "west"].map(|p| get(&b, s, p)),
            ["true", "true", "false", "true"]
        );
        let nether = state(&b, "nether_brick_fence");
        let s = desired(&b, fence, [Some(nether), None, None, None], None);
        assert_eq!(get(&b, s, "north"), "false", "wood and nether brick fences do not join");
    }

    #[test]
    fn panes_join_glass_but_not_gates() {
        let b = WorldBlocks::load();
        let pane = state(&b, "glass_pane");
        let s = desired(&b, pane, [Some(state(&b, "glass_pane")), Some(state(&b, "glass")), Some(state(&b, "oak_fence_gate")), None], None);
        assert_eq!(["north", "east", "south"].map(|p| get(&b, s, p)), ["true", "true", "false"]);
    }

    #[test]
    fn walls_get_a_post_unless_straight() {
        let b = WorldBlocks::load();
        let wall = state(&b, "cobblestone_wall");
        let line = desired(&b, wall, [Some(wall), None, Some(wall), None], None);
        assert_eq!((get(&b, line, "north"), get(&b, line, "up")), ("low".to_owned(), "false".to_owned()));
        let corner = desired(&b, wall, [Some(wall), Some(wall), None, None], None);
        assert_eq!(get(&b, corner, "up"), "true");
        let alone = desired(&b, wall, [None; 4], None);
        // Under a stone block a straight run stands tall and still has no post; under a torch it gets one.
        let under = desired(&b, wall, [Some(wall), None, Some(wall), None], Some(1));
        assert_eq!((get(&b, under, "north"), get(&b, under, "south"), get(&b, under, "up")), ("tall".to_owned(), "tall".to_owned(), "false".to_owned()));
        let lit = desired(&b, wall, [Some(wall), None, Some(wall), None], Some(state(&b, "torch")));
        assert_eq!((get(&b, lit, "north"), get(&b, lit, "up")), ("low".to_owned(), "true".to_owned()));
        // A wall on a wall: the lower one's sides rise where the upper one's run.
        let stacked = desired(&b, wall, [Some(wall), Some(wall), None, None], Some(line));
        assert_eq!((get(&b, stacked, "north"), get(&b, stacked, "east"), get(&b, stacked, "up")), ("tall".to_owned(), "low".to_owned(), "true".to_owned()));
        assert_eq!((get(&b, alone, "north"), get(&b, alone, "up")), ("none".to_owned(), "true".to_owned()));
    }

    #[test]
    fn stairs_bend_around_corners() {
        let b = WorldBlocks::load();
        let def = b.def_named("oak_stairs").unwrap();
        let base = def.default_state();
        let face = |name| def.with(base, &[("facing", name)]);
        let shape = |s: u16| def.get(s, "shape").unwrap().to_owned();
        // Facing north, with a stair in front facing west: outer corner on the left.
        let s = desired(&b, face("north"), [Some(face("west")), None, None, None], None);
        assert_eq!(shape(s), "outer_left");
        let s = desired(&b, face("north"), [Some(face("east")), None, None, None], None);
        assert_eq!(shape(s), "outer_right");
        // A stair behind running across it: inner corner.
        let s = desired(&b, face("north"), [None, None, Some(face("west")), None], None);
        assert_eq!(shape(s), "inner_left");
        let s = desired(&b, face("north"), [None, None, Some(face("east")), None], None);
        assert_eq!(shape(s), "inner_right");
        // In line, or different half, stays straight.
        assert_eq!(shape(desired(&b, face("north"), [Some(face("north")), None, Some(face("north")), None], None)), "straight");
        let top = def.with(face("west"), &[("half", "top")]);
        assert_eq!(shape(desired(&b, face("north"), [Some(top), None, None, None], None)), "straight");
    }

    #[test]
    fn other_blocks_are_untouched() {
        let b = WorldBlocks::load();
        assert_eq!(desired(&b, 1, [Some(1); 4], None), 1);
        let torch = state(&b, "torch");
        assert_eq!(desired(&b, torch, [Some(1); 4], None), torch);
    }
}
