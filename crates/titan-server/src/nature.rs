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

/// The four ways round, each the next clockwise.
const ROUND: [(Pos, &str); 4] = [((0, 0, -1), "north"), ((1, 0, 0), "east"), ((0, 0, 1), "south"), ((-1, 0, 0), "west")];

/// A vine spreads: sideways round what it hangs on, up, or down. Too many near and it stays as it is.
fn vine_grows(shared: &Shared, pos: Pos, state: u16) {
    let chance = crate::enchant::chance;
    let blocks = shared.world.blocks();
    let at = |p: Pos| shared.world.block_at_resident(p.0, p.1, p.2);
    let empty = |p: Pos| at(p).is_some_and(|s| blocks.is_air(s));
    let add = |p: Pos, d: Pos| (p.0 + d.0, p.1 + d.1, p.2 + d.2);
    let back = |d: Pos| (-d.0, -d.1, -d.2);
    let has = |s: u16, face: &str| blocks.property(s, face) == Some("true");
    // Whether a vine beside `p` could hang on it, `p` being that way from the vine.
    let holds = |p: Pos, way: Pos| at(p).is_some_and(|s| crate::physics::face_full(s, back(way)));
    let Some(plain) = blocks.state_of("vine") else { return };
    let room = || {
        let mut found = 0;
        (-4..=4).all(|x| (-1..=1).all(|y| (-4..=4).all(|z| {
            found += u32::from(at(add(pos, (x, y, z))).is_some_and(|s| blocks.name_of(s) == "vine"));
            found < 5
        })))
    };
    let place = |p: Pos, on: u16, face: &str| {
        let _ = shared.edit_block(p, blocks.changed(on, &[(face, "true")]));
    };
    let above = add(pos, (0, 1, 0));
    match chance(6) {
        n @ 0..=3 if !has(state, ROUND[n as usize].1) => {
            let n = n as usize;
            if !room() {
                return;
            }
            let (way, face) = ROUND[n];
            let next = add(pos, way);
            if !empty(next) {
                if holds(next, way) {
                    place(pos, state, face);
                }
                return;
            }
            let (cw, ccw, opposite) = (ROUND[(n + 1) % 4], ROUND[(n + 3) % 4], ROUND[(n + 2) % 4]);
            for turn in [cw, ccw] {
                if has(state, turn.1) && holds(add(next, turn.0), turn.0) {
                    return place(next, plain, turn.1);
                }
            }
            for turn in [cw, ccw] {
                let corner = add(next, turn.0);
                if has(state, turn.1) && empty(corner) && holds(add(pos, turn.0), opposite.0) {
                    return place(corner, plain, opposite.1);
                }
            }
            if chance(20) == 0 && holds(add(next, (0, 1, 0)), (0, 1, 0)) {
                place(next, plain, "up");
            }
            return;
        }
        4 if pos.1 < 319 => {
            if holds(above, (0, 1, 0)) {
                return place(pos, state, "up");
            }
            if empty(above) {
                if !room() {
                    return;
                }
                let mut up = state;
                for (d, face) in ROUND {
                    if chance(2) == 0 || !holds(add(above, d), d) {
                        up = blocks.changed(up, &[(face, "false")]);
                    }
                }
                if ROUND.iter().any(|(_, face)| has(up, face)) {
                    let _ = shared.edit_block(above, up);
                }
                return;
            }
        }
        _ => {}
    }
    // Down: onto the vine below, or into the open, with some of its own faces.
    let below = add(pos, (0, -1, 0));
    let Some(under) = at(below).filter(|s| blocks.is_air(*s) || blocks.name_of(*s) == "vine") else { return };
    let before = if blocks.is_air(under) { plain } else { under };
    let mut after = before;
    for (_, face) in ROUND {
        if chance(2) == 1 && has(state, face) {
            after = blocks.changed(after, &[(face, "true")]);
        }
    }
    if after != before && ROUND.iter().any(|(_, face)| has(after, face)) {
        let _ = shared.edit_block(below, after);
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
            if above.is_some_and(|s| blocks.dampening(s) >= 15 && blocks.liquid_of(s).is_none()) {
                if let Some(dirt) = blocks.state_of("dirt") {
                    let _ = shared.edit_block(pos, dirt);
                }
            }
        }
        "farmland" => {
            let moisture: u32 = blocks.property(state, "moisture").and_then(|m| m.parse().ok()).unwrap_or(0);
            if crate::farming::water_near(shared, pos) || crate::weather::rain_on(shared, (pos.0, pos.1 + 1, pos.2)) {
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
        "vine" if chance % 4 == 0 && shared.rules.on(crate::gamerules::rule::SPREAD_VINES) => vine_grows(shared, pos, state),
        // (Twice, as the game asks both the block and the fluid in it.)
        "lava" => {
            crate::fire::lava_spits(shared, pos);
            crate::fire::lava_spits(shared, pos);
        }
        // Snow and ice melt by a torch or in other bright light of blocks.
        "snow" | "ice" if shared.mobs.light_ready(shared, (pos.0 >> 4, pos.2 >> 4)) => {
            let bright = shared.world.light_kept(pos.0, pos.1, pos.2).is_some_and(|l| l.1 > if name == "ice" { 10 } else { 11 });
            if bright {
                let _ = shared.edit_block(pos, if name == "ice" && shared.dim != 1 { blocks.state_of("water").unwrap_or(0) } else { 0 });
            }
        }
        // One look in seven moves a sapling on, as in the game.
        sapling if sapling.ends_with("_sapling") && chance % 7 == 0 => {
            advance_sapling(shared, pos);
        }
        _ => {}
    }
}

/// Frosted ice's time came (`FrostedIceBlock.tick`): it cracks, sooner at its edges and in
/// the light, and after three cracks melts, and its neighbours begin to go too.
pub fn frosted_ice(shared: &Shared, pos: (i32, i32, i32), state: u16) {
    let blocks = shared.world.blocks();
    let age = |s: u16| blocks.property(s, "age").and_then(|a| a.parse::<i32>().ok()).unwrap_or(0);
    let round = [(0, -1, 0), (0, 1, 0), (0, 0, -1), (0, 0, 1), (-1, 0, 0), (1, 0, 0)].map(|d| (pos.0 + d.0, pos.1 + d.1, pos.2 + d.2));
    let icy = |p: (i32, i32, i32)| shared.world.block_at_resident(p.0, p.1, p.2).filter(|s| blocks.name_of(*s) == "frosted_ice");
    let wait = || 20 + i64::from(crate::enchant::chance(21));
    // Cracks once more, or melts. Whether it is gone.
    let crack = |p: (i32, i32, i32), s: u16| {
        if age(s) < 3 {
            let _ = shared.edit_block(p, blocks.changed(s, &[("age", &(age(s) + 1).to_string())]));
            shared.schedule(wait(), p);
            return false;
        }
        let _ = shared.edit_block(p, if shared.dim == 1 { 0 } else { blocks.state_of("water").unwrap_or(0) });
        true
    };
    let ripe = crate::enchant::chance(3) == 0 || round.iter().filter(|p| icy(**p).is_some()).count() < 4;
    let bright = shared.world.light_at(pos.0, pos.1, pos.2).is_some_and(|(sky, block)| {
        let sky = if shared.dim == 2 { 0 } else { i32::from(sky) - i32::from(crate::mobs::sky_darken(shared.day_time(), shared.weather())) };
        sky.max(i32::from(block)) > 11 - age(state) - 1
    });
    if !(ripe && bright) {
        shared.schedule(wait(), pos);
        return;
    }
    if crack(pos, state) {
        for p in round {
            if let Some(s) = icy(p) {
                crack(p, s);
            }
        }
    }
}

/// A frosted block went: any beside it left with fewer than two others melts as well.
pub fn frost_gone(shared: &Shared, pos: (i32, i32, i32)) {
    let round = |p: (i32, i32, i32)| [(0, -1, 0), (0, 1, 0), (0, 0, -1), (0, 0, 1), (-1, 0, 0), (1, 0, 0)].map(|d| (p.0 + d.0, p.1 + d.1, p.2 + d.2));
    let icy = |p: (i32, i32, i32)| shared.world.block_at_resident(p.0, p.1, p.2).is_some_and(|s| shared.world.blocks().name_of(s) == "frosted_ice");
    for p in round(pos).into_iter().filter(|p| icy(*p)) {
        if round(p).into_iter().filter(|n| icy(*n)).count() < 2 {
            let _ = shared.edit_block(p, if shared.dim == 1 { 0 } else { shared.world.blocks().state_of("water").unwrap_or(0) });
        }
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
