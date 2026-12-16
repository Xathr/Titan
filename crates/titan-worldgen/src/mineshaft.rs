//! The layout of an abandoned mineshaft: a room of earth hollowed out, and
//! from it corridors, crossings and stairs branching off at random, each
//! from the end or side of the one before, until they run into one another,
//! wander too far or branch too deep. All of it is then moved down under the
//! sea (or, in the badlands, up toward the surface).

use crate::random::LegacyRandom;
use crate::structure::Bounds;

/// The ways a piece can face: north, east, south, west.
const NORTH: u8 = 0;
const EAST: u8 = 1;
const SOUTH: u8 = 2;
const WEST: u8 = 3;

/// What a piece of a mineshaft is.
#[derive(Clone, Debug)]
pub enum Part {
    /// The room it starts from, and where on its walls the passages leading off it open.
    Room { entrances: Vec<Bounds> },
    /// A passage propped up every five blocks, perhaps laid with rails or thick with cobwebs.
    Corridor { rails: bool, spider: bool, sections: i32 },
    /// Where passages meet; a tall one has a second floor.
    Crossing { two_floored: bool },
    /// A flight of steps down.
    Stairs,
}

/// One piece of a mineshaft.
#[derive(Clone, Debug)]
pub struct Shaft {
    pub part: Part,
    /// Of dark oak, in the badlands; of oak elsewhere.
    pub mesa: bool,
    /// The way it faces, for pieces drawn turned (rooms and crossings are drawn as they lie in the world).
    pub orientation: Option<u8>,
}

/// A piece and its box.
pub struct Laid {
    pub bounds: Bounds,
    pub shaft: Shaft,
}

fn intersects(a: &Bounds, b: &Bounds) -> bool {
    a[3] >= b[0] && a[0] <= b[3] && a[4] >= b[1] && a[1] <= b[4] && a[5] >= b[2] && a[2] <= b[5]
}

fn moved(b: [i32; 6], foot: (i32, i32, i32)) -> Bounds {
    [b[0] + foot.0, b[1] + foot.1, b[2] + foot.2, b[3] + foot.0, b[4] + foot.1, b[5] + foot.2]
}

struct Builder<'a> {
    pieces: Vec<Laid>,
    /// How deep in the branching each piece is.
    depths: Vec<i32>,
    /// Which way each crossing was come into from.
    entered: Vec<u8>,
    random: &'a mut LegacyRandom,
    mesa: bool,
}

impl Builder<'_> {
    fn free(&self, b: &Bounds) -> bool {
        !self.pieces.iter().any(|p| intersects(&p.bounds, b))
    }

    fn add(&mut self, bounds: Bounds, part: Part, orientation: Option<u8>, depth: i32, entered: u8) -> usize {
        self.pieces.push(Laid { bounds, shaft: Shaft { part, mesa: self.mesa, orientation } });
        self.depths.push(depth);
        self.entered.push(entered);
        self.pieces.len() - 1
    }

    /// `createRandomShaftPiece`.
    fn random_piece(&mut self, foot: (i32, i32, i32), direction: u8, depth: i32) -> Option<usize> {
        let pick = self.random.next_int_bounded(100);
        if pick >= 80 {
            let top = if self.random.next_int_bounded(4) == 0 { 6 } else { 2 };
            let b = moved(
                match direction {
                    SOUTH => [-1, 0, 0, 3, top, 4],
                    WEST => [-4, 0, -1, 0, top, 3],
                    EAST => [0, 0, -1, 4, top, 3],
                    _ => [-1, 0, -4, 3, top, 0],
                },
                foot,
            );
            return self.free(&b).then(|| self.add(b, Part::Crossing { two_floored: b[4] - b[1] + 1 > 3 }, None, depth, direction));
        }
        if pick >= 70 {
            let b = moved(
                match direction {
                    SOUTH => [0, -5, 0, 2, 2, 8],
                    WEST => [-8, -5, 0, 0, 2, 2],
                    EAST => [0, -5, 0, 8, 2, 2],
                    _ => [0, -5, -8, 2, 2, 0],
                },
                foot,
            );
            return self.free(&b).then(|| self.add(b, Part::Stairs, Some(direction), depth, direction));
        }
        // A corridor as long as it can be, of two to four sections, shortened until it fits.
        let mut sections = self.random.next_int_bounded(3) + 2;
        while sections > 0 {
            let length = sections * 5;
            let b = moved(
                match direction {
                    SOUTH => [0, 0, 0, 2, 2, length - 1],
                    WEST => [-(length - 1), 0, 0, 0, 2, 2],
                    EAST => [0, 0, 0, length - 1, 2, 2],
                    _ => [0, 0, -(length - 1), 2, 2, 0],
                },
                foot,
            );
            if self.free(&b) {
                let rails = self.random.next_int_bounded(3) == 0;
                let spider = !rails && self.random.next_int_bounded(23) == 0;
                let sections = if direction % 2 == 0 { (b[5] - b[2] + 1) / 5 } else { (b[3] - b[0] + 1) / 5 };
                return Some(self.add(b, Part::Corridor { rails, spider, sections }, Some(direction), depth, direction));
            }
            sections -= 1;
        }
        None
    }

    /// `generateAndAddPiece`: a piece leading on from another, if it is not too deep or too far.
    fn branch(&mut self, foot: (i32, i32, i32), direction: u8, depth: i32) -> Option<usize> {
        let start = self.pieces[0].bounds;
        if depth > 8 || (foot.0 - start[0]).abs() > 80 || (foot.2 - start[2]).abs() > 80 {
            return None;
        }
        let made = self.random_piece(foot, direction, depth + 1)?;
        self.add_children(made);
        Some(made)
    }

    fn add_children(&mut self, index: usize) {
        let b = self.pieces[index].bounds;
        let depth = self.depths[index];
        match self.pieces[index].shaft.part.clone() {
            Part::Room { .. } => self.room_children(b, depth),
            Part::Corridor { .. } => self.corridor_children(b, self.pieces[index].shaft.orientation.unwrap_or(NORTH), depth),
            Part::Crossing { two_floored } => {
                let ahead: [(i32, i32, i32, u8); 3] = match self.entered[index] {
                    SOUTH => [(b[0] + 1, b[1], b[5] + 1, SOUTH), (b[0] - 1, b[1], b[2] + 1, WEST), (b[3] + 1, b[1], b[2] + 1, EAST)],
                    WEST => [(b[0] + 1, b[1], b[2] - 1, NORTH), (b[0] + 1, b[1], b[5] + 1, SOUTH), (b[0] - 1, b[1], b[2] + 1, WEST)],
                    EAST => [(b[0] + 1, b[1], b[2] - 1, NORTH), (b[0] + 1, b[1], b[5] + 1, SOUTH), (b[3] + 1, b[1], b[2] + 1, EAST)],
                    _ => [(b[0] + 1, b[1], b[2] - 1, NORTH), (b[0] - 1, b[1], b[2] + 1, WEST), (b[3] + 1, b[1], b[2] + 1, EAST)],
                };
                for (x, y, z, direction) in ahead {
                    self.branch((x, y, z), direction, depth);
                }
                if two_floored {
                    let up = b[1] + 4;
                    for (x, z, direction) in [(b[0] + 1, b[2] - 1, NORTH), (b[0] - 1, b[2] + 1, WEST), (b[3] + 1, b[2] + 1, EAST), (b[0] + 1, b[5] + 1, SOUTH)] {
                        if self.random.next_boolean() {
                            self.branch((x, up, z), direction, depth);
                        }
                    }
                }
            }
            Part::Stairs => {
                let foot = match self.pieces[index].shaft.orientation.unwrap_or(NORTH) {
                    SOUTH => (b[0], b[1], b[5] + 1, SOUTH),
                    WEST => (b[0] - 1, b[1], b[2], WEST),
                    EAST => (b[3] + 1, b[1], b[2], EAST),
                    _ => (b[0], b[1], b[2] - 1, NORTH),
                };
                self.branch((foot.0, foot.1, foot.2), foot.3, depth);
            }
        }
    }

    fn room_children(&mut self, b: Bounds, depth: i32) {
        let (x_span, y_span, z_span) = (b[3] - b[0] + 1, b[4] - b[1] + 1, b[5] - b[2] + 1);
        let height_space = (y_span - 4).max(1);
        // Along each wall, passages a few blocks apart, at random heights.
        for wall in [NORTH, SOUTH, WEST, EAST] {
            let span = if wall == NORTH || wall == SOUTH { x_span } else { z_span };
            let mut along = 0;
            while along < span {
                along += self.random.next_int_bounded(span);
                if along + 3 > span {
                    break;
                }
                let y = b[1] + self.random.next_int_bounded(height_space) + 1;
                let foot = match wall {
                    NORTH => (b[0] + along, y, b[2] - 1),
                    SOUTH => (b[0] + along, y, b[5] + 1),
                    WEST => (b[0] - 1, y, b[2] + along),
                    _ => (b[3] + 1, y, b[2] + along),
                };
                if let Some(child) = self.branch(foot, wall, depth) {
                    let c = self.pieces[child].bounds;
                    let entrance = match wall {
                        NORTH => [c[0], c[1], b[2], c[3], c[4], b[2] + 1],
                        SOUTH => [c[0], c[1], b[5] - 1, c[3], c[4], b[5]],
                        WEST => [b[0], c[1], c[2], b[0] + 1, c[4], c[5]],
                        _ => [b[3] - 1, c[1], c[2], b[3], c[4], c[5]],
                    };
                    if let Part::Room { entrances } = &mut self.pieces[0].shaft.part {
                        entrances.push(entrance);
                    }
                }
                along += 4;
            }
        }
    }

    fn corridor_children(&mut self, b: Bounds, facing: u8, depth: i32) {
        let end = self.random.next_int_bounded(4);
        let y = b[1] - 1 + self.random.next_int_bounded(3);
        // On from its far end: straight ahead half the time, else to one side.
        let (foot, direction) = match (facing, end) {
            (SOUTH, 0 | 1) => ((b[0], y, b[5] + 1), SOUTH),
            (SOUTH, 2) => ((b[0] - 1, y, b[5] - 3), WEST),
            (SOUTH, _) => ((b[3] + 1, y, b[5] - 3), EAST),
            (WEST, 0 | 1) => ((b[0] - 1, y, b[2]), WEST),
            (WEST, 2) => ((b[0], y, b[2] - 1), NORTH),
            (WEST, _) => ((b[0], y, b[5] + 1), SOUTH),
            (EAST, 0 | 1) => ((b[3] + 1, y, b[2]), EAST),
            (EAST, 2) => ((b[3] - 3, y, b[2] - 1), NORTH),
            (EAST, _) => ((b[3] - 3, y, b[5] + 1), SOUTH),
            (_, 0 | 1) => ((b[0], y, b[2] - 1), NORTH),
            (_, 2) => ((b[0] - 1, y, b[2]), WEST),
            (_, _) => ((b[3] + 1, y, b[2]), EAST),
        };
        self.branch(foot, direction, depth);
        if depth >= 8 {
            return;
        }
        // And off its sides, now and then.
        if facing == NORTH || facing == SOUTH {
            let mut z = b[2] + 3;
            while z + 3 <= b[5] {
                match self.random.next_int_bounded(5) {
                    0 => {
                        self.branch((b[0] - 1, b[1], z), WEST, depth + 1);
                    }
                    1 => {
                        self.branch((b[3] + 1, b[1], z), EAST, depth + 1);
                    }
                    _ => {}
                }
                z += 5;
            }
        } else {
            let mut x = b[0] + 3;
            while x + 3 <= b[3] {
                match self.random.next_int_bounded(5) {
                    0 => {
                        self.branch((x, b[1], b[2] - 1), NORTH, depth + 1);
                    }
                    1 => {
                        self.branch((x, b[1], b[5] + 1), SOUTH, depth + 1);
                    }
                    _ => {}
                }
                x += 5;
            }
        }
    }
}

/// `MineshaftStructure.findGenerationPoint`: the pieces of a mineshaft starting
/// in a chunk, and the height (of the chunk's middle, at the north edge) its
/// biome is judged at. `surface` gives the first free height of the bare land
/// in a column, which the badlands kind rises toward.
pub fn layout(random: &mut LegacyRandom, chunk_x: i32, chunk_z: i32, mesa: bool, surface: &dyn Fn(i32, i32) -> i32) -> (Vec<Laid>, i32) {
    random.next_double();
    let (west, north) = (chunk_x * 16 + 2, chunk_z * 16 + 2);
    let east = west + 7 + random.next_int_bounded(6);
    let top = 54 + random.next_int_bounded(6);
    let south = north + 7 + random.next_int_bounded(6);
    let mut builder = Builder { pieces: Vec::new(), depths: Vec::new(), entered: Vec::new(), random, mesa };
    builder.add([west, 50, north, east, top, south], Part::Room { entrances: Vec::new() }, None, 0, NORTH);
    builder.add_children(0);
    let mut whole = builder.pieces[0].bounds;
    for piece in &builder.pieces {
        for i in 0..3 {
            whole[i] = whole[i].min(piece.bounds[i]);
            whole[i + 3] = whole[i + 3].max(piece.bounds[i + 3]);
        }
    }
    const SEA_LEVEL: i32 = 63;
    let dy = if mesa {
        let middle = (whole[0] + (whole[3] - whole[0] + 1) / 2, whole[1] + (whole[4] - whole[1] + 1) / 2, whole[2] + (whole[5] - whole[2] + 1) / 2);
        let height = surface(middle.0, middle.2);
        let target = if height <= SEA_LEVEL { SEA_LEVEL } else { SEA_LEVEL + builder.random.next_int_bounded(height - SEA_LEVEL + 1) };
        target - middle.1
    } else {
        // `moveBelowSeaLevel`: its top somewhere below ten under the sea, above the bottom of the world.
        let highest = SEA_LEVEL - 10;
        let mut top = whole[4] - whole[1] + 1 + crate::structure::MIN_Y + 1;
        if top < highest {
            top += builder.random.next_int_bounded(highest - top);
        }
        top - whole[4]
    };
    let mut pieces = builder.pieces;
    for piece in &mut pieces {
        piece.bounds[1] += dy;
        piece.bounds[4] += dy;
        if let Part::Room { entrances } = &mut piece.shaft.part {
            for e in entrances {
                e[1] += dy;
                e[4] += dy;
            }
        }
    }
    (pieces, 50 + dy)
}
