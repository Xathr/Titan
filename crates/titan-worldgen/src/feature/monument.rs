//! The blocks of an ocean monument, as `OceanMonumentPieces` places them in
//! a chunk. The rooms below are the game's own drawing code, written out as
//! Rust: box by box and block by block, in the game's order.

#![allow(unused_mut, unused_variables, unused_assignments, unused_labels, clippy::all, clippy::pedantic)]

use super::{Ctx, low_y, Region, Wg};
use crate::monument::{DOWN, EAST, Graph, Kind, Monument, NORTH, SOUTH, UP, WEST};
use crate::structure::{Bounds, Piece};
use crate::surface::{AIR, Palette};

const BASE_GRAY: &str = "prismarine";
const BASE_LIGHT: &str = "prismarine_bricks";
const BASE_BLACK: &str = "dark_prismarine";
const DOT_DECO_DATA: &str = BASE_LIGHT;
const LAMP_BLOCK: &str = "sea_lantern";

/// Makes every block state a monument can place known.
pub(super) fn register(palette: &mut Palette) {
    for name in [BASE_GRAY, BASE_LIGHT, BASE_BLACK, LAMP_BLOCK, "gold_block", "wet_sponge"] {
        palette.id(name);
    }
}

/// One piece being drawn into a chunk.
pub(super) struct M<'a> {
    region: &'a mut Region,
    ctx: &'a Ctx,
    /// The chunk's corner block.
    chunk: (i32, i32),
    pub(super) bounds: Bounds,
    orientation: u8,
}

impl M<'_> {
    fn world(&self, x: i32, y: i32, z: i32) -> (i32, i32, i32) {
        crate::monument::world_pos(&self.bounds, self.orientation, x, y, z)
    }

    fn inside(&self, p: (i32, i32, i32)) -> bool {
        p.0 >= self.chunk.0 && p.0 <= self.chunk.0 + 15 && p.2 >= self.chunk.1 && p.2 <= self.chunk.1 + 15 && p.1 > low_y() && self.region.can_write(p.0, p.1, p.2)
    }

    fn get(&self, x: i32, y: i32, z: i32) -> u16 {
        let p = self.world(x, y, z);
        if self.inside(p) { self.region.get(p.0, p.1, p.2) } else { AIR }
    }

    fn id(&self, spec: &str) -> u16 {
        match spec {
            "air" => AIR,
            "water" => self.ctx.water,
            other => self.ctx.ids.get(other).copied().unwrap_or(AIR),
        }
    }

    fn place(&mut self, spec: &str, x: i32, y: i32, z: i32) {
        let p = self.world(x, y, z);
        if self.inside(p) {
            let id = self.id(spec);
            self.region.set(p.0, p.1, p.2, id);
        }
    }

    /// `generateBox`: faces of one block, the inside of another.
    fn boxed(&mut self, from: (i32, i32, i32), to: (i32, i32, i32), edge: &str, fill: &str) {
        for y in from.1..=to.1 {
            for x in from.0..=to.0 {
                for z in from.2..=to.2 {
                    let on_edge = y == from.1 || y == to.1 || x == from.0 || x == to.0 || z == from.2 || z == to.2;
                    self.place(if on_edge { edge } else { fill }, x, y, z);
                }
            }
        }
    }

    /// `generateWaterBox`: water below the sea's surface, air above, leaving ice and water as they are.
    fn water(&mut self, from: (i32, i32, i32), to: (i32, i32, i32)) {
        for y in from.1..=to.1 {
            for x in from.0..=to.0 {
                for z in from.2..=to.2 {
                    let here = self.get(x, y, z);
                    if matches!(self.ctx.name(here), "ice" | "packed_ice" | "blue_ice" | "water") {
                        continue;
                    }
                    if self.world(x, y, z).1 >= 63 {
                        self.place("air", x, y, z);
                    } else {
                        self.place("water", x, y, z);
                    }
                }
            }
        }
    }

    /// `generateDefaultFloor`.
    fn floor(&mut self, x: i32, z: i32, down_opening: bool) {
        if down_opening {
            self.boxed((x, 0, z), (x + 2, 0, z + 7), BASE_GRAY, BASE_GRAY);
            self.boxed((x + 5, 0, z), (x + 7, 0, z + 7), BASE_GRAY, BASE_GRAY);
            self.boxed((x + 3, 0, z), (x + 4, 0, z + 2), BASE_GRAY, BASE_GRAY);
            self.boxed((x + 3, 0, z + 5), (x + 4, 0, z + 7), BASE_GRAY, BASE_GRAY);
            self.boxed((x + 3, 0, z + 2), (x + 4, 0, z + 2), BASE_LIGHT, BASE_LIGHT);
            self.boxed((x + 3, 0, z + 5), (x + 4, 0, z + 5), BASE_LIGHT, BASE_LIGHT);
            self.boxed((x + 2, 0, z + 3), (x + 2, 0, z + 4), BASE_LIGHT, BASE_LIGHT);
            self.boxed((x + 5, 0, z + 3), (x + 5, 0, z + 4), BASE_LIGHT, BASE_LIGHT);
        } else {
            self.boxed((x, 0, z), (x + 7, 0, z + 7), BASE_GRAY, BASE_GRAY);
        }
    }

    /// `generateBoxOnFillOnly`: a block wherever there is still water (a source).
    fn fill_only(&mut self, from: (i32, i32, i32), to: (i32, i32, i32), spec: &str) {
        for y in from.1..=to.1 {
            for x in from.0..=to.0 {
                for z in from.2..=to.2 {
                    if self.get(x, y, z) == self.ctx.water {
                        self.place(spec, x, y, z);
                    }
                }
            }
        }
    }

    /// `fillColumnDown`: down through water and air to the ground.
    fn column_down(&mut self, spec: &str, x: i32, y: i32, z: i32) {
        let p = self.world(x, y, z);
        if !self.inside(p) {
            return;
        }
        let id = self.id(spec);
        let mut y = p.1;
        while y > low_y() + 1 {
            let here = self.region.get(p.0, y, p.2);
            let name = self.ctx.name(here);
            if !(matches!(name, "air" | "cave_air" | "void_air" | "water" | "lava" | "glow_lichen" | "seagrass" | "tall_seagrass") || here == AIR) {
                break;
            }
            self.region.set(p.0, y, p.2, id);
            y -= 1;
        }
    }

    fn elder(&mut self, x: i32, y: i32, z: i32) {
        let p = self.world(x, y, z);
        if self.inside(p) {
            self.region.note_creature(p, "elder_guardian");
            // The game keeps guardians swimming about a monument; two keep each elder company.
            self.region.note_creature(p, "guardian");
            self.region.note_creature(p, "guardian");
        }
    }

    /// `chunkIntersects`.
    fn intersects(&self, x0: i32, z0: i32, x1: i32, z1: i32) -> bool {
        let (a, b) = (self.world(x0, 0, z0), self.world(x1, 0, z1));
        a.0.max(b.0) >= self.chunk.0 && a.0.min(b.0) <= self.chunk.0 + 15 && a.2.max(b.2) >= self.chunk.1 && a.2.min(b.2) <= self.chunk.1 + 15
    }
}

/// Places the part of a monument in the chunk at `chunk` (chunk numbers).
pub(super) fn place(piece: &Piece, monument: &Monument, region: &mut Region, ctx: &Ctx, chunk: (i32, i32), random: &mut Wg) {
    let corner = (chunk.0 * 16, chunk.1 * 16);
    let mut m = M { region, ctx, chunk: corner, bounds: piece.bounds, orientation: piece.orientation };
    building(&mut m, random);
    let g = &monument.graph;
    for child in &monument.children {
        let b = child.bounds;
        if b[3] < corner.0 || b[0] > corner.0 + 15 || b[5] < corner.1 || b[2] > corner.1 + 15 {
            continue;
        }
        let mut m = M { region: &mut *m.region, ctx, chunk: corner, bounds: b, orientation: piece.orientation };
        match child.kind {
            Kind::Entry => entry(&mut m, g, child.room, 0, random),
            Kind::Core => core_room(&mut m, g, child.room, 0, random),
            Kind::DoubleXY => double_xy(&mut m, g, child.room, 0, random),
            Kind::DoubleYZ => double_yz(&mut m, g, child.room, 0, random),
            Kind::DoubleZ => double_z(&mut m, g, child.room, 0, random),
            Kind::DoubleX => double_x(&mut m, g, child.room, 0, random),
            Kind::DoubleY => double_y(&mut m, g, child.room, 0, random),
            Kind::SimpleTop => simple_top(&mut m, g, child.room, 0, random),
            Kind::Simple(design) => simple(&mut m, g, child.room, design, random),
            Kind::Wing(design) => wing_room(&mut m, g, child.room, design, random),
            Kind::Penthouse => penthouse(&mut m, g, child.room, 0, random),
        }
    }
}

// --- The game's drawing code, room by room ------------------------------------

pub(super) fn penthouse(m: &mut M<'_>, g: &Graph, room: usize, main_design: i32, random: &mut Wg) {
    let _ = (g, room, main_design, &random);
    m.boxed((2, -1, 2), (11, -1, 11), BASE_LIGHT, BASE_LIGHT);
    m.boxed((0, -1, 0), (1, -1, 11), BASE_GRAY, BASE_GRAY);
    m.boxed((12, -1, 0), (13, -1, 11), BASE_GRAY, BASE_GRAY);
    m.boxed((2, -1, 0), (11, -1, 1), BASE_GRAY, BASE_GRAY);
    m.boxed((2, -1, 12), (11, -1, 13), BASE_GRAY, BASE_GRAY);
    m.boxed((0, 0, 0), (0, 0, 13), BASE_LIGHT, BASE_LIGHT);
    m.boxed((13, 0, 0), (13, 0, 13), BASE_LIGHT, BASE_LIGHT);
    m.boxed((1, 0, 0), (12, 0, 0), BASE_LIGHT, BASE_LIGHT);
    m.boxed((1, 0, 13), (12, 0, 13), BASE_LIGHT, BASE_LIGHT);
    {
        let mut i = 2;
        while i <= 11 {
            'c1: {
                m.place(LAMP_BLOCK, 0, 0, i);
                m.place(LAMP_BLOCK, 13, 0, i);
                m.place(LAMP_BLOCK, i, 0, 0);
            }
            i += 3;
        }
    }
    m.boxed((2, 0, 3), (4, 0, 9), BASE_LIGHT, BASE_LIGHT);
    m.boxed((9, 0, 3), (11, 0, 9), BASE_LIGHT, BASE_LIGHT);
    m.boxed((4, 0, 9), (9, 0, 11), BASE_LIGHT, BASE_LIGHT);
    m.place(BASE_LIGHT, 5, 0, 8);
    m.place(BASE_LIGHT, 8, 0, 8);
    m.place(BASE_LIGHT, 10, 0, 10);
    m.place(BASE_LIGHT, 3, 0, 10);
    m.boxed((3, 0, 3), (3, 0, 7), BASE_BLACK, BASE_BLACK);
    m.boxed((10, 0, 3), (10, 0, 7), BASE_BLACK, BASE_BLACK);
    m.boxed((6, 0, 10), (7, 0, 10), BASE_BLACK, BASE_BLACK);
    let mut x = 3;
    {
        let mut i = 0;
        while i < 2 {
            'c2: {
                {
                    let mut z = 2;
                    while z <= 8 {
                        'c3: {
                            m.boxed((x, 0, z), (x, 2, z), BASE_LIGHT, BASE_LIGHT);
                        }
                        z += 3;
                    }
                }
                x = 10;
            }
            i += 1;
        }
    }
    m.boxed((5, 0, 10), (5, 2, 10), BASE_LIGHT, BASE_LIGHT);
    m.boxed((8, 0, 10), (8, 2, 10), BASE_LIGHT, BASE_LIGHT);
    m.boxed((6, -1, 7), (7, -1, 8), BASE_BLACK, BASE_BLACK);
    m.water((6, -1, 3), (7, -1, 4));
    m.elder(6, 1, 6);
}

pub(super) fn wing_room(m: &mut M<'_>, g: &Graph, room: usize, main_design: i32, random: &mut Wg) {
    let _ = (g, room, main_design, &random);
    if main_design == 0 {
        {
            let mut i = 0;
            while i < 4 {
                'c4: {
                    m.boxed((10 - i, 3 - i, 20 - i), (12 + i, 3 - i, 20), BASE_LIGHT, BASE_LIGHT);
                }
                i += 1;
            }
        }
        m.boxed((7, 0, 6), (15, 0, 16), BASE_LIGHT, BASE_LIGHT);
        m.boxed((6, 0, 6), (6, 3, 20), BASE_LIGHT, BASE_LIGHT);
        m.boxed((16, 0, 6), (16, 3, 20), BASE_LIGHT, BASE_LIGHT);
        m.boxed((7, 1, 7), (7, 1, 20), BASE_LIGHT, BASE_LIGHT);
        m.boxed((15, 1, 7), (15, 1, 20), BASE_LIGHT, BASE_LIGHT);
        m.boxed((7, 1, 6), (9, 3, 6), BASE_LIGHT, BASE_LIGHT);
        m.boxed((13, 1, 6), (15, 3, 6), BASE_LIGHT, BASE_LIGHT);
        m.boxed((8, 1, 7), (9, 1, 7), BASE_LIGHT, BASE_LIGHT);
        m.boxed((13, 1, 7), (14, 1, 7), BASE_LIGHT, BASE_LIGHT);
        m.boxed((9, 0, 5), (13, 0, 5), BASE_LIGHT, BASE_LIGHT);
        m.boxed((10, 0, 7), (12, 0, 7), BASE_BLACK, BASE_BLACK);
        m.boxed((8, 0, 10), (8, 0, 12), BASE_BLACK, BASE_BLACK);
        m.boxed((14, 0, 10), (14, 0, 12), BASE_BLACK, BASE_BLACK);
        {
            let mut z = 18;
            while z >= 7 {
                'c5: {
                    m.place(LAMP_BLOCK, 6, 3, z);
                    m.place(LAMP_BLOCK, 16, 3, z);
                }
                z -= 3;
            }
        }
        m.place(LAMP_BLOCK, 10, 0, 10);
        m.place(LAMP_BLOCK, 12, 0, 10);
        m.place(LAMP_BLOCK, 10, 0, 12);
        m.place(LAMP_BLOCK, 12, 0, 12);
        m.place(LAMP_BLOCK, 8, 3, 6);
        m.place(LAMP_BLOCK, 14, 3, 6);
        m.place(BASE_LIGHT, 4, 2, 4);
        m.place(LAMP_BLOCK, 4, 1, 4);
        m.place(BASE_LIGHT, 4, 0, 4);
        m.place(BASE_LIGHT, 18, 2, 4);
        m.place(LAMP_BLOCK, 18, 1, 4);
        m.place(BASE_LIGHT, 18, 0, 4);
        m.place(BASE_LIGHT, 4, 2, 18);
        m.place(LAMP_BLOCK, 4, 1, 18);
        m.place(BASE_LIGHT, 4, 0, 18);
        m.place(BASE_LIGHT, 18, 2, 18);
        m.place(LAMP_BLOCK, 18, 1, 18);
        m.place(BASE_LIGHT, 18, 0, 18);
        m.place(BASE_LIGHT, 9, 7, 20);
        m.place(BASE_LIGHT, 13, 7, 20);
        m.boxed((6, 0, 21), (7, 4, 21), BASE_LIGHT, BASE_LIGHT);
        m.boxed((15, 0, 21), (16, 4, 21), BASE_LIGHT, BASE_LIGHT);
        m.elder(11, 2, 16);
    } else if main_design == 1 {
        let mut i = 0;
        m.boxed((9, 3, 18), (13, 3, 20), BASE_LIGHT, BASE_LIGHT);
        m.boxed((9, 0, 18), (9, 2, 18), BASE_LIGHT, BASE_LIGHT);
        m.boxed((13, 0, 18), (13, 2, 18), BASE_LIGHT, BASE_LIGHT);
        let mut x = 9;
        let mut z = 20;
        let mut y = 5;
        {
            let mut i = 0;
            while i < 2 {
                'c6: {
                    m.place(BASE_LIGHT, x, 6, 20);
                    m.place(LAMP_BLOCK, x, 5, 20);
                    m.place(BASE_LIGHT, x, 4, 20);
                    x = 13;
                }
                i += 1;
            }
        }
        m.boxed((7, 3, 7), (15, 3, 14), BASE_LIGHT, BASE_LIGHT);
        x = 10;
        {
            let mut i = 0;
            while i < 2 {
                'c7: {
                    m.boxed((x, 0, 10), (x, 6, 10), BASE_LIGHT, BASE_LIGHT);
                    m.boxed((x, 0, 12), (x, 6, 12), BASE_LIGHT, BASE_LIGHT);
                    m.place(LAMP_BLOCK, x, 0, 10);
                    m.place(LAMP_BLOCK, x, 0, 12);
                    m.place(LAMP_BLOCK, x, 4, 10);
                    m.place(LAMP_BLOCK, x, 4, 12);
                    x = 12;
                }
                i += 1;
            }
        }
        x = 8;
        {
            let mut i = 0;
            while i < 2 {
                'c8: {
                    m.boxed((x, 0, 7), (x, 2, 7), BASE_LIGHT, BASE_LIGHT);
                    m.boxed((x, 0, 14), (x, 2, 14), BASE_LIGHT, BASE_LIGHT);
                    x = 14;
                }
                i += 1;
            }
        }
        m.boxed((8, 3, 8), (8, 3, 13), BASE_BLACK, BASE_BLACK);
        m.boxed((14, 3, 8), (14, 3, 13), BASE_BLACK, BASE_BLACK);
        m.elder(11, 5, 13);
    }
}

pub(super) fn core_room(m: &mut M<'_>, g: &Graph, room: usize, main_design: i32, random: &mut Wg) {
    let _ = (g, room, main_design, &random);
    m.fill_only((1, 8, 0), (14, 8, 14), BASE_GRAY);
    let mut y = 7;
    let mut block = BASE_LIGHT;
    m.boxed((0, 7, 0), (0, 7, 15), block, block);
    m.boxed((15, 7, 0), (15, 7, 15), block, block);
    m.boxed((1, 7, 0), (15, 7, 0), block, block);
    m.boxed((1, 7, 15), (14, 7, 15), block, block);
    {
        let mut y = 1;
        while y <= 6 {
            'c9: {
                block = BASE_LIGHT;
                if y == 2 || y == 6 {
                    block = BASE_GRAY;
                }
                {
                    let mut x = 0;
                    while x <= 15 {
                        'c10: {
                            m.boxed((x, y, 0), (x, y, 1), block, block);
                            m.boxed((x, y, 6), (x, y, 9), block, block);
                            m.boxed((x, y, 14), (x, y, 15), block, block);
                        }
                        x += 15;
                    }
                }
                m.boxed((1, y, 0), (1, y, 0), block, block);
                m.boxed((6, y, 0), (9, y, 0), block, block);
                m.boxed((14, y, 0), (14, y, 0), block, block);
                m.boxed((1, y, 15), (14, y, 15), block, block);
            }
            y += 1;
        }
    }
    m.boxed((6, 3, 6), (9, 6, 9), BASE_BLACK, BASE_BLACK);
    m.boxed((7, 4, 7), (8, 5, 8), "gold_block", "gold_block");
    {
        let mut y = 3;
        while y <= 6 {
            'c11: {
                {
                    let mut x = 6;
                    while x <= 9 {
                        'c12: {
                            m.place(LAMP_BLOCK, x, y, 6);
                            m.place(LAMP_BLOCK, x, y, 9);
                        }
                        x += 3;
                    }
                }
            }
            y += 3;
        }
    }
    m.boxed((5, 1, 6), (5, 2, 6), BASE_LIGHT, BASE_LIGHT);
    m.boxed((5, 1, 9), (5, 2, 9), BASE_LIGHT, BASE_LIGHT);
    m.boxed((10, 1, 6), (10, 2, 6), BASE_LIGHT, BASE_LIGHT);
    m.boxed((10, 1, 9), (10, 2, 9), BASE_LIGHT, BASE_LIGHT);
    m.boxed((6, 1, 5), (6, 2, 5), BASE_LIGHT, BASE_LIGHT);
    m.boxed((9, 1, 5), (9, 2, 5), BASE_LIGHT, BASE_LIGHT);
    m.boxed((6, 1, 10), (6, 2, 10), BASE_LIGHT, BASE_LIGHT);
    m.boxed((9, 1, 10), (9, 2, 10), BASE_LIGHT, BASE_LIGHT);
    m.boxed((5, 2, 5), (5, 6, 5), BASE_LIGHT, BASE_LIGHT);
    m.boxed((5, 2, 10), (5, 6, 10), BASE_LIGHT, BASE_LIGHT);
    m.boxed((10, 2, 5), (10, 6, 5), BASE_LIGHT, BASE_LIGHT);
    m.boxed((10, 2, 10), (10, 6, 10), BASE_LIGHT, BASE_LIGHT);
    m.boxed((5, 7, 1), (5, 7, 6), BASE_LIGHT, BASE_LIGHT);
    m.boxed((10, 7, 1), (10, 7, 6), BASE_LIGHT, BASE_LIGHT);
    m.boxed((5, 7, 9), (5, 7, 14), BASE_LIGHT, BASE_LIGHT);
    m.boxed((10, 7, 9), (10, 7, 14), BASE_LIGHT, BASE_LIGHT);
    m.boxed((1, 7, 5), (6, 7, 5), BASE_LIGHT, BASE_LIGHT);
    m.boxed((1, 7, 10), (6, 7, 10), BASE_LIGHT, BASE_LIGHT);
    m.boxed((9, 7, 5), (14, 7, 5), BASE_LIGHT, BASE_LIGHT);
    m.boxed((9, 7, 10), (14, 7, 10), BASE_LIGHT, BASE_LIGHT);
    m.boxed((2, 1, 2), (2, 1, 3), BASE_LIGHT, BASE_LIGHT);
    m.boxed((3, 1, 2), (3, 1, 2), BASE_LIGHT, BASE_LIGHT);
    m.boxed((13, 1, 2), (13, 1, 3), BASE_LIGHT, BASE_LIGHT);
    m.boxed((12, 1, 2), (12, 1, 2), BASE_LIGHT, BASE_LIGHT);
    m.boxed((2, 1, 12), (2, 1, 13), BASE_LIGHT, BASE_LIGHT);
    m.boxed((3, 1, 13), (3, 1, 13), BASE_LIGHT, BASE_LIGHT);
    m.boxed((13, 1, 12), (13, 1, 13), BASE_LIGHT, BASE_LIGHT);
    m.boxed((12, 1, 13), (12, 1, 13), BASE_LIGHT, BASE_LIGHT);
}

pub(super) fn double_yz(m: &mut M<'_>, g: &Graph, room: usize, main_design: i32, random: &mut Wg) {
    let _ = (g, room, main_design, &random);
    let mut block = BASE_LIGHT;
    let mut y = 0;
    let mut north = g.conn(Some(room), NORTH);
    let mut south = Some(room);
    let mut north_up = g.conn(north, UP);
    let mut south_up = g.conn(south, UP);
    if g.index(Some(room)) / 25 > 0 {
        m.floor(0, 8, g.open(north, DOWN));
        m.floor(0, 0, g.open(south, DOWN));
    }
    if g.conn(south_up, UP).is_none() {
        m.fill_only((1, 8, 1), (6, 8, 7), BASE_GRAY);
    }
    if g.conn(north_up, UP).is_none() {
        m.fill_only((1, 8, 8), (6, 8, 14), BASE_GRAY);
    }
    {
        let mut y = 1;
        while y <= 7 {
            'c13: {
                block = BASE_LIGHT;
                if y == 2 || y == 6 {
                    block = BASE_GRAY;
                }
                m.boxed((0, y, 0), (0, y, 15), block, block);
                m.boxed((7, y, 0), (7, y, 15), block, block);
                m.boxed((1, y, 0), (6, y, 0), block, block);
                m.boxed((1, y, 15), (6, y, 15), block, block);
            }
            y += 1;
        }
    }
    {
        let mut y = 1;
        while y <= 7 {
            'c14: {
                block = BASE_BLACK;
                if y == 2 || y == 6 {
                    block = LAMP_BLOCK;
                }
                m.boxed((3, y, 7), (4, y, 8), block, block);
            }
            y += 1;
        }
    }
    if g.open(south, SOUTH) {
        m.water((3, 1, 0), (4, 2, 0));
    }
    if g.open(south, EAST) {
        m.water((7, 1, 3), (7, 2, 4));
    }
    if g.open(south, WEST) {
        m.water((0, 1, 3), (0, 2, 4));
    }
    if g.open(north, NORTH) {
        m.water((3, 1, 15), (4, 2, 15));
    }
    if g.open(north, WEST) {
        m.water((0, 1, 11), (0, 2, 12));
    }
    if g.open(north, EAST) {
        m.water((7, 1, 11), (7, 2, 12));
    }
    if g.open(south_up, SOUTH) {
        m.water((3, 5, 0), (4, 6, 0));
    }
    if g.open(south_up, EAST) {
        m.water((7, 5, 3), (7, 6, 4));
        m.boxed((5, 4, 2), (6, 4, 5), BASE_LIGHT, BASE_LIGHT);
        m.boxed((6, 1, 2), (6, 3, 2), BASE_LIGHT, BASE_LIGHT);
        m.boxed((6, 1, 5), (6, 3, 5), BASE_LIGHT, BASE_LIGHT);
    }
    if g.open(south_up, WEST) {
        m.water((0, 5, 3), (0, 6, 4));
        m.boxed((1, 4, 2), (2, 4, 5), BASE_LIGHT, BASE_LIGHT);
        m.boxed((1, 1, 2), (1, 3, 2), BASE_LIGHT, BASE_LIGHT);
        m.boxed((1, 1, 5), (1, 3, 5), BASE_LIGHT, BASE_LIGHT);
    }
    if g.open(north_up, NORTH) {
        m.water((3, 5, 15), (4, 6, 15));
    }
    if g.open(north_up, WEST) {
        m.water((0, 5, 11), (0, 6, 12));
        m.boxed((1, 4, 10), (2, 4, 13), BASE_LIGHT, BASE_LIGHT);
        m.boxed((1, 1, 10), (1, 3, 10), BASE_LIGHT, BASE_LIGHT);
        m.boxed((1, 1, 13), (1, 3, 13), BASE_LIGHT, BASE_LIGHT);
    }
    if g.open(north_up, EAST) {
        m.water((7, 5, 11), (7, 6, 12));
        m.boxed((5, 4, 10), (6, 4, 13), BASE_LIGHT, BASE_LIGHT);
        m.boxed((6, 1, 10), (6, 3, 10), BASE_LIGHT, BASE_LIGHT);
        m.boxed((6, 1, 13), (6, 3, 13), BASE_LIGHT, BASE_LIGHT);
    }
}

pub(super) fn double_xy(m: &mut M<'_>, g: &Graph, room: usize, main_design: i32, random: &mut Wg) {
    let _ = (g, room, main_design, &random);
    let mut east = g.conn(Some(room), EAST);
    let mut west = Some(room);
    let mut west_up = g.conn(west, UP);
    let mut east_up = g.conn(east, UP);
    if g.index(Some(room)) / 25 > 0 {
        m.floor(8, 0, g.open(east, DOWN));
        m.floor(0, 0, g.open(west, DOWN));
    }
    if g.conn(west_up, UP).is_none() {
        m.fill_only((1, 8, 1), (7, 8, 6), BASE_GRAY);
    }
    if g.conn(east_up, UP).is_none() {
        m.fill_only((8, 8, 1), (14, 8, 6), BASE_GRAY);
    }
    {
        let mut y = 1;
        while y <= 7 {
            'c15: {
                let mut block = BASE_LIGHT;
                if y == 2 || y == 6 {
                    block = BASE_GRAY;
                }
                m.boxed((0, y, 0), (0, y, 7), block, block);
                m.boxed((15, y, 0), (15, y, 7), block, block);
                m.boxed((1, y, 0), (15, y, 0), block, block);
                m.boxed((1, y, 7), (14, y, 7), block, block);
            }
            y += 1;
        }
    }
    m.boxed((2, 1, 3), (2, 7, 4), BASE_LIGHT, BASE_LIGHT);
    m.boxed((3, 1, 2), (4, 7, 2), BASE_LIGHT, BASE_LIGHT);
    m.boxed((3, 1, 5), (4, 7, 5), BASE_LIGHT, BASE_LIGHT);
    m.boxed((13, 1, 3), (13, 7, 4), BASE_LIGHT, BASE_LIGHT);
    m.boxed((11, 1, 2), (12, 7, 2), BASE_LIGHT, BASE_LIGHT);
    m.boxed((11, 1, 5), (12, 7, 5), BASE_LIGHT, BASE_LIGHT);
    m.boxed((5, 1, 3), (5, 3, 4), BASE_LIGHT, BASE_LIGHT);
    m.boxed((10, 1, 3), (10, 3, 4), BASE_LIGHT, BASE_LIGHT);
    m.boxed((5, 7, 2), (10, 7, 5), BASE_LIGHT, BASE_LIGHT);
    m.boxed((5, 5, 2), (5, 7, 2), BASE_LIGHT, BASE_LIGHT);
    m.boxed((10, 5, 2), (10, 7, 2), BASE_LIGHT, BASE_LIGHT);
    m.boxed((5, 5, 5), (5, 7, 5), BASE_LIGHT, BASE_LIGHT);
    m.boxed((10, 5, 5), (10, 7, 5), BASE_LIGHT, BASE_LIGHT);
    m.place(BASE_LIGHT, 6, 6, 2);
    m.place(BASE_LIGHT, 9, 6, 2);
    m.place(BASE_LIGHT, 6, 6, 5);
    m.place(BASE_LIGHT, 9, 6, 5);
    m.boxed((5, 4, 3), (6, 4, 4), BASE_LIGHT, BASE_LIGHT);
    m.boxed((9, 4, 3), (10, 4, 4), BASE_LIGHT, BASE_LIGHT);
    m.place(LAMP_BLOCK, 5, 4, 2);
    m.place(LAMP_BLOCK, 5, 4, 5);
    m.place(LAMP_BLOCK, 10, 4, 2);
    m.place(LAMP_BLOCK, 10, 4, 5);
    if g.open(west, SOUTH) {
        m.water((3, 1, 0), (4, 2, 0));
    }
    if g.open(west, NORTH) {
        m.water((3, 1, 7), (4, 2, 7));
    }
    if g.open(west, WEST) {
        m.water((0, 1, 3), (0, 2, 4));
    }
    if g.open(east, SOUTH) {
        m.water((11, 1, 0), (12, 2, 0));
    }
    if g.open(east, NORTH) {
        m.water((11, 1, 7), (12, 2, 7));
    }
    if g.open(east, EAST) {
        m.water((15, 1, 3), (15, 2, 4));
    }
    if g.open(west_up, SOUTH) {
        m.water((3, 5, 0), (4, 6, 0));
    }
    if g.open(west_up, NORTH) {
        m.water((3, 5, 7), (4, 6, 7));
    }
    if g.open(west_up, WEST) {
        m.water((0, 5, 3), (0, 6, 4));
    }
    if g.open(east_up, SOUTH) {
        m.water((11, 5, 0), (12, 6, 0));
    }
    if g.open(east_up, NORTH) {
        m.water((11, 5, 7), (12, 6, 7));
    }
    if g.open(east_up, EAST) {
        m.water((15, 5, 3), (15, 6, 4));
    }
}

pub(super) fn double_z(m: &mut M<'_>, g: &Graph, room: usize, main_design: i32, random: &mut Wg) {
    let _ = (g, room, main_design, &random);
    let mut north = g.conn(Some(room), NORTH);
    let mut south = Some(room);
    if g.index(Some(room)) / 25 > 0 {
        m.floor(0, 8, g.open(north, DOWN));
        m.floor(0, 0, g.open(south, DOWN));
    }
    if g.conn(south, UP).is_none() {
        m.fill_only((1, 4, 1), (6, 4, 7), BASE_GRAY);
    }
    if g.conn(north, UP).is_none() {
        m.fill_only((1, 4, 8), (6, 4, 14), BASE_GRAY);
    }
    m.boxed((0, 3, 0), (0, 3, 15), BASE_LIGHT, BASE_LIGHT);
    m.boxed((7, 3, 0), (7, 3, 15), BASE_LIGHT, BASE_LIGHT);
    m.boxed((1, 3, 0), (7, 3, 0), BASE_LIGHT, BASE_LIGHT);
    m.boxed((1, 3, 15), (6, 3, 15), BASE_LIGHT, BASE_LIGHT);
    m.boxed((0, 2, 0), (0, 2, 15), BASE_GRAY, BASE_GRAY);
    m.boxed((7, 2, 0), (7, 2, 15), BASE_GRAY, BASE_GRAY);
    m.boxed((1, 2, 0), (7, 2, 0), BASE_GRAY, BASE_GRAY);
    m.boxed((1, 2, 15), (6, 2, 15), BASE_GRAY, BASE_GRAY);
    m.boxed((0, 1, 0), (0, 1, 15), BASE_LIGHT, BASE_LIGHT);
    m.boxed((7, 1, 0), (7, 1, 15), BASE_LIGHT, BASE_LIGHT);
    m.boxed((1, 1, 0), (7, 1, 0), BASE_LIGHT, BASE_LIGHT);
    m.boxed((1, 1, 15), (6, 1, 15), BASE_LIGHT, BASE_LIGHT);
    m.boxed((1, 1, 1), (1, 1, 2), BASE_LIGHT, BASE_LIGHT);
    m.boxed((6, 1, 1), (6, 1, 2), BASE_LIGHT, BASE_LIGHT);
    m.boxed((1, 3, 1), (1, 3, 2), BASE_LIGHT, BASE_LIGHT);
    m.boxed((6, 3, 1), (6, 3, 2), BASE_LIGHT, BASE_LIGHT);
    m.boxed((1, 1, 13), (1, 1, 14), BASE_LIGHT, BASE_LIGHT);
    m.boxed((6, 1, 13), (6, 1, 14), BASE_LIGHT, BASE_LIGHT);
    m.boxed((1, 3, 13), (1, 3, 14), BASE_LIGHT, BASE_LIGHT);
    m.boxed((6, 3, 13), (6, 3, 14), BASE_LIGHT, BASE_LIGHT);
    m.boxed((2, 1, 6), (2, 3, 6), BASE_LIGHT, BASE_LIGHT);
    m.boxed((5, 1, 6), (5, 3, 6), BASE_LIGHT, BASE_LIGHT);
    m.boxed((2, 1, 9), (2, 3, 9), BASE_LIGHT, BASE_LIGHT);
    m.boxed((5, 1, 9), (5, 3, 9), BASE_LIGHT, BASE_LIGHT);
    m.boxed((3, 2, 6), (4, 2, 6), BASE_LIGHT, BASE_LIGHT);
    m.boxed((3, 2, 9), (4, 2, 9), BASE_LIGHT, BASE_LIGHT);
    m.boxed((2, 2, 7), (2, 2, 8), BASE_LIGHT, BASE_LIGHT);
    m.boxed((5, 2, 7), (5, 2, 8), BASE_LIGHT, BASE_LIGHT);
    m.place(LAMP_BLOCK, 2, 2, 5);
    m.place(LAMP_BLOCK, 5, 2, 5);
    m.place(LAMP_BLOCK, 2, 2, 10);
    m.place(LAMP_BLOCK, 5, 2, 10);
    m.place(BASE_LIGHT, 2, 3, 5);
    m.place(BASE_LIGHT, 5, 3, 5);
    m.place(BASE_LIGHT, 2, 3, 10);
    m.place(BASE_LIGHT, 5, 3, 10);
    if g.open(south, SOUTH) {
        m.water((3, 1, 0), (4, 2, 0));
    }
    if g.open(south, EAST) {
        m.water((7, 1, 3), (7, 2, 4));
    }
    if g.open(south, WEST) {
        m.water((0, 1, 3), (0, 2, 4));
    }
    if g.open(north, NORTH) {
        m.water((3, 1, 15), (4, 2, 15));
    }
    if g.open(north, WEST) {
        m.water((0, 1, 11), (0, 2, 12));
    }
    if g.open(north, EAST) {
        m.water((7, 1, 11), (7, 2, 12));
    }
}

pub(super) fn double_x(m: &mut M<'_>, g: &Graph, room: usize, main_design: i32, random: &mut Wg) {
    let _ = (g, room, main_design, &random);
    let mut east = g.conn(Some(room), EAST);
    let mut west = Some(room);
    if g.index(Some(room)) / 25 > 0 {
        m.floor(8, 0, g.open(east, DOWN));
        m.floor(0, 0, g.open(west, DOWN));
    }
    if g.conn(west, UP).is_none() {
        m.fill_only((1, 4, 1), (7, 4, 6), BASE_GRAY);
    }
    if g.conn(east, UP).is_none() {
        m.fill_only((8, 4, 1), (14, 4, 6), BASE_GRAY);
    }
    m.boxed((0, 3, 0), (0, 3, 7), BASE_LIGHT, BASE_LIGHT);
    m.boxed((15, 3, 0), (15, 3, 7), BASE_LIGHT, BASE_LIGHT);
    m.boxed((1, 3, 0), (15, 3, 0), BASE_LIGHT, BASE_LIGHT);
    m.boxed((1, 3, 7), (14, 3, 7), BASE_LIGHT, BASE_LIGHT);
    m.boxed((0, 2, 0), (0, 2, 7), BASE_GRAY, BASE_GRAY);
    m.boxed((15, 2, 0), (15, 2, 7), BASE_GRAY, BASE_GRAY);
    m.boxed((1, 2, 0), (15, 2, 0), BASE_GRAY, BASE_GRAY);
    m.boxed((1, 2, 7), (14, 2, 7), BASE_GRAY, BASE_GRAY);
    m.boxed((0, 1, 0), (0, 1, 7), BASE_LIGHT, BASE_LIGHT);
    m.boxed((15, 1, 0), (15, 1, 7), BASE_LIGHT, BASE_LIGHT);
    m.boxed((1, 1, 0), (15, 1, 0), BASE_LIGHT, BASE_LIGHT);
    m.boxed((1, 1, 7), (14, 1, 7), BASE_LIGHT, BASE_LIGHT);
    m.boxed((5, 1, 0), (10, 1, 4), BASE_LIGHT, BASE_LIGHT);
    m.boxed((6, 2, 0), (9, 2, 3), BASE_GRAY, BASE_GRAY);
    m.boxed((5, 3, 0), (10, 3, 4), BASE_LIGHT, BASE_LIGHT);
    m.place(LAMP_BLOCK, 6, 2, 3);
    m.place(LAMP_BLOCK, 9, 2, 3);
    if g.open(west, SOUTH) {
        m.water((3, 1, 0), (4, 2, 0));
    }
    if g.open(west, NORTH) {
        m.water((3, 1, 7), (4, 2, 7));
    }
    if g.open(west, WEST) {
        m.water((0, 1, 3), (0, 2, 4));
    }
    if g.open(east, SOUTH) {
        m.water((11, 1, 0), (12, 2, 0));
    }
    if g.open(east, NORTH) {
        m.water((11, 1, 7), (12, 2, 7));
    }
    if g.open(east, EAST) {
        m.water((15, 1, 3), (15, 2, 4));
    }
}

pub(super) fn double_y(m: &mut M<'_>, g: &Graph, room: usize, main_design: i32, random: &mut Wg) {
    let _ = (g, room, main_design, &random);
    if g.index(Some(room)) / 25 > 0 {
        m.floor(0, 0, g.open(Some(room), DOWN));
    }
    let mut above = g.conn(Some(room), UP);
    if g.conn(above, UP).is_none() {
        m.fill_only((1, 8, 1), (6, 8, 6), BASE_GRAY);
    }
    m.boxed((0, 4, 0), (0, 4, 7), BASE_LIGHT, BASE_LIGHT);
    m.boxed((7, 4, 0), (7, 4, 7), BASE_LIGHT, BASE_LIGHT);
    m.boxed((1, 4, 0), (6, 4, 0), BASE_LIGHT, BASE_LIGHT);
    m.boxed((1, 4, 7), (6, 4, 7), BASE_LIGHT, BASE_LIGHT);
    m.boxed((2, 4, 1), (2, 4, 2), BASE_LIGHT, BASE_LIGHT);
    m.boxed((1, 4, 2), (1, 4, 2), BASE_LIGHT, BASE_LIGHT);
    m.boxed((5, 4, 1), (5, 4, 2), BASE_LIGHT, BASE_LIGHT);
    m.boxed((6, 4, 2), (6, 4, 2), BASE_LIGHT, BASE_LIGHT);
    m.boxed((2, 4, 5), (2, 4, 6), BASE_LIGHT, BASE_LIGHT);
    m.boxed((1, 4, 5), (1, 4, 5), BASE_LIGHT, BASE_LIGHT);
    m.boxed((5, 4, 5), (5, 4, 6), BASE_LIGHT, BASE_LIGHT);
    m.boxed((6, 4, 5), (6, 4, 5), BASE_LIGHT, BASE_LIGHT);
    let mut definition = Some(room);
    {
        let mut y = 1;
        while y <= 5 {
            'c16: {
                let mut z = 0;
                if g.open(definition, SOUTH) {
                    m.boxed((2, y, z), (2, y + 2, z), BASE_LIGHT, BASE_LIGHT);
                    m.boxed((5, y, z), (5, y + 2, z), BASE_LIGHT, BASE_LIGHT);
                    m.boxed((3, y + 2, z), (4, y + 2, z), BASE_LIGHT, BASE_LIGHT);
                } else {
                    m.boxed((0, y, z), (7, y + 2, z), BASE_LIGHT, BASE_LIGHT);
                    m.boxed((0, y + 1, z), (7, y + 1, z), BASE_GRAY, BASE_GRAY);
                }
                z = 7;
                if g.open(definition, NORTH) {
                    m.boxed((2, y, z), (2, y + 2, z), BASE_LIGHT, BASE_LIGHT);
                    m.boxed((5, y, z), (5, y + 2, z), BASE_LIGHT, BASE_LIGHT);
                    m.boxed((3, y + 2, z), (4, y + 2, z), BASE_LIGHT, BASE_LIGHT);
                } else {
                    m.boxed((0, y, z), (7, y + 2, z), BASE_LIGHT, BASE_LIGHT);
                    m.boxed((0, y + 1, z), (7, y + 1, z), BASE_GRAY, BASE_GRAY);
                }
                let mut x = 0;
                if g.open(definition, WEST) {
                    m.boxed((x, y, 2), (x, y + 2, 2), BASE_LIGHT, BASE_LIGHT);
                    m.boxed((x, y, 5), (x, y + 2, 5), BASE_LIGHT, BASE_LIGHT);
                    m.boxed((x, y + 2, 3), (x, y + 2, 4), BASE_LIGHT, BASE_LIGHT);
                } else {
                    m.boxed((x, y, 0), (x, y + 2, 7), BASE_LIGHT, BASE_LIGHT);
                    m.boxed((x, y + 1, 0), (x, y + 1, 7), BASE_GRAY, BASE_GRAY);
                }
                x = 7;
                if g.open(definition, EAST) {
                    m.boxed((x, y, 2), (x, y + 2, 2), BASE_LIGHT, BASE_LIGHT);
                    m.boxed((x, y, 5), (x, y + 2, 5), BASE_LIGHT, BASE_LIGHT);
                    m.boxed((x, y + 2, 3), (x, y + 2, 4), BASE_LIGHT, BASE_LIGHT);
                } else {
                    m.boxed((x, y, 0), (x, y + 2, 7), BASE_LIGHT, BASE_LIGHT);
                    m.boxed((x, y + 1, 0), (x, y + 1, 7), BASE_GRAY, BASE_GRAY);
                }
                definition = above;
            }
            y += 4;
        }
    }
}

pub(super) fn simple_top(m: &mut M<'_>, g: &Graph, room: usize, main_design: i32, random: &mut Wg) {
    let _ = (g, room, main_design, &random);
    if g.index(Some(room)) / 25 > 0 {
        m.floor(0, 0, g.open(Some(room), DOWN));
    }
    if g.conn(Some(room), UP).is_none() {
        m.fill_only((1, 4, 1), (6, 4, 6), BASE_GRAY);
    }
    {
        let mut x = 1;
        while x <= 6 {
            'c17: {
                {
                    let mut z = 1;
                    while z <= 6 {
                        'c18: {
                            if random.next_int_bounded(3) == 0 {
                                break 'c18;
                            }
                            let mut y0 = 2 + if random.next_int_bounded(4) == 0 { 0 } else { 1 };
                            let mut wet_sponge = "wet_sponge";
                            m.boxed((x, y0, z), (x, 3, z), wet_sponge, wet_sponge);
                        }
                        z += 1;
                    }
                }
            }
            x += 1;
        }
    }
    m.boxed((0, 1, 0), (0, 1, 7), BASE_LIGHT, BASE_LIGHT);
    m.boxed((7, 1, 0), (7, 1, 7), BASE_LIGHT, BASE_LIGHT);
    m.boxed((1, 1, 0), (6, 1, 0), BASE_LIGHT, BASE_LIGHT);
    m.boxed((1, 1, 7), (6, 1, 7), BASE_LIGHT, BASE_LIGHT);
    m.boxed((0, 2, 0), (0, 2, 7), BASE_BLACK, BASE_BLACK);
    m.boxed((7, 2, 0), (7, 2, 7), BASE_BLACK, BASE_BLACK);
    m.boxed((1, 2, 0), (6, 2, 0), BASE_BLACK, BASE_BLACK);
    m.boxed((1, 2, 7), (6, 2, 7), BASE_BLACK, BASE_BLACK);
    m.boxed((0, 3, 0), (0, 3, 7), BASE_LIGHT, BASE_LIGHT);
    m.boxed((7, 3, 0), (7, 3, 7), BASE_LIGHT, BASE_LIGHT);
    m.boxed((1, 3, 0), (6, 3, 0), BASE_LIGHT, BASE_LIGHT);
    m.boxed((1, 3, 7), (6, 3, 7), BASE_LIGHT, BASE_LIGHT);
    m.boxed((0, 1, 3), (0, 2, 4), BASE_BLACK, BASE_BLACK);
    m.boxed((7, 1, 3), (7, 2, 4), BASE_BLACK, BASE_BLACK);
    m.boxed((3, 1, 0), (4, 2, 0), BASE_BLACK, BASE_BLACK);
    m.boxed((3, 1, 7), (4, 2, 7), BASE_BLACK, BASE_BLACK);
    if g.open(Some(room), SOUTH) {
        m.water((3, 1, 0), (4, 2, 0));
    }
}

pub(super) fn simple(m: &mut M<'_>, g: &Graph, room: usize, main_design: i32, random: &mut Wg) {
    let _ = (g, room, main_design, &random);
    let mut center_pillar = false;
    if g.index(Some(room)) / 25 > 0 {
        m.floor(0, 0, g.open(Some(room), DOWN));
    }
    if g.conn(Some(room), UP).is_none() {
        m.fill_only((1, 4, 1), (6, 4, 6), BASE_GRAY);
    }
    center_pillar = main_design != 0 && random.next_boolean() && !g.open(Some(room), DOWN) && !g.open(Some(room), UP) && g.count(Some(room)) > 1;
    if main_design == 0 {
        m.boxed((0, 1, 0), (2, 1, 2), BASE_LIGHT, BASE_LIGHT);
        m.boxed((0, 3, 0), (2, 3, 2), BASE_LIGHT, BASE_LIGHT);
        m.boxed((0, 2, 0), (0, 2, 2), BASE_GRAY, BASE_GRAY);
        m.boxed((1, 2, 0), (2, 2, 0), BASE_GRAY, BASE_GRAY);
        m.place(LAMP_BLOCK, 1, 2, 1);
        m.boxed((5, 1, 0), (7, 1, 2), BASE_LIGHT, BASE_LIGHT);
        m.boxed((5, 3, 0), (7, 3, 2), BASE_LIGHT, BASE_LIGHT);
        m.boxed((7, 2, 0), (7, 2, 2), BASE_GRAY, BASE_GRAY);
        m.boxed((5, 2, 0), (6, 2, 0), BASE_GRAY, BASE_GRAY);
        m.place(LAMP_BLOCK, 6, 2, 1);
        m.boxed((0, 1, 5), (2, 1, 7), BASE_LIGHT, BASE_LIGHT);
        m.boxed((0, 3, 5), (2, 3, 7), BASE_LIGHT, BASE_LIGHT);
        m.boxed((0, 2, 5), (0, 2, 7), BASE_GRAY, BASE_GRAY);
        m.boxed((1, 2, 7), (2, 2, 7), BASE_GRAY, BASE_GRAY);
        m.place(LAMP_BLOCK, 1, 2, 6);
        m.boxed((5, 1, 5), (7, 1, 7), BASE_LIGHT, BASE_LIGHT);
        m.boxed((5, 3, 5), (7, 3, 7), BASE_LIGHT, BASE_LIGHT);
        m.boxed((7, 2, 5), (7, 2, 7), BASE_GRAY, BASE_GRAY);
        m.boxed((5, 2, 7), (6, 2, 7), BASE_GRAY, BASE_GRAY);
        m.place(LAMP_BLOCK, 6, 2, 6);
        if g.open(Some(room), SOUTH) {
            m.boxed((3, 3, 0), (4, 3, 0), BASE_LIGHT, BASE_LIGHT);
        } else {
            m.boxed((3, 3, 0), (4, 3, 1), BASE_LIGHT, BASE_LIGHT);
            m.boxed((3, 2, 0), (4, 2, 0), BASE_GRAY, BASE_GRAY);
            m.boxed((3, 1, 0), (4, 1, 1), BASE_LIGHT, BASE_LIGHT);
        }
        if g.open(Some(room), NORTH) {
            m.boxed((3, 3, 7), (4, 3, 7), BASE_LIGHT, BASE_LIGHT);
        } else {
            m.boxed((3, 3, 6), (4, 3, 7), BASE_LIGHT, BASE_LIGHT);
            m.boxed((3, 2, 7), (4, 2, 7), BASE_GRAY, BASE_GRAY);
            m.boxed((3, 1, 6), (4, 1, 7), BASE_LIGHT, BASE_LIGHT);
        }
        if g.open(Some(room), WEST) {
            m.boxed((0, 3, 3), (0, 3, 4), BASE_LIGHT, BASE_LIGHT);
        } else {
            m.boxed((0, 3, 3), (1, 3, 4), BASE_LIGHT, BASE_LIGHT);
            m.boxed((0, 2, 3), (0, 2, 4), BASE_GRAY, BASE_GRAY);
            m.boxed((0, 1, 3), (1, 1, 4), BASE_LIGHT, BASE_LIGHT);
        }
        if g.open(Some(room), EAST) {
            m.boxed((7, 3, 3), (7, 3, 4), BASE_LIGHT, BASE_LIGHT);
        } else {
            m.boxed((6, 3, 3), (7, 3, 4), BASE_LIGHT, BASE_LIGHT);
            m.boxed((7, 2, 3), (7, 2, 4), BASE_GRAY, BASE_GRAY);
            m.boxed((6, 1, 3), (7, 1, 4), BASE_LIGHT, BASE_LIGHT);
        }
    } else if main_design == 1 {
        m.boxed((2, 1, 2), (2, 3, 2), BASE_LIGHT, BASE_LIGHT);
        m.boxed((2, 1, 5), (2, 3, 5), BASE_LIGHT, BASE_LIGHT);
        m.boxed((5, 1, 5), (5, 3, 5), BASE_LIGHT, BASE_LIGHT);
        m.boxed((5, 1, 2), (5, 3, 2), BASE_LIGHT, BASE_LIGHT);
        m.place(LAMP_BLOCK, 2, 2, 2);
        m.place(LAMP_BLOCK, 2, 2, 5);
        m.place(LAMP_BLOCK, 5, 2, 5);
        m.place(LAMP_BLOCK, 5, 2, 2);
        m.boxed((0, 1, 0), (1, 3, 0), BASE_LIGHT, BASE_LIGHT);
        m.boxed((0, 1, 1), (0, 3, 1), BASE_LIGHT, BASE_LIGHT);
        m.boxed((0, 1, 7), (1, 3, 7), BASE_LIGHT, BASE_LIGHT);
        m.boxed((0, 1, 6), (0, 3, 6), BASE_LIGHT, BASE_LIGHT);
        m.boxed((6, 1, 7), (7, 3, 7), BASE_LIGHT, BASE_LIGHT);
        m.boxed((7, 1, 6), (7, 3, 6), BASE_LIGHT, BASE_LIGHT);
        m.boxed((6, 1, 0), (7, 3, 0), BASE_LIGHT, BASE_LIGHT);
        m.boxed((7, 1, 1), (7, 3, 1), BASE_LIGHT, BASE_LIGHT);
        m.place(BASE_GRAY, 1, 2, 0);
        m.place(BASE_GRAY, 0, 2, 1);
        m.place(BASE_GRAY, 1, 2, 7);
        m.place(BASE_GRAY, 0, 2, 6);
        m.place(BASE_GRAY, 6, 2, 7);
        m.place(BASE_GRAY, 7, 2, 6);
        m.place(BASE_GRAY, 6, 2, 0);
        m.place(BASE_GRAY, 7, 2, 1);
        if !g.open(Some(room), SOUTH) {
            m.boxed((1, 3, 0), (6, 3, 0), BASE_LIGHT, BASE_LIGHT);
            m.boxed((1, 2, 0), (6, 2, 0), BASE_GRAY, BASE_GRAY);
            m.boxed((1, 1, 0), (6, 1, 0), BASE_LIGHT, BASE_LIGHT);
        }
        if !g.open(Some(room), NORTH) {
            m.boxed((1, 3, 7), (6, 3, 7), BASE_LIGHT, BASE_LIGHT);
            m.boxed((1, 2, 7), (6, 2, 7), BASE_GRAY, BASE_GRAY);
            m.boxed((1, 1, 7), (6, 1, 7), BASE_LIGHT, BASE_LIGHT);
        }
        if !g.open(Some(room), WEST) {
            m.boxed((0, 3, 1), (0, 3, 6), BASE_LIGHT, BASE_LIGHT);
            m.boxed((0, 2, 1), (0, 2, 6), BASE_GRAY, BASE_GRAY);
            m.boxed((0, 1, 1), (0, 1, 6), BASE_LIGHT, BASE_LIGHT);
        }
        if !g.open(Some(room), EAST) {
            m.boxed((7, 3, 1), (7, 3, 6), BASE_LIGHT, BASE_LIGHT);
            m.boxed((7, 2, 1), (7, 2, 6), BASE_GRAY, BASE_GRAY);
            m.boxed((7, 1, 1), (7, 1, 6), BASE_LIGHT, BASE_LIGHT);
        }
    } else if main_design == 2 {
        m.boxed((0, 1, 0), (0, 1, 7), BASE_LIGHT, BASE_LIGHT);
        m.boxed((7, 1, 0), (7, 1, 7), BASE_LIGHT, BASE_LIGHT);
        m.boxed((1, 1, 0), (6, 1, 0), BASE_LIGHT, BASE_LIGHT);
        m.boxed((1, 1, 7), (6, 1, 7), BASE_LIGHT, BASE_LIGHT);
        m.boxed((0, 2, 0), (0, 2, 7), BASE_BLACK, BASE_BLACK);
        m.boxed((7, 2, 0), (7, 2, 7), BASE_BLACK, BASE_BLACK);
        m.boxed((1, 2, 0), (6, 2, 0), BASE_BLACK, BASE_BLACK);
        m.boxed((1, 2, 7), (6, 2, 7), BASE_BLACK, BASE_BLACK);
        m.boxed((0, 3, 0), (0, 3, 7), BASE_LIGHT, BASE_LIGHT);
        m.boxed((7, 3, 0), (7, 3, 7), BASE_LIGHT, BASE_LIGHT);
        m.boxed((1, 3, 0), (6, 3, 0), BASE_LIGHT, BASE_LIGHT);
        m.boxed((1, 3, 7), (6, 3, 7), BASE_LIGHT, BASE_LIGHT);
        m.boxed((0, 1, 3), (0, 2, 4), BASE_BLACK, BASE_BLACK);
        m.boxed((7, 1, 3), (7, 2, 4), BASE_BLACK, BASE_BLACK);
        m.boxed((3, 1, 0), (4, 2, 0), BASE_BLACK, BASE_BLACK);
        m.boxed((3, 1, 7), (4, 2, 7), BASE_BLACK, BASE_BLACK);
        if g.open(Some(room), SOUTH) {
            m.water((3, 1, 0), (4, 2, 0));
        }
        if g.open(Some(room), NORTH) {
            m.water((3, 1, 7), (4, 2, 7));
        }
        if g.open(Some(room), WEST) {
            m.water((0, 1, 3), (0, 2, 4));
        }
        if g.open(Some(room), EAST) {
            m.water((7, 1, 3), (7, 2, 4));
        }
    }
    if center_pillar {
        m.boxed((3, 1, 3), (4, 1, 4), BASE_LIGHT, BASE_LIGHT);
        m.boxed((3, 2, 3), (4, 2, 4), BASE_GRAY, BASE_GRAY);
        m.boxed((3, 3, 3), (4, 3, 4), BASE_LIGHT, BASE_LIGHT);
    }
}

pub(super) fn entry(m: &mut M<'_>, g: &Graph, room: usize, main_design: i32, random: &mut Wg) {
    let _ = (g, room, main_design, &random);
    m.boxed((0, 3, 0), (2, 3, 7), BASE_LIGHT, BASE_LIGHT);
    m.boxed((5, 3, 0), (7, 3, 7), BASE_LIGHT, BASE_LIGHT);
    m.boxed((0, 2, 0), (1, 2, 7), BASE_LIGHT, BASE_LIGHT);
    m.boxed((6, 2, 0), (7, 2, 7), BASE_LIGHT, BASE_LIGHT);
    m.boxed((0, 1, 0), (0, 1, 7), BASE_LIGHT, BASE_LIGHT);
    m.boxed((7, 1, 0), (7, 1, 7), BASE_LIGHT, BASE_LIGHT);
    m.boxed((0, 1, 7), (7, 3, 7), BASE_LIGHT, BASE_LIGHT);
    m.boxed((1, 1, 0), (2, 3, 0), BASE_LIGHT, BASE_LIGHT);
    m.boxed((5, 1, 0), (6, 3, 0), BASE_LIGHT, BASE_LIGHT);
    if g.open(Some(room), NORTH) {
        m.water((3, 1, 7), (4, 2, 7));
    }
    if g.open(Some(room), WEST) {
        m.water((0, 1, 3), (1, 2, 4));
    }
    if g.open(Some(room), EAST) {
        m.water((6, 1, 3), (7, 2, 4));
    }
}

fn generate_wing(m: &mut M<'_>, random: &mut Wg, is_flipped: bool, xoff: i32) {
    let _ = &random;
    let mut section_width = 24;
    if m.intersects(xoff, 0, xoff + 23, 20) {
        let mut z = 0;
        m.boxed((xoff + 0, 0, 0), (xoff + 24, 0, 20), BASE_GRAY, BASE_GRAY);
        m.water((xoff + 0, 1, 0), (xoff + 24, 10, 20));
        {
            let mut i = 0;
            while i < 4 {
                'c19: {
                    m.boxed((xoff + i, i + 1, i), (xoff + i, i + 1, 20), BASE_LIGHT, BASE_LIGHT);
                    m.boxed((xoff + i + 7, i + 5, i + 7), (xoff + i + 7, i + 5, 20), BASE_LIGHT, BASE_LIGHT);
                    m.boxed((xoff + 17 - i, i + 5, i + 7), (xoff + 17 - i, i + 5, 20), BASE_LIGHT, BASE_LIGHT);
                    m.boxed((xoff + 24 - i, i + 1, i), (xoff + 24 - i, i + 1, 20), BASE_LIGHT, BASE_LIGHT);
                    m.boxed((xoff + i + 1, i + 1, i), (xoff + 23 - i, i + 1, i), BASE_LIGHT, BASE_LIGHT);
                    m.boxed((xoff + i + 8, i + 5, i + 7), (xoff + 16 - i, i + 5, i + 7), BASE_LIGHT, BASE_LIGHT);
                }
                i += 1;
            }
        }
        m.boxed((xoff + 4, 4, 4), (xoff + 6, 4, 20), BASE_GRAY, BASE_GRAY);
        m.boxed((xoff + 7, 4, 4), (xoff + 17, 4, 6), BASE_GRAY, BASE_GRAY);
        m.boxed((xoff + 18, 4, 4), (xoff + 20, 4, 20), BASE_GRAY, BASE_GRAY);
        m.boxed((xoff + 11, 8, 11), (xoff + 13, 8, 20), BASE_GRAY, BASE_GRAY);
        m.place(DOT_DECO_DATA, xoff + 12, 9, 12);
        m.place(DOT_DECO_DATA, xoff + 12, 9, 15);
        m.place(DOT_DECO_DATA, xoff + 12, 9, 18);
        let mut left_pos = xoff + (if is_flipped { 19 } else { 5 });
        let mut right_pos = xoff + (if is_flipped { 5 } else { 19 });
        {
            let mut z = 20;
            while z >= 5 {
                'c20: {
                    m.place(DOT_DECO_DATA, left_pos, 5, z);
                }
                z -= 3;
            }
        }
        {
            let mut z = 19;
            while z >= 7 {
                'c21: {
                    m.place(DOT_DECO_DATA, right_pos, 5, z);
                }
                z -= 3;
            }
        }
        {
            let mut i = 0;
            while i < 4 {
                'c22: {
                    let mut pos = if is_flipped { xoff + 24 - (17 - i * 3) } else { xoff + 17 - i * 3 };
                    m.place(DOT_DECO_DATA, pos, 5, 5);
                }
                i += 1;
            }
        }
        m.place(DOT_DECO_DATA, right_pos, 5, 5);
        m.boxed((xoff + 11, 1, 12), (xoff + 13, 7, 12), BASE_GRAY, BASE_GRAY);
        m.boxed((xoff + 12, 1, 11), (xoff + 12, 7, 13), BASE_GRAY, BASE_GRAY);
    }
}

fn generate_entrance_archs(m: &mut M<'_>, random: &mut Wg) {
    let _ = &random;
    if m.intersects(22, 5, 35, 17) {
        m.water((25, 0, 0), (32, 8, 20));
        {
            let mut i = 0;
            while i < 4 {
                'c23: {
                    m.boxed((24, 2, 5 + i * 4), (24, 4, 5 + i * 4), BASE_LIGHT, BASE_LIGHT);
                    m.boxed((22, 4, 5 + i * 4), (23, 4, 5 + i * 4), BASE_LIGHT, BASE_LIGHT);
                    m.place(BASE_LIGHT, 25, 5, 5 + i * 4);
                    m.place(BASE_LIGHT, 26, 6, 5 + i * 4);
                    m.place(LAMP_BLOCK, 26, 5, 5 + i * 4);
                    m.boxed((33, 2, 5 + i * 4), (33, 4, 5 + i * 4), BASE_LIGHT, BASE_LIGHT);
                    m.boxed((34, 4, 5 + i * 4), (35, 4, 5 + i * 4), BASE_LIGHT, BASE_LIGHT);
                    m.place(BASE_LIGHT, 32, 5, 5 + i * 4);
                    m.place(BASE_LIGHT, 31, 6, 5 + i * 4);
                    m.place(LAMP_BLOCK, 31, 5, 5 + i * 4);
                    m.boxed((27, 6, 5 + i * 4), (30, 6, 5 + i * 4), BASE_GRAY, BASE_GRAY);
                }
                i += 1;
            }
        }
    }
}

fn generate_entrance_wall(m: &mut M<'_>, random: &mut Wg) {
    let _ = &random;
    if m.intersects(15, 20, 42, 21) {
        let mut i = 0;
        m.boxed((15, 0, 21), (42, 0, 21), BASE_GRAY, BASE_GRAY);
        m.water((26, 1, 21), (31, 3, 21));
        m.boxed((21, 12, 21), (36, 12, 21), BASE_GRAY, BASE_GRAY);
        m.boxed((17, 11, 21), (40, 11, 21), BASE_GRAY, BASE_GRAY);
        m.boxed((16, 10, 21), (41, 10, 21), BASE_GRAY, BASE_GRAY);
        m.boxed((15, 7, 21), (42, 9, 21), BASE_GRAY, BASE_GRAY);
        m.boxed((16, 6, 21), (41, 6, 21), BASE_GRAY, BASE_GRAY);
        m.boxed((17, 5, 21), (40, 5, 21), BASE_GRAY, BASE_GRAY);
        m.boxed((21, 4, 21), (36, 4, 21), BASE_GRAY, BASE_GRAY);
        m.boxed((22, 3, 21), (26, 3, 21), BASE_GRAY, BASE_GRAY);
        m.boxed((31, 3, 21), (35, 3, 21), BASE_GRAY, BASE_GRAY);
        m.boxed((23, 2, 21), (25, 2, 21), BASE_GRAY, BASE_GRAY);
        m.boxed((32, 2, 21), (34, 2, 21), BASE_GRAY, BASE_GRAY);
        m.boxed((28, 4, 20), (29, 4, 21), BASE_LIGHT, BASE_LIGHT);
        m.place(BASE_LIGHT, 27, 3, 21);
        m.place(BASE_LIGHT, 30, 3, 21);
        m.place(BASE_LIGHT, 26, 2, 21);
        m.place(BASE_LIGHT, 31, 2, 21);
        m.place(BASE_LIGHT, 25, 1, 21);
        m.place(BASE_LIGHT, 32, 1, 21);
        {
            let mut i = 0;
            while i < 7 {
                'c24: {
                    m.place(BASE_BLACK, 28 - i, 6 + i, 21);
                    m.place(BASE_BLACK, 29 + i, 6 + i, 21);
                }
                i += 1;
            }
        }
        {
            let mut i = 0;
            while i < 4 {
                'c25: {
                    m.place(BASE_BLACK, 28 - i, 9 + i, 21);
                    m.place(BASE_BLACK, 29 + i, 9 + i, 21);
                }
                i += 1;
            }
        }
        m.place(BASE_BLACK, 28, 12, 21);
        m.place(BASE_BLACK, 29, 12, 21);
        {
            let mut i = 0;
            while i < 3 {
                'c26: {
                    m.place(BASE_BLACK, 22 - i * 2, 8, 21);
                    m.place(BASE_BLACK, 22 - i * 2, 9, 21);
                    m.place(BASE_BLACK, 35 + i * 2, 8, 21);
                    m.place(BASE_BLACK, 35 + i * 2, 9, 21);
                }
                i += 1;
            }
        }
        m.water((15, 13, 21), (42, 15, 21));
        m.water((15, 1, 21), (15, 6, 21));
        m.water((16, 1, 21), (16, 5, 21));
        m.water((17, 1, 21), (20, 4, 21));
        m.water((21, 1, 21), (21, 3, 21));
        m.water((22, 1, 21), (22, 2, 21));
        m.water((23, 1, 21), (24, 1, 21));
        m.water((42, 1, 21), (42, 6, 21));
        m.water((41, 1, 21), (41, 5, 21));
        m.water((37, 1, 21), (40, 4, 21));
        m.water((36, 1, 21), (36, 3, 21));
        m.water((33, 1, 21), (34, 1, 21));
        m.water((35, 1, 21), (35, 2, 21));
    }
}

fn generate_roof_piece(m: &mut M<'_>, random: &mut Wg) {
    let _ = &random;
    if m.intersects(21, 21, 36, 36) {
        m.boxed((21, 0, 22), (36, 0, 36), BASE_GRAY, BASE_GRAY);
        m.water((21, 1, 22), (36, 23, 36));
        {
            let mut i = 0;
            while i < 4 {
                'c27: {
                    m.boxed((21 + i, 13 + i, 21 + i), (36 - i, 13 + i, 21 + i), BASE_LIGHT, BASE_LIGHT);
                    m.boxed((21 + i, 13 + i, 36 - i), (36 - i, 13 + i, 36 - i), BASE_LIGHT, BASE_LIGHT);
                    m.boxed((21 + i, 13 + i, 22 + i), (21 + i, 13 + i, 35 - i), BASE_LIGHT, BASE_LIGHT);
                    m.boxed((36 - i, 13 + i, 22 + i), (36 - i, 13 + i, 35 - i), BASE_LIGHT, BASE_LIGHT);
                }
                i += 1;
            }
        }
        m.boxed((25, 16, 25), (32, 16, 32), BASE_GRAY, BASE_GRAY);
        m.boxed((25, 17, 25), (25, 19, 25), BASE_LIGHT, BASE_LIGHT);
        m.boxed((32, 17, 25), (32, 19, 25), BASE_LIGHT, BASE_LIGHT);
        m.boxed((25, 17, 32), (25, 19, 32), BASE_LIGHT, BASE_LIGHT);
        m.boxed((32, 17, 32), (32, 19, 32), BASE_LIGHT, BASE_LIGHT);
        m.place(BASE_LIGHT, 26, 20, 26);
        m.place(BASE_LIGHT, 27, 21, 27);
        m.place(LAMP_BLOCK, 27, 20, 27);
        m.place(BASE_LIGHT, 26, 20, 31);
        m.place(BASE_LIGHT, 27, 21, 30);
        m.place(LAMP_BLOCK, 27, 20, 30);
        m.place(BASE_LIGHT, 31, 20, 31);
        m.place(BASE_LIGHT, 30, 21, 30);
        m.place(LAMP_BLOCK, 30, 20, 30);
        m.place(BASE_LIGHT, 31, 20, 26);
        m.place(BASE_LIGHT, 30, 21, 27);
        m.place(LAMP_BLOCK, 30, 20, 27);
        m.boxed((28, 21, 27), (29, 21, 27), BASE_GRAY, BASE_GRAY);
        m.boxed((27, 21, 28), (27, 21, 29), BASE_GRAY, BASE_GRAY);
        m.boxed((28, 21, 30), (29, 21, 30), BASE_GRAY, BASE_GRAY);
        m.boxed((30, 21, 28), (30, 21, 29), BASE_GRAY, BASE_GRAY);
    }
}

fn generate_lower_wall(m: &mut M<'_>, random: &mut Wg) {
    let _ = &random;
    let mut z = 0;
    let mut i = 0;
    if m.intersects(0, 21, 6, 58) {
        m.boxed((0, 0, 21), (6, 0, 57), BASE_GRAY, BASE_GRAY);
        m.water((0, 1, 21), (6, 7, 57));
        m.boxed((4, 4, 21), (6, 4, 53), BASE_GRAY, BASE_GRAY);
        {
            let mut i = 0;
            while i < 4 {
                'c28: {
                    m.boxed((i, i + 1, 21), (i, i + 1, 57 - i), BASE_LIGHT, BASE_LIGHT);
                }
                i += 1;
            }
        }
        {
            let mut z = 23;
            while z < 53 {
                'c29: {
                    m.place(DOT_DECO_DATA, 5, 5, z);
                }
                z += 3;
            }
        }
        m.place(DOT_DECO_DATA, 5, 5, 52);
        {
            let mut i = 0;
            while i < 4 {
                'c30: {
                    m.boxed((i, i + 1, 21), (i, i + 1, 57 - i), BASE_LIGHT, BASE_LIGHT);
                }
                i += 1;
            }
        }
        m.boxed((4, 1, 52), (6, 3, 52), BASE_GRAY, BASE_GRAY);
        m.boxed((5, 1, 51), (5, 3, 53), BASE_GRAY, BASE_GRAY);
    }
    if m.intersects(51, 21, 58, 58) {
        m.boxed((51, 0, 21), (57, 0, 57), BASE_GRAY, BASE_GRAY);
        m.water((51, 1, 21), (57, 7, 57));
        m.boxed((51, 4, 21), (53, 4, 53), BASE_GRAY, BASE_GRAY);
        {
            let mut i = 0;
            while i < 4 {
                'c31: {
                    m.boxed((57 - i, i + 1, 21), (57 - i, i + 1, 57 - i), BASE_LIGHT, BASE_LIGHT);
                }
                i += 1;
            }
        }
        {
            let mut z = 23;
            while z < 53 {
                'c32: {
                    m.place(DOT_DECO_DATA, 52, 5, z);
                }
                z += 3;
            }
        }
        m.place(DOT_DECO_DATA, 52, 5, 52);
        m.boxed((51, 1, 52), (53, 3, 52), BASE_GRAY, BASE_GRAY);
        m.boxed((52, 1, 51), (52, 3, 53), BASE_GRAY, BASE_GRAY);
    }
    if m.intersects(0, 51, 57, 57) {
        m.boxed((7, 0, 51), (50, 0, 57), BASE_GRAY, BASE_GRAY);
        m.water((7, 1, 51), (50, 10, 57));
        {
            let mut i = 0;
            while i < 4 {
                'c33: {
                    m.boxed((i + 1, i + 1, 57 - i), (56 - i, i + 1, 57 - i), BASE_LIGHT, BASE_LIGHT);
                }
                i += 1;
            }
        }
    }
}

fn generate_middle_wall(m: &mut M<'_>, random: &mut Wg) {
    let _ = &random;
    let mut z = 0;
    let mut i = 0;
    if m.intersects(7, 21, 13, 50) {
        m.boxed((7, 0, 21), (13, 0, 50), BASE_GRAY, BASE_GRAY);
        m.water((7, 1, 21), (13, 10, 50));
        m.boxed((11, 8, 21), (13, 8, 53), BASE_GRAY, BASE_GRAY);
        {
            let mut i = 0;
            while i < 4 {
                'c34: {
                    m.boxed((i + 7, i + 5, 21), (i + 7, i + 5, 54), BASE_LIGHT, BASE_LIGHT);
                }
                i += 1;
            }
        }
        {
            let mut z = 21;
            while z <= 45 {
                'c35: {
                    m.place(DOT_DECO_DATA, 12, 9, z);
                }
                z += 3;
            }
        }
    }
    if m.intersects(44, 21, 50, 54) {
        m.boxed((44, 0, 21), (50, 0, 50), BASE_GRAY, BASE_GRAY);
        m.water((44, 1, 21), (50, 10, 50));
        m.boxed((44, 8, 21), (46, 8, 53), BASE_GRAY, BASE_GRAY);
        {
            let mut i = 0;
            while i < 4 {
                'c36: {
                    m.boxed((50 - i, i + 5, 21), (50 - i, i + 5, 54), BASE_LIGHT, BASE_LIGHT);
                }
                i += 1;
            }
        }
        {
            let mut z = 21;
            while z <= 45 {
                'c37: {
                    m.place(DOT_DECO_DATA, 45, 9, z);
                }
                z += 3;
            }
        }
    }
    if m.intersects(8, 44, 49, 54) {
        m.boxed((14, 0, 44), (43, 0, 50), BASE_GRAY, BASE_GRAY);
        m.water((14, 1, 44), (43, 10, 50));
        {
            let mut x = 12;
            while x <= 45 {
                'c38: {
                    m.place(DOT_DECO_DATA, x, 9, 45);
                    m.place(DOT_DECO_DATA, x, 9, 52);
                    if x != 12 && x != 18 && x != 24 && x != 33 && x != 39 && x != 45 {
                        break 'c38;
                    }
                    m.place(DOT_DECO_DATA, x, 9, 47);
                    m.place(DOT_DECO_DATA, x, 9, 50);
                    m.place(DOT_DECO_DATA, x, 10, 45);
                    m.place(DOT_DECO_DATA, x, 10, 46);
                    m.place(DOT_DECO_DATA, x, 10, 51);
                    m.place(DOT_DECO_DATA, x, 10, 52);
                    m.place(DOT_DECO_DATA, x, 11, 47);
                    m.place(DOT_DECO_DATA, x, 11, 50);
                    m.place(DOT_DECO_DATA, x, 12, 48);
                    m.place(DOT_DECO_DATA, x, 12, 49);
                }
                x += 3;
            }
        }
        {
            let mut i = 0;
            while i < 3 {
                'c39: {
                    m.boxed((8 + i, 5 + i, 54), (49 - i, 5 + i, 54), BASE_GRAY, BASE_GRAY);
                }
                i += 1;
            }
        }
        m.boxed((11, 8, 54), (46, 8, 54), BASE_LIGHT, BASE_LIGHT);
        m.boxed((14, 8, 44), (43, 8, 53), BASE_GRAY, BASE_GRAY);
    }
}

fn generate_upper_wall(m: &mut M<'_>, random: &mut Wg) {
    let _ = &random;
    let mut z = 0;
    let mut i = 0;
    if m.intersects(14, 21, 20, 43) {
        m.boxed((14, 0, 21), (20, 0, 43), BASE_GRAY, BASE_GRAY);
        m.water((14, 1, 22), (20, 14, 43));
        m.boxed((18, 12, 22), (20, 12, 39), BASE_GRAY, BASE_GRAY);
        m.boxed((18, 12, 21), (20, 12, 21), BASE_LIGHT, BASE_LIGHT);
        {
            let mut i = 0;
            while i < 4 {
                'c40: {
                    m.boxed((i + 14, i + 9, 21), (i + 14, i + 9, 43 - i), BASE_LIGHT, BASE_LIGHT);
                }
                i += 1;
            }
        }
        {
            let mut z = 23;
            while z <= 39 {
                'c41: {
                    m.place(DOT_DECO_DATA, 19, 13, z);
                }
                z += 3;
            }
        }
    }
    if m.intersects(37, 21, 43, 43) {
        m.boxed((37, 0, 21), (43, 0, 43), BASE_GRAY, BASE_GRAY);
        m.water((37, 1, 22), (43, 14, 43));
        m.boxed((37, 12, 22), (39, 12, 39), BASE_GRAY, BASE_GRAY);
        m.boxed((37, 12, 21), (39, 12, 21), BASE_LIGHT, BASE_LIGHT);
        {
            let mut i = 0;
            while i < 4 {
                'c42: {
                    m.boxed((43 - i, i + 9, 21), (43 - i, i + 9, 43 - i), BASE_LIGHT, BASE_LIGHT);
                }
                i += 1;
            }
        }
        {
            let mut z = 23;
            while z <= 39 {
                'c43: {
                    m.place(DOT_DECO_DATA, 38, 13, z);
                }
                z += 3;
            }
        }
    }
    if m.intersects(15, 37, 42, 43) {
        m.boxed((21, 0, 37), (36, 0, 43), BASE_GRAY, BASE_GRAY);
        m.water((21, 1, 37), (36, 14, 43));
        m.boxed((21, 12, 37), (36, 12, 39), BASE_GRAY, BASE_GRAY);
        {
            let mut i = 0;
            while i < 4 {
                'c44: {
                    m.boxed((15 + i, i + 9, 43 - i), (42 - i, i + 9, 43 - i), BASE_LIGHT, BASE_LIGHT);
                }
                i += 1;
            }
        }
        {
            let mut x = 21;
            while x <= 36 {
                'c45: {
                    m.place(DOT_DECO_DATA, x, 13, 38);
                }
                x += 3;
            }
        }
    }
}

pub(super) fn building(m: &mut M<'_>, random: &mut Wg) {
    let mut water_height = (63).max(64) - m.bounds[1];
    m.water((0, 0, 0), (58, water_height, 58));
    generate_wing(m, random, false, 0);
    generate_wing(m, random, true, 33);
    generate_entrance_archs(m, random);
    generate_entrance_wall(m, random);
    generate_roof_piece(m, random);
    generate_lower_wall(m, random);
    generate_middle_wall(m, random);
    generate_upper_wall(m, random);
    {
        let mut pillar_x = 0;
        while pillar_x < 7 {
            'c46: {
                let mut pillar_z = 0;
                while pillar_z < 7 {
                    'c47: {
                        if pillar_z == 0 && pillar_x == 3 {
                            pillar_z = 6;
                        }
                        let mut bx = pillar_x * 9;
                        let mut bz = pillar_z * 9;
                        {
                            let mut w = 0;
                            while w < 4 {
                                'c48: {
                                    {
                                        let mut d = 0;
                                        while d < 4 {
                                            'c49: {
                                                m.place(BASE_LIGHT, bx + w, 0, bz + d);
                                                m.column_down(BASE_LIGHT, bx + w, -1, bz + d);
                                            }
                                            d += 1;
                                        }
                                    }
                                }
                                w += 1;
                            }
                        }
                        if pillar_x == 0 || pillar_x == 6 {
                            pillar_z += 1;
                            break 'c47;
                        }
                        pillar_z += 6;
                    }
                }
            }
            pillar_x += 1;
        }
    }
    {
        let mut i = 0;
        while i < 5 {
            'c50: {
                m.water((-1 - i, 0 + i * 2, -1 - i), (-1 - i, 23, 58 + i));
                m.water((58 + i, 0 + i * 2, -1 - i), (58 + i, 23, 58 + i));
                m.water((0 - i, 0 + i * 2, -1 - i), (57 + i, 23, -1 - i));
                m.water((0 - i, 0 + i * 2, 58 + i), (57 + i, 23, 58 + i));
            }
            i += 1;
        }
    }
}
