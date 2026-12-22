//! Flowing water and lava.
//!
//! Each fluid block has a level: 0 is a source, 1 to 7 are flowing (the higher,
//! the thinner), and 8 is water or lava falling. A block is looked at some
//! ticks after something next to it changes ([`touch`]). It first works out
//! what it should be from its neighbours (a flow dries up when its supply is
//! gone, and two water sources side by side make a third), then pushes fluid
//! down, or if it cannot fall, sideways.

use crate::state::Shared;

type Pos = (i32, i32, i32);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fluid {
    Water,
    Lava,
}

impl Fluid {
    /// Ticks between a change and the fluid next to it reacting: 5 for water
    /// and 30 for lava, or 10 for lava in the nether, as in the game.
    pub fn delay(self, nether: bool) -> i64 {
        match self {
            Self::Water => 5,
            Self::Lava if nether => 10,
            Self::Lava => 30,
        }
    }

    /// How much weaker a flow gets with each block it travels: water reaches 7
    /// blocks from a source, lava 3 (7 in the nether).
    fn drop(self, nether: bool) -> i32 {
        match self {
            Self::Water => 1,
            Self::Lava if nether => 1,
            Self::Lava => 2,
        }
    }
}

/// Whether there is water in a block, by itself or round something.
pub fn holds_water(blocks: &crate::world::WorldBlocks, state: u16) -> bool {
    blocks.fluid_of(state).is_some_and(|f| f.0 == Fluid::Water) || blocks.property(state, "waterlogged") == Some("true") || matches!(blocks.name_of(state), "seagrass" | "tall_seagrass" | "kelp" | "kelp_plant" | "bubble_column")
}

/// How much fluid a block holds, 8 (full) down to 1.
fn strength(level: u8) -> i32 {
    if level == 0 || level >= 8 { 8 } else { 8 - i32::from(level) }
}

const SIDES: [(i32, i32); 4] = [(0, -1), (1, 0), (0, 1), (-1, 0)];

fn add(p: Pos, d: (i32, i32, i32)) -> Pos {
    (p.0 + d.0, p.1 + d.1, p.2 + d.2)
}

/// Asks for the fluid at and around `pos` to be looked at, after `pos` changed.
pub fn touch(shared: &Shared, pos: Pos) {
    let blocks = shared.world.blocks();
    for d in [(0, 0, 0), (0, 1, 0), (0, -1, 0), (1, 0, 0), (-1, 0, 0), (0, 0, 1), (0, 0, -1)] {
        let at = add(pos, d);
        if let Some((fluid, _)) = shared.world.block_at_resident(at.0, at.1, at.2).and_then(|s| blocks.fluid_of(s)) {
            shared.schedule(fluid.delay(shared.like() == 1), at);
        }
    }
}

/// Runs one block's fluid update, recording what changed.
pub fn tick(shared: &Shared, pos: Pos, changed: &mut Vec<(Pos, u16)>) {
    let world = &shared.world;
    let blocks = world.blocks();
    // Only chunks in memory are looked at or changed: reading others would mean
    // making them again in the middle of a tick.
    let block_at = |x: i32, y: i32, z: i32| if world.is_resident(x >> 4, z >> 4) { world.block_at(x, y, z) } else { None };
    let fluid_at = |p: Pos| block_at(p.0, p.1, p.2).and_then(|s| blocks.fluid_of(s));
    let mut set = |p: Pos, state: u16| {
        if world.is_resident(p.0 >> 4, p.2 >> 4) && matches!(world.set_block(p, state, |_| {}), Ok(true)) {
            changed.push((p, state));
        }
    };
    let Some((kind, mut level)) = fluid_at(pos) else { return };
    let wake = |p: Pos, fluid: Fluid| shared.schedule(fluid.delay(shared.like() == 1), p);
    let all_around = |p: Pos| [(0, 1, 0), (0, -1, 0), (1, 0, 0), (-1, 0, 0), (0, 0, 1), (0, 0, -1)].map(|d| add(p, d));
    let stone = |name: &str| blocks.parse_state(name).unwrap_or(0);

    // Lava turns to rock where it meets water.
    if kind == Fluid::Lava {
        let touching_water = all_around(pos).iter().any(|p| *p != add(pos, (0, -1, 0)) && matches!(fluid_at(*p), Some((Fluid::Water, _))));
        if touching_water {
            set(pos, stone(if level == 0 { "obsidian" } else { "cobblestone" }));
            return;
        }
    }

    // What this block should be, given its neighbours.
    if level != 0 {
        let fed_from_above = fluid_at(add(pos, (0, 1, 0))).is_some_and(|(k, _)| k == kind);
        let (mut feed, mut sources) = (0, 0);
        for (dx, dz) in SIDES {
            if let Some((k, l)) = fluid_at(add(pos, (dx, 0, dz))) {
                if k == kind {
                    feed = feed.max(strength(l) - kind.drop(shared.like() == 1));
                    sources += i32::from(l == 0);
                }
            }
        }
        let below = block_at(pos.0, pos.1 - 1, pos.2).unwrap_or(0);
        let rests_on_something = matches!(fluid_at(add(pos, (0, -1, 0))), Some((_, 0))) || (!blocks.is_air(below) && blocks.fluid_of(below).is_none());
        let wanted = if fed_from_above {
            Some(8)
        } else if sources >= 2 && rests_on_something && shared.rules.on(if kind == Fluid::Water { crate::gamerules::rule::WATER_SOURCE_CONVERSION } else { crate::gamerules::rule::LAVA_SOURCE_CONVERSION }) {
            Some(0)
        } else if feed > 0 {
            Some((8 - feed) as u8)
        } else {
            None
        };
        match wanted {
            None => {
                set(pos, 0);
                for p in all_around(pos) {
                    if let Some((k, _)) = fluid_at(p) {
                        wake(p, k);
                    }
                }
                return;
            }
            Some(new) if new != level => {
                set(pos, blocks.fluid_state(kind, new));
                level = new;
                for p in all_around(pos) {
                    if let Some((k, _)) = fluid_at(p) {
                        wake(p, k);
                    }
                }
            }
            _ => {}
        }
    }

    // Push: down if there is room, otherwise sideways.
    let down = add(pos, (0, -1, 0));
    let below = block_at(down.0, down.1, down.2);
    let falling = blocks.fluid_state(kind, 8);
    match below {
        Some(state) if blocks.is_air(state) => {
            set(down, falling);
            wake(down, kind);
            return;
        }
        Some(state) => match blocks.fluid_of(state) {
            Some((k, l)) if k != kind => {
                // Water and lava meeting below: the lower block turns to rock.
                set(down, stone(if kind == Fluid::Water && l == 0 { "obsidian" } else if kind == Fluid::Water { "cobblestone" } else { "stone" }));
                return;
            }
            Some((_, l)) if l != 0 && l < 8 => {
                set(down, falling);
                wake(down, kind);
                return;
            }
            Some((_, l)) if l >= 8 => return, // the column carries on
            _ => {}
        },
        None => return,
    }

    let reach = strength(level) - kind.drop(shared.like() == 1);
    if reach <= 0 {
        return;
    }
    let flowing = blocks.fluid_state(kind, (8 - reach) as u8);
    for (dx, dz) in SIDES {
        let side = add(pos, (dx, 0, dz));
        let Some(state) = block_at(side.0, side.1, side.2) else { continue };
        if blocks.is_air(state) {
            set(side, flowing);
            wake(side, kind);
        } else if let Some((k, l)) = blocks.fluid_of(state) {
            if k == kind && l != 0 && l < 8 && strength(l) < reach {
                set(side, flowing);
                wake(side, kind);
            } else if k != kind && kind == Fluid::Water {
                set(side, stone(if l == 0 { "obsidian" } else { "cobblestone" }));
            }
        }
    }
}

/// A point on a line of sight: the block it is in and the block it was in
/// just before.
pub struct Ray {
    pub hit: Pos,
    pub before: Option<Pos>,
}

/// Follows a line from `from` in the direction a player with this yaw and
/// pitch (degrees) is looking, up to `reach` blocks, until `stop` says a block
/// ends it.
pub fn cast(from: (f64, f64, f64), yaw: f32, pitch: f32, reach: f64, mut stop: impl FnMut(Pos) -> bool) -> Option<Ray> {
    let (yaw, pitch) = (f64::from(yaw).to_radians(), f64::from(pitch).to_radians());
    let dir = (-yaw.sin() * pitch.cos(), -pitch.sin(), yaw.cos() * pitch.cos());
    let mut before = None;
    let mut last = None;
    let mut t = 0.0;
    while t <= reach {
        let cell = ((from.0 + dir.0 * t).floor() as i32, (from.1 + dir.1 * t).floor() as i32, (from.2 + dir.2 * t).floor() as i32);
        if last != Some(cell) {
            if stop(cell) {
                return Some(Ray { hit: cell, before });
            }
            before = Some(cell);
            last = Some(cell);
        }
        t += 0.05;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::config::Config;
    use crate::state::{PlayTiming, Shared};

    fn flat_server() -> Shared {
        let config = Config { world_dir: std::path::PathBuf::new(), world_type: "flat".into(), ..Config::default() };
        Shared::new(config, PlayTiming::default()).unwrap()
    }

    fn run(shared: &Shared, ticks: usize) {
        for _ in 0..ticks {
            let now = shared.advance_world();
            shared.run_scheduled(now);
        }
    }

    fn level(shared: &Shared, x: i32, y: i32, z: i32) -> Option<(Fluid, u8)> {
        shared.world.block_at(x, y, z).and_then(|s| shared.world.blocks().fluid_of(s))
    }

    fn place(shared: &Shared, name: &str, pos: Pos) {
        let state = shared.world.blocks().parse_state(name).unwrap();
        shared.edit_block(pos, state).unwrap();
    }

    #[test]
    fn water_spreads_seven_blocks_and_thins_out() {
        let s = flat_server();
        place(&s, "water", (10, -60, 10));
        run(&s, 120);
        for d in 0..=7 {
            let expected = u8::try_from(d).unwrap();
            assert_eq!(level(&s, 10 + d, -60, 10), Some((Fluid::Water, expected)), "distance {d}");
        }
        assert_eq!(level(&s, 18, -60, 10), None, "no further");
        assert_eq!(level(&s, 11, -60, 11), Some((Fluid::Water, 2)), "diagonals are two steps away");
        assert_eq!(level(&s, 10, -61, 10), None, "the ground below is solid");
    }

    #[test]
    fn taking_the_source_away_dries_the_flow_up() {
        let s = flat_server();
        place(&s, "water", (0, -60, 0));
        run(&s, 100);
        assert!(level(&s, 4, -60, 0).is_some());
        s.edit_block((0, -60, 0), 0).unwrap();
        run(&s, 300);
        for x in -8..=8 {
            for z in -8..=8 {
                assert_eq!(level(&s, x, -60, z), None, "{x} {z} still wet");
            }
        }
    }

    #[test]
    fn water_falls_and_spreads_where_it_lands() {
        let s = flat_server();
        place(&s, "water", (0, -52, 0));
        run(&s, 150);
        for y in -59..=-53 {
            assert_eq!(level(&s, 0, y, 0), Some((Fluid::Water, 8)), "falling at {y}");
        }
        assert_eq!(level(&s, 0, -60, 0), Some((Fluid::Water, 8)));
        assert_eq!(level(&s, 1, -60, 0), Some((Fluid::Water, 1)), "spreads out at the bottom");
        assert_eq!(level(&s, 1, -55, 0), None, "but not sideways up in the air");
    }

    #[test]
    fn two_sources_beside_a_gap_make_a_third() {
        let s = flat_server();
        place(&s, "water", (0, -60, 0));
        place(&s, "water", (2, -60, 0));
        run(&s, 60);
        assert_eq!(level(&s, 1, -60, 0), Some((Fluid::Water, 0)), "the gap became a source");
    }

    #[test]
    fn lava_is_slow_and_short_and_turns_to_rock_beside_water() {
        let s = flat_server();
        place(&s, "lava", (0, -60, 0));
        run(&s, 200);
        let levels: Vec<_> = (0..=4).map(|d| level(&s, d, -60, 0).map(|(_, l)| l)).collect();
        assert_eq!(levels, [Some(0), Some(2), Some(4), Some(6), None]);
        place(&s, "water", (-1, -60, 0));
        run(&s, 40);
        let blocks = s.world.blocks();
        assert_eq!(s.world.block_at(0, -60, 0), blocks.parse_state("obsidian").ok(), "a lava source touched by water");
    }

    #[test]
    fn a_hole_dug_beside_water_fills_up() {
        let s = flat_server();
        // A pool of water with a wall, then the wall is removed.
        for x in 0..3 {
            for z in 0..3 {
                place(&s, "water", (x, -60, z));
            }
        }
        for z in -10..=12 {
            place(&s, "stone", (3, -60, z));
        }
        run(&s, 40);
        assert_eq!(level(&s, 4, -60, 1), None, "the wall holds");
        s.edit_block((3, -60, 1), 0).unwrap();
        run(&s, 40);
        assert!(level(&s, 3, -60, 1).is_some() && level(&s, 4, -60, 1).is_some(), "water flows through the gap");
    }

    /// Times a large flood. Run with
    /// `cargo test --release -- --ignored --nocapture flood_speed`.
    #[test]
    #[ignore = "measurement"]
    fn flood_speed() {
        let s = flat_server();
        let water = s.world.blocks().parse_state("water").unwrap();
        let cells: Vec<_> = (0..30).flat_map(|x| (0..30).flat_map(move |z| (0..30).map(move |y| ((x, -50 + y, z), water)))).collect();
        s.edit_many(&cells);
        let started = std::time::Instant::now();
        let mut worst = std::time::Duration::ZERO;
        for tick in 0..600 {
            let t = std::time::Instant::now();
            let now = s.advance_world();
            s.run_scheduled(now);
            worst = worst.max(t.elapsed());
            if tick > 20 && t.elapsed().as_micros() < 50 {
                println!("settled after {tick} ticks");
                break;
            }
        }
        println!("27000 water blocks: {:?} total, worst tick {worst:?}", started.elapsed());
    }

    #[test]
    fn strength_counts_down_and_falling_is_full() {
        assert_eq!([strength(0), strength(1), strength(7), strength(8)], [8, 7, 1, 8]);
    }

    #[test]
    fn a_ray_looks_the_way_a_player_faces() {
        // Yaw 0 faces south (+z), pitch positive looks down.
        let south = cast((0.5, 10.5, 0.5), 0.0, 0.0, 5.0, |c| c.2 >= 3).unwrap();
        assert_eq!((south.hit, south.before), ((0, 10, 3), Some((0, 10, 2))));
        let east = cast((0.5, 10.5, 0.5), -90.0, 0.0, 5.0, |c| c.0 >= 3).unwrap();
        assert_eq!(east.hit.0, 3);
        let down = cast((0.5, 10.5, 0.5), 0.0, 90.0, 5.0, |c| c.1 <= 7).unwrap();
        assert_eq!(down.hit, (0, 7, 0));
        assert!(cast((0.5, 10.5, 0.5), 0.0, 0.0, 2.0, |c| c.2 >= 3).is_none(), "out of reach");
    }
}
