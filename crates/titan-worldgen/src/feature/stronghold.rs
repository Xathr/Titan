//! The blocks of a stronghold's pieces, as `StrongholdPieces` places them in a chunk.

use super::pieces::{Canvas, turned};
use super::Wg;
use crate::surface::Palette;
use crate::stronghold::{Door, Hall, Room};

type Pos = (i32, i32, i32);

const CAVE_AIR: &str = "cave_air";
const BRICKS: &str = "stone_bricks";
const SLAB: &str = "smooth_stone_slab";

/// Every block state a stronghold places (each is also made known turned every way).
const SPECS: &[&str] = &[
    "stone_bricks",
    "cracked_stone_bricks",
    "mossy_stone_bricks",
    "infested_stone_bricks",
    "cave_air",
    "cobblestone",
    "oak_planks",
    "bookshelf",
    "cobweb",
    "water",
    "lava",
    "spawner",
    "torch",
    "end_portal",
    "smooth_stone_slab",
    "smooth_stone_slab[type=double]",
    "stone_brick_slab",
    "wall_torch[facing=north]",
    "wall_torch[facing=east]",
    "wall_torch[facing=south]",
    "wall_torch[facing=west]",
    "ladder[facing=west]",
    "ladder[facing=south]",
    "stone_button[face=wall,facing=north]",
    "stone_button[face=wall,facing=south]",
    "cobblestone_stairs[facing=south]",
    "stone_brick_stairs[facing=north]",
    "iron_bars[north=true,south=true]",
    "iron_bars[east=true,north=true,south=true]",
    "iron_bars[east=true,west=true]",
    "iron_bars[west=true]",
    "iron_bars[east=true]",
    "oak_fence[east=true,west=true]",
    "oak_fence[north=true,south=true]",
    "oak_fence[east=true,north=true]",
    "oak_fence[east=true,south=true]",
    "oak_fence[north=true,west=true]",
    "oak_fence[south=true,west=true]",
    "oak_fence[east=true]",
    "oak_fence[west=true]",
    "oak_fence[east=true,north=true,south=true,west=true]",
];

const DOORS: [&str; 2] = ["oak_door", "iron_door"];

fn door_spec(name: &str, facing: &str, upper: bool) -> String {
    format!("{name}[facing={facing},half={},hinge=left]", if upper { "upper" } else { "lower" })
}

fn frame_spec(facing: &str, eye: bool) -> String {
    format!("end_portal_frame[eye={eye},facing={facing}]")
}

/// Makes every block state a stronghold can place known.
pub(super) fn register(palette: &mut Palette) {
    let mut specs: Vec<String> = SPECS.iter().map(|s| (*s).to_owned()).collect();
    for name in DOORS {
        for facing in ["north", "west"] {
            for upper in [false, true] {
                specs.push(door_spec(name, facing, upper));
            }
        }
    }
    for facing in ["north", "east", "south", "west"] {
        for eye in [false, true] {
            specs.push(frame_spec(facing, eye));
        }
    }
    for spec in specs {
        for orientation in 0..4 {
            palette.id(&turned(&spec, orientation));
        }
    }
}

/// `SmoothStoneSelector` over a box: cracked, mossy, infested or plain bricks for its faces, air inside.
fn stone_box(c: &mut Canvas<'_>, random: &mut Wg, from: Pos, to: Pos, skip_air: bool) {
    for y in from.1..=to.1 {
        for x in from.0..=to.0 {
            for z in from.2..=to.2 {
                if skip_air && matches!(c.ctx.name(c.get(x, y, z)), "air" | "cave_air" | "void_air") {
                    continue;
                }
                let edge = y == from.1 || y == to.1 || x == from.0 || x == to.0 || z == from.2 || z == to.2;
                let spec = if edge {
                    let pick = random.next_float();
                    if pick < 0.2 {
                        "cracked_stone_bricks"
                    } else if pick < 0.5 {
                        "mossy_stone_bricks"
                    } else if pick < 0.55 {
                        "infested_stone_bricks"
                    } else {
                        BRICKS
                    }
                } else {
                    CAVE_AIR
                };
                c.place(spec, x, y, z);
            }
        }
    }
}

fn maybe(c: &mut Canvas<'_>, random: &mut Wg, chance: f32, spec: &str, x: i32, y: i32, z: i32) {
    if random.next_float() < chance {
        c.place(spec, x, y, z);
    }
}

fn air(c: &mut Canvas<'_>, from: Pos, to: Pos) {
    c.boxed(from, to, CAVE_AIR, CAVE_AIR, false);
}

/// `generateSmallDoor`: a doorway three wide and three high.
fn doorway(c: &mut Canvas<'_>, door: Door, x: i32, y: i32, z: i32) {
    match door {
        Door::Opening => air(c, (x, y, z), (x + 2, y + 2, z)),
        Door::Wood | Door::Iron => {
            for (dx, dy) in [(0, 0), (0, 1), (0, 2), (1, 2), (2, 2), (2, 1), (2, 0)] {
                c.place(BRICKS, x + dx, y + dy, z);
            }
            let name = if door == Door::Wood { "oak_door" } else { "iron_door" };
            c.place(&door_spec(name, "north", false), x + 1, y, z);
            c.place(&door_spec(name, "north", true), x + 1, y + 1, z);
            if door == Door::Iron {
                c.place("stone_button[face=wall,facing=north]", x + 2, y + 1, z + 1);
                c.place("stone_button[face=wall,facing=south]", x + 2, y + 1, z - 1);
            }
        }
        Door::Grates => {
            c.place(CAVE_AIR, x + 1, y, z);
            c.place(CAVE_AIR, x + 1, y + 1, z);
            c.place("iron_bars[west=true]", x, y, z);
            c.place("iron_bars[west=true]", x, y + 1, z);
            c.place("iron_bars[east=true,west=true]", x, y + 2, z);
            c.place("iron_bars[east=true,west=true]", x + 1, y + 2, z);
            c.place("iron_bars[east=true,west=true]", x + 2, y + 2, z);
            c.place("iron_bars[east=true]", x + 2, y + 1, z);
            c.place("iron_bars[east=true]", x + 2, y, z);
        }
    }
}

/// Places the part of a stronghold piece in the canvas's chunk.
pub(super) fn place(c: &mut Canvas<'_>, hall: &Hall, random: &mut Wg) {
    let door = hall.door;
    let o = hall.orientation;
    match hall.room {
        Room::Straight { left, right } => {
            stone_box(c, random, (0, 0, 0), (4, 4, 6), true);
            doorway(c, door, 1, 1, 0);
            doorway(c, Door::Opening, 1, 1, 6);
            maybe(c, random, 0.1, "wall_torch[facing=east]", 1, 2, 1);
            maybe(c, random, 0.1, "wall_torch[facing=west]", 3, 2, 1);
            maybe(c, random, 0.1, "wall_torch[facing=east]", 1, 2, 5);
            maybe(c, random, 0.1, "wall_torch[facing=west]", 3, 2, 5);
            if left {
                air(c, (0, 1, 2), (0, 3, 4));
            }
            if right {
                air(c, (4, 1, 2), (4, 3, 4));
            }
        }
        Room::PrisonHall => prison_hall(c, random, door),
        Room::LeftTurn | Room::RightTurn => {
            stone_box(c, random, (0, 0, 0), (4, 4, 4), true);
            doorway(c, door, 1, 1, 0);
            let west_side = (o == 0 || o == 1) == (hall.room == Room::LeftTurn);
            if west_side {
                air(c, (0, 1, 1), (0, 3, 3));
            } else {
                air(c, (4, 1, 1), (4, 3, 3));
            }
        }
        Room::RoomCrossing { kind } => room_crossing(c, random, door, kind),
        Room::StraightStairsDown => {
            stone_box(c, random, (0, 0, 0), (4, 10, 7), true);
            doorway(c, door, 1, 7, 0);
            doorway(c, Door::Opening, 1, 1, 7);
            for i in 0..6 {
                for x in 1..=3 {
                    c.place("cobblestone_stairs[facing=south]", x, 6 - i, 1 + i);
                }
                if i < 5 {
                    for x in 1..=3 {
                        c.place(BRICKS, x, 5 - i, 1 + i);
                    }
                }
            }
        }
        Room::StairsDown { .. } => {
            stone_box(c, random, (0, 0, 0), (4, 10, 4), true);
            doorway(c, door, 1, 7, 0);
            doorway(c, Door::Opening, 1, 1, 4);
            for (spec, x, y, z) in [
                (BRICKS, 2, 6, 1),
                (BRICKS, 1, 5, 1),
                (SLAB, 1, 6, 1),
                (BRICKS, 1, 5, 2),
                (BRICKS, 1, 4, 3),
                (SLAB, 1, 5, 3),
                (BRICKS, 2, 4, 3),
                (BRICKS, 3, 3, 3),
                (SLAB, 3, 4, 3),
                (BRICKS, 3, 3, 2),
                (BRICKS, 3, 2, 1),
                (SLAB, 3, 3, 1),
                (BRICKS, 2, 2, 1),
                (BRICKS, 1, 1, 1),
                (SLAB, 1, 2, 1),
                (BRICKS, 1, 1, 2),
                (SLAB, 1, 1, 3),
            ] {
                c.place(spec, x, y, z);
            }
        }
        Room::FiveCrossing { left_low, left_high, right_low, right_high } => {
            stone_box(c, random, (0, 0, 0), (9, 8, 10), true);
            doorway(c, door, 4, 3, 0);
            if left_low {
                air(c, (0, 3, 1), (0, 5, 3));
            }
            if right_low {
                air(c, (9, 3, 1), (9, 5, 3));
            }
            if left_high {
                air(c, (0, 5, 7), (0, 7, 9));
            }
            if right_high {
                air(c, (9, 5, 7), (9, 7, 9));
            }
            air(c, (5, 1, 10), (7, 3, 10));
            stone_box(c, random, (1, 2, 1), (8, 2, 6), false);
            stone_box(c, random, (4, 1, 5), (4, 4, 9), false);
            stone_box(c, random, (8, 1, 5), (8, 4, 9), false);
            stone_box(c, random, (1, 4, 7), (3, 4, 9), false);
            stone_box(c, random, (1, 3, 5), (3, 3, 6), false);
            c.fill((1, 3, 4), (3, 3, 4), SLAB);
            c.fill((1, 4, 6), (3, 4, 6), SLAB);
            stone_box(c, random, (5, 1, 7), (7, 1, 8), false);
            c.fill((5, 1, 9), (7, 1, 9), SLAB);
            c.fill((5, 2, 7), (7, 2, 7), SLAB);
            c.fill((4, 5, 7), (4, 5, 9), SLAB);
            c.fill((8, 5, 7), (8, 5, 9), SLAB);
            c.fill((5, 5, 7), (7, 5, 9), "smooth_stone_slab[type=double]");
            c.place("wall_torch[facing=south]", 6, 5, 6);
        }
        Room::ChestCorridor => {
            stone_box(c, random, (0, 0, 0), (4, 4, 6), true);
            doorway(c, door, 1, 1, 0);
            doorway(c, Door::Opening, 1, 1, 6);
            c.fill((3, 1, 2), (3, 1, 4), BRICKS);
            for (x, y, z) in [(3, 1, 1), (3, 1, 5), (3, 2, 2), (3, 2, 4), (2, 1, 2), (2, 1, 3), (2, 1, 4)] {
                c.place("stone_brick_slab", x, y, z);
            }
            let spot = c.world(3, 2, 3);
            if c.inside(spot) {
                c.chest(3, 2, 3, "chests/stronghold_corridor", random);
            }
        }
        Room::Library { tall } => library(c, random, door, tall),
        Room::PortalRoom => portal_room(c, random),
        Room::Filler { steps } => {
            for i in 0..steps {
                for x in 0..=4 {
                    c.place(BRICKS, x, 0, i);
                }
                for y in 1..=3 {
                    c.place(BRICKS, 0, y, i);
                    for x in 1..=3 {
                        c.place(CAVE_AIR, x, y, i);
                    }
                    c.place(BRICKS, 4, y, i);
                }
                for x in 0..=4 {
                    c.place(BRICKS, x, 4, i);
                }
            }
        }
    }
}

fn prison_hall(c: &mut Canvas<'_>, random: &mut Wg, door: Door) {
    stone_box(c, random, (0, 0, 0), (8, 4, 10), true);
    doorway(c, door, 1, 1, 0);
    air(c, (1, 1, 10), (3, 3, 10));
    for z in [1, 3, 7, 9] {
        stone_box(c, random, (4, 1, z), (4, 3, z), false);
    }
    for y in 1..=3 {
        c.place("iron_bars[north=true,south=true]", 4, y, 4);
        c.place("iron_bars[east=true,north=true,south=true]", 4, y, 5);
        c.place("iron_bars[north=true,south=true]", 4, y, 6);
        for x in 5..=7 {
            c.place("iron_bars[east=true,west=true]", x, y, 5);
        }
    }
    c.place("iron_bars[north=true,south=true]", 4, 3, 2);
    c.place("iron_bars[north=true,south=true]", 4, 3, 8);
    for z in [2, 8] {
        c.place(&door_spec("iron_door", "west", false), 4, 1, z);
        c.place(&door_spec("iron_door", "west", true), 4, 2, z);
    }
}

fn room_crossing(c: &mut Canvas<'_>, random: &mut Wg, door: Door, kind: i32) {
    stone_box(c, random, (0, 0, 0), (10, 6, 10), true);
    doorway(c, door, 4, 1, 0);
    air(c, (4, 1, 10), (6, 3, 10));
    air(c, (0, 1, 4), (0, 3, 6));
    air(c, (10, 1, 4), (10, 3, 6));
    match kind {
        0 => {
            for y in 1..=3 {
                c.place(BRICKS, 5, y, 5);
            }
            c.place("wall_torch[facing=west]", 4, 3, 5);
            c.place("wall_torch[facing=east]", 6, 3, 5);
            c.place("wall_torch[facing=south]", 5, 3, 4);
            c.place("wall_torch[facing=north]", 5, 3, 6);
            for (x, z) in [(4, 4), (4, 5), (4, 6), (6, 4), (6, 5), (6, 6), (5, 4), (5, 6)] {
                c.place(SLAB, x, 1, z);
            }
        }
        1 => {
            for i in 0..5 {
                c.place(BRICKS, 3, 1, 3 + i);
                c.place(BRICKS, 7, 1, 3 + i);
                c.place(BRICKS, 3 + i, 1, 3);
                c.place(BRICKS, 3 + i, 1, 7);
            }
            for y in 1..=3 {
                c.place(BRICKS, 5, y, 5);
            }
            c.place("water", 5, 4, 5);
        }
        2 => {
            for z in 1..=9 {
                c.place("cobblestone", 1, 3, z);
                c.place("cobblestone", 9, 3, z);
            }
            for x in 1..=9 {
                c.place("cobblestone", x, 3, 1);
                c.place("cobblestone", x, 3, 9);
            }
            for (x, y, z) in [(5, 1, 4), (5, 1, 6), (5, 3, 4), (5, 3, 6), (4, 1, 5), (6, 1, 5), (4, 3, 5), (6, 3, 5)] {
                c.place("cobblestone", x, y, z);
            }
            for y in 1..=3 {
                for (x, z) in [(4, 4), (6, 4), (4, 6), (6, 6)] {
                    c.place("cobblestone", x, y, z);
                }
            }
            c.place("wall_torch[facing=north]", 5, 3, 5);
            for z in 2..=8 {
                c.place("oak_planks", 2, 3, z);
                c.place("oak_planks", 3, 3, z);
                if z <= 3 || z >= 7 {
                    for x in 4..=6 {
                        c.place("oak_planks", x, 3, z);
                    }
                }
                c.place("oak_planks", 7, 3, z);
                c.place("oak_planks", 8, 3, z);
            }
            for y in 1..=3 {
                c.place("ladder[facing=west]", 9, y, 3);
            }
            c.chest(3, 4, 8, "chests/stronghold_crossing", random);
        }
        _ => {}
    }
}

fn library(c: &mut Canvas<'_>, random: &mut Wg, door: Door, tall: bool) {
    let height = if tall { 11 } else { 6 };
    stone_box(c, random, (0, 0, 0), (13, height - 1, 14), true);
    doorway(c, door, 4, 1, 0);
    for y in 1..=4 {
        for x in 2..=11 {
            for z in 1..=13 {
                if random.next_float() <= 0.07 {
                    c.place("cobweb", x, y, z);
                }
            }
        }
    }
    for d in 1..=13 {
        if (d - 1) % 4 == 0 {
            c.fill((1, 1, d), (1, 4, d), "oak_planks");
            c.fill((12, 1, d), (12, 4, d), "oak_planks");
            c.place("wall_torch[facing=east]", 2, 3, d);
            c.place("wall_torch[facing=west]", 11, 3, d);
            if tall {
                c.fill((1, 6, d), (1, 9, d), "oak_planks");
                c.fill((12, 6, d), (12, 9, d), "oak_planks");
            }
            continue;
        }
        c.fill((1, 1, d), (1, 4, d), "bookshelf");
        c.fill((12, 1, d), (12, 4, d), "bookshelf");
        if tall {
            c.fill((1, 6, d), (1, 9, d), "bookshelf");
            c.fill((12, 6, d), (12, 9, d), "bookshelf");
        }
    }
    for d in (3..12).step_by(2) {
        c.fill((3, 1, d), (4, 3, d), "bookshelf");
        c.fill((6, 1, d), (7, 3, d), "bookshelf");
        c.fill((9, 1, d), (10, 3, d), "bookshelf");
    }
    if tall {
        c.fill((1, 5, 1), (3, 5, 13), "oak_planks");
        c.fill((10, 5, 1), (12, 5, 13), "oak_planks");
        c.fill((4, 5, 1), (9, 5, 2), "oak_planks");
        c.fill((4, 5, 12), (9, 5, 13), "oak_planks");
        c.place("oak_planks", 9, 5, 11);
        c.place("oak_planks", 8, 5, 11);
        c.place("oak_planks", 9, 5, 10);
        let (we, ns) = ("oak_fence[east=true,west=true]", "oak_fence[north=true,south=true]");
        c.fill((3, 6, 3), (3, 6, 11), ns);
        c.fill((10, 6, 3), (10, 6, 9), ns);
        c.fill((4, 6, 2), (9, 6, 2), we);
        c.fill((4, 6, 12), (7, 6, 12), we);
        c.place("oak_fence[east=true,north=true]", 3, 6, 2);
        c.place("oak_fence[east=true,south=true]", 3, 6, 12);
        c.place("oak_fence[north=true,west=true]", 10, 6, 2);
        for i in 0..=2 {
            c.place("oak_fence[south=true,west=true]", 8 + i, 6, 12 - i);
            if i != 2 {
                c.place("oak_fence[east=true,north=true]", 8 + i, 6, 11 - i);
            }
        }
        for y in 1..=7 {
            c.place("ladder[facing=south]", 10, y, 13);
        }
        let (east, west) = ("oak_fence[east=true]", "oak_fence[west=true]");
        c.place(east, 6, 9, 7);
        c.place(west, 7, 9, 7);
        c.place(east, 6, 8, 7);
        c.place(west, 7, 8, 7);
        c.place("oak_fence[east=true,north=true,south=true,west=true]", 6, 7, 7);
        c.place("oak_fence[east=true,north=true,south=true,west=true]", 7, 7, 7);
        c.place(east, 5, 7, 7);
        c.place(west, 8, 7, 7);
        c.place("oak_fence[east=true,north=true]", 6, 7, 6);
        c.place("oak_fence[east=true,south=true]", 6, 7, 8);
        c.place("oak_fence[north=true,west=true]", 7, 7, 6);
        c.place("oak_fence[south=true,west=true]", 7, 7, 8);
        for (x, z) in [(5, 7), (8, 7), (6, 6), (6, 8), (7, 6), (7, 8)] {
            c.place("torch", x, 8, z);
        }
    }
    c.chest(3, 3, 5, "chests/stronghold_library", random);
    if tall {
        c.place(CAVE_AIR, 12, 9, 1);
        c.chest(12, 8, 1, "chests/stronghold_library", random);
    }
}

fn portal_room(c: &mut Canvas<'_>, random: &mut Wg) {
    stone_box(c, random, (0, 0, 0), (10, 7, 15), false);
    doorway(c, Door::Grates, 4, 1, 0);
    stone_box(c, random, (1, 6, 1), (1, 6, 14), false);
    stone_box(c, random, (9, 6, 1), (9, 6, 14), false);
    stone_box(c, random, (2, 6, 1), (8, 6, 2), false);
    stone_box(c, random, (2, 6, 14), (8, 6, 14), false);
    stone_box(c, random, (1, 1, 1), (2, 1, 4), false);
    stone_box(c, random, (8, 1, 1), (9, 1, 4), false);
    c.fill((1, 1, 1), (1, 1, 3), "lava");
    c.fill((9, 1, 1), (9, 1, 3), "lava");
    stone_box(c, random, (3, 1, 8), (7, 1, 12), false);
    c.fill((4, 1, 9), (6, 1, 11), "lava");
    for z in (3..14).step_by(2) {
        c.fill((0, 3, z), (0, 4, z), "iron_bars[north=true,south=true]");
        c.fill((10, 3, z), (10, 4, z), "iron_bars[north=true,south=true]");
    }
    for x in (2..9).step_by(2) {
        c.fill((x, 3, 15), (x, 4, 15), "iron_bars[east=true,west=true]");
    }
    stone_box(c, random, (4, 1, 5), (6, 1, 7), false);
    stone_box(c, random, (4, 2, 6), (6, 2, 7), false);
    stone_box(c, random, (4, 3, 7), (6, 3, 7), false);
    for x in 4..=6 {
        c.place("stone_brick_stairs[facing=north]", x, 1, 4);
        c.place("stone_brick_stairs[facing=north]", x, 2, 5);
        c.place("stone_brick_stairs[facing=north]", x, 3, 6);
    }
    let mut eyes = [false; 12];
    for eye in &mut eyes {
        *eye = random.next_float() > 0.9;
    }
    let frames = [("north", 4, 8), ("north", 5, 8), ("north", 6, 8), ("south", 4, 12), ("south", 5, 12), ("south", 6, 12), ("east", 3, 9), ("east", 3, 10), ("east", 3, 11), ("west", 7, 9), ("west", 7, 10), ("west", 7, 11)];
    for (i, (facing, x, z)) in frames.into_iter().enumerate() {
        c.place(&frame_spec(facing, eyes[i]), x, 3, z);
    }
    if eyes.iter().all(|e| *e) {
        for x in 4..=6 {
            for z in 9..=11 {
                c.place("end_portal", x, 3, z);
            }
        }
    }
    let spot = c.world(5, 3, 6);
    if c.inside(spot) {
        if let Some(&spawner) = c.ctx.ids.get("spawner") {
            c.region.set(spot.0, spot.1, spot.2, spawner);
            c.region.note_creature(spot, "silverfish_spawner");
        }
    }
}
