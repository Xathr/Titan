//! The layout of a stronghold, as `StrongholdPieces` lays it out: a stair down
//! from the start, then rooms and corridors picked by weight, each from a
//! door of one before, until the portal room has been placed. It is tried
//! again, with the next seed, until one has a portal room.

use crate::random::LegacyRandom;
use crate::structure::Bounds;

const NORTH: u8 = 0;
const EAST: u8 = 1;
const SOUTH: u8 = 2;
const WEST: u8 = 3;

/// The doorway a piece is entered by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Door {
    Opening,
    Wood,
    Grates,
    Iron,
}

/// What a piece of a stronghold is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Room {
    /// The first piece: a stair down (`source`), or one met later.
    StairsDown { source: bool },
    Straight { left: bool, right: bool },
    PrisonHall,
    LeftTurn,
    RightTurn,
    /// One of five furnishings (0 to 4).
    RoomCrossing { kind: i32 },
    StraightStairsDown,
    FiveCrossing { left_low: bool, left_high: bool, right_low: bool, right_high: bool },
    ChestCorridor,
    Library { tall: bool },
    PortalRoom,
    /// A short stretch of corridor that runs into another piece.
    Filler { steps: i32 },
}

/// One piece of a stronghold.
#[derive(Clone, Debug)]
pub struct Hall {
    pub room: Room,
    pub door: Door,
    pub orientation: u8,
}

pub struct Laid {
    pub bounds: Bounds,
    pub hall: Hall,
}

/// Which of the weighted kinds a piece is (an index into [`WEIGHTS`]).
const STRAIGHT: usize = 0;
const PRISON_HALL: usize = 1;
const LEFT_TURN: usize = 2;
const RIGHT_TURN: usize = 3;
const ROOM_CROSSING: usize = 4;
const STRAIGHT_STAIRS_DOWN: usize = 5;
const STAIRS_DOWN: usize = 6;
const FIVE_CROSSING: usize = 7;
const CHEST_CORRIDOR: usize = 8;
const LIBRARY: usize = 9;
const PORTAL_ROOM: usize = 10;

/// Each kind's weight and the most of it there may be (0: no limit).
const WEIGHTS: [(i32, i32); 11] = [(40, 0), (5, 5), (20, 0), (20, 0), (10, 6), (5, 5), (5, 5), (5, 4), (5, 4), (10, 2), (20, 1)];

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
    depths: Vec<i32>,
    random: &'a mut LegacyRandom,
    /// The kinds still in play, by index, with how many of each are placed.
    current: Vec<usize>,
    placed: [i32; 11],
    imposed: Option<usize>,
    total_weight: i32,
    previous: Option<usize>,
    pending: Vec<usize>,
    portal_room: bool,
}

impl Builder<'_> {
    fn collision(&self, b: &Bounds) -> Option<usize> {
        self.pieces.iter().position(|p| intersects(&p.bounds, b))
    }

    fn free(&self, b: &Bounds) -> bool {
        b[1] > 10 && self.collision(b).is_none()
    }

    fn door(&mut self) -> Door {
        match self.random.next_int_bounded(5) {
            2 => Door::Wood,
            3 => Door::Grates,
            4 => Door::Iron,
            _ => Door::Opening,
        }
    }

    /// `updatePieceWeight`: whether any kind with a limit has room left.
    fn update_weights(&mut self) -> bool {
        self.total_weight = self.current.iter().map(|k| WEIGHTS[*k].0).sum();
        self.current.iter().any(|k| WEIGHTS[*k].1 > 0 && self.placed[*k] < WEIGHTS[*k].1)
    }

    fn may_place(&self, kind: usize, depth: i32) -> bool {
        let (_, max) = WEIGHTS[kind];
        let room = max == 0 || self.placed[kind] < max;
        room && match kind {
            LIBRARY => depth > 4,
            PORTAL_ROOM => depth > 5,
            _ => true,
        }
    }

    /// `findAndCreatePieceFactory`: the piece of a kind that fits at a door, if one does.
    fn create(&mut self, kind: usize, foot: (i32, i32, i32), direction: u8) -> Option<(Bounds, Hall)> {
        let simple = |b: &mut Self, off: (i32, i32, i32), w: i32, h: i32, d: i32| {
            let bounds = orient(foot, off, w, h, d, direction);
            b.free(&bounds).then_some(bounds)
        };
        let hall = |room, door| Hall { room, door, orientation: direction };
        match kind {
            STRAIGHT => {
                let bounds = simple(self, (-1, -1, 0), 5, 5, 7)?;
                let door = self.door();
                let left = self.random.next_int_bounded(2) == 0;
                let right = self.random.next_int_bounded(2) == 0;
                Some((bounds, hall(Room::Straight { left, right }, door)))
            }
            PRISON_HALL => {
                let bounds = simple(self, (-1, -1, 0), 9, 5, 11)?;
                Some((bounds, hall(Room::PrisonHall, self.door())))
            }
            LEFT_TURN | RIGHT_TURN => {
                let bounds = simple(self, (-1, -1, 0), 5, 5, 5)?;
                Some((bounds, hall(if kind == LEFT_TURN { Room::LeftTurn } else { Room::RightTurn }, self.door())))
            }
            ROOM_CROSSING => {
                let bounds = simple(self, (-4, -1, 0), 11, 7, 11)?;
                let door = self.door();
                Some((bounds, hall(Room::RoomCrossing { kind: self.random.next_int_bounded(5) }, door)))
            }
            STRAIGHT_STAIRS_DOWN => {
                let bounds = simple(self, (-1, -7, 0), 5, 11, 8)?;
                Some((bounds, hall(Room::StraightStairsDown, self.door())))
            }
            STAIRS_DOWN => {
                let bounds = simple(self, (-1, -7, 0), 5, 11, 5)?;
                Some((bounds, hall(Room::StairsDown { source: false }, self.door())))
            }
            FIVE_CROSSING => {
                let bounds = simple(self, (-4, -3, 0), 10, 9, 11)?;
                let door = self.door();
                let left_low = self.random.next_boolean();
                let left_high = self.random.next_boolean();
                let right_low = self.random.next_boolean();
                let right_high = self.random.next_int_bounded(3) > 0;
                Some((bounds, hall(Room::FiveCrossing { left_low, left_high, right_low, right_high }, door)))
            }
            CHEST_CORRIDOR => {
                let bounds = simple(self, (-1, -1, 0), 5, 5, 7)?;
                Some((bounds, hall(Room::ChestCorridor, self.door())))
            }
            LIBRARY => {
                // Tall if there is room for it, else low.
                let bounds = simple(self, (-4, -1, 0), 14, 11, 15).or_else(|| simple(self, (-4, -1, 0), 14, 6, 15))?;
                let door = self.door();
                Some((bounds, hall(Room::Library { tall: bounds[4] - bounds[1] + 1 > 6 }, door)))
            }
            PORTAL_ROOM => {
                let bounds = simple(self, (-4, -1, 0), 11, 8, 16)?;
                Some((bounds, hall(Room::PortalRoom, Door::Opening)))
            }
            _ => None,
        }
    }

    /// `generatePieceFromSmallDoor`.
    fn piece_at_door(&mut self, foot: (i32, i32, i32), direction: u8, depth: i32) -> Option<(Bounds, Hall)> {
        if !self.update_weights() {
            return None;
        }
        if let Some(kind) = self.imposed.take() {
            if let Some(made) = self.create(kind, foot, direction) {
                return Some(made);
            }
        }
        let mut attempts = 0;
        'attempts: while attempts < 5 {
            attempts += 1;
            let mut pick = self.random.next_int_bounded(self.total_weight);
            for i in 0..self.current.len() {
                let kind = self.current[i];
                pick -= WEIGHTS[kind].0;
                if pick >= 0 {
                    continue;
                }
                if !self.may_place(kind, depth) || Some(kind) == self.previous {
                    continue 'attempts;
                }
                let Some(made) = self.create(kind, foot, direction) else { continue };
                self.placed[kind] += 1;
                self.previous = Some(kind);
                let max = WEIGHTS[kind].1;
                if max != 0 && self.placed[kind] >= max {
                    self.current.remove(i);
                }
                return Some(made);
            }
        }
        // A short corridor up to whatever is in the way, if something is.
        let full = orient(foot, (-1, -1, 0), 5, 5, 4, direction);
        let hit = self.pieces[self.collision(&full)?].bounds;
        if hit[1] != full[1] {
            return None;
        }
        for depth_left in (1..=2).rev() {
            let short = orient(foot, (-1, -1, 0), 5, 5, depth_left, direction);
            if intersects(&hit, &short) {
                continue;
            }
            let bounds = orient(foot, (-1, -1, 0), 5, 5, depth_left + 1, direction);
            if bounds[1] <= 1 {
                return None;
            }
            let steps = if direction % 2 == 0 { bounds[5] - bounds[2] + 1 } else { bounds[3] - bounds[0] + 1 };
            return Some((bounds, Hall { room: Room::Filler { steps }, door: Door::Opening, orientation: direction }));
        }
        None
    }

    /// `generateAndAddPiece`.
    fn add(&mut self, foot: (i32, i32, i32), direction: u8, depth: i32) {
        let start = self.pieces[0].bounds;
        if depth > 50 || (foot.0 - start[0]).abs() > 112 || (foot.2 - start[2]).abs() > 112 {
            return;
        }
        if let Some((bounds, hall)) = self.piece_at_door(foot, direction, depth + 1) {
            self.pieces.push(Laid { bounds, hall });
            self.depths.push(depth + 1);
            self.pending.push(self.pieces.len() - 1);
        }
    }

    fn forward(&mut self, index: usize, x_off: i32, y_off: i32) {
        let (b, o, depth) = (self.pieces[index].bounds, self.pieces[index].hall.orientation, self.depths[index]);
        let foot = match o {
            NORTH => (b[0] + x_off, b[1] + y_off, b[2] - 1),
            SOUTH => (b[0] + x_off, b[1] + y_off, b[5] + 1),
            WEST => (b[0] - 1, b[1] + y_off, b[2] + x_off),
            _ => (b[3] + 1, b[1] + y_off, b[2] + x_off),
        };
        self.add(foot, o, depth);
    }

    fn left(&mut self, index: usize, y_off: i32, z_off: i32) {
        let (b, o, depth) = (self.pieces[index].bounds, self.pieces[index].hall.orientation, self.depths[index]);
        match o {
            NORTH | SOUTH => self.add((b[0] - 1, b[1] + y_off, b[2] + z_off), WEST, depth),
            _ => self.add((b[0] + z_off, b[1] + y_off, b[2] - 1), NORTH, depth),
        }
    }

    fn right(&mut self, index: usize, y_off: i32, z_off: i32) {
        let (b, o, depth) = (self.pieces[index].bounds, self.pieces[index].hall.orientation, self.depths[index]);
        match o {
            NORTH | SOUTH => self.add((b[3] + 1, b[1] + y_off, b[2] + z_off), EAST, depth),
            _ => self.add((b[0] + z_off, b[1] + y_off, b[5] + 1), SOUTH, depth),
        }
    }

    /// `addChildren` of each kind of piece.
    fn children(&mut self, index: usize) {
        let o = self.pieces[index].hall.orientation;
        match self.pieces[index].hall.room {
            Room::StairsDown { source } => {
                if source {
                    self.imposed = Some(FIVE_CROSSING);
                }
                self.forward(index, 1, 1);
            }
            Room::Straight { left, right } => {
                self.forward(index, 1, 1);
                if left {
                    self.left(index, 1, 2);
                }
                if right {
                    self.right(index, 1, 2);
                }
            }
            Room::PrisonHall | Room::StraightStairsDown | Room::ChestCorridor => self.forward(index, 1, 1),
            Room::LeftTurn => {
                if o == NORTH || o == EAST {
                    self.left(index, 1, 1);
                } else {
                    self.right(index, 1, 1);
                }
            }
            Room::RightTurn => {
                if o == NORTH || o == EAST {
                    self.right(index, 1, 1);
                } else {
                    self.left(index, 1, 1);
                }
            }
            Room::RoomCrossing { .. } => {
                self.forward(index, 4, 1);
                self.left(index, 1, 4);
                self.right(index, 1, 4);
            }
            Room::FiveCrossing { left_low, left_high, right_low, right_high } => {
                let (mut a, mut b) = (3, 5);
                if o == WEST || o == NORTH {
                    a = 8 - a;
                    b = 8 - b;
                }
                self.forward(index, 5, 1);
                if left_low {
                    self.left(index, a, 1);
                }
                if left_high {
                    self.left(index, b, 7);
                }
                if right_low {
                    self.right(index, a, 1);
                }
                if right_high {
                    self.right(index, b, 7);
                }
            }
            Room::PortalRoom => self.portal_room = true,
            Room::Library { .. } | Room::Filler { .. } => {}
        }
    }
}

/// The pieces of a stronghold starting in a chunk, moved down under the sea.
pub fn layout(seed: i64, chunk_x: i32, chunk_z: i32, bottom: i32, sea_level: i32) -> Vec<Laid> {
    let mut tries = 0i64;
    loop {
        let mut random = crate::structure::large_feature_random(seed.wrapping_add(tries), chunk_x, chunk_z);
        tries += 1;
        let direction = random.next_int_bounded(4) as u8;
        let (west, north) = (chunk_x * 16 + 2, chunk_z * 16 + 2);
        // The start: a stair down, five wide and five deep, at height 64.
        let bounds = [west, 64, north, west + 4, 74, north + 4];
        let mut builder = Builder {
            pieces: vec![Laid { bounds, hall: Hall { room: Room::StairsDown { source: true }, door: Door::Opening, orientation: direction } }],
            depths: vec![0],
            random: &mut random,
            current: (0..WEIGHTS.len()).collect(),
            placed: [0; 11],
            imposed: None,
            total_weight: 0,
            previous: None,
            pending: Vec::new(),
            portal_room: false,
        };
        builder.children(0);
        while !builder.pending.is_empty() {
            let at = builder.random.next_int_bounded(builder.pending.len() as i32) as usize;
            let next = builder.pending.remove(at);
            builder.children(next);
        }
        // `moveBelowSeaLevel`.
        let mut whole = builder.pieces[0].bounds;
        for piece in &builder.pieces {
            for i in 0..3 {
                whole[i] = whole[i].min(piece.bounds[i]);
                whole[i + 3] = whole[i + 3].max(piece.bounds[i + 3]);
            }
        }
        let highest = sea_level - 10;
        let mut top = whole[4] - whole[1] + 1 + bottom + 1;
        if top < highest {
            top += builder.random.next_int_bounded(highest - top);
        }
        let dy = top - whole[4];
        let found = builder.portal_room;
        let mut pieces = builder.pieces;
        for piece in &mut pieces {
            piece.bounds[1] += dy;
            piece.bounds[4] += dy;
        }
        if found && !pieces.is_empty() {
            return pieces;
        }
    }
}
