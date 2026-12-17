//! The layout of a nether fortress, as `NetherFortressPieces` lays it out: a
//! bridge crossing at the start, bridges and rooms picked by weight from each
//! open end, and through a castle entrance the halls of the castle, until the
//! pieces run out of room or depth; then the whole is moved to a height
//! between 48 and 70.

use crate::random::LegacyRandom;
use crate::structure::Bounds;

const NORTH: u8 = 0;
const EAST: u8 = 1;
const SOUTH: u8 = 2;
const WEST: u8 = 3;

/// What a piece of a fortress is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    BridgeStraight,
    /// The four-way bridge (the start is one).
    BridgeCrossing,
    RoomCrossing,
    StairsRoom,
    /// The blaze spawner's throne.
    MonsterThrone,
    CastleEntrance,
    CastleSmallCorridor,
    CastleSmallCorridorCrossing,
    CastleSmallCorridorRightTurn { chest: bool },
    CastleSmallCorridorLeftTurn { chest: bool },
    CastleCorridorStairs,
    CastleCorridorTBalcony,
    /// The nether wart garden.
    CastleStalkRoom,
    /// A broken-off end of bridge, its ragged shape from its own seed.
    BridgeEndFiller { seed: i32 },
}

/// One piece of a fortress.
#[derive(Clone, Debug)]
pub struct Laid {
    pub bounds: Bounds,
    pub part: Part,
    pub orientation: u8,
    depth: i32,
}

// The weighted kinds, bridge pieces then castle pieces.
const BRIDGE_STRAIGHT: usize = 0;
const BRIDGE_CROSSING: usize = 1;
const ROOM_CROSSING: usize = 2;
const STAIRS_ROOM: usize = 3;
const MONSTER_THRONE: usize = 4;
const CASTLE_ENTRANCE: usize = 5;
const SMALL_CORRIDOR: usize = 6;
const SMALL_CORRIDOR_CROSSING: usize = 7;
const RIGHT_TURN: usize = 8;
const LEFT_TURN: usize = 9;
const CORRIDOR_STAIRS: usize = 10;
const T_BALCONY: usize = 11;
const STALK_ROOM: usize = 12;

/// Each kind's weight, the most there may be (0: no limit), and whether it may follow itself.
const WEIGHTS: [(i32, i32, bool); 13] = [
    (30, 0, true),
    (10, 4, false),
    (10, 4, false),
    (10, 3, false),
    (5, 2, false),
    (5, 1, false),
    (25, 0, true),
    (15, 5, false),
    (5, 10, false),
    (5, 10, false),
    (10, 3, true),
    (7, 2, false),
    (5, 2, false),
];

fn intersects(a: &Bounds, b: &Bounds) -> bool {
    a[3] >= b[0] && a[0] <= b[3] && a[4] >= b[1] && a[1] <= b[4] && a[5] >= b[2] && a[2] <= b[5]
}

/// `BoundingBox.orientBox`.
#[allow(clippy::too_many_arguments)]
fn orient(foot: (i32, i32, i32), off: (i32, i32, i32), width: i32, height: i32, depth: i32, direction: u8) -> Bounds {
    let (fx, fy, fz) = foot;
    let (ox, oy, oz) = off;
    match direction {
        NORTH => [fx + ox, fy + oy, fz - depth + 1 + oz, fx + width - 1 + ox, fy + height - 1 + oy, fz + oz],
        WEST => [fx - depth + 1 + oz, fy + oy, fz + ox, fx + oz, fy + height - 1 + oy, fz + width - 1 + ox],
        EAST => [fx + oz, fy + oy, fz + ox, fx + depth - 1 + oz, fy + height - 1 + oy, fz + width - 1 + ox],
        _ => [fx + ox, fy + oy, fz + oz, fx + width - 1 + ox, fy + height - 1 + oy, fz + depth - 1 + oz],
    }
}

struct Builder<'a> {
    pieces: Vec<Laid>,
    random: &'a mut LegacyRandom,
    /// The kinds still in play, by index, for bridges and for the castle.
    bridge: Vec<usize>,
    castle: Vec<usize>,
    placed: [i32; 13],
    previous: Option<usize>,
    pending: Vec<usize>,
}

impl Builder<'_> {
    fn free(&self, b: &Bounds) -> bool {
        b[1] > 10 && !self.pieces.iter().any(|p| intersects(&p.bounds, b))
    }

    /// `createPiece` of a kind: the piece, if it fits.
    fn create(&mut self, kind: usize, foot: (i32, i32, i32), direction: u8, depth: i32) -> Option<Laid> {
        let (off, size, part) = match kind {
            BRIDGE_STRAIGHT => ((-1, -3, 0), (5, 10, 19), Part::BridgeStraight),
            BRIDGE_CROSSING => ((-8, -3, 0), (19, 10, 19), Part::BridgeCrossing),
            ROOM_CROSSING => ((-2, 0, 0), (7, 9, 7), Part::RoomCrossing),
            STAIRS_ROOM => ((-2, 0, 0), (7, 11, 7), Part::StairsRoom),
            MONSTER_THRONE => ((-2, 0, 0), (7, 8, 9), Part::MonsterThrone),
            CASTLE_ENTRANCE => ((-5, -3, 0), (13, 14, 13), Part::CastleEntrance),
            SMALL_CORRIDOR => ((-1, 0, 0), (5, 7, 5), Part::CastleSmallCorridor),
            SMALL_CORRIDOR_CROSSING => ((-1, 0, 0), (5, 7, 5), Part::CastleSmallCorridorCrossing),
            RIGHT_TURN => ((-1, 0, 0), (5, 7, 5), Part::CastleSmallCorridorRightTurn { chest: false }),
            LEFT_TURN => ((-1, 0, 0), (5, 7, 5), Part::CastleSmallCorridorLeftTurn { chest: false }),
            CORRIDOR_STAIRS => ((-1, -7, 0), (5, 14, 10), Part::CastleCorridorStairs),
            T_BALCONY => ((-3, 0, 0), (9, 7, 9), Part::CastleCorridorTBalcony),
            _ => ((-5, -3, 0), (13, 14, 13), Part::CastleStalkRoom),
        };
        let bounds = orient(foot, off, size.0, size.1, size.2, direction);
        if !self.free(&bounds) {
            return None;
        }
        // The turns decide on a chest as they are made.
        let part = match part {
            Part::CastleSmallCorridorRightTurn { .. } => Part::CastleSmallCorridorRightTurn { chest: self.random.next_int_bounded(3) == 0 },
            Part::CastleSmallCorridorLeftTurn { .. } => Part::CastleSmallCorridorLeftTurn { chest: self.random.next_int_bounded(3) == 0 },
            other => other,
        };
        Some(Laid { bounds, part, orientation: direction, depth })
    }

    /// `BridgeEndFiller.createPiece`.
    fn end_filler(&mut self, foot: (i32, i32, i32), direction: u8, depth: i32) -> Option<Laid> {
        let bounds = orient(foot, (-1, -3, 0), 5, 10, 8, direction);
        if !self.free(&bounds) {
            return None;
        }
        let seed = self.random.next_int();
        Some(Laid { bounds, part: Part::BridgeEndFiller { seed }, orientation: direction, depth })
    }

    /// `generatePiece`: a piece of the kinds in play, by weight, else an end of bridge.
    fn generate(&mut self, castle: bool, foot: (i32, i32, i32), direction: u8, depth: i32) -> Option<Laid> {
        let list = if castle { self.castle.clone() } else { self.bridge.clone() };
        let any_limited = list.iter().any(|k| WEIGHTS[*k].1 > 0 && self.placed[*k] < WEIGHTS[*k].1);
        let total: i32 = list.iter().map(|k| WEIGHTS[*k].0).sum();
        let total = if any_limited { total } else { -1 };
        if total > 0 && depth <= 30 {
            let mut attempts = 0;
            'attempts: while attempts < 5 {
                attempts += 1;
                let mut pick = self.random.next_int_bounded(total);
                for &kind in &list {
                    pick -= WEIGHTS[kind].0;
                    if pick >= 0 {
                        continue;
                    }
                    let (_, max, in_row) = WEIGHTS[kind];
                    let room = max == 0 || self.placed[kind] < max;
                    if !room || Some(kind) == self.previous && !in_row {
                        continue 'attempts;
                    }
                    let Some(made) = self.create(kind, foot, direction, depth) else { continue };
                    self.placed[kind] += 1;
                    self.previous = Some(kind);
                    if max != 0 && self.placed[kind] >= max {
                        let current = if castle { &mut self.castle } else { &mut self.bridge };
                        current.retain(|k| *k != kind);
                    }
                    return Some(made);
                }
            }
        }
        self.end_filler(foot, direction, depth)
    }

    /// `generateAndAddPiece`.
    fn add(&mut self, foot: (i32, i32, i32), direction: u8, depth: i32, castle: bool) {
        let start = self.pieces[0].bounds;
        if (foot.0 - start[0]).abs() > 112 || (foot.2 - start[2]).abs() > 112 {
            // An end of bridge is made (its seed drawn) but left out.
            let _ = self.end_filler(foot, direction, depth);
            return;
        }
        if let Some(piece) = self.generate(castle, foot, direction, depth + 1) {
            self.pieces.push(piece);
            self.pending.push(self.pieces.len() - 1);
        }
    }

    fn forward(&mut self, index: usize, x_off: i32, y_off: i32, castle: bool) {
        let p = &self.pieces[index];
        let (b, o, depth) = (p.bounds, p.orientation, p.depth);
        let foot = match o {
            NORTH => (b[0] + x_off, b[1] + y_off, b[2] - 1),
            SOUTH => (b[0] + x_off, b[1] + y_off, b[5] + 1),
            WEST => (b[0] - 1, b[1] + y_off, b[2] + x_off),
            _ => (b[3] + 1, b[1] + y_off, b[2] + x_off),
        };
        self.add(foot, o, depth, castle);
    }

    fn left(&mut self, index: usize, y_off: i32, z_off: i32, castle: bool) {
        let p = &self.pieces[index];
        let (b, o, depth) = (p.bounds, p.orientation, p.depth);
        match o {
            NORTH | SOUTH => self.add((b[0] - 1, b[1] + y_off, b[2] + z_off), WEST, depth, castle),
            _ => self.add((b[0] + z_off, b[1] + y_off, b[2] - 1), NORTH, depth, castle),
        }
    }

    fn right(&mut self, index: usize, y_off: i32, z_off: i32, castle: bool) {
        let p = &self.pieces[index];
        let (b, o, depth) = (p.bounds, p.orientation, p.depth);
        match o {
            NORTH | SOUTH => self.add((b[3] + 1, b[1] + y_off, b[2] + z_off), EAST, depth, castle),
            _ => self.add((b[0] + z_off, b[1] + y_off, b[5] + 1), SOUTH, depth, castle),
        }
    }

    /// `addChildren` of each kind of piece.
    fn children(&mut self, index: usize) {
        let o = self.pieces[index].orientation;
        match self.pieces[index].part {
            Part::BridgeStraight => self.forward(index, 1, 3, false),
            Part::BridgeCrossing => {
                self.forward(index, 8, 3, false);
                self.left(index, 3, 8, false);
                self.right(index, 3, 8, false);
            }
            Part::RoomCrossing => {
                self.forward(index, 2, 0, false);
                self.left(index, 0, 2, false);
                self.right(index, 0, 2, false);
            }
            Part::StairsRoom => self.right(index, 6, 2, false),
            Part::CastleEntrance => self.forward(index, 5, 3, true),
            Part::CastleSmallCorridor | Part::CastleCorridorStairs => self.forward(index, 1, 0, true),
            Part::CastleSmallCorridorRightTurn { .. } => self.right(index, 0, 1, true),
            Part::CastleSmallCorridorLeftTurn { .. } => self.left(index, 0, 1, true),
            Part::CastleCorridorTBalcony => {
                let z_off = if o == WEST || o == NORTH { 5 } else { 1 };
                let castle = self.random.next_int_bounded(8) > 0;
                self.left(index, 0, z_off, castle);
                let castle = self.random.next_int_bounded(8) > 0;
                self.right(index, 0, z_off, castle);
            }
            Part::CastleSmallCorridorCrossing => {
                self.forward(index, 1, 0, true);
                self.left(index, 0, 1, true);
                self.right(index, 0, 1, true);
            }
            Part::CastleStalkRoom => {
                self.forward(index, 5, 3, true);
                self.forward(index, 5, 11, true);
            }
            Part::MonsterThrone | Part::BridgeEndFiller { .. } => {}
        }
    }
}

/// The pieces of a fortress starting in a chunk.
pub fn layout(seed: i64, chunk_x: i32, chunk_z: i32) -> Vec<Laid> {
    let mut random = crate::structure::large_feature_random(seed, chunk_x, chunk_z);
    let direction = random.next_int_bounded(4) as u8;
    let (west, north) = (chunk_x * 16 + 2, chunk_z * 16 + 2);
    let bounds = [west, 64, north, west + 18, 73, north + 18];
    let mut builder = Builder {
        pieces: vec![Laid { bounds, part: Part::BridgeCrossing, orientation: direction, depth: 0 }],
        random: &mut random,
        bridge: (BRIDGE_STRAIGHT..=CASTLE_ENTRANCE).collect(),
        castle: (SMALL_CORRIDOR..=STALK_ROOM).collect(),
        placed: [0; 13],
        previous: None,
        pending: Vec::new(),
    };
    builder.children(0);
    while !builder.pending.is_empty() {
        let at = builder.random.next_int_bounded(builder.pending.len() as i32) as usize;
        let next = builder.pending.remove(at);
        builder.children(next);
    }
    // `moveInsideHeights(random, 48, 70)`.
    let mut whole = builder.pieces[0].bounds;
    for piece in &builder.pieces {
        for i in 0..3 {
            whole[i] = whole[i].min(piece.bounds[i]);
            whole[i + 3] = whole[i + 3].max(piece.bounds[i + 3]);
        }
    }
    let span = 70 - 48 + 1 - (whole[4] - whole[1] + 1);
    let y = if span > 1 { 48 + builder.random.next_int_bounded(span) } else { 48 };
    let dy = y - whole[1];
    let mut pieces = builder.pieces;
    for piece in &mut pieces {
        piece.bounds[1] += dy;
        piece.bounds[4] += dy;
    }
    pieces
}
