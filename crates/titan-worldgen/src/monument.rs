//! The layout of an ocean monument, as `OceanMonumentPieces.MonumentBuilding`
//! lays it out: a grid of rooms three floors high, joined to their
//! neighbours, with doorways closed off at random (always leaving a way from
//! the entrance to every room), then rooms fitted to the grid, largest first.

use crate::random::LegacyRandom;
use crate::structure::Bounds;

/// The sides of a room, by the game's numbering (`Direction.get3DDataValue`).
pub const DOWN: usize = 0;
pub const UP: usize = 1;
pub const NORTH: usize = 2;
pub const SOUTH: usize = 3;
pub const WEST: usize = 4;
pub const EAST: usize = 5;

const STEPS: [(i32, i32, i32); 6] = [(0, -1, 0), (0, 1, 0), (0, 0, -1), (0, 0, 1), (-1, 0, 0), (1, 0, 0)];

fn opposite(side: usize) -> usize {
    side ^ 1
}

/// One cell of the grid (or one of the wings or the penthouse above it).
#[derive(Clone, Debug)]
pub struct RoomDef {
    pub index: i32,
    pub connections: [Option<usize>; 6],
    pub has_opening: [bool; 6],
    claimed: bool,
    is_source: bool,
    scan_index: i32,
}

impl RoomDef {
    fn new(index: i32) -> Self {
        Self { index, connections: [None; 6], has_opening: [false; 6], claimed: false, is_source: false, scan_index: 0 }
    }
}

/// The rooms of a monument and how they join.
#[derive(Clone, Debug, Default)]
pub struct Graph {
    pub rooms: Vec<RoomDef>,
}

impl Graph {
    pub fn conn(&self, room: Option<usize>, side: usize) -> Option<usize> {
        self.rooms[room?].connections[side]
    }

    pub fn open(&self, room: Option<usize>, side: usize) -> bool {
        room.is_some_and(|r| self.rooms[r].has_opening[side])
    }

    pub fn index(&self, room: Option<usize>) -> i32 {
        room.map_or(0, |r| self.rooms[r].index)
    }

    pub fn count(&self, room: Option<usize>) -> i32 {
        room.map_or(0, |r| self.rooms[r].has_opening.iter().filter(|o| **o).count() as i32)
    }

    fn connect(&mut self, a: usize, side: usize, b: usize) {
        self.rooms[a].connections[side] = Some(b);
        self.rooms[b].connections[opposite(side)] = Some(a);
    }

    fn claimed(&self, room: Option<usize>) -> bool {
        room.is_some_and(|r| self.rooms[r].claimed)
    }

    fn claim(&mut self, room: Option<usize>) {
        if let Some(r) = room {
            self.rooms[r].claimed = true;
        }
    }

    /// `RoomDefinition.findSource`: whether a way leads from the room to the entrance.
    fn find_source(&mut self, room: usize, scan: i32) -> bool {
        if self.rooms[room].is_source {
            return true;
        }
        self.rooms[room].scan_index = scan;
        for side in 0..6 {
            let Some(next) = self.rooms[room].connections[side] else { continue };
            if !self.rooms[room].has_opening[side] || self.rooms[next].scan_index == scan {
                continue;
            }
            if self.find_source(next, scan) {
                return true;
            }
        }
        false
    }
}

/// What a piece inside the monument is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Entry,
    Core,
    DoubleXY,
    DoubleYZ,
    DoubleZ,
    DoubleX,
    DoubleY,
    SimpleTop,
    /// One of three designs.
    Simple(i32),
    /// One of two designs.
    Wing(i32),
    Penthouse,
}

#[derive(Clone, Debug)]
pub struct Child {
    pub kind: Kind,
    pub room: usize,
    pub bounds: Bounds,
}

/// A whole monument: the building, its rooms and the pieces inside it.
#[derive(Clone, Debug)]
pub struct Monument {
    pub graph: Graph,
    pub children: Vec<Child>,
}

fn room_index(x: i32, y: i32, z: i32) -> i32 {
    y * 25 + z * 5 + x
}

/// Where a spot of a piece facing `orientation` lies (`StructurePiece.getWorldPos`).
pub fn world_pos(b: &Bounds, orientation: u8, x: i32, y: i32, z: i32) -> (i32, i32, i32) {
    let (wx, wz) = match orientation {
        0 => (b[0] + x, b[5] - z),
        2 => (b[0] + x, b[2] + z),
        3 => (b[3] - z, b[2] + x),
        _ => (b[0] + z, b[2] + x),
    };
    (wx, b[1] + y, wz)
}

/// The box of a room piece, before it is moved into the building.
fn room_box(orientation: u8, index: i32, size: (i32, i32, i32)) -> Bounds {
    let (rx, rz, ry) = (index % 5, index / 5 % 5, index / 25);
    let (w, h, d) = (size.0 * 8, size.1 * 4, size.2 * 8);
    let mut b = if orientation % 2 == 0 { [0, 0, 0, w - 1, h - 1, d - 1] } else { [0, 0, 0, d - 1, h - 1, w - 1] };
    let (dx, dy, dz) = match orientation {
        0 => (rx * 8, ry * 4, -(rz + size.2) * 8 + 1),
        2 => (rx * 8, ry * 4, rz * 8),
        3 => (-(rz + size.2) * 8 + 1, ry * 4, rx * 8),
        _ => (rz * 8, ry * 4, rx * 8),
    };
    for (i, v) in [dx, dy, dz].into_iter().enumerate() {
        b[i] += v;
        b[i + 3] += v;
    }
    b
}

fn corners(a: (i32, i32, i32), b: (i32, i32, i32)) -> Bounds {
    [a.0.min(b.0), a.1.min(b.1), a.2.min(b.2), a.0.max(b.0), a.1.max(b.1), a.2.max(b.2)]
}

/// The box of the building (58 by 23 by 58, from height 39).
pub fn building_box(west: i32, north: i32) -> Bounds {
    [west, 39, north, west + 57, 61, north + 57]
}

/// `MonumentBuilding`'s constructor.
pub fn layout(random: &mut LegacyRandom, west: i32, north: i32, orientation: u8) -> Monument {
    let bounds = building_box(west, north);
    let mut g = Graph::default();
    let mut grid: [Option<usize>; 75] = [None; 75];
    let add = |g: &mut Graph, index: i32| {
        g.rooms.push(RoomDef::new(index));
        g.rooms.len() - 1
    };
    for (y, xs, zs) in [(0, 0..5, 0..4), (1, 0..5, 0..4), (2, 1..4, 0..2)] {
        for x in xs.clone() {
            for z in zs.clone() {
                let index = room_index(x, y, z);
                grid[index as usize] = Some(add(&mut g, index));
            }
        }
    }
    let source = grid[room_index(2, 0, 0) as usize].expect("the entrance room");
    for x in 0..5 {
        for z in 0..5 {
            for y in 0..3 {
                let Some(here) = grid[room_index(x, y, z) as usize] else { continue };
                for (side, (sx, sy, sz)) in STEPS.iter().enumerate() {
                    let (nx, ny, nz) = (x + sx, y + sy, z + sz);
                    if !(0..5).contains(&nx) || !(0..5).contains(&nz) || !(0..3).contains(&ny) {
                        continue;
                    }
                    let Some(there) = grid[room_index(nx, ny, nz) as usize] else { continue };
                    // The grid's north is the world's south: rooms beside each other along z join the other way round.
                    if nz == z {
                        g.connect(here, side, there);
                    } else {
                        g.connect(here, opposite(side), there);
                    }
                }
            }
        }
    }
    let roof = add(&mut g, 1003);
    let left_wing = add(&mut g, 1001);
    let right_wing = add(&mut g, 1002);
    g.connect(grid[room_index(2, 2, 0) as usize].expect("the top room"), UP, roof);
    g.connect(grid[room_index(0, 1, 0) as usize].expect("the left wing's room"), SOUTH, left_wing);
    g.connect(grid[room_index(4, 1, 0) as usize].expect("the right wing's room"), SOUTH, right_wing);
    for r in [roof, left_wing, right_wing] {
        g.rooms[r].claimed = true;
    }
    g.rooms[source].is_source = true;
    let core = grid[room_index(random.next_int_bounded(4), 0, 2) as usize].expect("a core room");
    let c = Some(core);
    let (east, north_room, up) = (g.conn(c, EAST), g.conn(c, NORTH), g.conn(c, UP));
    for r in [c, east, north_room, g.conn(east, NORTH), up, g.conn(east, UP), g.conn(north_room, UP), g.conn(g.conn(east, NORTH), UP)] {
        g.claim(r);
    }
    let mut defs: Vec<usize> = Vec::new();
    for slot in grid.iter().flatten() {
        let room = &mut g.rooms[*slot];
        for side in 0..6 {
            room.has_opening[side] = room.connections[side].is_some();
        }
        defs.push(*slot);
    }
    for side in 0..6 {
        g.rooms[roof].has_opening[side] = g.rooms[roof].connections[side].is_some();
    }
    // `Util.shuffle`.
    for i in (2..=defs.len()).rev() {
        let to = random.next_int_bounded(i as i32) as usize;
        defs.swap(i - 1, to);
    }
    // Close off up to two doorways of each room, where a way round is left.
    let mut scan = 1;
    for &room in &defs {
        let (mut closed, mut attempts) = (0, 0);
        while closed < 2 && attempts < 5 {
            attempts += 1;
            let side = random.next_int_bounded(6) as usize;
            if !g.rooms[room].has_opening[side] {
                continue;
            }
            let other = g.rooms[room].connections[side].expect("an opening leads somewhere");
            g.rooms[room].has_opening[side] = false;
            g.rooms[other].has_opening[opposite(side)] = false;
            let first = g.find_source(room, scan);
            scan += 1;
            let both = first && {
                let second = g.find_source(other, scan);
                scan += 1;
                second
            };
            if both {
                closed += 1;
                continue;
            }
            g.rooms[room].has_opening[side] = true;
            g.rooms[other].has_opening[opposite(side)] = true;
        }
    }
    defs.extend([roof, left_wing, right_wing]);

    g.rooms[source].claimed = true;
    let mut children = vec![Child { kind: Kind::Entry, room: source, bounds: room_box(orientation, g.rooms[source].index, (1, 1, 1)) }, Child { kind: Kind::Core, room: core, bounds: room_box(orientation, g.rooms[core].index, (2, 2, 2)) }];
    for &room in &defs {
        let r = Some(room);
        if g.claimed(r) || g.rooms[room].index >= 75 {
            continue;
        }
        let free = |g: &Graph, side: usize| g.open(r, side) && !g.claimed(g.conn(r, side));
        let (kind, size) = if free(&g, EAST) && free(&g, UP) && g.open(g.conn(r, EAST), UP) && !g.claimed(g.conn(g.conn(r, EAST), UP)) {
            for claim in [r, g.conn(r, EAST), g.conn(r, UP), g.conn(g.conn(r, EAST), UP)] {
                g.claim(claim);
            }
            (Kind::DoubleXY, (2, 2, 1))
        } else if free(&g, NORTH) && free(&g, UP) && g.open(g.conn(r, NORTH), UP) && !g.claimed(g.conn(g.conn(r, NORTH), UP)) {
            for claim in [r, g.conn(r, NORTH), g.conn(r, UP), g.conn(g.conn(r, NORTH), UP)] {
                g.claim(claim);
            }
            (Kind::DoubleYZ, (1, 2, 2))
        } else if free(&g, NORTH) {
            g.claim(r);
            g.claim(g.conn(r, NORTH));
            (Kind::DoubleZ, (1, 1, 2))
        } else if free(&g, EAST) {
            g.claim(r);
            g.claim(g.conn(r, EAST));
            (Kind::DoubleX, (2, 1, 1))
        } else if free(&g, UP) {
            g.claim(r);
            g.claim(g.conn(r, UP));
            (Kind::DoubleY, (1, 2, 1))
        } else if ![WEST, EAST, NORTH, SOUTH, UP].iter().any(|s| g.open(r, *s)) {
            g.claim(r);
            (Kind::SimpleTop, (1, 1, 1))
        } else {
            g.claim(r);
            (Kind::Simple(random.next_int_bounded(3)), (1, 1, 1))
        };
        children.push(Child { kind, room, bounds: room_box(orientation, g.rooms[room].index, size) });
    }
    // Into the building, nine in and twenty-two back from its corner.
    let offset = world_pos(&bounds, orientation, 9, 0, 22);
    for child in &mut children {
        for i in 0..3 {
            let v = [offset.0, offset.1, offset.2][i];
            child.bounds[i] += v;
            child.bounds[i + 3] += v;
        }
    }
    let at = |x, y, z| world_pos(&bounds, orientation, x, y, z);
    let wing = random.next_int();
    children.push(Child { kind: Kind::Wing(wing & 1), room: source, bounds: corners(at(1, 1, 1), at(23, 8, 21)) });
    children.push(Child { kind: Kind::Wing(wing.wrapping_add(1) & 1), room: source, bounds: corners(at(34, 1, 1), at(56, 8, 21)) });
    children.push(Child { kind: Kind::Penthouse, room: source, bounds: corners(at(22, 13, 22), at(35, 17, 35)) });
    Monument { graph: g, children }
}
