//! The layout of an end city, as `EndCityPieces` lays it out: a house of
//! floors, then towers, bridges, more houses, fat towers and perhaps a ship,
//! each part kept only if it does not run into what is already there.

use crate::random::LegacyRandom;
use crate::structure::{Bounds, turn_about};

/// One template of the city: its name (under `end_city/`), where its corner
/// goes, its turn, and whether its air is placed.
#[derive(Clone, Debug)]
pub struct Part {
    pub template: &'static str,
    pub position: (i32, i32, i32),
    pub rotation: u8,
    pub overwrite: bool,
    pub bounds: Bounds,
    depth: i32,
}

fn bounds_of(template: &str, position: (i32, i32, i32), rotation: u8) -> Bounds {
    let size = crate::templates::raw(&format!("end_city/{template}")).map_or((1, 1, 1), |r| r.size);
    let a = turn_about((0, 0, 0), rotation, (0, 0));
    let b = turn_about((size.0 - 1, size.1 - 1, size.2 - 1), rotation, (0, 0));
    let p = position;
    [p.0 + a.0.min(b.0), p.1, p.2 + a.2.min(b.2), p.0 + a.0.max(b.0), p.1 + size.1 - 1, p.2 + a.2.max(b.2)]
}

fn part(template: &'static str, position: (i32, i32, i32), rotation: u8, overwrite: bool) -> Part {
    Part { template, position, rotation, overwrite, bounds: bounds_of(template, position, rotation), depth: 0 }
}

/// `addPiece`: a template joined to its parent at an offset turned as the parent is.
fn add(parent: &Part, offset: (i32, i32, i32), template: &'static str, rotation: u8, overwrite: bool) -> Part {
    let d = turn_about(offset, parent.rotation, (0, 0));
    part(template, (parent.position.0 + d.0, parent.position.1 + d.1, parent.position.2 + d.2), rotation, overwrite)
}

fn intersects(a: &Bounds, b: &Bounds) -> bool {
    a[3] >= b[0] && a[0] <= b[3] && a[4] >= b[1] && a[1] <= b[4] && a[5] >= b[2] && a[2] <= b[5]
}

#[derive(Clone, Copy)]
enum Generator {
    HouseTower,
    Tower,
    TowerBridge,
    FatTower,
}

struct Builder<'a> {
    random: &'a mut LegacyRandom,
    /// The tower bridges' memory that a ship has been made.
    ship: bool,
}

const TOWER_BRIDGES: [(u8, (i32, i32, i32)); 4] = [(0, (1, -1, 0)), (1, (6, -1, 1)), (3, (0, -1, 5)), (2, (5, -1, 6))];
const FAT_TOWER_BRIDGES: [(u8, (i32, i32, i32)); 4] = [(0, (4, -1, 0)), (1, (12, -1, 4)), (3, (0, -1, 8)), (2, (8, -1, 12))];

impl Builder<'_> {
    /// `recursiveChildren`: the parts of a generator, kept if they do not run
    /// into anything but the parent's own group.
    fn children(&mut self, generator: Generator, depth: i32, parent: &Part, offset: (i32, i32, i32), pieces: &mut Vec<Part>) -> bool {
        if depth > 8 {
            return false;
        }
        let mut made = Vec::new();
        if self.generate(generator, depth, parent, offset, &mut made) {
            let tag = self.random.next_int();
            let mut collision = false;
            for child in &mut made {
                child.depth = tag;
                if let Some(hit) = pieces.iter().find(|p| intersects(&p.bounds, &child.bounds)) {
                    if hit.depth != parent.depth {
                        collision = true;
                        break;
                    }
                }
            }
            if !collision {
                pieces.extend(made);
                return true;
            }
        }
        false
    }

    fn generate(&mut self, generator: Generator, depth: i32, parent: &Part, offset: (i32, i32, i32), pieces: &mut Vec<Part>) -> bool {
        let rotation = parent.rotation;
        match generator {
            Generator::HouseTower => {
                if depth > 8 {
                    return false;
                }
                let mut last = add(parent, offset, "base_floor", rotation, true);
                pieces.push(last.clone());
                match self.random.next_int_bounded(3) {
                    0 => {
                        last = add(&last, (-1, 4, -1), "base_roof", rotation, true);
                        pieces.push(last);
                    }
                    1 => {
                        last = add(&last, (-1, 0, -1), "second_floor_2", rotation, false);
                        pieces.push(last.clone());
                        last = add(&last, (-1, 8, -1), "second_roof", rotation, false);
                        pieces.push(last.clone());
                        self.children(Generator::Tower, depth + 1, &last, (0, 0, 0), pieces);
                    }
                    _ => {
                        last = add(&last, (-1, 0, -1), "second_floor_2", rotation, false);
                        pieces.push(last.clone());
                        last = add(&last, (-1, 4, -1), "third_floor_2", rotation, false);
                        pieces.push(last.clone());
                        last = add(&last, (-1, 8, -1), "third_roof", rotation, true);
                        pieces.push(last.clone());
                        self.children(Generator::Tower, depth + 1, &last, (0, 0, 0), pieces);
                    }
                }
                true
            }
            Generator::Tower => {
                let (bx, bz) = (3 + self.random.next_int_bounded(2), 3 + self.random.next_int_bounded(2));
                let mut last = add(parent, (bx, -3, bz), "tower_base", rotation, true);
                pieces.push(last.clone());
                last = add(&last, (0, 7, 0), "tower_piece", rotation, true);
                pieces.push(last.clone());
                let mut bridge = (self.random.next_int_bounded(3) == 0).then(|| last.clone());
                let height = 1 + self.random.next_int_bounded(3);
                for i in 0..height {
                    last = add(&last, (0, 4, 0), "tower_piece", rotation, true);
                    pieces.push(last.clone());
                    if i < height - 1 && self.random.next_boolean() {
                        bridge = Some(last.clone());
                    }
                }
                if let Some(bridge) = bridge {
                    for (turn, at) in TOWER_BRIDGES {
                        if !self.random.next_boolean() {
                            continue;
                        }
                        let start = add(&bridge, at, "bridge_end", (rotation + turn) % 4, true);
                        pieces.push(start.clone());
                        self.children(Generator::TowerBridge, depth + 1, &start, (0, 0, 0), pieces);
                    }
                    pieces.push(add(&last, (-1, 4, -1), "tower_top", rotation, true));
                } else if depth == 7 {
                    pieces.push(add(&last, (-1, 4, -1), "tower_top", rotation, true));
                } else {
                    return self.children(Generator::FatTower, depth + 1, &last, (0, 0, 0), pieces);
                }
                true
            }
            Generator::TowerBridge => {
                let length = self.random.next_int_bounded(4) + 1;
                let mut last = add(parent, (0, 0, -4), "bridge_piece", rotation, true);
                last.depth = -1;
                pieces.push(last.clone());
                let mut next_y = 0;
                for _ in 0..length {
                    if self.random.next_boolean() {
                        last = add(&last, (0, next_y, -4), "bridge_piece", rotation, true);
                        pieces.push(last.clone());
                        next_y = 0;
                        continue;
                    }
                    last = if self.random.next_boolean() { add(&last, (0, next_y, -4), "bridge_steep_stairs", rotation, true) } else { add(&last, (0, next_y, -8), "bridge_gentle_stairs", rotation, true) };
                    pieces.push(last.clone());
                    next_y = 4;
                }
                if self.ship || self.random.next_int_bounded(10 - depth) != 0 {
                    if !self.children(Generator::HouseTower, depth + 1, &last, (-3, next_y + 1, -11), pieces) {
                        return false;
                    }
                } else {
                    let (sx, sz) = (-8 + self.random.next_int_bounded(8), -70 + self.random.next_int_bounded(10));
                    pieces.push(add(&last, (sx, next_y, sz), "ship", rotation, true));
                    self.ship = true;
                }
                let mut end = add(&last, (4, next_y, 0), "bridge_end", (rotation + 2) % 4, true);
                end.depth = -1;
                pieces.push(end);
                true
            }
            Generator::FatTower => {
                let mut last = add(parent, (-3, 4, -3), "fat_tower_base", rotation, true);
                pieces.push(last.clone());
                last = add(&last, (0, 4, 0), "fat_tower_middle", rotation, true);
                pieces.push(last.clone());
                let mut i = 0;
                while i < 2 && self.random.next_int_bounded(3) != 0 {
                    last = add(&last, (0, 8, 0), "fat_tower_middle", rotation, true);
                    pieces.push(last.clone());
                    for (turn, at) in FAT_TOWER_BRIDGES {
                        if !self.random.next_boolean() {
                            continue;
                        }
                        let start = add(&last, at, "bridge_end", (rotation + turn) % 4, true);
                        pieces.push(start.clone());
                        self.children(Generator::TowerBridge, depth + 1, &start, (0, 0, 0), pieces);
                    }
                    i += 1;
                }
                pieces.push(add(&last, (-2, 8, -2), "fat_tower_top", rotation, true));
                true
            }
        }
    }
}

/// `startHouseTower`: the parts of a city whose first floor's corner is at `origin`.
pub fn layout(origin: (i32, i32, i32), rotation: u8, random: &mut LegacyRandom) -> Vec<Part> {
    let mut builder = Builder { random, ship: false };
    let mut pieces = Vec::new();
    let mut last = part("base_floor", origin, rotation, true);
    pieces.push(last.clone());
    last = add(&last, (-1, 0, -1), "second_floor_1", rotation, false);
    pieces.push(last.clone());
    last = add(&last, (-1, 4, -1), "third_floor_1", rotation, false);
    pieces.push(last.clone());
    last = add(&last, (-1, 8, -1), "third_roof", rotation, true);
    pieces.push(last.clone());
    builder.children(Generator::Tower, 1, &last, (0, 0, 0), &mut pieces);
    pieces
}
