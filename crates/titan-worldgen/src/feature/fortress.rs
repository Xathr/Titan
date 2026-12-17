//! The blocks of a nether fortress's pieces, as `NetherFortressPieces` places them in a chunk.

use super::Wg;
use super::pieces::{Canvas, turned};
use crate::fortress::Part;
use crate::surface::Palette;

type Pos = (i32, i32, i32);

const NB: &str = "nether_bricks";
const AIR: &str = "air";
const NS: &str = "nether_brick_fence[north=true,south=true]";
const WE: &str = "nether_brick_fence[east=true,west=true]";
const NSE: &str = "nether_brick_fence[east=true,north=true,south=true]";
const NSW: &str = "nether_brick_fence[north=true,south=true,west=true]";

/// Every block state a fortress places (each is also made known turned every way).
const SPECS: &[&str] = &[
    NB,
    "nether_brick_fence",
    NS,
    WE,
    NSE,
    NSW,
    "nether_brick_fence[west=true]",
    "nether_brick_fence[east=true]",
    "nether_brick_fence[east=true,north=true]",
    "nether_brick_fence[north=true,west=true]",
    "nether_brick_fence[east=true,south=true]",
    "nether_brick_fence[south=true,west=true]",
    "nether_brick_stairs[facing=south]",
    "nether_brick_stairs[facing=north]",
    "nether_brick_stairs[facing=east]",
    "nether_brick_stairs[facing=west]",
    "soul_sand",
    "nether_wart",
    "lava",
    "spawner",
];

/// Makes every block state a fortress can place known.
pub(super) fn register(palette: &mut Palette) {
    for spec in SPECS {
        for orientation in 0..4 {
            palette.id(&turned(spec, orientation));
        }
    }
    // The dried ghasts by the nether's fossils.
    for facing in ["north", "east", "south", "west"] {
        palette.id(&format!("dried_ghast[facing={facing},hydration=0,waterlogged=false]"));
    }
}

fn b(c: &mut Canvas<'_>, from: Pos, to: Pos, block: &str) {
    c.boxed(from, to, block, block, false);
}

/// Posts of bricks down to the ground under the spots of a piece.
fn columns(c: &mut Canvas<'_>, xs: std::ops::RangeInclusive<i32>, zs: std::ops::RangeInclusive<i32>) {
    for x in xs {
        for z in zs.clone() {
            c.column_down(NB, x, -1, z);
        }
    }
}

pub(super) fn place(c: &mut Canvas<'_>, part: Part, random: &mut Wg) {
    match part {
        Part::BridgeStraight => {
            b(c, (0, 3, 0), (4, 4, 18), NB);
            b(c, (1, 5, 0), (3, 7, 18), AIR);
            b(c, (0, 5, 0), (0, 5, 18), NB);
            b(c, (4, 5, 0), (4, 5, 18), NB);
            b(c, (0, 2, 0), (4, 2, 5), NB);
            b(c, (0, 2, 13), (4, 2, 18), NB);
            b(c, (0, 0, 0), (4, 1, 3), NB);
            b(c, (0, 0, 15), (4, 1, 18), NB);
            for x in 0..=4 {
                for z in 0..=2 {
                    c.column_down(NB, x, -1, z);
                    c.column_down(NB, x, -1, 18 - z);
                }
            }
            b(c, (0, 1, 1), (0, 4, 1), NSE);
            b(c, (0, 3, 4), (0, 4, 4), NSE);
            b(c, (0, 3, 14), (0, 4, 14), NSE);
            b(c, (0, 1, 17), (0, 4, 17), NSE);
            b(c, (4, 1, 1), (4, 4, 1), NSW);
            b(c, (4, 3, 4), (4, 4, 4), NSW);
            b(c, (4, 3, 14), (4, 4, 14), NSW);
            b(c, (4, 1, 17), (4, 4, 17), NSW);
        }
        Part::BridgeCrossing => {
            b(c, (7, 3, 0), (11, 4, 18), NB);
            b(c, (0, 3, 7), (18, 4, 11), NB);
            b(c, (8, 5, 0), (10, 7, 18), AIR);
            b(c, (0, 5, 8), (18, 7, 10), AIR);
            b(c, (7, 5, 0), (7, 5, 7), NB);
            b(c, (7, 5, 11), (7, 5, 18), NB);
            b(c, (11, 5, 0), (11, 5, 7), NB);
            b(c, (11, 5, 11), (11, 5, 18), NB);
            b(c, (0, 5, 7), (7, 5, 7), NB);
            b(c, (11, 5, 7), (18, 5, 7), NB);
            b(c, (0, 5, 11), (7, 5, 11), NB);
            b(c, (11, 5, 11), (18, 5, 11), NB);
            b(c, (7, 2, 0), (11, 2, 5), NB);
            b(c, (7, 2, 13), (11, 2, 18), NB);
            b(c, (7, 0, 0), (11, 1, 3), NB);
            b(c, (7, 0, 15), (11, 1, 18), NB);
            for x in 7..=11 {
                for z in 0..=2 {
                    c.column_down(NB, x, -1, z);
                    c.column_down(NB, x, -1, 18 - z);
                }
            }
            b(c, (0, 2, 7), (5, 2, 11), NB);
            b(c, (13, 2, 7), (18, 2, 11), NB);
            b(c, (0, 0, 7), (3, 1, 11), NB);
            b(c, (15, 0, 7), (18, 1, 11), NB);
            for x in 0..=2 {
                for z in 7..=11 {
                    c.column_down(NB, x, -1, z);
                    c.column_down(NB, 18 - x, -1, z);
                }
            }
        }
        Part::RoomCrossing => {
            b(c, (0, 0, 0), (6, 1, 6), NB);
            b(c, (0, 2, 0), (6, 7, 6), AIR);
            b(c, (0, 2, 0), (1, 6, 0), NB);
            b(c, (0, 2, 6), (1, 6, 6), NB);
            b(c, (5, 2, 0), (6, 6, 0), NB);
            b(c, (5, 2, 6), (6, 6, 6), NB);
            b(c, (0, 2, 0), (0, 6, 1), NB);
            b(c, (0, 2, 5), (0, 6, 6), NB);
            b(c, (6, 2, 0), (6, 6, 1), NB);
            b(c, (6, 2, 5), (6, 6, 6), NB);
            b(c, (2, 6, 0), (4, 6, 0), NB);
            b(c, (2, 5, 0), (4, 5, 0), WE);
            b(c, (2, 6, 6), (4, 6, 6), NB);
            b(c, (2, 5, 6), (4, 5, 6), WE);
            b(c, (0, 6, 2), (0, 6, 4), NB);
            b(c, (0, 5, 2), (0, 5, 4), NS);
            b(c, (6, 6, 2), (6, 6, 4), NB);
            b(c, (6, 5, 2), (6, 5, 4), NS);
            columns(c, 0..=6, 0..=6);
        }
        Part::StairsRoom => {
            b(c, (0, 0, 0), (6, 1, 6), NB);
            b(c, (0, 2, 0), (6, 10, 6), AIR);
            b(c, (0, 2, 0), (1, 8, 0), NB);
            b(c, (5, 2, 0), (6, 8, 0), NB);
            b(c, (0, 2, 1), (0, 8, 6), NB);
            b(c, (6, 2, 1), (6, 8, 6), NB);
            b(c, (1, 2, 6), (5, 8, 6), NB);
            b(c, (0, 3, 2), (0, 5, 4), NS);
            b(c, (6, 3, 2), (6, 5, 2), NS);
            b(c, (6, 3, 4), (6, 5, 4), NS);
            c.place(NB, 5, 2, 5);
            b(c, (4, 2, 5), (4, 3, 5), NB);
            b(c, (3, 2, 5), (3, 4, 5), NB);
            b(c, (2, 2, 5), (2, 5, 5), NB);
            b(c, (1, 2, 5), (1, 6, 5), NB);
            b(c, (1, 7, 1), (5, 7, 4), NB);
            b(c, (6, 8, 2), (6, 8, 4), AIR);
            b(c, (2, 6, 0), (4, 8, 0), NB);
            b(c, (2, 5, 0), (4, 5, 0), WE);
            columns(c, 0..=6, 0..=6);
        }
        Part::MonsterThrone => {
            b(c, (0, 2, 0), (6, 7, 7), AIR);
            b(c, (1, 0, 0), (5, 1, 7), NB);
            b(c, (1, 2, 1), (5, 2, 7), NB);
            b(c, (1, 3, 2), (5, 3, 7), NB);
            b(c, (1, 4, 3), (5, 4, 7), NB);
            b(c, (1, 2, 0), (1, 4, 2), NB);
            b(c, (5, 2, 0), (5, 4, 2), NB);
            b(c, (1, 5, 2), (1, 5, 3), NB);
            b(c, (5, 5, 2), (5, 5, 3), NB);
            b(c, (0, 5, 3), (0, 5, 8), NB);
            b(c, (6, 5, 3), (6, 5, 8), NB);
            b(c, (1, 5, 8), (5, 5, 8), NB);
            c.place("nether_brick_fence[west=true]", 1, 6, 3);
            c.place("nether_brick_fence[east=true]", 5, 6, 3);
            c.place("nether_brick_fence[east=true,north=true]", 0, 6, 3);
            c.place("nether_brick_fence[north=true,west=true]", 6, 6, 3);
            b(c, (0, 6, 4), (0, 6, 7), NS);
            b(c, (6, 6, 4), (6, 6, 7), NS);
            c.place("nether_brick_fence[east=true,south=true]", 0, 6, 8);
            c.place("nether_brick_fence[south=true,west=true]", 6, 6, 8);
            b(c, (1, 6, 8), (5, 6, 8), WE);
            c.place("nether_brick_fence[east=true]", 1, 7, 8);
            b(c, (2, 7, 8), (4, 7, 8), WE);
            c.place("nether_brick_fence[west=true]", 5, 7, 8);
            c.place("nether_brick_fence[east=true]", 2, 8, 8);
            c.place(WE, 3, 8, 8);
            c.place("nether_brick_fence[west=true]", 4, 8, 8);
            let spot = c.world(3, 5, 5);
            if c.inside(spot) {
                c.place("spawner", 3, 5, 5);
                c.region.note_creature(spot, "blaze_spawner");
            }
            columns(c, 0..=6, 0..=6);
        }
        Part::CastleEntrance | Part::CastleStalkRoom => {
            b(c, (0, 3, 0), (12, 4, 12), NB);
            b(c, (0, 5, 0), (12, 13, 12), AIR);
            b(c, (0, 5, 0), (1, 12, 12), NB);
            b(c, (11, 5, 0), (12, 12, 12), NB);
            b(c, (2, 5, 11), (4, 12, 12), NB);
            b(c, (8, 5, 11), (10, 12, 12), NB);
            b(c, (5, 9, 11), (7, 12, 12), NB);
            b(c, (2, 5, 0), (4, 12, 1), NB);
            b(c, (8, 5, 0), (10, 12, 1), NB);
            b(c, (5, 9, 0), (7, 12, 1), NB);
            b(c, (2, 11, 2), (10, 12, 10), NB);
            if part == Part::CastleEntrance {
                b(c, (5, 8, 0), (7, 8, 0), "nether_brick_fence");
            }
            for i in (1..=11).step_by(2) {
                b(c, (i, 10, 0), (i, 11, 0), WE);
                b(c, (i, 10, 12), (i, 11, 12), WE);
                b(c, (0, 10, i), (0, 11, i), NS);
                b(c, (12, 10, i), (12, 11, i), NS);
                c.place(NB, i, 13, 0);
                c.place(NB, i, 13, 12);
                c.place(NB, 0, 13, i);
                c.place(NB, 12, 13, i);
                if i == 11 {
                    continue;
                }
                c.place(WE, i + 1, 13, 0);
                c.place(WE, i + 1, 13, 12);
                c.place(NS, 0, 13, i + 1);
                c.place(NS, 12, 13, i + 1);
            }
            c.place("nether_brick_fence[east=true,north=true]", 0, 13, 0);
            c.place("nether_brick_fence[east=true,south=true]", 0, 13, 12);
            c.place("nether_brick_fence[south=true,west=true]", 12, 13, 12);
            c.place("nether_brick_fence[north=true,west=true]", 12, 13, 0);
            for z in (3..=9).step_by(2) {
                b(c, (1, 7, z), (1, 8, z), NSW);
                b(c, (11, 7, z), (11, 8, z), NSE);
            }
            if part == Part::CastleEntrance {
                castle_floor(c);
                b(c, (5, 5, 5), (7, 5, 7), NB);
                b(c, (6, 1, 6), (6, 4, 6), AIR);
                c.place(NB, 6, 0, 6);
                c.place("lava", 6, 5, 6);
            } else {
                stalk_room(c);
            }
        }
        Part::CastleSmallCorridor => {
            b(c, (0, 0, 0), (4, 1, 4), NB);
            b(c, (0, 2, 0), (4, 5, 4), AIR);
            b(c, (0, 2, 0), (0, 5, 4), NB);
            b(c, (4, 2, 0), (4, 5, 4), NB);
            b(c, (0, 3, 1), (0, 4, 1), NS);
            b(c, (0, 3, 3), (0, 4, 3), NS);
            b(c, (4, 3, 1), (4, 4, 1), NS);
            b(c, (4, 3, 3), (4, 4, 3), NS);
            b(c, (0, 6, 0), (4, 6, 4), NB);
            columns(c, 0..=4, 0..=4);
        }
        Part::CastleSmallCorridorRightTurn { chest } => {
            b(c, (0, 0, 0), (4, 1, 4), NB);
            b(c, (0, 2, 0), (4, 5, 4), AIR);
            b(c, (0, 2, 0), (0, 5, 4), NB);
            b(c, (0, 3, 1), (0, 4, 1), NS);
            b(c, (0, 3, 3), (0, 4, 3), NS);
            b(c, (4, 2, 0), (4, 5, 0), NB);
            b(c, (1, 2, 4), (4, 5, 4), NB);
            b(c, (1, 3, 4), (1, 4, 4), WE);
            b(c, (3, 3, 4), (3, 4, 4), WE);
            if chest && c.inside(c.world(1, 2, 3)) {
                c.chest(1, 2, 3, "chests/nether_bridge", random);
            }
            b(c, (0, 6, 0), (4, 6, 4), NB);
            columns(c, 0..=4, 0..=4);
        }
        Part::CastleSmallCorridorLeftTurn { chest } => {
            b(c, (0, 0, 0), (4, 1, 4), NB);
            b(c, (0, 2, 0), (4, 5, 4), AIR);
            b(c, (4, 2, 0), (4, 5, 4), NB);
            b(c, (4, 3, 1), (4, 4, 1), NS);
            b(c, (4, 3, 3), (4, 4, 3), NS);
            b(c, (0, 2, 0), (0, 5, 0), NB);
            b(c, (0, 2, 4), (3, 5, 4), NB);
            b(c, (1, 3, 4), (1, 4, 4), WE);
            b(c, (3, 3, 4), (3, 4, 4), WE);
            if chest && c.inside(c.world(3, 2, 3)) {
                c.chest(3, 2, 3, "chests/nether_bridge", random);
            }
            b(c, (0, 6, 0), (4, 6, 4), NB);
            columns(c, 0..=4, 0..=4);
        }
        Part::CastleCorridorStairs => {
            let stairs = "nether_brick_stairs[facing=south]";
            for step in 0..=9 {
                let floor = (7 - step).max(1);
                let roof = (floor + 5).max(14 - step).min(13);
                let z = step;
                b(c, (0, 0, z), (4, floor, z), NB);
                b(c, (1, floor + 1, z), (3, roof - 1, z), AIR);
                if step <= 6 {
                    c.place(stairs, 1, floor + 1, z);
                    c.place(stairs, 2, floor + 1, z);
                    c.place(stairs, 3, floor + 1, z);
                }
                b(c, (0, roof, z), (4, roof, z), NB);
                b(c, (0, floor + 1, z), (0, roof - 1, z), NB);
                b(c, (4, floor + 1, z), (4, roof - 1, z), NB);
                if step & 1 == 0 {
                    b(c, (0, floor + 2, z), (0, floor + 3, z), NS);
                    b(c, (4, floor + 2, z), (4, floor + 3, z), NS);
                }
                for x in 0..=4 {
                    c.column_down(NB, x, -1, z);
                }
            }
        }
        Part::CastleCorridorTBalcony => {
            b(c, (0, 0, 0), (8, 1, 8), NB);
            b(c, (0, 2, 0), (8, 5, 8), AIR);
            b(c, (0, 6, 0), (8, 6, 5), NB);
            b(c, (0, 2, 0), (2, 5, 0), NB);
            b(c, (6, 2, 0), (8, 5, 0), NB);
            b(c, (1, 3, 0), (1, 4, 0), WE);
            b(c, (7, 3, 0), (7, 4, 0), WE);
            b(c, (0, 2, 4), (8, 2, 8), NB);
            b(c, (1, 1, 4), (2, 2, 4), AIR);
            b(c, (6, 1, 4), (7, 2, 4), AIR);
            b(c, (1, 3, 8), (7, 3, 8), WE);
            c.place("nether_brick_fence[east=true,south=true]", 0, 3, 8);
            c.place("nether_brick_fence[south=true,west=true]", 8, 3, 8);
            b(c, (0, 3, 6), (0, 3, 7), NS);
            b(c, (8, 3, 6), (8, 3, 7), NS);
            b(c, (0, 3, 4), (0, 5, 5), NB);
            b(c, (8, 3, 4), (8, 5, 5), NB);
            b(c, (1, 3, 5), (2, 5, 5), NB);
            b(c, (6, 3, 5), (7, 5, 5), NB);
            b(c, (1, 4, 5), (1, 5, 5), WE);
            b(c, (7, 4, 5), (7, 5, 5), WE);
            for z in 0..=5 {
                for x in 0..=8 {
                    c.column_down(NB, x, -1, z);
                }
            }
        }
        Part::CastleSmallCorridorCrossing => {
            b(c, (0, 0, 0), (4, 1, 4), NB);
            b(c, (0, 2, 0), (4, 5, 4), AIR);
            b(c, (0, 2, 0), (0, 5, 0), NB);
            b(c, (4, 2, 0), (4, 5, 0), NB);
            b(c, (0, 2, 4), (0, 5, 4), NB);
            b(c, (4, 2, 4), (4, 5, 4), NB);
            b(c, (0, 6, 0), (4, 6, 4), NB);
            columns(c, 0..=4, 0..=4);
        }
        Part::BridgeEndFiller { seed } => {
            // Its own random, from its seed: the game's `createThreadLocalInstance`, a legacy random.
            let mut own = crate::random::LegacyRandom::new(i64::from(seed));
            for x in 0..=4 {
                for y in 3..=4 {
                    let z = own.next_int_bounded(8);
                    b(c, (x, y, 0), (x, y, z), NB);
                }
            }
            let z = own.next_int_bounded(8);
            b(c, (0, 5, 0), (0, 5, z), NB);
            let z = own.next_int_bounded(8);
            b(c, (4, 5, 0), (4, 5, z), NB);
            for x in 0..=4 {
                let z = own.next_int_bounded(5);
                b(c, (x, 2, 0), (x, 2, z), NB);
            }
            for x in 0..=4 {
                for y in 0..=1 {
                    let z = own.next_int_bounded(3);
                    b(c, (x, y, 0), (x, y, z), NB);
                }
            }
        }
    }
}

/// The floor and posts of the castle's two big rooms.
fn castle_floor(c: &mut Canvas<'_>) {
    b(c, (4, 2, 0), (8, 2, 12), NB);
    b(c, (0, 2, 4), (12, 2, 8), NB);
    b(c, (4, 0, 0), (8, 1, 3), NB);
    b(c, (4, 0, 9), (8, 1, 12), NB);
    b(c, (0, 0, 4), (3, 1, 8), NB);
    b(c, (9, 0, 4), (12, 1, 8), NB);
    for x in 4..=8 {
        for z in 0..=2 {
            c.column_down(NB, x, -1, z);
            c.column_down(NB, x, -1, 12 - z);
        }
    }
    for x in 0..=2 {
        for z in 4..=8 {
            c.column_down(NB, x, -1, z);
            c.column_down(NB, 12 - x, -1, z);
        }
    }
}

/// The nether wart garden of the stalk room, with its stair up.
fn stalk_room(c: &mut Canvas<'_>) {
    let stairs = "nether_brick_stairs[facing=north]";
    for i in 0..=6 {
        let z = i + 4;
        for x in 5..=7 {
            c.place(stairs, x, 5 + i, z);
        }
        if (5..=8).contains(&z) {
            b(c, (5, 5, z), (7, i + 4, z), NB);
        } else if (9..=10).contains(&z) {
            b(c, (5, 8, z), (7, i + 4, z), NB);
        }
        if i >= 1 {
            b(c, (5, 6 + i, z), (7, 9 + i, z), AIR);
        }
    }
    for x in 5..=7 {
        c.place(stairs, x, 12, 11);
    }
    b(c, (5, 6, 7), (5, 7, 7), NSE);
    b(c, (7, 6, 7), (7, 7, 7), NSW);
    b(c, (5, 13, 12), (7, 13, 12), AIR);
    b(c, (2, 5, 2), (3, 5, 3), NB);
    b(c, (2, 5, 9), (3, 5, 10), NB);
    b(c, (2, 5, 4), (2, 5, 8), NB);
    b(c, (9, 5, 2), (10, 5, 3), NB);
    b(c, (9, 5, 9), (10, 5, 10), NB);
    b(c, (10, 5, 4), (10, 5, 8), NB);
    let (east, west) = ("nether_brick_stairs[facing=east]", "nether_brick_stairs[facing=west]");
    for z in [2, 3, 9, 10] {
        c.place(west, 4, 5, z);
    }
    for z in [2, 3, 9, 10] {
        c.place(east, 8, 5, z);
    }
    b(c, (3, 4, 4), (4, 4, 8), "soul_sand");
    b(c, (8, 4, 4), (9, 4, 8), "soul_sand");
    b(c, (3, 5, 4), (4, 5, 8), "nether_wart");
    b(c, (8, 5, 4), (9, 5, 8), "nether_wart");
    castle_floor(c);
}
