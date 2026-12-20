//! Things that happen on their own near players: grass spreads over dirt and
//! dies under blocks, farmland dries out or soaks, and saplings grow into trees.
//!
//! The game picks random blocks in every loaded chunk each tick. Titan looks
//! only around players, a few dozen blocks a second each, which costs next to
//! nothing and changes the same things over a few minutes.

use crate::state::Shared;

type Pos = (i32, i32, i32);

/// How far round each player blocks are looked at: 32 blocks each way, and
/// 16 up and down.
const REACH: (i32, i32) = (32, 16);

fn roll(shared: &Shared, a: u64, b: u64) -> u64 {
    let mut x = (shared.world_ticks() as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ a.wrapping_mul(0xC2B2_AE3D_27D4_EB4F) ^ b.wrapping_mul(0x1656_67B1_9E37_79F9);
    x ^= x >> 31;
    x = x.wrapping_mul(0xFF51_AFD7_ED55_8CCD);
    x ^= x >> 29;
    x
}

/// The tree a sapling grows into: its log and leaves, and how tall the trunk is at least.
fn species(sapling: &str) -> Option<(&'static str, &'static str, i32, bool)> {
    Some(match sapling {
        "oak_sapling" => ("oak_log", "oak_leaves", 4, false),
        "birch_sapling" => ("birch_log", "birch_leaves", 5, false),
        "spruce_sapling" => ("spruce_log", "spruce_leaves", 6, true),
        "jungle_sapling" => ("jungle_log", "jungle_leaves", 5, false),
        "acacia_sapling" => ("acacia_log", "acacia_leaves", 5, false),
        "cherry_sapling" => ("cherry_log", "cherry_leaves", 5, false),
        "dark_oak_sapling" => ("dark_oak_log", "dark_oak_leaves", 5, false),
        "pale_oak_sapling" => ("pale_oak_log", "pale_oak_leaves", 5, false),
        _ => return None,
    })
}

/// Grows the sapling at `pos` into a tree, if there is room above it.
pub fn grow_tree(shared: &Shared, pos: Pos) -> bool {
    let blocks = shared.world.blocks();
    let Some(state) = shared.world.block_at(pos.0, pos.1, pos.2) else { return false };
    let Some((log, leaves, least, cone)) = species(blocks.name_of(state)) else { return false };
    let (Some(log), Some(leaf)) = (blocks.state_of(log), blocks.state_of(leaves)) else { return false };
    let height = least + (roll(shared, pos.0 as u64, pos.2 as u64) % 3) as i32;
    let open = |p: Pos| {
        shared.world.block_at(p.0, p.1, p.2).is_some_and(|s| {
            let name = blocks.name_of(s);
            blocks.is_air(s) || name.ends_with("_leaves") || crate::mobs::walk_through(name)
        })
    };
    // The trunk needs a clear column, with a little room over it.
    if !(1..=height + 1).all(|dy| open((pos.0, pos.1 + dy, pos.2))) {
        return false;
    }
    for dy in 0..height {
        let _ = shared.edit_block((pos.0, pos.1 + dy, pos.2), log);
    }
    // Leaves: a wide part round the top of the trunk and a narrow cap, or a pointed cone for spruce.
    let top = pos.1 + height;
    let layers: Vec<(i32, i32)> = if cone {
        let mut out = vec![(top, 0), (top - 1, 1)];
        out.extend((2..=height - 2).map(|d| (top - d, 1 + (d % 2))));
        out
    } else {
        vec![(top, 1), (top - 1, 1), (top - 2, 2), (top - 3, 2)]
    };
    for (y, radius) in layers {
        for dx in -radius..=radius {
            for dz in -radius..=radius {
                let corner = radius > 0 && dx.abs() == radius && dz.abs() == radius;
                // Corners are cut off the cap, and off about half of the wide layers.
                if corner && (radius == 1 || roll(shared, ((dx + 8) as u64 * 31).wrapping_add(y as u64), (dz + 8) as u64) % 2 == 0) {
                    continue;
                }
                let p = (pos.0 + dx, y, pos.2 + dz);
                if shared.world.block_at(p.0, p.1, p.2).is_some_and(|s| blocks.is_air(s) || crate::mobs::walk_through(blocks.name_of(s))) {
                    let _ = shared.edit_block(p, leaf);
                }
            }
        }
    }
    true
}

/// Moves a sapling on: first it gets ready, then it becomes a tree.
pub fn advance_sapling(shared: &Shared, pos: Pos) -> bool {
    let blocks = shared.world.blocks();
    let Some(state) = shared.world.block_at(pos.0, pos.1, pos.2) else { return false };
    if blocks.property(state, "stage") == Some("0") {
        shared.edit_block(pos, blocks.changed(state, &[("stage", "1")])).is_ok()
    } else {
        grow_tree(shared, pos)
    }
}

/// What one look at the block at `pos` does.
fn visit(shared: &Shared, pos: Pos, chance: u64) {
    let blocks = shared.world.blocks();
    let Some(state) = shared.world.block_at(pos.0, pos.1, pos.2) else { return };
    if blocks.is_air(state) {
        return;
    }
    let name = blocks.name_of(state);
    let above = shared.world.block_at(pos.0, pos.1 + 1, pos.2);
    match name {
        "dirt" => {
            // Grass creeps onto dirt that has room above it from grass beside, above or below.
            let clear = above.is_some_and(|s| blocks.is_air(s) || crate::mobs::walk_through(blocks.name_of(s)));
            let grass_near = clear
                && (-1..=1).any(|dy| {
                    [(1, 0), (-1, 0), (0, 1), (0, -1)].iter().any(|(dx, dz)| shared.world.block_at(pos.0 + dx, pos.1 + dy, pos.2 + dz).is_some_and(|s| blocks.name_of(s) == "grass_block"))
                });
            if grass_near {
                if let Some(grass) = blocks.state_of("grass_block") {
                    let _ = shared.edit_block(pos, grass);
                }
            }
        }
        "grass_block" => {
            // Grass with something solid on it dies back to dirt.
            if above.is_some_and(|s| blocks.dampening(s) >= 15 && blocks.fluid_of(s).is_none()) {
                if let Some(dirt) = blocks.state_of("dirt") {
                    let _ = shared.edit_block(pos, dirt);
                }
            }
        }
        "farmland" => {
            let moisture: u32 = blocks.property(state, "moisture").and_then(|m| m.parse().ok()).unwrap_or(0);
            if crate::farming::water_near(shared, pos) {
                if moisture < 7 {
                    let _ = shared.edit_block(pos, blocks.changed(state, &[("moisture", "7")]));
                }
            } else if moisture > 0 {
                let _ = shared.edit_block(pos, blocks.changed(state, &[("moisture", &(moisture - 1).to_string())]));
            } else if !above.is_some_and(|s| crate::farming::full_age(blocks.name_of(s)).is_some()) {
                // Dry and with nothing growing on it: back to dirt.
                if let Some(dirt) = blocks.state_of("dirt") {
                    let _ = shared.edit_block(pos, dirt);
                }
            }
        }
        // One look in seven moves a sapling on, as in the game.
        sapling if sapling.ends_with("_sapling") && chance % 7 == 0 => {
            advance_sapling(shared, pos);
        }
        _ => {}
    }
}

/// Every tick: looks at random blocks round each player, as many as the game
/// does (`random_tick_speed`, 3 to start with, for each 16 by 16 by 16 piece
/// of the world), so a block is looked at about once a minute.
pub fn tick(shared: &Shared) {
    let speed = shared.rules.number(crate::gamerules::rule::RANDOM_TICK_SPEED).clamp(0, 4096) as u64;
    let (wide, high) = (2 * REACH.0 + 1, 2 * REACH.1 + 1);
    let samples = (wide * wide * high) as u64 * speed / 4096;
    for (i, at) in shared.players.positions().into_iter().enumerate() {
        for n in 0..samples {
            let r = roll(shared, i as u64 + 1, n);
            let (dx, dy, dz) = ((r % wide as u64) as i32 - REACH.0, ((r >> 12) % high as u64) as i32 - REACH.1, ((r >> 20) % wide as u64) as i32 - REACH.0);
            let pos = (at.0.floor() as i32 + dx, at.1.floor() as i32 + dy, at.2.floor() as i32 + dz);
            if shared.world.is_resident(pos.0 >> 4, pos.2 >> 4) {
                visit(shared, pos, r >> 32);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_ordinary_sapling_has_a_tree() {
        for name in ["oak", "birch", "spruce", "jungle", "acacia", "cherry", "dark_oak", "pale_oak"] {
            let (log, leaves, least, _) = species(&format!("{name}_sapling")).unwrap();
            assert!(log.starts_with(name) && leaves.starts_with(name) && least >= 4);
        }
        assert!(species("mangrove_propagule").is_none() && species("stone").is_none());
    }
}
