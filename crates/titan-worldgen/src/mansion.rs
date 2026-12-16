//! The layout of a woodland mansion, as `WoodlandMansionPieces` lays it out:
//! a grid of eleven by eleven cells, eight blocks each, with corridors wound
//! through it from the entrance, rooms of one, two or four cells fitted into
//! the rest, a smaller third floor over a stairway, and walls and roofs
//! traced round the edge. Every part is a template.

use crate::random::LegacyRandom;

/// Sides, as `Direction`'s horizontal ones are numbered here: north, east, south, west.
const NORTH: u8 = 0;
const EAST: u8 = 1;
const SOUTH: u8 = 2;
const WEST: u8 = 3;
/// A room whose door is in its floor (a secret room).
const UP: u8 = 4;

const CLEAR: i32 = 0;
const CORRIDOR: i32 = 1;
const ROOM: i32 = 2;
const START_ROOM: i32 = 3;
const BLOCKED: i32 = 5;
const ROOM_1X1: i32 = 0x10000;
const ROOM_1X2: i32 = 0x20000;
const ROOM_2X2: i32 = 0x40000;
const ROOM_ORIGIN: i32 = 0x10_0000;
const ROOM_DOOR: i32 = 0x20_0000;
const ROOM_STAIRS: i32 = 0x40_0000;
const ROOM_CORRIDOR: i32 = 0x80_0000;
const ROOM_TYPE: i32 = 0xF_0000;
const ROOM_ID: i32 = 0xFFFF;

const SIZE: i32 = 11;
const ENTRANCE: (i32, i32) = (7, 4);

fn step(side: u8) -> (i32, i32) {
    [(0, -1), (1, 0), (0, 1), (-1, 0)][usize::from(side)]
}

fn clockwise(side: u8) -> u8 {
    (side + 1) % 4
}

fn counter_clockwise(side: u8) -> u8 {
    (side + 3) % 4
}

fn opposite(side: u8) -> u8 {
    (side + 2) % 4
}

/// `Direction.from2DDataValue`: south, west, north, east.
fn from_2d(value: i32) -> u8 {
    [SOUTH, WEST, NORTH, EAST][value as usize]
}

/// `Rotation.rotate` of a side.
fn turn(rotation: u8, side: u8) -> u8 {
    (side + rotation) % 4
}

/// `SimpleGrid`: cells, and what lies outside them.
#[derive(Clone)]
struct Grid {
    cells: [[i32; SIZE as usize]; SIZE as usize],
    outside: i32,
}

impl Grid {
    fn new(outside: i32) -> Self {
        Self { cells: [[0; SIZE as usize]; SIZE as usize], outside }
    }

    fn get(&self, x: i32, y: i32) -> i32 {
        if (0..SIZE).contains(&x) && (0..SIZE).contains(&y) { self.cells[x as usize][y as usize] } else { self.outside }
    }

    fn set(&mut self, x: i32, y: i32, value: i32) {
        if (0..SIZE).contains(&x) && (0..SIZE).contains(&y) {
            self.cells[x as usize][y as usize] = value;
        }
    }

    fn fill(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, value: i32) {
        for y in y0..=y1 {
            for x in x0..=x1 {
                self.set(x, y, value);
            }
        }
    }

    fn set_if(&mut self, x: i32, y: i32, if_value: i32, value: i32) {
        if self.get(x, y) == if_value {
            self.set(x, y, value);
        }
    }

    fn edges_to(&self, x: i32, y: i32, value: i32) -> bool {
        self.get(x - 1, y) == value || self.get(x + 1, y) == value || self.get(x, y + 1) == value || self.get(x, y - 1) == value
    }

    fn is_house(&self, x: i32, y: i32) -> bool {
        matches!(self.get(x, y), 1..=4)
    }
}

/// `MansionGrid`.
struct Plan {
    base: Grid,
    third: Grid,
    rooms: [Grid; 3],
}

fn corridor(grid: &mut Grid, random: &mut LegacyRandom, x: i32, y: i32, heading: u8, depth: i32) {
    if depth <= 0 {
        return;
    }
    let (hx, hy) = step(heading);
    grid.set(x, y, CORRIDOR);
    grid.set_if(x + hx, y + hy, CLEAR, CORRIDOR);
    for _ in 0..8 {
        let next = from_2d(random.next_int_bounded(4));
        if next == opposite(heading) || next == EAST && random.next_boolean() {
            continue;
        }
        let (nx, ny) = (x + hx, y + hy);
        let (dx, dy) = step(next);
        if grid.get(nx + dx, ny + dy) != CLEAR || grid.get(nx + dx * 2, ny + dy * 2) != CLEAR {
            continue;
        }
        corridor(grid, random, x + hx + dx, y + hy + dy, next, depth - 1);
        break;
    }
    let (cx, cy) = step(clockwise(heading));
    let (ax, ay) = step(counter_clockwise(heading));
    grid.set_if(x + cx, y + cy, CLEAR, ROOM);
    grid.set_if(x + ax, y + ay, CLEAR, ROOM);
    grid.set_if(x + hx + cx, y + hy + cy, CLEAR, ROOM);
    grid.set_if(x + hx + ax, y + hy + ay, CLEAR, ROOM);
    grid.set_if(x + hx * 2, y + hy * 2, CLEAR, ROOM);
    grid.set_if(x + cx * 2, y + cy * 2, CLEAR, ROOM);
    grid.set_if(x + ax * 2, y + ay * 2, CLEAR, ROOM);
}

/// Fills in the gaps in the edge of the house; true if it filled any.
fn clean_edges(grid: &mut Grid) -> bool {
    let mut touched = false;
    for y in 0..SIZE {
        for x in 0..SIZE {
            if grid.get(x, y) != CLEAR {
                continue;
            }
            let house = |g: &Grid, x: i32, y: i32| i32::from(g.is_house(x, y));
            let direct = house(grid, x + 1, y) + house(grid, x - 1, y) + house(grid, x, y + 1) + house(grid, x, y - 1);
            if direct >= 3 {
                grid.set(x, y, ROOM);
                touched = true;
                continue;
            }
            if direct != 2 {
                continue;
            }
            let diagonal = house(grid, x + 1, y + 1) + house(grid, x - 1, y + 1) + house(grid, x + 1, y - 1) + house(grid, x - 1, y - 1);
            if diagonal > 1 {
                continue;
            }
            grid.set(x, y, ROOM);
            touched = true;
        }
    }
    touched
}

/// `identifyRooms`: groups the room cells of one grid into rooms, each with a door.
fn identify_rooms(from: &Grid, rooms: &mut Grid, random: &mut LegacyRandom) {
    let mut cells = Vec::new();
    for y in 0..SIZE {
        for x in 0..SIZE {
            if from.get(x, y) == ROOM {
                cells.push((x, y));
            }
        }
    }
    for i in (2..=cells.len()).rev() {
        let to = random.next_int_bounded(i as i32) as usize;
        cells.swap(i - 1, to);
    }
    let mut id = 10;
    for (x, y) in cells {
        if rooms.get(x, y) != CLEAR {
            continue;
        }
        let (mut x0, mut x1, mut y0, mut y1) = (x, x, y, y);
        let mut kind = ROOM_1X1;
        let free = |dx: i32, dy: i32| rooms.get(x + dx, y + dy) == CLEAR && from.get(x + dx, y + dy) == ROOM;
        if free(1, 0) && free(0, 1) && free(1, 1) {
            x1 += 1;
            y1 += 1;
            kind = ROOM_2X2;
        } else if free(-1, 0) && free(0, 1) && free(-1, 1) {
            x0 -= 1;
            y1 += 1;
            kind = ROOM_2X2;
        } else if free(-1, 0) && free(0, -1) && free(-1, -1) {
            x0 -= 1;
            y0 -= 1;
            kind = ROOM_2X2;
        } else if free(1, 0) {
            x1 += 1;
            kind = ROOM_1X2;
        } else if free(0, 1) {
            y1 += 1;
            kind = ROOM_1X2;
        } else if free(-1, 0) {
            x0 -= 1;
            kind = ROOM_1X2;
        } else if free(0, -1) {
            y0 -= 1;
            kind = ROOM_1X2;
        }
        let mut door_x = if random.next_boolean() { x0 } else { x1 };
        let mut door_y = if random.next_boolean() { y0 } else { y1 };
        let mut door = ROOM_DOOR;
        let other_x = |v: i32| if v == x0 { x1 } else { x0 };
        let other_y = |v: i32| if v == y0 { y1 } else { y0 };
        if !from.edges_to(door_x, door_y, CORRIDOR) {
            door_x = other_x(door_x);
            door_y = other_y(door_y);
            if !from.edges_to(door_x, door_y, CORRIDOR) {
                door_y = other_y(door_y);
                if !from.edges_to(door_x, door_y, CORRIDOR) {
                    door_x = other_x(door_x);
                    door_y = other_y(door_y);
                    if !from.edges_to(door_x, door_y, CORRIDOR) {
                        door = 0;
                        door_x = x0;
                        door_y = y0;
                    }
                }
            }
        }
        for ry in y0..=y1 {
            for rx in x0..=x1 {
                let flags = if rx == door_x && ry == door_y { ROOM_ORIGIN | door } else { 0 };
                rooms.set(rx, ry, flags | kind | id);
            }
        }
        id += 1;
    }
}

impl Plan {
    fn new(random: &mut LegacyRandom) -> Self {
        let (ex, ey) = ENTRANCE;
        let mut base = Grid::new(BLOCKED);
        base.fill(ex, ey, ex + 1, ey + 1, START_ROOM);
        base.fill(ex - 1, ey, ex - 1, ey + 1, ROOM);
        base.fill(ex + 2, ey - 2, ex + 3, ey + 3, BLOCKED);
        base.fill(ex + 1, ey - 2, ex + 1, ey - 1, CORRIDOR);
        base.fill(ex + 1, ey + 2, ex + 1, ey + 3, CORRIDOR);
        base.set(ex - 1, ey - 1, CORRIDOR);
        base.set(ex - 1, ey + 2, CORRIDOR);
        base.fill(0, 0, 11, 1, BLOCKED);
        base.fill(0, 9, 11, 11, BLOCKED);
        corridor(&mut base, random, ex, ey - 2, WEST, 6);
        corridor(&mut base, random, ex, ey + 3, WEST, 6);
        corridor(&mut base, random, ex - 2, ey - 1, WEST, 3);
        corridor(&mut base, random, ex - 2, ey + 2, WEST, 3);
        while clean_edges(&mut base) {}
        let mut rooms = [Grid::new(BLOCKED), Grid::new(BLOCKED), Grid::new(BLOCKED)];
        identify_rooms(&base, &mut rooms[0], random);
        identify_rooms(&base, &mut rooms[1], random);
        rooms[0].fill(ex + 1, ey, ex + 1, ey + 1, ROOM_CORRIDOR);
        rooms[1].fill(ex + 1, ey, ex + 1, ey + 1, ROOM_CORRIDOR);
        let mut plan = Self { base, third: Grid::new(BLOCKED), rooms };
        plan.third_floor(random);
        let third = plan.third.clone();
        identify_rooms(&third, &mut plan.rooms[2], random);
        plan
    }

    fn is_room(&self, x: i32, y: i32, floor: usize, id: i32) -> bool {
        self.rooms[floor].get(x, y) & ROOM_ID == id
    }

    /// The side of a two-cell room its other cell is on.
    fn room_1x2_side(&self, x: i32, y: i32, floor: usize, id: i32) -> Option<u8> {
        (0..4).find(|&side| {
            let (dx, dy) = step(side);
            self.is_room(x + dx, y + dy, floor, id)
        })
    }

    /// `setupThirdFloor`: a stairway up from one of the second floor's long rooms, and corridors on from it.
    fn third_floor(&mut self, random: &mut LegacyRandom) {
        let mut candidates = Vec::new();
        for y in 0..SIZE {
            for x in 0..SIZE {
                let data = self.rooms[1].get(x, y);
                if data & ROOM_TYPE == ROOM_1X2 && data & ROOM_DOOR == ROOM_DOOR {
                    candidates.push((x, y));
                }
            }
        }
        if candidates.is_empty() {
            self.third.fill(0, 0, SIZE, SIZE, BLOCKED);
            return;
        }
        let (rx, ry) = candidates[random.next_int_bounded(candidates.len() as i32) as usize];
        let data = self.rooms[1].get(rx, ry);
        self.rooms[1].set(rx, ry, data | ROOM_STAIRS);
        let Some(side) = self.room_1x2_side(rx, ry, 1, data & ROOM_ID) else { return };
        let (end_x, end_y) = (rx + step(side).0, ry + step(side).1);
        for y in 0..SIZE {
            for x in 0..SIZE {
                if !self.base.is_house(x, y) {
                    self.third.set(x, y, BLOCKED);
                } else if x == rx && y == ry {
                    self.third.set(x, y, START_ROOM);
                } else if x == end_x && y == end_y {
                    self.third.set(x, y, START_ROOM);
                    self.rooms[2].set(x, y, ROOM_CORRIDOR);
                }
            }
        }
        let ways: Vec<u8> = (0..4)
            .filter(|&side| {
                let (dx, dy) = step(side);
                self.third.get(end_x + dx, end_y + dy) == CLEAR
            })
            .collect();
        if ways.is_empty() {
            self.third.fill(0, 0, SIZE, SIZE, BLOCKED);
            self.rooms[1].set(rx, ry, data);
            return;
        }
        let way = ways[random.next_int_bounded(ways.len() as i32) as usize];
        let (dx, dy) = step(way);
        corridor(&mut self.third, random, end_x + dx, end_y + dy, way, 4);
        while clean_edges(&mut self.third) {}
    }
}

/// One template of the mansion, placed as the game places it: about its
/// corner, turned, then perhaps mirrored (1 north for south, 2 east for west).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Part {
    pub template: String,
    pub position: (i32, i32, i32),
    pub rotation: u8,
    pub mirror: u8,
}

type Pos = (i32, i32, i32);

fn moved(pos: Pos, side: u8, by: i32) -> Pos {
    let (dx, dz) = step(side);
    (pos.0 + dx * by, pos.1, pos.2 + dz * by)
}

fn up(pos: Pos, by: i32) -> Pos {
    (pos.0, pos.1 + by, pos.2)
}

/// Which rooms each floor is furnished with.
#[derive(Clone, Copy)]
enum Floor {
    First,
    Upper,
}

impl Floor {
    fn room_1x1(self, random: &mut LegacyRandom) -> String {
        match self {
            Floor::First => format!("1x1_a{}", random.next_int_bounded(5) + 1),
            Floor::Upper => format!("1x1_b{}", random.next_int_bounded(5) + 1),
        }
    }

    fn room_1x1_secret(self, random: &mut LegacyRandom) -> String {
        format!("1x1_as{}", random.next_int_bounded(4) + 1)
    }

    fn side_entrance(self, random: &mut LegacyRandom, stairs: bool) -> String {
        match self {
            Floor::First => format!("1x2_a{}", random.next_int_bounded(9) + 1),
            Floor::Upper if stairs => "1x2_c_stairs".to_owned(),
            Floor::Upper => format!("1x2_c{}", random.next_int_bounded(4) + 1),
        }
    }

    fn front_entrance(self, random: &mut LegacyRandom, stairs: bool) -> String {
        match self {
            Floor::First => format!("1x2_b{}", random.next_int_bounded(5) + 1),
            Floor::Upper if stairs => "1x2_d_stairs".to_owned(),
            Floor::Upper => format!("1x2_d{}", random.next_int_bounded(5) + 1),
        }
    }

    fn room_1x2_secret(self, random: &mut LegacyRandom) -> String {
        match self {
            Floor::First => format!("1x2_s{}", random.next_int_bounded(2) + 1),
            Floor::Upper => format!("1x2_se{}", random.next_int_bounded(1) + 1),
        }
    }

    fn room_2x2(self, random: &mut LegacyRandom) -> String {
        match self {
            Floor::First => format!("2x2_a{}", random.next_int_bounded(4) + 1),
            Floor::Upper => format!("2x2_b{}", random.next_int_bounded(5) + 1),
        }
    }
}

/// `MansionPiecePlacer`.
struct Placer<'a> {
    random: &'a mut LegacyRandom,
    parts: Vec<Part>,
    start: (i32, i32),
}

/// Where the wall tracer is and which way it faces.
struct Tracer {
    position: Pos,
    rotation: u8,
    wall: &'static str,
}

impl Placer<'_> {
    fn add(&mut self, template: &str, position: Pos, rotation: u8) {
        self.add_mirrored(template, position, rotation, 0);
    }

    fn add_mirrored(&mut self, template: &str, position: Pos, rotation: u8, mirror: u8) {
        self.parts.push(Part { template: format!("woodland_mansion/{template}"), position, rotation, mirror });
    }

    /// Where a cell of the grid starts, from an origin.
    fn cell(&self, origin: Pos, rotation: u8, x: i32, y: i32) -> Pos {
        let pos = moved(origin, turn(rotation, SOUTH), 8 + (y - self.start.1) * 8);
        moved(pos, turn(rotation, EAST), (x - self.start.0) * 8)
    }

    fn create(&mut self, origin: Pos, rotation: u8, plan: &mut Plan) {
        let mut first = Tracer { position: origin, rotation, wall: "wall_flat" };
        self.add("entrance", moved(first.position, turn(rotation, WEST), 9), rotation);
        first.position = moved(first.position, turn(rotation, SOUTH), 16);
        let mut second = Tracer { position: up(first.position, 8), rotation: first.rotation, wall: "wall_window" };
        self.start = (ENTRANCE.0 + 1, ENTRANCE.1 + 1);
        let end = (ENTRANCE.0 + 1, ENTRANCE.1);
        let base = plan.base.clone();
        let third = plan.third.clone();
        self.outer_walls(&mut first, &base, SOUTH, self.start, end);
        self.outer_walls(&mut second, &base, SOUTH, self.start, end);
        let mut top = Tracer { position: up(first.position, 19), rotation: first.rotation, wall: "wall_window" };
        'found: for y in 0..SIZE {
            for x in (0..SIZE).rev() {
                if !third.is_house(x, y) {
                    continue;
                }
                top.position = moved(top.position, turn(rotation, SOUTH), 8 + (y - self.start.1) * 8);
                top.position = moved(top.position, turn(rotation, EAST), (x - self.start.0) * 8);
                self.wall_piece(&mut top);
                self.outer_walls(&mut top, &third, SOUTH, (x, y), (x, y));
                break 'found;
            }
        }
        self.roof(up(origin, 16), rotation, &base, Some(&third));
        self.roof(up(origin, 27), rotation, &third, None);
        for floor in 0..3usize {
            let floor_origin = up(origin, 8 * floor as i32 + if floor == 2 { 3 } else { 0 });
            let rooms = plan.rooms[floor].clone();
            let grid = if floor == 2 { &third } else { &base };
            let furnish = if floor == 0 { Floor::First } else { Floor::Upper };
            let south_piece = if floor == 0 { "carpet_south_1" } else { "carpet_south_2" };
            let west_piece = if floor == 0 { "carpet_west_1" } else { "carpet_west_2" };
            let joins = |x: i32, y: i32| grid.get(x, y) == CORRIDOR || rooms.get(x, y) & ROOM_CORRIDOR == ROOM_CORRIDOR;
            for y in 0..SIZE {
                for x in 0..SIZE {
                    if grid.get(x, y) != CORRIDOR {
                        continue;
                    }
                    let pos = self.cell(floor_origin, rotation, x, y);
                    self.add("corridor_floor", pos, rotation);
                    if joins(x, y - 1) {
                        self.add("carpet_north", up(moved(pos, turn(rotation, EAST), 1), 1), rotation);
                    }
                    if joins(x + 1, y) {
                        self.add("carpet_east", up(moved(moved(pos, turn(rotation, SOUTH), 1), turn(rotation, EAST), 5), 1), rotation);
                    }
                    if joins(x, y + 1) {
                        self.add(south_piece, moved(moved(pos, turn(rotation, SOUTH), 5), turn(rotation, WEST), 1), rotation);
                    }
                    if joins(x - 1, y) {
                        self.add(west_piece, moved(moved(pos, turn(rotation, WEST), 1), turn(rotation, NORTH), 1), rotation);
                    }
                }
            }
            let wall_piece = if floor == 0 { "indoors_wall_1" } else { "indoors_wall_2" };
            let door_piece = if floor == 0 { "indoors_door_1" } else { "indoors_door_2" };
            for y in 0..SIZE {
                for x in 0..SIZE {
                    let mut stair_top = floor == 2 && grid.get(x, y) == START_ROOM;
                    if grid.get(x, y) != ROOM && !stair_top {
                        continue;
                    }
                    let data = rooms.get(x, y);
                    let kind = data & ROOM_TYPE;
                    let id = data & ROOM_ID;
                    stair_top = stair_top && data & ROOM_CORRIDOR == ROOM_CORRIDOR;
                    let mut doors = Vec::new();
                    if data & ROOM_DOOR == ROOM_DOOR {
                        for side in 0..4 {
                            let (dx, dy) = step(side);
                            if grid.get(x + dx, y + dy) == CORRIDOR {
                                doors.push(side);
                            }
                        }
                    }
                    let door = if !doors.is_empty() {
                        Some(doors[self.random.next_int_bounded(doors.len() as i32) as usize])
                    } else if data & ROOM_ORIGIN == ROOM_ORIGIN {
                        Some(UP)
                    } else {
                        None
                    };
                    let room_pos = moved(moved(floor_origin, turn(rotation, SOUTH), 8 + (y - self.start.1) * 8), turn(rotation, EAST), -1 + (x - self.start.0) * 8);
                    let pick = |side: u8| if door == Some(side) { door_piece } else { wall_piece };
                    if grid.is_house(x - 1, y) && !plan.is_room(x - 1, y, floor, id) {
                        self.add(pick(WEST), room_pos, rotation);
                    }
                    if grid.get(x + 1, y) == CORRIDOR && !stair_top {
                        self.add(pick(EAST), moved(room_pos, turn(rotation, EAST), 8), rotation);
                    }
                    if grid.is_house(x, y + 1) && !plan.is_room(x, y + 1, floor, id) {
                        let pos = moved(moved(room_pos, turn(rotation, SOUTH), 7), turn(rotation, EAST), 7);
                        self.add(pick(SOUTH), pos, (rotation + 1) % 4);
                    }
                    if grid.get(x, y - 1) == CORRIDOR && !stair_top {
                        let pos = moved(moved(room_pos, turn(rotation, NORTH), 1), turn(rotation, EAST), 7);
                        self.add(pick(NORTH), pos, (rotation + 1) % 4);
                    }
                    match (kind, door) {
                        (ROOM_1X1, _) => self.room_1x1(room_pos, rotation, door, furnish),
                        (ROOM_1X2, Some(door)) => {
                            let side = plan.room_1x2_side(x, y, floor, id);
                            let stairs = data & ROOM_STAIRS == ROOM_STAIRS;
                            self.room_1x2(room_pos, rotation, side, door, furnish, stairs);
                        }
                        (ROOM_2X2, Some(UP)) => {
                            self.add("2x2_s1", moved(room_pos, turn(rotation, EAST), 1), rotation);
                        }
                        (ROOM_2X2, Some(door)) => {
                            let mut side = clockwise(door);
                            let (dx, dy) = step(side);
                            if !plan.is_room(x + dx, y + dy, floor, id) {
                                side = opposite(side);
                            }
                            self.room_2x2(room_pos, rotation, side, door, furnish);
                        }
                        _ => {}
                    }
                }
            }
        }
    }

    fn outer_walls(&mut self, tracer: &mut Tracer, grid: &Grid, mut heading: u8, start: (i32, i32), end: (i32, i32)) {
        let (mut x, mut y) = start;
        let first = heading;
        loop {
            let (hx, hy) = step(heading);
            if !grid.is_house(x + hx, y + hy) {
                self.turn_outer(tracer);
                heading = clockwise(heading);
                if !(x == end.0 && y == end.1 && first == heading) {
                    self.wall_piece(tracer);
                }
            } else {
                let (lx, ly) = step(counter_clockwise(heading));
                if grid.is_house(x + hx + lx, y + hy + ly) {
                    self.turn_inner(tracer);
                    x += hx;
                    y += hy;
                    heading = counter_clockwise(heading);
                } else {
                    x += hx;
                    y += hy;
                    if !(x == end.0 && y == end.1 && first == heading) {
                        self.wall_piece(tracer);
                    }
                }
            }
            if x == end.0 && y == end.1 && first == heading {
                break;
            }
        }
    }

    fn wall_piece(&mut self, tracer: &mut Tracer) {
        self.add(tracer.wall, moved(tracer.position, turn(tracer.rotation, EAST), 7), tracer.rotation);
        tracer.position = moved(tracer.position, turn(tracer.rotation, SOUTH), 8);
    }

    fn turn_outer(&mut self, tracer: &mut Tracer) {
        tracer.position = moved(tracer.position, turn(tracer.rotation, SOUTH), -1);
        self.add("wall_corner", tracer.position, tracer.rotation);
        tracer.position = moved(tracer.position, turn(tracer.rotation, SOUTH), -7);
        tracer.position = moved(tracer.position, turn(tracer.rotation, WEST), -6);
        tracer.rotation = (tracer.rotation + 1) % 4;
    }

    fn turn_inner(&mut self, tracer: &mut Tracer) {
        tracer.position = moved(tracer.position, turn(tracer.rotation, SOUTH), 6);
        tracer.position = moved(tracer.position, turn(tracer.rotation, EAST), 8);
        tracer.rotation = (tracer.rotation + 3) % 4;
    }

    fn roof(&mut self, origin: Pos, rotation: u8, grid: &Grid, above: Option<&Grid>) {
        let (east, south, west, north) = (turn(rotation, EAST), turn(rotation, SOUTH), turn(rotation, WEST), turn(rotation, NORTH));
        let (cw, half, ccw) = ((rotation + 1) % 4, (rotation + 2) % 4, (rotation + 3) % 4);
        let covered = |x: i32, y: i32| above.is_some_and(|a| a.is_house(x, y));
        for y in 0..SIZE {
            for x in 0..SIZE {
                let pos = self.cell(origin, rotation, x, y);
                if !grid.is_house(x, y) || covered(x, y) {
                    continue;
                }
                self.add("roof", up(pos, 3), rotation);
                if !grid.is_house(x + 1, y) {
                    self.add("roof_front", moved(pos, east, 6), rotation);
                }
                if !grid.is_house(x - 1, y) {
                    self.add("roof_front", moved(moved(pos, east, 0), south, 7), half);
                }
                if !grid.is_house(x, y - 1) {
                    self.add("roof_front", moved(pos, west, 1), ccw);
                }
                if !grid.is_house(x, y + 1) {
                    self.add("roof_front", moved(moved(pos, east, 6), south, 6), cw);
                }
            }
        }
        if above.is_some() {
            for y in 0..SIZE {
                for x in 0..SIZE {
                    let pos = self.cell(origin, rotation, x, y);
                    if !grid.is_house(x, y) || !covered(x, y) {
                        continue;
                    }
                    if !grid.is_house(x + 1, y) {
                        self.add("small_wall", moved(pos, east, 7), rotation);
                    }
                    if !grid.is_house(x - 1, y) {
                        self.add("small_wall", moved(moved(pos, west, 1), south, 6), half);
                    }
                    if !grid.is_house(x, y - 1) {
                        self.add("small_wall", moved(moved(pos, west, 0), north, 1), ccw);
                    }
                    if !grid.is_house(x, y + 1) {
                        self.add("small_wall", moved(moved(pos, east, 6), south, 7), cw);
                    }
                    if !grid.is_house(x + 1, y) {
                        if !grid.is_house(x, y - 1) {
                            self.add("small_wall_corner", moved(moved(pos, east, 7), north, 2), rotation);
                        }
                        if !grid.is_house(x, y + 1) {
                            self.add("small_wall_corner", moved(moved(pos, east, 8), south, 7), cw);
                        }
                    }
                    if grid.is_house(x - 1, y) {
                        continue;
                    }
                    if !grid.is_house(x, y - 1) {
                        self.add("small_wall_corner", moved(moved(pos, west, 2), north, 1), ccw);
                    }
                    if !grid.is_house(x, y + 1) {
                        self.add("small_wall_corner", moved(moved(pos, west, 1), south, 8), half);
                    }
                }
            }
        }
        for y in 0..SIZE {
            for x in 0..SIZE {
                let pos = self.cell(origin, rotation, x, y);
                if !grid.is_house(x, y) || covered(x, y) {
                    continue;
                }
                if !grid.is_house(x + 1, y) {
                    let p2 = moved(pos, east, 6);
                    if !grid.is_house(x, y + 1) {
                        self.add("roof_corner", moved(p2, south, 6), rotation);
                    } else if grid.is_house(x + 1, y + 1) {
                        self.add("roof_inner_corner", moved(p2, south, 5), rotation);
                    }
                    if !grid.is_house(x, y - 1) {
                        self.add("roof_corner", p2, ccw);
                    } else if grid.is_house(x + 1, y - 1) {
                        self.add("roof_inner_corner", moved(moved(pos, east, 9), north, 2), cw);
                    }
                }
                if grid.is_house(x - 1, y) {
                    continue;
                }
                let p2 = pos;
                if !grid.is_house(x, y + 1) {
                    self.add("roof_corner", moved(p2, south, 6), cw);
                } else if grid.is_house(x - 1, y + 1) {
                    self.add("roof_inner_corner", moved(moved(p2, south, 8), west, 3), ccw);
                }
                if !grid.is_house(x, y - 1) {
                    self.add("roof_corner", p2, half);
                } else if grid.is_house(x - 1, y - 1) {
                    self.add("roof_inner_corner", moved(p2, south, 1), half);
                }
            }
        }
    }

    fn room_1x1(&mut self, room_pos: Pos, rotation: u8, door: Option<u8>, floor: Floor) {
        let mut piece_rotation = 0u8;
        let mut name = floor.room_1x1(self.random);
        match door {
            Some(EAST) => {}
            Some(NORTH) => piece_rotation = 3,
            Some(WEST) => piece_rotation = 2,
            Some(SOUTH) => piece_rotation = 1,
            _ => name = floor.room_1x1_secret(self.random),
        }
        // `getZeroPositionWithTransform` of (1, 0, 0) with no mirror, for a room 7 by 7.
        let zero = match piece_rotation {
            1 => (7, 0),
            2 => (7, 6),
            3 => (1, 6),
            _ => (1, 0),
        };
        let turned = match rotation {
            1 => (-zero.1, zero.0),
            2 => (-zero.0, -zero.1),
            3 => (zero.1, -zero.0),
            _ => zero,
        };
        self.add(&name, (room_pos.0 + turned.0, room_pos.1, room_pos.2 + turned.1), (piece_rotation + rotation) % 4);
    }

    fn room_1x2(&mut self, room_pos: Pos, rotation: u8, side: Option<u8>, door: u8, floor: Floor, stairs: bool) {
        let (east, south, west, north) = (turn(rotation, EAST), turn(rotation, SOUTH), turn(rotation, WEST), turn(rotation, NORTH));
        let (cw, half, ccw) = ((rotation + 1) % 4, (rotation + 2) % 4, (rotation + 3) % 4);
        let Some(side) = side else { return };
        match (door, side) {
            (EAST, SOUTH) => {
                let name = floor.side_entrance(self.random, stairs);
                self.add(&name, moved(room_pos, east, 1), rotation);
            }
            (EAST, NORTH) => {
                let name = floor.side_entrance(self.random, stairs);
                self.add_mirrored(&name, moved(moved(room_pos, east, 1), south, 6), rotation, 1);
            }
            (WEST, NORTH) => {
                let name = floor.side_entrance(self.random, stairs);
                self.add(&name, moved(moved(room_pos, east, 7), south, 6), half);
            }
            (WEST, SOUTH) => {
                let name = floor.side_entrance(self.random, stairs);
                self.add_mirrored(&name, moved(room_pos, east, 7), rotation, 2);
            }
            (SOUTH, EAST) => {
                let name = floor.side_entrance(self.random, stairs);
                self.add_mirrored(&name, moved(room_pos, east, 1), cw, 1);
            }
            (SOUTH, WEST) => {
                let name = floor.side_entrance(self.random, stairs);
                self.add(&name, moved(room_pos, east, 7), cw);
            }
            (NORTH, WEST) => {
                let name = floor.side_entrance(self.random, stairs);
                self.add_mirrored(&name, moved(moved(room_pos, east, 7), south, 6), cw, 2);
            }
            (NORTH, EAST) => {
                let name = floor.side_entrance(self.random, stairs);
                self.add(&name, moved(moved(room_pos, east, 1), south, 6), ccw);
            }
            (SOUTH, NORTH) => {
                let name = floor.front_entrance(self.random, stairs);
                self.add(&name, moved(moved(room_pos, east, 1), north, 8), rotation);
            }
            (NORTH, SOUTH) => {
                let name = floor.front_entrance(self.random, stairs);
                self.add(&name, moved(moved(room_pos, east, 7), south, 14), half);
            }
            (WEST, EAST) => {
                let name = floor.front_entrance(self.random, stairs);
                self.add(&name, moved(room_pos, east, 15), cw);
            }
            (EAST, WEST) => {
                let name = floor.front_entrance(self.random, stairs);
                self.add(&name, moved(moved(room_pos, west, 7), south, 6), ccw);
            }
            (UP, EAST) => {
                let name = floor.room_1x2_secret(self.random);
                self.add(&name, moved(room_pos, east, 15), cw);
            }
            (UP, SOUTH) => {
                let name = floor.room_1x2_secret(self.random);
                self.add(&name, moved(moved(room_pos, east, 1), north, 0), rotation);
            }
            _ => {}
        }
    }

    fn room_2x2(&mut self, room_pos: Pos, rotation: u8, side: u8, door: u8, floor: Floor) {
        let (mut east, mut south, mut turned, mut mirror) = (0, 0, rotation, 0u8);
        match (door, side) {
            (EAST, SOUTH) => east = -7,
            (EAST, NORTH) => (east, south, mirror) = (-7, 6, 1),
            (NORTH, EAST) => (east, south, turned) = (1, 14, (rotation + 3) % 4),
            (NORTH, WEST) => (east, south, turned, mirror) = (7, 14, (rotation + 3) % 4, 1),
            (SOUTH, WEST) => (east, south, turned) = (7, -8, (rotation + 1) % 4),
            (SOUTH, EAST) => (east, south, turned, mirror) = (1, -8, (rotation + 1) % 4, 1),
            (WEST, NORTH) => (east, south, turned) = (15, 6, (rotation + 2) % 4),
            (WEST, SOUTH) => (east, mirror) = (15, 2),
            _ => {}
        }
        let pos = moved(moved(room_pos, turn(rotation, EAST), east), turn(rotation, SOUTH), south);
        let name = floor.room_2x2(self.random);
        self.add_mirrored(&name, pos, turned, mirror);
    }
}

/// The templates of a mansion standing at `origin` (its entrance), turned `rotation`.
pub fn layout(random: &mut LegacyRandom, origin: Pos, rotation: u8) -> Vec<Part> {
    let mut plan = Plan::new(random);
    let mut placer = Placer { random, parts: Vec::new(), start: (0, 0) };
    placer.create(origin, rotation, &mut plan);
    placer.parts
}
