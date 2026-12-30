//! Things that happen on their own: crops, saplings, cane, cactus, bamboo and vines grow,
//! grass and mushrooms spread, farmland dries out or soaks, copper weathers, ice melts by a
//! torch, dripstone drips and lengthens.
//!
//! As in the game, every tick a few random blocks of each 16 by 16 by 16 piece of the land
//! near players are looked at (`random_tick_speed`, 3 to start with), and what one of those
//! can do, it may do. Pieces with nothing of the kind in them are passed over whole.

use crate::enchant;
use crate::state::Shared;

pub mod changing;
pub mod creeping;
mod growing;
mod meal;

pub use growing::{feed, joined, living_states};
pub use meal::feed_water;

type Pos = (i32, i32, i32);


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

/// What a sapling grows into, as the game has it: the trees of one alone and of four together,
/// each with its weight.
type Weighed = &'static [(&'static str, u32)];

fn trees(sapling: &str, flowers: bool) -> Option<(Weighed, Weighed)> {
    Some(match sapling {
        "oak_sapling" if flowers => (&[("oak_bees_005", 9), ("fancy_oak_bees_005", 1)], &[]),
        "oak_sapling" => (&[("oak", 9), ("fancy_oak", 1)], &[]),
        "spruce_sapling" => (&[("spruce", 1)], &[("mega_spruce", 1), ("mega_pine", 1)]),
        "mangrove_propagule" => (&[("mangrove", 15), ("tall_mangrove", 85)], &[]),
        "azalea" | "flowering_azalea" => (&[("azalea_tree", 1)], &[]),
        "birch_sapling" if flowers => (&[("birch_bees_005", 1)], &[]),
        "birch_sapling" => (&[("birch", 1)], &[]),
        "jungle_sapling" => (&[("jungle_tree_no_vine", 1)], &[("mega_jungle_tree", 1)]),
        "acacia_sapling" => (&[("acacia", 1)], &[]),
        "cherry_sapling" if flowers => (&[("cherry_bees_005", 1)], &[]),
        "cherry_sapling" => (&[("cherry", 1)], &[]),
        "dark_oak_sapling" => (&[], &[("dark_oak", 1)]),
        "pale_oak_sapling" => (&[], &[("pale_oak_bonemeal", 1)]),
        "poplar_sapling" => (&[("red_poplar", 1), ("orange_poplar", 1), ("yellow_poplar", 1)], &[]),
        _ => return None,
    })
}

fn pick(from: Weighed) -> Option<&'static str> {
    let mut n = enchant::chance(from.iter().map(|t| t.1).sum::<u32>().max(1));
    from.iter().find(|t| match n.checked_sub(t.1) {
        Some(left) => {
            n = left;
            false
        }
        None => true,
    }).map(|t| t.0)
}

/// Grows a tree the way the world's generator makes them (`TreeGrower`), four saplings together
/// into a big one. It is worked out aside from the tick, and stands a moment later. `None`
/// where there is no such generator.
fn grow_real_tree(shared: &Shared, pos: Pos, name: &str, state: u16) -> Option<bool> {
    let blocks = shared.world.blocks();
    if !shared.world.grows_trees() || shared.arc().is_none() {
        return None;
    }
    let at = |p: Pos| shared.world.block_at_resident(p.0, p.1, p.2);
    let is = |p: Pos| at(p).is_some_and(|s| blocks.name_of(s) == name);
    let flowers = (-2..=2).any(|x| (-1..=1).any(|y| (-2..=2).any(|z| at((pos.0 + x, pos.1 + y, pos.2 + z)).is_some_and(|s| crate::script::packs::in_tag("block", "flowers", blocks.name_of(s))))));
    let (alone, together) = trees(name, flowers)?;
    let four = |c: Pos| [(0, 0), (1, 0), (0, 1), (1, 1)].map(|d| (c.0 + d.0, c.1, c.2 + d.1));
    let corner = [(0, 0), (0, -1), (-1, 0), (-1, -1)].map(|d| (pos.0 + d.0, pos.1, pos.2 + d.1)).into_iter().find(|c| !together.is_empty() && four(*c).into_iter().all(is));
    let (tree, from, gone) = match corner {
        Some(c) => (pick(together)?, c, four(c).to_vec()),
        None => {
            let Some(tree) = pick(alone) else { return Some(false) };
            (tree, pos, vec![pos])
        }
    };
    let before: Vec<(Pos, u16)> = gone.iter().map(|p| (*p, at(*p).unwrap_or(state))).collect();
    Some(raise(shared, tree, from, before))
}

/// Has the world's generator make a feature at a spot, aside from the tick: in place of the
/// `before` blocks, which stay if there is no room for it. Whether it can at all.
fn raise(shared: &Shared, feature: &'static str, from: Pos, before: Vec<(Pos, u16)>) -> bool {
    let Some(here) = shared.arc().filter(|_| shared.world.grows_trees()) else { return false };
    let work = move || {
        let world = &here.world;
        // A tree by the edge of the land in memory reaches into the land beside it.
        for (x, z) in (-1..=1).flat_map(|x| (-1..=1).map(move |z| (x, z))) {
            let _ = world.block_at(from.0 + x * 16, from.1, from.2 + z * 16);
        }
        for (p, _) in &before {
            let _ = here.take_block(*p);
        }
        let seed = i64::from(enchant::chance(u32::MAX));
        match world.placed(&crate::terrain::Request::Feature(feature), from, seed) {
            Ok(made) if !made.blocks.is_empty() => {
                crate::script::land::set_down(&crate::script::Source::server(&here, "Server"), &made, seed);
            }
            // No room: the saplings stay (unless something has been put there meanwhile).
            _ => {
                for (p, s) in before {
                    if world.block_at_resident(p.0, p.1, p.2).is_some_and(|now| world.blocks().is_air(now) || world.blocks().liquid_of(now).is_some()) {
                        let _ = here.edit_block(p, s);
                    }
                }
            }
        }
    };
    match tokio::runtime::Handle::try_current() {
        Ok(runtime) => drop(runtime.spawn_blocking(work)),
        Err(_) => work(),
    }
    true
}

/// Grows the sapling at `pos` into a tree, if there is room above it.
pub fn grow_tree(shared: &Shared, pos: Pos) -> bool {
    let blocks = shared.world.blocks();
    let Some(state) = shared.world.block_at(pos.0, pos.1, pos.2) else { return false };
    let name = blocks.name_of(state);
    if crate::happen::tell(crate::happen::Of::Tree, || about![shared.dim, pos.0, pos.1, pos.2, name]).no() {
        return false;
    }
    if let Some(done) = grow_real_tree(shared, pos, name, state) {
        return done;
    }
    let Some((log, leaves, least, cone)) = species(name) else { return false };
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
        4 if pos.1 < shared.limits().1 => {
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
        let _ = shared.edit_block(p, if crate::environment::flag_at(shared, "gameplay/water_evaporates", p) { 0 } else { blocks.state_of("water").unwrap_or(0) });
        true
    };
    let ripe = crate::enchant::chance(3) == 0 || round.iter().filter(|p| icy(**p).is_some()).count() < 4;
    let bright = shared.world.light_at(pos.0, pos.1, pos.2).is_some_and(|(sky, block)| {
        let sky = if shared.dim == 2 { 0 } else { i32::from(sky) - i32::from(crate::environment::sky_darken(shared)) };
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
            let _ = shared.edit_block(p, if crate::environment::flag_at(shared, "gameplay/water_evaporates", p) { 0 } else { shared.world.blocks().state_of("water").unwrap_or(0) });
        }
    }
}

/// The chunks near players, where the land lives: each once, however many are near it.
fn living(shared: &Shared) -> std::sync::Arc<Vec<(i32, i32)>> {
    let reach = i32::from(shared.live.view_distance()).min(i32::from(shared.live.simulation_distance()));
    let chunks = shared.world.chunks_near(&shared.players.positions(), reach);
    let forced = shared.script.forced(shared.dim);
    if forced.is_empty() {
        return chunks;
    }
    let mut all = (*chunks).clone();
    all.extend(forced);
    all.sort_unstable();
    all.dedup();
    std::sync::Arc::new(all)
}

/// Every tick: looks at a few random blocks of the land near players.
pub fn tick(shared: &Shared) {
    let speed = shared.rules.number(crate::gamerules::rule::RANDOM_TICK_SPEED).clamp(0, 4096) as u32;
    if speed == 0 {
        return;
    }
    let mut found = Vec::new();
    shared.world.random_blocks(&living(shared), speed, &mut found);
    for (pos, was) in found {
        // (One before it may have changed it.)
        if let Some(state) = shared.world.block_at_resident(pos.0, pos.1, pos.2).filter(|s| *s == was) {
            crate::java::heard::turn_of(pos, || crate::world::as_growth(|| growing::visit(shared, pos, state)));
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

    /// A tree at the corner of a chunk whose neighbours are not in memory comes out whole, and
    /// leaves a player put in its way (a state the generator never makes) do not stop it.
    #[test]
    #[ignore = "makes real land: 40 s unless built for release"]
    fn a_tree_grows_over_the_edge_of_what_is_in_memory() {
        let config = crate::config::Config { world_dir: Default::default(), world_type: "vanilla".to_owned(), online_mode: false, plugins: false, spawn_monsters: false, spawn_animals: false, ..Default::default() };
        let shared = Shared::new(config, Default::default()).unwrap().with_nether().unwrap();
        let world = &shared.world;
        let at = (1600, 250, 1600);
        let put = |p: Pos, block: &str| shared.edit_block(p, world.blocks().parse_state(block).unwrap()).unwrap();
        put((at.0, at.1 - 1, at.2), "dirt");
        put(at, "oak_sapling");
        for y in 2..5 {
            put((at.0, at.1 + y, at.2), "oak_leaves[persistent=true,distance=7]");
        }
        assert!(!world.is_resident(99, 99));
        assert!(raise(&shared, "oak", at, vec![(at, world.blocks().state_of("oak_sapling").unwrap())]));
        let name = |p: Pos| world.blocks().name_of(world.block_at(p.0, p.1, p.2).unwrap());
        assert_eq!(name((at.0, at.1 + 2, at.2)), "oak_log", "up through the leaves");
        let leaves = |x: i32, z: i32| (0..3).flat_map(|a| (0..3).flat_map(move |b| (0..10).map(move |y| (a, y, b)))).filter(|(a, y, b)| name((at.0 + a * x, at.1 + y, at.2 + b * z)) == "oak_leaves").count();
        for (x, z) in [(1, 1), (1, -1), (-1, 1), (-1, -1)] {
            assert!(leaves(x, z) > 8, "leaves on every side");
        }
    }
}
