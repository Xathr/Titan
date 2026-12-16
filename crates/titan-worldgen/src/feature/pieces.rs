//! The blocks of structure pieces. A piece is described as if it faced
//! north; where it faces another way, positions and block states are turned
//! (and for two of the four ways, mirrored) to match, as the game does it.

use super::{Ctx, MIN_Y, Region};
use crate::structure::{Bounds, Kind, Piece};
use crate::surface::{AIR, Palette};

type Pos = (i32, i32, i32);

const FACINGS: [&str; 4] = ["north", "east", "south", "west"];
const SHAPES: [&str; 5] = ["straight", "inner_left", "inner_right", "outer_left", "outer_right"];

/// Makes every block state the pieces can place known.
pub(super) fn register(palette: &mut Palette) {
    for plain in ["spruce_planks", "oak_log[axis=y]", "potted_red_mushroom", "crafting_table", "cauldron"] {
        palette.id(plain);
    }
    for stairs in ["spruce_stairs"] {
        for facing in FACINGS {
            for shape in SHAPES {
                palette.id(&stairs_spec(stairs, facing, shape));
            }
        }
    }
    for fence in ["oak_fence"] {
        for sides in 0..16u8 {
            palette.id(&fence_spec(fence, sides));
        }
    }
}

fn stairs_spec(name: &str, facing: &str, shape: &str) -> String {
    format!("{name}[facing={facing},half=bottom,shape={shape},waterlogged=false]")
}

/// A fence joined to the sides given as bits: north, east, south, west.
fn fence_spec(name: &str, sides: u8) -> String {
    let on = |bit: u8| sides & (1 << bit) != 0;
    format!("{name}[east={},north={},south={},waterlogged=false,west={}]", on(1), on(0), on(2), on(3))
}

/// A block state as a piece facing `orientation` places it.
fn turned(spec: &str, orientation: u8) -> String {
    let mut spec = spec.to_owned();
    let facing = FACINGS.iter().position(|f| spec.contains(&format!("facing={f}")));
    let mut facing_now = facing;
    // Facing south or west, the piece is mirrored front to back.
    if matches!(orientation, 2 | 3) {
        if let Some(f) = facing_now.filter(|f| f % 2 == 0) {
            facing_now = Some((f + 2) % 4);
            for (from, to) in [("_left", "_LEFT"), ("_right", "_left"), ("_LEFT", "_right")] {
                spec = spec.replace(&format!("shape=inner{from}"), &format!("shape=inner{to}")).replace(&format!("shape=outer{from}"), &format!("shape=outer{to}"));
            }
        }
    }
    // Facing east or west, it is turned a quarter clockwise.
    if matches!(orientation, 1 | 3) {
        facing_now = facing_now.map(|f| (f + 1) % 4);
        spec = if spec.contains("axis=x") { spec.replace("axis=x", "axis=z") } else { spec.replace("axis=z", "axis=x") };
    }
    if let (Some(from), Some(to)) = (facing, facing_now) {
        spec = spec.replace(&format!("facing={}", FACINGS[from]), &format!("facing={}", FACINGS[to]));
    }
    spec
}

struct Canvas<'a> {
    region: &'a mut Region,
    ctx: &'a Ctx,
    /// The chunk being made: only its blocks are written.
    chunk: (i32, i32),
    bounds: Bounds,
    orientation: u8,
    /// Fences placed, to be joined to their neighbours at the end.
    fences: Vec<Pos>,
}

impl Canvas<'_> {
    fn world(&self, x: i32, y: i32, z: i32) -> Pos {
        let b = &self.bounds;
        let (wx, wz) = match self.orientation {
            0 => (b[0] + x, b[5] - z),
            2 => (b[0] + x, b[2] + z),
            3 => (b[3] - z, b[2] + x),
            _ => (b[0] + z, b[2] + x),
        };
        (wx, y + b[1], wz)
    }

    fn inside(&self, pos: Pos) -> bool {
        pos.0 >> 4 == self.chunk.0 && pos.2 >> 4 == self.chunk.1
    }

    fn place(&mut self, spec: &str, x: i32, y: i32, z: i32) {
        let pos = self.world(x, y, z);
        if !self.inside(pos) {
            return;
        }
        let id = if spec == "air" { AIR } else { self.ctx.ids.get(&turned(spec, self.orientation)).copied().unwrap_or(AIR) };
        self.region.set(pos.0, pos.1, pos.2, id);
        if spec.ends_with("_fence") || spec.contains("_fence[") {
            self.fences.push(pos);
        }
    }

    /// A box of one block (the game can give its faces another; nothing here does).
    fn fill(&mut self, from: Pos, to: Pos, spec: &str) {
        for y in from.1..=to.1 {
            for x in from.0..=to.0 {
                for z in from.2..=to.2 {
                    self.place(spec, x, y, z);
                }
            }
        }
    }

    /// A post down to the ground: through air, water and the plants in it.
    fn column_down(&mut self, spec: &str, x: i32, start_y: i32, z: i32) {
        let pos = self.world(x, start_y, z);
        if !self.inside(pos) {
            return;
        }
        let Some(&id) = self.ctx.ids.get(&turned(spec, self.orientation)) else { return };
        let mut y = pos.1;
        while y > MIN_Y + 1 {
            let there = self.region.get(pos.0, y, pos.2);
            if !(there == AIR || self.ctx.is_fluid(there) || matches!(self.ctx.name(there), "glow_lichen" | "seagrass" | "tall_seagrass")) {
                break;
            }
            self.region.set(pos.0, y, pos.2, id);
            y -= 1;
        }
    }

    /// Joins the fences placed to the blocks beside them, as the game does when the chunk is finished.
    fn join_fences(&mut self) {
        #[cfg(test)]
        if std::env::var("LOOSE_FENCES").is_ok() {
            return;
        }
        for pos in std::mem::take(&mut self.fences) {
            let name = self.ctx.name(self.region.get(pos.0, pos.1, pos.2)).to_owned();
            if !name.ends_with("_fence") {
                continue;
            }
            let mut sides = 0u8;
            for (bit, (dx, dz)) in [(0, -1), (1, 0), (0, 1), (-1, 0)].into_iter().enumerate() {
                let beside = self.region.get(pos.0 + dx, pos.1, pos.2 + dz);
                let beside_name = self.ctx.name(beside);
                if beside_name.ends_with("_fence") && !beside_name.contains("nether_brick") || self.ctx.full_collision(beside) && !beside_name.ends_with("leaves") {
                    sides |= 1 << bit;
                }
            }
            if let Some(&id) = self.ctx.ids.get(&fence_spec(&name, sides)) {
                self.region.set(pos.0, pos.1, pos.2, id);
            }
        }
    }
}

/// Puts the part of a piece that lies in the middle chunk of `region` into it.
pub(super) fn place(piece: &Piece, region: &mut Region, ctx: &Ctx, chunk: (i32, i32)) {
    let mut canvas = Canvas { region, ctx, chunk, bounds: piece.bounds, orientation: piece.orientation, fences: Vec::new() };
    match piece.kind {
        Kind::SwampHut => swamp_hut(&mut canvas),
    }
    canvas.join_fences();
}

/// The witch's hut: spruce planks on four oak posts, with a porch.
fn swamp_hut(c: &mut Canvas<'_>) {
    let (planks, log, fence) = ("spruce_planks", "oak_log[axis=y]", "oak_fence[east=false,north=false,south=false,waterlogged=false,west=false]");
    c.fill((1, 1, 1), (5, 1, 7), planks);
    c.fill((1, 4, 2), (5, 4, 7), planks);
    c.fill((2, 1, 0), (4, 1, 0), planks);
    c.fill((2, 2, 2), (3, 3, 2), planks);
    c.fill((1, 2, 3), (1, 3, 6), planks);
    c.fill((5, 2, 3), (5, 3, 6), planks);
    c.fill((2, 2, 7), (4, 3, 7), planks);
    c.fill((1, 0, 2), (1, 3, 2), log);
    c.fill((5, 0, 2), (5, 3, 2), log);
    c.fill((1, 0, 7), (1, 3, 7), log);
    c.fill((5, 0, 7), (5, 3, 7), log);
    c.place(fence, 2, 3, 2);
    c.place(fence, 3, 3, 7);
    c.place("air", 1, 3, 4);
    c.place("air", 5, 3, 4);
    c.place("air", 5, 3, 5);
    c.place("potted_red_mushroom", 1, 3, 5);
    c.place("crafting_table", 3, 2, 6);
    c.place("cauldron", 4, 2, 6);
    c.place(fence, 1, 2, 1);
    c.place(fence, 5, 2, 1);
    let stairs = |facing: &str, shape: &str| stairs_spec("spruce_stairs", facing, shape);
    c.fill((0, 4, 1), (6, 4, 1), &stairs("north", "straight"));
    c.fill((0, 4, 2), (0, 4, 7), &stairs("east", "straight"));
    c.fill((6, 4, 2), (6, 4, 7), &stairs("west", "straight"));
    c.fill((0, 4, 8), (6, 4, 8), &stairs("south", "straight"));
    c.place(&stairs("north", "outer_right"), 0, 4, 1);
    c.place(&stairs("north", "outer_left"), 6, 4, 1);
    c.place(&stairs("south", "outer_left"), 0, 4, 8);
    c.place(&stairs("south", "outer_right"), 6, 4, 8);
    for z in [2, 7] {
        for x in [1, 5] {
            c.column_down(log, x, -1, z);
        }
    }
}
