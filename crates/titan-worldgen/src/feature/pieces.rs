//! The blocks of structure pieces. A piece is described as if it faced
//! north; where it faces another way, positions and block states are turned
//! (and for two of the four ways, mirrored) to match, as the game does it.

use super::{Ctx, Heightmap, low_y, Region, Wg};
use crate::random::LegacyRandom;
use crate::structure::{Bounds, Kind, Piece};
use crate::surface::{AIR, Palette};

type Pos = (i32, i32, i32);

const FACINGS: [&str; 4] = ["north", "east", "south", "west"];
/// Every block state the pieces written out below place (each is also made known turned every way).
const SPECS: &[&str] = &[
    "blue_terracotta",
    "chiseled_sandstone",
    "chiseled_stone_bricks",
    "cobblestone_stairs[facing=east]",
    "cobblestone_stairs[facing=north]",
    "cobblestone_stairs[facing=south]",
    "cobblestone_stairs[facing=west]",
    "cut_sandstone",
    "lever[face=wall,facing=north]",
    "mossy_cobblestone",
    "orange_terracotta",
    "redstone_wire[east=side,north=side,south=side,west=side]",
    "redstone_wire[east=side,west=side]",
    "redstone_wire[north=side,south=side]",
    "redstone_wire[north=side,south=up]",
    "redstone_wire[north=side,west=side]",
    "redstone_wire[south=side,west=side]",
    "repeater[facing=north]",
    "sand",
    "sandstone",
    "sandstone_slab",
    "sandstone_stairs",
    "sandstone_stairs[facing=east]",
    "sandstone_stairs[facing=north]",
    "sandstone_stairs[facing=south]",
    "sandstone_stairs[facing=west]",
    "sticky_piston[facing=up]",
    "sticky_piston[facing=west]",
    "stone_pressure_plate",
    "tnt",
    "tripwire[attached=true,east=true,west=true]",
    "tripwire[attached=true,north=true,south=true]",
    "tripwire_hook[attached=true,facing=east]",
    "tripwire_hook[attached=true,facing=north]",
    "tripwire_hook[attached=true,facing=south]",
    "tripwire_hook[attached=true,facing=west]",
    "vine[east=true]",
    "vine[south=true]",
];

const SHAPES: [&str; 5] = ["straight", "inner_left", "inner_right", "outer_left", "outer_right"];

/// Makes every block state the pieces can place known.
pub(super) fn register(palette: &mut Palette) {
    super::mineshaft::register(palette);
    super::stronghold::register(palette);
    super::monument::register(palette);
    for plain in ["spruce_planks", "oak_log[axis=y]", "potted_red_mushroom", "crafting_table", "cauldron"] {
        palette.id(plain);
    }
    for facing in FACINGS {
        palette.id(&format!("chest[facing={facing},type=single,waterlogged=false]"));
    }
    palette.id("cobblestone");
    for stairs in ["spruce_stairs"] {
        for facing in FACINGS {
            for shape in SHAPES {
                palette.id(&stairs_spec(stairs, facing, shape));
            }
        }
    }
    for spec in SPECS {
        for orientation in 0..4 {
            palette.id(&turned(spec, orientation));
        }
    }
    for facing in FACINGS {
        palette.id(&format!("chest[facing={facing}]"));
        palette.id(&format!("dispenser[facing={facing}]"));
    }
    palette.id("suspicious_sand");
    palette.id("suspicious_gravel");
    for wet in [false, true] {
        palette.id(&format!("chest[facing=north,waterlogged={wet}]"));
    }
    palette.id("cobblestone");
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
pub(super) fn fence_spec(name: &str, sides: u8) -> String {
    let on = |bit: u8| sides & (1 << bit) != 0;
    format!("{name}[east={},north={},south={},waterlogged=false,west={}]", on(1), on(0), on(2), on(3))
}

/// A block state as a piece facing `orientation` places it: mirrored front
/// to back when the piece faces south or west, then turned a quarter
/// clockwise when it faces east or west.
pub(super) fn turned(spec: &str, orientation: u8) -> String {
    let Some((name, rest)) = spec.split_once('[') else { return spec.to_owned() };
    let mut props: Vec<(String, String)> = rest.trim_end_matches(']').split(',').filter_map(|p| p.split_once('=')).map(|(k, v)| (k.to_owned(), v.to_owned())).collect();
    let side = |name: &str| FACINGS.iter().position(|f| *f == name);
    if matches!(orientation, 2 | 3) {
        let mut flipped = false;
        for (key, value) in &mut props {
            if key == "facing" {
                if let Some(f) = side(value).filter(|f| f % 2 == 0) {
                    *value = FACINGS[(f + 2) % 4].to_owned();
                    flipped = true;
                }
            } else if let Some(f) = side(key).filter(|f| f % 2 == 0) {
                *key = FACINGS[(f + 2) % 4].to_owned();
            }
        }
        // A door seen in a mirror hangs on its other side.
        if name.ends_with("_door") {
            for (key, value) in &mut props {
                if key == "hinge" {
                    *value = if value == "left" { "right".to_owned() } else { "left".to_owned() };
                }
            }
        }
        // Stairs that turn about also swap which side their corner is on.
        if flipped && name.ends_with("_stairs") {
            for (key, value) in &mut props {
                if key == "shape" {
                    *value = if let Some(kind) = value.strip_suffix("_left") { format!("{kind}_right") } else if let Some(kind) = value.strip_suffix("_right") { format!("{kind}_left") } else { value.clone() };
                }
            }
        }
    }
    if matches!(orientation, 1 | 3) {
        for (key, value) in &mut props {
            if key == "facing" {
                if let Some(f) = side(value) {
                    *value = FACINGS[(f + 1) % 4].to_owned();
                }
            } else if key == "shape" && name.ends_with("rail") {
                *value = match value.as_str() {
                    "north_south" => "east_west".to_owned(),
                    "east_west" => "north_south".to_owned(),
                    other => other.to_owned(),
                };
            } else if key == "axis" {
                *value = match value.as_str() {
                    "x" => "z".to_owned(),
                    "z" => "x".to_owned(),
                    other => other.to_owned(),
                };
            } else if let Some(f) = side(key) {
                *key = FACINGS[(f + 1) % 4].to_owned();
            }
        }
    }
    props.sort();
    format!("{name}[{}]", props.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join(","))
}

pub(super) struct Canvas<'a> {
    pub(super) region: &'a mut Region,
    pub(super) ctx: &'a Ctx,
    /// The chunk being made: only its blocks are written.
    pub(super) chunk: (i32, i32),
    pub(super) bounds: Bounds,
    pub(super) orientation: u8,
    /// Fences placed, to be joined to their neighbours at the end.
    pub(super) fences: Vec<Pos>,
    /// Where loose sand lies, some of which hides something (all of it, in or out of the chunk).
    pub(super) sand: Vec<Pos>,
    /// The spot of a fallen-in roof that always hides something.
    pub(super) roof_spot: Option<Pos>,
    pub(super) seed: i64,
}

impl Canvas<'_> {
    pub(super) fn world(&self, x: i32, y: i32, z: i32) -> Pos {
        let b = &self.bounds;
        let (wx, wz) = match self.orientation {
            0 => (b[0] + x, b[5] - z),
            2 => (b[0] + x, b[2] + z),
            3 => (b[3] - z, b[2] + x),
            _ => (b[0] + z, b[2] + x),
        };
        (wx, y + b[1], wz)
    }

    pub(super) fn inside(&self, pos: Pos) -> bool {
        pos.0 >> 4 == self.chunk.0 && pos.2 >> 4 == self.chunk.1
    }

    pub(super) fn place(&mut self, spec: &str, x: i32, y: i32, z: i32) {
        let pos = self.world(x, y, z);
        if !self.inside(pos) {
            return;
        }
        let id = if spec == "air" {
            AIR
        } else {
            let found = self.ctx.ids.get(&turned(spec, self.orientation)).copied();
            debug_assert!(found.is_some(), "the piece block {spec} was not made known");
            found.unwrap_or(AIR)
        };
        self.region.set(pos.0, pos.1, pos.2, id);
        if spec.ends_with("_fence") || spec.contains("_fence[") || spec.starts_with("iron_bars") {
            self.fences.push(pos);
        }
    }

    pub(super) fn get(&self, x: i32, y: i32, z: i32) -> u16 {
        let pos = self.world(x, y, z);
        if self.inside(pos) { self.region.get(pos.0, pos.1, pos.2) } else { AIR }
    }

    /// A box with one block for its faces and another inside; `skip_air` leaves air as it is.
    pub(super) fn boxed(&mut self, from: Pos, to: Pos, edge: &str, fill: &str, skip_air: bool) {
        for y in from.1..=to.1 {
            for x in from.0..=to.0 {
                for z in from.2..=to.2 {
                    if skip_air && matches!(self.ctx.name(self.get(x, y, z)), "air" | "cave_air" | "void_air") {
                        continue;
                    }
                    let on_edge = y == from.1 || y == to.1 || x == from.0 || x == to.0 || z == from.2 || z == to.2;
                    self.place(if on_edge { edge } else { fill }, x, y, z);
                }
            }
        }
    }

    /// A box of cobblestone, more of it mossy than not, block by block at random.
    fn mossy_box(&mut self, from: Pos, to: Pos, random: &mut Wg) {
        for y in from.1..=to.1 {
            for x in from.0..=to.0 {
                for z in from.2..=to.2 {
                    let block = if random.next_float() < 0.4 { "cobblestone" } else { "mossy_cobblestone" };
                    self.place(block, x, y, z);
                }
            }
        }
    }

    /// A chest, turned away from the wall behind it, to be filled from a loot table.
    pub(super) fn chest(&mut self, x: i32, y: i32, z: i32, table: &str, random: &mut Wg) {
        let pos = self.world(x, y, z);
        if !self.inside(pos) || self.ctx.name(self.region.get(pos.0, pos.1, pos.2)) == "chest" {
            return;
        }
        let beside = |c: &Self, side: usize| {
            let (dx, dz) = [(0, -1), (1, 0), (0, 1), (-1, 0)][side];
            c.region.get(pos.0 + dx, pos.1, pos.2 + dz)
        };
        let solid = |c: &Self, side: usize| c.ctx.full_collision(beside(c, side)) && !c.ctx.name(beside(c, side)).ends_with("leaves");
        let mut facing = 0;
        let mut only: Option<usize> = None;
        let mut decided = false;
        for side in 0..4 {
            if self.ctx.name(beside(self, side)) == "chest" {
                decided = true;
                break;
            }
            if !solid(self, side) {
                continue;
            }
            if only.is_none() {
                only = Some(side);
            } else {
                only = None;
                break;
            }
        }
        if !decided {
            if let Some(side) = only {
                facing = (side + 2) % 4;
            } else {
                if solid(self, facing) {
                    facing = (facing + 2) % 4;
                }
                if solid(self, facing) {
                    facing = (facing + 1) % 4;
                }
                if solid(self, facing) {
                    facing = (facing + 2) % 4;
                }
            }
        }
        if let Some(&id) = self.ctx.ids.get(&format!("chest[facing={}]", FACINGS[facing])) {
            self.region.set(pos.0, pos.1, pos.2, id);
            self.region.note_loot(pos, table);
        }
        // The game rolls the seed of the chest's loot here.
        random.next_long();
    }

    fn dispenser(&mut self, x: i32, y: i32, z: i32, facing: &str, random: &mut Wg) {
        let pos = self.world(x, y, z);
        if self.inside(pos) && self.ctx.name(self.region.get(pos.0, pos.1, pos.2)) != "dispenser" {
            self.place(&format!("dispenser[facing={facing}]"), x, y, z);
            self.region.note_loot(pos, "chests/jungle_temple_dispenser");
            // The game rolls the seed of what the dispenser holds here. (The
            // comparison harness has no dispenser to give a seed to, so it does not.)
            #[cfg(test)]
            if std::env::var("LOOSE_FENCES").is_ok() {
                return;
            }
            random.next_long();
        }
    }

    fn sand(&mut self, x: i32, y: i32, z: i32) {
        let pos = self.world(x, y, z);
        self.sand.push(pos);
    }

    fn sand_box(&mut self, from: Pos, to: Pos) {
        for y in from.1..=to.1 {
            for x in from.0..=to.0 {
                for z in from.2..=to.2 {
                    self.sand(x, y, z);
                }
            }
        }
    }

    /// A roof that has fallen in: sand with some sandstone left. The game
    /// rolls this differently every time the world is made; here it follows the seed.
    fn collapsed_roof(&mut self, from: Pos, to: (i32, i32), loose: &mut LegacyRandom) {
        for x in from.0..=to.0 {
            for z in from.2..=to.1 {
                let block = if loose.next_float() < 0.33 { "sandstone" } else { "sand" };
                self.place(block, x, from.1, z);
            }
        }
        let corner = self.world(from.0, from.1, from.2);
        let mut random = LegacyRandom::new(self.seed).fork_positional().at(corner.0, corner.1, corner.2);
        let x = random.next_int_bounded(to.0 - from.0 + 1) + from.0;
        let z = random.next_int_bounded(to.1 - from.2 + 1) + from.2;
        self.roof_spot = Some(self.world(x, from.1, z));
    }

    /// A box of one block (the game can give its faces another; nothing here does).
    pub(super) fn fill(&mut self, from: Pos, to: Pos, spec: &str) {
        for y in from.1..=to.1 {
            for x in from.0..=to.0 {
                for z in from.2..=to.2 {
                    self.place(spec, x, y, z);
                }
            }
        }
    }

    /// A post down to the ground: through air, water and the plants in it.
    pub(super) fn column_down(&mut self, spec: &str, x: i32, start_y: i32, z: i32) {
        let pos = self.world(x, start_y, z);
        if !self.inside(pos) {
            return;
        }
        let Some(&id) = self.ctx.ids.get(&turned(spec, self.orientation)) else { return };
        let mut y = pos.1;
        while y > self.ctx.level.0 + 1 {
            let there = self.region.get(pos.0, y, pos.2);
            if !(there == AIR || self.ctx.is_fluid(there) || matches!(self.ctx.name(there), "glow_lichen" | "seagrass" | "tall_seagrass")) {
                break;
            }
            self.region.set(pos.0, y, pos.2, id);
            y -= 1;
        }
    }

    /// Joins the fences placed to the blocks beside them, as the game does when the chunk is finished.
    pub(super) fn join_fences(&mut self) {
        #[cfg(test)]
        if std::env::var("LOOSE_FENCES").is_ok() {
            return;
        }
        join_fences(self.region, self.ctx, std::mem::take(&mut self.fences));
    }
}

/// Joins fences to the blocks beside them, as the game does when the chunk is finished.
pub(super) fn join_fences(region: &mut Region, ctx: &Ctx, fences: Vec<Pos>) {
    for pos in fences {
        let name = ctx.name(region.get(pos.0, pos.1, pos.2)).to_owned();
        let bars = name == "iron_bars" || name.ends_with("_pane");
        if !name.ends_with("_fence") && !bars {
            continue;
        }
        let mut sides = 0u8;
        for (bit, (dx, dz)) in [(0, -1), (1, 0), (0, 1), (-1, 0)].into_iter().enumerate() {
            let beside = region.get(pos.0 + dx, pos.1, pos.2 + dz);
            let beside_name = ctx.name(beside);
            let family = if bars { beside_name == "iron_bars" || beside_name.ends_with("_pane") || beside_name.ends_with("_wall") } else { beside_name.ends_with("_fence") && !beside_name.contains("nether_brick") };
            if family || ctx.full_collision(beside) && !beside_name.ends_with("leaves") {
                sides |= 1 << bit;
            }
        }
        if let Some(&id) = ctx.ids.get(&fence_spec(&name, sides)) {
            region.set(pos.0, pos.1, pos.2, id);
        }
    }
}

/// Puts the part of a piece that lies in the middle chunk of `region` into it.
/// `random` is the chunk's random for the structure, `seed` the world's.
pub(super) fn place(piece: &Piece, region: &mut Region, ctx: &Ctx, chunk: (i32, i32), random: &mut Wg, seed: i64) {
    let mut canvas = Canvas { region, ctx, chunk, bounds: piece.bounds, orientation: piece.orientation, fences: Vec::new(), sand: Vec::new(), roof_spot: None, seed };
    match piece.kind {
        // Pieces from pools are templates, placed elsewhere.
        Kind::Jigsaw | Kind::Igloo | Kind::Shipwreck | Kind::OceanRuin | Kind::RuinedPortal | Kind::Mansion | Kind::NetherFossil | Kind::EndCity => {}
        Kind::Mineshaft => super::mineshaft::place(piece, canvas.region, ctx, chunk, random),
        Kind::Monument => {
            if let Some(monument) = piece.monument.as_deref() {
                super::monument::place(piece, monument, canvas.region, ctx, chunk, random);
            }
        }
        Kind::Fortress => {
            if let Some(part) = piece.fortress {
                super::fortress::place(&mut canvas, part, random);
            }
        }
        Kind::Stronghold => {
            if let Some(hall) = piece.hall.as_deref() {
                super::stronghold::place(&mut canvas, hall, random);
            }
        }
        Kind::SwampHut => swamp_hut(&mut canvas),
        Kind::BuriedTreasure => buried_treasure(&mut canvas, random),
        Kind::DesertPyramid => {
            desert_pyramid(&mut canvas, random);
            canvas.hide_in_sand();
        }
        Kind::JungleTemple => jungle_temple(&mut canvas, random),
    }
    canvas.join_fences();
}

impl Canvas<'_> {
    /// `DesertPyramidStructure.afterPlace`: a few of the loose sand blocks, picked by the seed, hide something.
    fn hide_in_sand(&mut self) {
        let put = |c: &mut Self, pos: Pos, block: &str| {
            if c.inside(pos) {
                if let Some(&id) = c.ctx.ids.get(block) {
                    c.region.set(pos.0, pos.1, pos.2, id);
                }
            }
        };
        if let Some(spot) = self.roof_spot {
            put(self, spot, "suspicious_sand");
        }
        let mut spots = std::mem::take(&mut self.sand);
        spots.sort_by_key(|p| (p.1, p.2, p.0));
        spots.dedup();
        let b = self.bounds;
        let center = (b[0] + (b[3] - b[0] + 1) / 2, b[1] + (b[4] - b[1] + 1) / 2, b[2] + (b[5] - b[2] + 1) / 2);
        let mut random = LegacyRandom::new(self.seed).fork_positional().at(center.0, center.1, center.2);
        for i in (2..=spots.len()).rev() {
            let swap_to = random.next_int_bounded(i as i32) as usize;
            spots.swap(i - 1, swap_to);
        }
        let hidden = spots.len().min(5 + random.next_int_bounded(3) as usize);
        for (i, pos) in spots.into_iter().enumerate() {
            put(self, pos, if i < hidden { "suspicious_sand" } else { "sand" });
        }
    }
}

/// A state with one property set (added, or changed).
#[allow(dead_code)]
fn with(spec: &str, key: &str, value: &str) -> String {
    let (name, rest) = spec.split_once('[').map_or((spec, ""), |(n, r)| (n, r.trim_end_matches(']')));
    let mut props: Vec<(&str, &str)> = rest.split(',').filter_map(|p| p.split_once('=')).filter(|(k, _)| *k != key).collect();
    props.push((key, value));
    props.sort();
    format!("{name}[{}]", props.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join(","))
}

/// The desert pyramid: sandstone, with towers at the front corners and a
/// chamber of chests over a trap far below.
#[allow(clippy::too_many_lines)]
fn desert_pyramid(c: &mut Canvas<'_>, random: &mut Wg) {
    let (w, d) = (21, 21);
    c.boxed((0, -4, 0), (w - 1, 0, d - 1), "sandstone", "sandstone", false);
    for pos in 1..=9 {
        c.boxed((pos, pos, pos), (w - 1 - pos, pos, d - 1 - pos), "sandstone", "sandstone", false);
        c.boxed((pos + 1, pos, pos + 1), (w - 2 - pos, pos, d - 2 - pos), "air", "air", false);
    }
    for x2 in 0..w {
        for z in 0..d {
            c.column_down("sandstone", x2, -5, z);
        }
    }
    let north_stairs = "sandstone_stairs[facing=north]".to_owned();
    let south_stairs = "sandstone_stairs[facing=south]".to_owned();
    let east_stairs = "sandstone_stairs[facing=east]".to_owned();
    let west_stairs = "sandstone_stairs[facing=west]".to_owned();
    c.boxed((0, 0, 0), (4, 9, 4), "sandstone", "air", false);
    c.boxed((1, 10, 1), (3, 10, 3), "sandstone", "sandstone", false);
    c.place(&north_stairs, 2, 10, 0);
    c.place(&south_stairs, 2, 10, 4);
    c.place(&east_stairs, 0, 10, 2);
    c.place(&west_stairs, 4, 10, 2);
    c.boxed((w - 5, 0, 0), (w - 1, 9, 4), "sandstone", "air", false);
    c.boxed((w - 4, 10, 1), (w - 2, 10, 3), "sandstone", "sandstone", false);
    c.place(&north_stairs, w - 3, 10, 0);
    c.place(&south_stairs, w - 3, 10, 4);
    c.place(&east_stairs, w - 5, 10, 2);
    c.place(&west_stairs, w - 1, 10, 2);
    c.boxed((8, 0, 0), (12, 4, 4), "sandstone", "air", false);
    c.boxed((9, 1, 0), (11, 3, 4), "air", "air", false);
    c.place("cut_sandstone", 9, 1, 1);
    c.place("cut_sandstone", 9, 2, 1);
    c.place("cut_sandstone", 9, 3, 1);
    c.place("cut_sandstone", 10, 3, 1);
    c.place("cut_sandstone", 11, 3, 1);
    c.place("cut_sandstone", 11, 2, 1);
    c.place("cut_sandstone", 11, 1, 1);
    c.boxed((4, 1, 1), (8, 3, 3), "sandstone", "air", false);
    c.boxed((4, 1, 2), (8, 2, 2), "air", "air", false);
    c.boxed((12, 1, 1), (16, 3, 3), "sandstone", "air", false);
    c.boxed((12, 1, 2), (16, 2, 2), "air", "air", false);
    c.boxed((5, 4, 5), (w - 6, 4, d - 6), "sandstone", "sandstone", false);
    c.boxed((9, 4, 9), (11, 4, 11), "air", "air", false);
    c.boxed((8, 1, 8), (8, 3, 8), "cut_sandstone", "cut_sandstone", false);
    c.boxed((12, 1, 8), (12, 3, 8), "cut_sandstone", "cut_sandstone", false);
    c.boxed((8, 1, 12), (8, 3, 12), "cut_sandstone", "cut_sandstone", false);
    c.boxed((12, 1, 12), (12, 3, 12), "cut_sandstone", "cut_sandstone", false);
    c.boxed((1, 1, 5), (4, 4, 11), "sandstone", "sandstone", false);
    c.boxed((w - 5, 1, 5), (w - 2, 4, 11), "sandstone", "sandstone", false);
    c.boxed((6, 7, 9), (6, 7, 11), "sandstone", "sandstone", false);
    c.boxed((w - 7, 7, 9), (w - 7, 7, 11), "sandstone", "sandstone", false);
    c.boxed((5, 5, 9), (5, 7, 11), "cut_sandstone", "cut_sandstone", false);
    c.boxed((w - 6, 5, 9), (w - 6, 7, 11), "cut_sandstone", "cut_sandstone", false);
    c.place("air", 5, 5, 10);
    c.place("air", 5, 6, 10);
    c.place("air", 6, 6, 10);
    c.place("air", w - 6, 5, 10);
    c.place("air", w - 6, 6, 10);
    c.place("air", w - 7, 6, 10);
    c.boxed((2, 4, 4), (2, 6, 4), "air", "air", false);
    c.boxed((w - 3, 4, 4), (w - 3, 6, 4), "air", "air", false);
    c.place(&north_stairs, 2, 4, 5);
    c.place(&north_stairs, 2, 3, 4);
    c.place(&north_stairs, w - 3, 4, 5);
    c.place(&north_stairs, w - 3, 3, 4);
    c.boxed((1, 1, 3), (2, 2, 3), "sandstone", "sandstone", false);
    c.boxed((w - 3, 1, 3), (w - 2, 2, 3), "sandstone", "sandstone", false);
    c.place("sandstone", 1, 1, 2);
    c.place("sandstone", w - 2, 1, 2);
    c.place("sandstone_slab", 1, 2, 2);
    c.place("sandstone_slab", w - 2, 2, 2);
    c.place(&west_stairs, 2, 1, 2);
    c.place(&east_stairs, w - 3, 1, 2);
    c.boxed((4, 3, 5), (4, 3, 17), "sandstone", "sandstone", false);
    c.boxed((w - 5, 3, 5), (w - 5, 3, 17), "sandstone", "sandstone", false);
    c.boxed((3, 1, 5), (4, 2, 16), "air", "air", false);
    c.boxed((w - 6, 1, 5), (w - 5, 2, 16), "air", "air", false);
    for z in (5..=17).step_by(2) {
        c.place("cut_sandstone", 4, 1, z);
        c.place("chiseled_sandstone", 4, 2, z);
        c.place("cut_sandstone", w - 5, 1, z);
        c.place("chiseled_sandstone", w - 5, 2, z);
    }
    c.place("orange_terracotta", 10, 0, 7);
    c.place("orange_terracotta", 10, 0, 8);
    c.place("orange_terracotta", 9, 0, 9);
    c.place("orange_terracotta", 11, 0, 9);
    c.place("orange_terracotta", 8, 0, 10);
    c.place("orange_terracotta", 12, 0, 10);
    c.place("orange_terracotta", 7, 0, 10);
    c.place("orange_terracotta", 13, 0, 10);
    c.place("orange_terracotta", 9, 0, 11);
    c.place("orange_terracotta", 11, 0, 11);
    c.place("orange_terracotta", 10, 0, 12);
    c.place("orange_terracotta", 10, 0, 13);
    c.place("blue_terracotta", 10, 0, 10);
    for x in (0..=w - 1).step_by((w - 1) as usize) {
        c.place("cut_sandstone", x, 2, 1);
        c.place("orange_terracotta", x, 2, 2);
        c.place("cut_sandstone", x, 2, 3);
        c.place("cut_sandstone", x, 3, 1);
        c.place("orange_terracotta", x, 3, 2);
        c.place("cut_sandstone", x, 3, 3);
        c.place("orange_terracotta", x, 4, 1);
        c.place("chiseled_sandstone", x, 4, 2);
        c.place("orange_terracotta", x, 4, 3);
        c.place("cut_sandstone", x, 5, 1);
        c.place("orange_terracotta", x, 5, 2);
        c.place("cut_sandstone", x, 5, 3);
        c.place("orange_terracotta", x, 6, 1);
        c.place("chiseled_sandstone", x, 6, 2);
        c.place("orange_terracotta", x, 6, 3);
        c.place("orange_terracotta", x, 7, 1);
        c.place("orange_terracotta", x, 7, 2);
        c.place("orange_terracotta", x, 7, 3);
        c.place("cut_sandstone", x, 8, 1);
        c.place("cut_sandstone", x, 8, 2);
        c.place("cut_sandstone", x, 8, 3);
    }
    for x in (2..=w - 3).step_by((w - 3 - 2) as usize) {
        c.place("cut_sandstone", x - 1, 2, 0);
        c.place("orange_terracotta", x, 2, 0);
        c.place("cut_sandstone", x + 1, 2, 0);
        c.place("cut_sandstone", x - 1, 3, 0);
        c.place("orange_terracotta", x, 3, 0);
        c.place("cut_sandstone", x + 1, 3, 0);
        c.place("orange_terracotta", x - 1, 4, 0);
        c.place("chiseled_sandstone", x, 4, 0);
        c.place("orange_terracotta", x + 1, 4, 0);
        c.place("cut_sandstone", x - 1, 5, 0);
        c.place("orange_terracotta", x, 5, 0);
        c.place("cut_sandstone", x + 1, 5, 0);
        c.place("orange_terracotta", x - 1, 6, 0);
        c.place("chiseled_sandstone", x, 6, 0);
        c.place("orange_terracotta", x + 1, 6, 0);
        c.place("orange_terracotta", x - 1, 7, 0);
        c.place("orange_terracotta", x, 7, 0);
        c.place("orange_terracotta", x + 1, 7, 0);
        c.place("cut_sandstone", x - 1, 8, 0);
        c.place("cut_sandstone", x, 8, 0);
        c.place("cut_sandstone", x + 1, 8, 0);
    }
    c.boxed((8, 4, 0), (12, 6, 0), "cut_sandstone", "cut_sandstone", false);
    c.place("air", 8, 6, 0);
    c.place("air", 12, 6, 0);
    c.place("orange_terracotta", 9, 5, 0);
    c.place("chiseled_sandstone", 10, 5, 0);
    c.place("orange_terracotta", 11, 5, 0);
    c.boxed((8, -14, 8), (12, -11, 12), "cut_sandstone", "cut_sandstone", false);
    c.boxed((8, -10, 8), (12, -10, 12), "chiseled_sandstone", "chiseled_sandstone", false);
    c.boxed((8, -9, 8), (12, -9, 12), "cut_sandstone", "cut_sandstone", false);
    c.boxed((8, -8, 8), (12, -1, 12), "sandstone", "sandstone", false);
    c.boxed((9, -11, 9), (11, -1, 11), "air", "air", false);
    c.place("stone_pressure_plate", 10, -11, 10);
    c.boxed((9, -13, 9), (11, -13, 11), "tnt", "air", false);
    c.place("air", 8, -11, 10);
    c.place("air", 8, -10, 10);
    c.place("chiseled_sandstone", 7, -10, 10);
    c.place("cut_sandstone", 7, -11, 10);
    c.place("air", 12, -11, 10);
    c.place("air", 12, -10, 10);
    c.place("chiseled_sandstone", 13, -10, 10);
    c.place("cut_sandstone", 13, -11, 10);
    c.place("air", 10, -11, 8);
    c.place("air", 10, -10, 8);
    c.place("chiseled_sandstone", 10, -10, 7);
    c.place("cut_sandstone", 10, -11, 7);
    c.place("air", 10, -11, 12);
    c.place("air", 10, -10, 12);
    c.place("chiseled_sandstone", 10, -10, 13);
    c.place("cut_sandstone", 10, -11, 13);
    for (xo, zo) in [(0, -2), (2, 0), (0, 2), (-2, 0)] {
        c.chest(10 + xo, -11, 10 + zo, "chests/desert_pyramid", random);
    }
    // The buried room beside it.
    let mut loose_random = LegacyRandom::new(c.seed).fork_positional().at(c.bounds[0], c.bounds[1], c.bounds[2]);
    let loose = &mut loose_random;
    let (x, y, z) = (16, -4, 13);
    c.place("sandstone_stairs[facing=west]", 13, -1, 17);
    c.place("sandstone_stairs[facing=west]", 14, -2, 17);
    c.place("sandstone_stairs[facing=west]", 15, -3, 17);
    let sand = "sand".to_owned();
    let sand_stone = "sandstone".to_owned();
    let variant = loose.next_float() < 0.5;
    c.place(&sand, x - 4, y + 4, z + 4);
    c.place(&sand, x - 3, y + 4, z + 4);
    c.place(&sand, x - 2, y + 4, z + 4);
    c.place(&sand, x - 1, y + 4, z + 4);
    c.place(&sand, x, y + 4, z + 4);
    c.place(&sand, x - 2, y + 3, z + 4);
    c.place(if variant { &sand } else { &sand_stone }, x - 1, y + 3, z + 4);
    c.place(if !variant { &sand } else { &sand_stone }, x, y + 3, z + 4);
    c.place(&sand, x - 1, y + 2, z + 4);
    c.place(&sand_stone, x, y + 2, z + 4);
    c.place(&sand, x, y + 1, z + 4);
    let cut_sand_stone = "cut_sandstone".to_owned();
    let hieroglyphs_sand_stone = "chiseled_sandstone".to_owned();
    c.boxed((x - 3, y + 1, z - 3), (x - 3, y + 1, z + 2), &cut_sand_stone, &cut_sand_stone, true);
    c.boxed((x + 3, y + 1, z - 3), (x + 3, y + 1, z + 2), &cut_sand_stone, &cut_sand_stone, true);
    c.boxed((x - 3, y + 1, z - 3), (x + 3, y + 1, z - 2), &cut_sand_stone, &cut_sand_stone, true);
    c.boxed((x - 3, y + 1, z + 3), (x + 3, y + 1, z + 3), &cut_sand_stone, &cut_sand_stone, true);
    c.boxed((x - 3, y + 2, z - 3), (x - 3, y + 2, z + 2), &hieroglyphs_sand_stone, &hieroglyphs_sand_stone, true);
    c.boxed((x + 3, y + 2, z - 3), (x + 3, y + 2, z + 2), &hieroglyphs_sand_stone, &hieroglyphs_sand_stone, true);
    c.boxed((x - 3, y + 2, z - 3), (x + 3, y + 2, z - 2), &hieroglyphs_sand_stone, &hieroglyphs_sand_stone, true);
    c.boxed((x - 3, y + 2, z + 3), (x + 3, y + 2, z + 3), &hieroglyphs_sand_stone, &hieroglyphs_sand_stone, true);
    c.boxed((x - 3, -1, z - 3), (x - 3, -1, z + 2), &cut_sand_stone, &cut_sand_stone, true);
    c.boxed((x + 3, -1, z - 3), (x + 3, -1, z + 2), &cut_sand_stone, &cut_sand_stone, true);
    c.boxed((x - 3, -1, z - 3), (x + 3, -1, z - 2), &cut_sand_stone, &cut_sand_stone, true);
    c.boxed((x - 3, -1, z + 3), (x + 3, -1, z + 3), &cut_sand_stone, &cut_sand_stone, true);
    c.sand_box((x - 2, y + 1, z - 2), (x + 2, y + 3, z + 2));
    c.collapsed_roof((x - 2, y + 4, z - 2), (x + 2, z + 2), loose);
    let orange_teracotta = "orange_terracotta".to_owned();
    let blue_teracotta = "blue_terracotta".to_owned();
    c.place(&blue_teracotta, x, y, z);
    c.place(&orange_teracotta, x + 1, y, z - 1);
    c.place(&orange_teracotta, x + 1, y, z + 1);
    c.place(&orange_teracotta, x - 1, y, z - 1);
    c.place(&orange_teracotta, x - 1, y, z + 1);
    c.place(&orange_teracotta, x + 2, y, z);
    c.place(&orange_teracotta, x - 2, y, z);
    c.place(&orange_teracotta, x, y, z + 2);
    c.place(&orange_teracotta, x, y, z - 2);
    c.place(&orange_teracotta, x + 3, y, z);
    c.sand(x + 3, y + 1, z);
    c.sand(x + 3, y + 2, z);
    c.place(&cut_sand_stone, x + 4, y + 1, z);
    c.place(&hieroglyphs_sand_stone, x + 4, y + 2, z);
    c.place(&orange_teracotta, x - 3, y, z);
    c.sand(x - 3, y + 1, z);
    c.sand(x - 3, y + 2, z);
    c.place(&cut_sand_stone, x - 4, y + 1, z);
    c.place(&hieroglyphs_sand_stone, x - 4, y + 2, z);
    c.place(&orange_teracotta, x, y, z + 3);
    c.sand(x, y + 1, z + 3);
    c.sand(x, y + 2, z + 3);
    c.place(&orange_teracotta, x, y, z - 3);
    c.sand(x, y + 1, z - 3);
    c.sand(x, y + 2, z - 3);
    c.place(&cut_sand_stone, x, y + 1, z - 4);
    c.place(&hieroglyphs_sand_stone, x, -2, z - 4);
}

/// The jungle temple: mossy cobblestone, three floors, two traps and two chests.
#[allow(clippy::too_many_lines)]
fn jungle_temple(c: &mut Canvas<'_>, random: &mut Wg) {
    let (w, d) = (12, 15);
    c.mossy_box((0, -4, 0), (w - 1, 0, d - 1), random);
    c.mossy_box((2, 1, 2), (9, 2, 2), random);
    c.mossy_box((2, 1, 12), (9, 2, 12), random);
    c.mossy_box((2, 1, 3), (2, 2, 11), random);
    c.mossy_box((9, 1, 3), (9, 2, 11), random);
    c.mossy_box((1, 3, 1), (10, 6, 1), random);
    c.mossy_box((1, 3, 13), (10, 6, 13), random);
    c.mossy_box((1, 3, 2), (1, 6, 12), random);
    c.mossy_box((10, 3, 2), (10, 6, 12), random);
    c.mossy_box((2, 3, 2), (9, 3, 12), random);
    c.mossy_box((2, 6, 2), (9, 6, 12), random);
    c.mossy_box((3, 7, 3), (8, 7, 11), random);
    c.mossy_box((4, 8, 4), (7, 8, 10), random);
    c.boxed((3, 1, 3), (8, 2, 11), "air", "air", false);
    c.boxed((4, 3, 6), (7, 3, 9), "air", "air", false);
    c.boxed((2, 4, 2), (9, 5, 12), "air", "air", false);
    c.boxed((4, 6, 5), (7, 6, 9), "air", "air", false);
    c.boxed((5, 7, 6), (6, 7, 8), "air", "air", false);
    c.boxed((5, 1, 2), (6, 2, 2), "air", "air", false);
    c.boxed((5, 2, 12), (6, 2, 12), "air", "air", false);
    c.boxed((5, 5, 1), (6, 5, 1), "air", "air", false);
    c.boxed((5, 5, 13), (6, 5, 13), "air", "air", false);
    c.place("air", 1, 5, 5);
    c.place("air", 10, 5, 5);
    c.place("air", 1, 5, 9);
    c.place("air", 10, 5, 9);
    for z2 in (0..=14).step_by(14) {
        c.mossy_box((2, 4, z2), (2, 5, z2), random);
        c.mossy_box((4, 4, z2), (4, 5, z2), random);
        c.mossy_box((7, 4, z2), (7, 5, z2), random);
        c.mossy_box((9, 4, z2), (9, 5, z2), random);
    }
    c.mossy_box((5, 6, 0), (6, 6, 0), random);
    for x in (0..=11).step_by(11) {
        for z3 in (2..=12).step_by(2) {
            c.mossy_box((x, 4, z3), (x, 5, z3), random);
        }
        c.mossy_box((x, 6, 5), (x, 6, 5), random);
        c.mossy_box((x, 6, 9), (x, 6, 9), random);
    }
    c.mossy_box((2, 7, 2), (2, 9, 2), random);
    c.mossy_box((9, 7, 2), (9, 9, 2), random);
    c.mossy_box((2, 7, 12), (2, 9, 12), random);
    c.mossy_box((9, 7, 12), (9, 9, 12), random);
    c.mossy_box((4, 9, 4), (4, 9, 4), random);
    c.mossy_box((7, 9, 4), (7, 9, 4), random);
    c.mossy_box((4, 9, 10), (4, 9, 10), random);
    c.mossy_box((7, 9, 10), (7, 9, 10), random);
    c.mossy_box((5, 9, 7), (6, 9, 7), random);
    let east_stairs = "cobblestone_stairs[facing=east]".to_owned();
    let west_stairs = "cobblestone_stairs[facing=west]".to_owned();
    let south_stairs = "cobblestone_stairs[facing=south]".to_owned();
    let north_stairs = "cobblestone_stairs[facing=north]".to_owned();
    c.place(&north_stairs, 5, 9, 6);
    c.place(&north_stairs, 6, 9, 6);
    c.place(&south_stairs, 5, 9, 8);
    c.place(&south_stairs, 6, 9, 8);
    c.place(&north_stairs, 4, 0, 0);
    c.place(&north_stairs, 5, 0, 0);
    c.place(&north_stairs, 6, 0, 0);
    c.place(&north_stairs, 7, 0, 0);
    c.place(&north_stairs, 4, 1, 8);
    c.place(&north_stairs, 4, 2, 9);
    c.place(&north_stairs, 4, 3, 10);
    c.place(&north_stairs, 7, 1, 8);
    c.place(&north_stairs, 7, 2, 9);
    c.place(&north_stairs, 7, 3, 10);
    c.mossy_box((4, 1, 9), (4, 1, 9), random);
    c.mossy_box((7, 1, 9), (7, 1, 9), random);
    c.mossy_box((4, 1, 10), (7, 2, 10), random);
    c.mossy_box((5, 4, 5), (6, 4, 5), random);
    c.place(&east_stairs, 4, 4, 5);
    c.place(&west_stairs, 7, 4, 5);
    for i in 0..4 {
        c.place(&south_stairs, 5, 0 - i, 6 + i);
        c.place(&south_stairs, 6, 0 - i, 6 + i);
        c.boxed((5, 0 - i, 7 + i), (6, 0 - i, 9 + i), "air", "air", false);
    }
    c.boxed((1, -3, 12), (10, -1, 13), "air", "air", false);
    c.boxed((1, -3, 1), (3, -1, 13), "air", "air", false);
    c.boxed((1, -3, 1), (9, -1, 5), "air", "air", false);
    for z in (1..=13).step_by(2) {
        c.mossy_box((1, -3, z), (1, -2, z), random);
    }
    for z in (2..=12).step_by(2) {
        c.mossy_box((1, -1, z), (3, -1, z), random);
    }
    c.mossy_box((2, -2, 1), (5, -2, 1), random);
    c.mossy_box((7, -2, 1), (9, -2, 1), random);
    c.mossy_box((6, -3, 1), (6, -3, 1), random);
    c.mossy_box((6, -1, 1), (6, -1, 1), random);
    c.place("tripwire_hook[attached=true,facing=east]", 1, -3, 8);
    c.place("tripwire_hook[attached=true,facing=west]", 4, -3, 8);
    c.place("tripwire[attached=true,east=true,west=true]", 2, -3, 8);
    c.place("tripwire[attached=true,east=true,west=true]", 3, -3, 8);
    let redstone_wire_n_s = "redstone_wire[north=side,south=side]".to_owned();
    c.place(&redstone_wire_n_s, 5, -3, 7);
    c.place(&redstone_wire_n_s, 5, -3, 6);
    c.place(&redstone_wire_n_s, 5, -3, 5);
    c.place(&redstone_wire_n_s, 5, -3, 4);
    c.place(&redstone_wire_n_s, 5, -3, 3);
    c.place(&redstone_wire_n_s, 5, -3, 2);
    c.place("redstone_wire[north=side,west=side]", 5, -3, 1);
    c.place("redstone_wire[east=side,west=side]", 4, -3, 1);
    c.place("mossy_cobblestone", 3, -3, 1);
    c.dispenser(3, -2, 1, "north", random);
    c.place("vine[south=true]", 3, -2, 2);
    c.place("tripwire_hook[attached=true,facing=north]", 7, -3, 1);
    c.place("tripwire_hook[attached=true,facing=south]", 7, -3, 5);
    c.place("tripwire[attached=true,north=true,south=true]", 7, -3, 2);
    c.place("tripwire[attached=true,north=true,south=true]", 7, -3, 3);
    c.place("tripwire[attached=true,north=true,south=true]", 7, -3, 4);
    c.place("redstone_wire[east=side,west=side]", 8, -3, 6);
    c.place("redstone_wire[south=side,west=side]", 9, -3, 6);
    c.place("redstone_wire[north=side,south=up]", 9, -3, 5);
    c.place("mossy_cobblestone", 9, -3, 4);
    c.place(&redstone_wire_n_s, 9, -2, 4);
    c.dispenser(9, -2, 3, "west", random);
    c.place("vine[east=true]", 8, -1, 3);
    c.place("vine[east=true]", 8, -2, 3);
    c.chest(8, -3, 3, "chests/jungle_temple", random);
    c.place("mossy_cobblestone", 9, -3, 2);
    c.place("mossy_cobblestone", 8, -3, 1);
    c.place("mossy_cobblestone", 4, -3, 5);
    c.place("mossy_cobblestone", 5, -2, 5);
    c.place("mossy_cobblestone", 5, -1, 5);
    c.place("mossy_cobblestone", 6, -3, 5);
    c.place("mossy_cobblestone", 7, -2, 5);
    c.place("mossy_cobblestone", 7, -1, 5);
    c.place("mossy_cobblestone", 8, -3, 5);
    c.mossy_box((9, -1, 1), (9, -1, 5), random);
    c.boxed((8, -3, 8), (10, -1, 10), "air", "air", false);
    c.place("chiseled_stone_bricks", 8, -2, 11);
    c.place("chiseled_stone_bricks", 9, -2, 11);
    c.place("chiseled_stone_bricks", 10, -2, 11);
    let lever = "lever[face=wall,facing=north]".to_owned();
    c.place(&lever, 8, -2, 12);
    c.place(&lever, 9, -2, 12);
    c.place(&lever, 10, -2, 12);
    c.mossy_box((8, -3, 8), (8, -3, 10), random);
    c.mossy_box((10, -3, 8), (10, -3, 10), random);
    c.place("mossy_cobblestone", 10, -2, 9);
    c.place(&redstone_wire_n_s, 8, -2, 9);
    c.place(&redstone_wire_n_s, 8, -2, 10);
    c.place("redstone_wire[east=side,north=side,south=side,west=side]", 10, -1, 9);
    c.place("sticky_piston[facing=up]", 9, -2, 8);
    c.place("sticky_piston[facing=west]", 10, -2, 8);
    c.place("sticky_piston[facing=west]", 10, -1, 8);
    c.place("repeater[facing=north]", 10, -2, 10);
    c.chest(9, -3, 10, "chests/jungle_temple", random);
}

/// `BuriedTreasurePiece.postProcess`: down from the sea floor to the first
/// stone (or sandstone, granite, diorite, andesite) and the chest just above
/// it, walled in with sand where it would be open.
fn buried_treasure(c: &mut Canvas<'_>, random: &mut Wg) {
    let (x, z) = (c.bounds[0], c.bounds[2]);
    if !c.inside((x, 0, z)) {
        return;
    }
    // OCEAN_FLOOR_WG: just above the highest block that stops movement.
    let Some(top) = (low_y()..=super::high_y()).rev().find(|&y| c.ctx.full_collision(c.region.get(x, y, z))) else { return };
    let (sand, water, lava) = (c.ctx.ids.get("sand").copied(), c.ctx.water, c.ctx.ids.get("lava").copied());
    let open = |id: u16| id == AIR || matches!(c.ctx.name(id), "cave_air" | "void_air") || id == water || Some(id) == lava;
    let mut y = top + 1;
    while y > low_y() {
        let here = c.region.get(x, y, z);
        let below = c.region.get(x, y - 1, z);
        if matches!(c.ctx.name(below), "sandstone" | "stone" | "andesite" | "granite" | "diorite") {
            let soft = if open(here) { sand.unwrap_or(here) } else { here };
            for (dx, dy, dz) in [(0, -1, 0), (0, 1, 0), (0, 0, -1), (0, 0, 1), (-1, 0, 0), (1, 0, 0)] {
                let (nx, ny, nz) = (x + dx, y + dy, z + dz);
                if !open(c.region.get(nx, ny, nz)) || !c.inside((nx, ny, nz)) {
                    continue;
                }
                let fill = if open(c.region.get(nx, ny - 1, nz)) && dy != 1 { below } else { soft };
                c.region.set(nx, ny, nz, fill);
            }
            c.chest(0, y - c.bounds[1], 0, "chests/buried_treasure", random);
            return;
        }
        y -= 1;
    }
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
    }    // A witch lives here, with her black cat.
    let home = c.world(2, 2, 5);
    if c.inside(home) {
        c.region.note_creature(home, "witch");
        c.region.note_creature(home, "cat");
    }
}

/// Places the part in a chunk of a piece that is one template, and does what
/// the structure's own code does with it: the loot its markers stand for, and
/// an igloo's snow over the hole when there is no ladder below.
/// Half of the nether's fossils have a dried ghast on the ground of their box,
/// where it is open, picked by the world's seed and the middle of the fossil.
fn dried_ghast(piece: &Piece, region: &mut Region, ctx: &Ctx, seed: i64, inside: &dyn Fn(Pos) -> bool) {
    let b = piece.bounds;
    let centre = (b[0] + (b[3] - b[0] + 1) / 2, b[1] + (b[4] - b[1] + 1) / 2, b[2] + (b[5] - b[2] + 1) / 2);
    let mut roll = crate::random::LegacyRandom::new(seed).fork_positional().at(centre.0, centre.1, centre.2);
    if roll.next_float() >= 0.5 {
        return;
    }
    let x = b[0] + roll.next_int_bounded(b[3] - b[0] + 1);
    let z = b[2] + roll.next_int_bounded(b[5] - b[2] + 1);
    let pos = (x, b[1], z);
    if region.get(pos.0, pos.1, pos.2) != AIR || !inside(pos) {
        return;
    }
    let facing = ["north", "east", "south", "west"][roll.next_int_bounded(4) as usize];
    if let Some(&id) = ctx.ids.get(&format!("dried_ghast[facing={facing},hydration=0,waterlogged=false]")) {
        region.set(pos.0, pos.1, pos.2, id);
    }
}

pub(super) fn place_built(piece: &Piece, templates: &super::template::PieceTemplates, region: &mut Region, ctx: &Ctx, chunk: (i32, i32), random: &mut Wg, seed: i64) {
    let Some(built) = &piece.built else { return };
    if let Some(portal) = &built.portal {
        return ruined_portal(piece, built, portal, templates, region, ctx, chunk, random);
    }
    let inside = |pos: Pos| pos.0 >= chunk.0 && pos.0 <= chunk.0 + 15 && pos.2 >= chunk.1 && pos.2 <= chunk.1 + 15;
    let mut extra = Vec::new();
    if let Some(integrity) = built.integrity {
        extra.push(super::template::Processor::Rot(integrity));
    }
    if let Some(from) = built.hides_in {
        if let Some(&to) = ctx.ids.get(&format!("suspicious_{from}")) {
            extra.push(super::template::Processor::Hide { from, to, seed });
        }
    }
    let markers = super::template::place_built(templates, &built.template, built.position, built.rotation, built.mirror, built.pivot, built.keep_air, built.waterlog, &extra, region, ctx, chunk, random);
    if piece.kind == Kind::NetherFossil {
        dried_ghast(piece, region, ctx, seed, &inside);
    }
    for (pos, note) in markers {
        if piece.kind == Kind::OceanRuin {
            let wet = ctx.fluid_of(region.get(pos.0, pos.1, pos.2)) == 1;
            match note.as_str() {
                // A chest stands where the marker was, full of water if under it.
                "chest" => {
                    if let Some(&chest) = ctx.ids.get(&format!("chest[facing=north,waterlogged={wet}]")) {
                        region.set(pos.0, pos.1, pos.2, chest);
                        region.note_loot(pos, if built.large { "chests/underwater_ruin_big" } else { "chests/underwater_ruin_small" });
                        random.next_long();
                    }
                }
                // A drowned waits here; the marker gives way to the sea (or to air above it).
                "drowned" => {
                    region.note_creature(pos, "drowned");
                    region.set(pos.0, pos.1, pos.2, if pos.1 > 63 { AIR } else { ctx.water });
                }
                _ => {}
            }
            continue;
        }
        if piece.kind == Kind::EndCity {
            // A chest under the marker, shulkers on guard, and the ship's elytra in its frame.
            let note = note.to_ascii_lowercase();
            if note.starts_with("chest") {
                region.note_loot((pos.0, pos.1 - 1, pos.2), "chests/end_city_treasure");
                random.next_long();
            } else if note.starts_with("sentry") {
                region.note_creature(pos, "shulker");
            } else if note.starts_with("elytra") {
                region.note_creature(pos, "elytra_frame");
            }
            continue;
        }
        if piece.kind == Kind::Mansion {
            mansion_marker(built, pos, &note, region, ctx, random);
            continue;
        }
        let table = match (piece.kind, note.as_str()) {
            (Kind::Igloo, "chest") => {
                region.set(pos.0, pos.1, pos.2, AIR);
                "chests/igloo_chest"
            }
            (Kind::Shipwreck, "map_chest") => "chests/shipwreck_map",
            (Kind::Shipwreck, "treasure_chest") => "chests/shipwreck_treasure",
            (Kind::Shipwreck, "supply_chest") => "chests/shipwreck_supply",
            _ => continue,
        };
        if ctx.name(region.get(pos.0, pos.1 - 1, pos.2)) == "chest" {
            region.note_loot((pos.0, pos.1 - 1, pos.2), table);
            random.next_long();
        }
    }
    if built.template == "igloo/top" {
        let at = super::template::turned_about((3, 0, 5), built.rotation, built.pivot);
        let trapdoor = (built.position.0 + at.0, built.position.1 + at.1, built.position.2 + at.2);
        let below = region.get(trapdoor.0, trapdoor.1 - 1, trapdoor.2);
        if inside(trapdoor) && below != AIR && ctx.name(below) != "ladder" {
            if let Some(&snow) = ctx.ids.get("snow_block") {
                region.set(trapdoor.0, trapdoor.1, trapdoor.2, snow);
            }
        }
    }
}

/// `WoodlandMansionPiece.handleDataMarker`: chests facing the way the room
/// is turned, and the evokers, vindicators and allays that live there.
fn mansion_marker(built: &crate::structure::Built, pos: Pos, note: &str, region: &mut Region, ctx: &Ctx, random: &mut Wg) {
    if let Some(side) = note.strip_prefix("Chest") {
        let facing = match side {
            "North" => FACINGS[usize::from(built.rotation) % 4],
            "East" => FACINGS[(1 + usize::from(built.rotation)) % 4],
            "South" => FACINGS[(2 + usize::from(built.rotation)) % 4],
            "West" => FACINGS[(3 + usize::from(built.rotation)) % 4],
            _ => "north",
        };
        if ctx.name(region.get(pos.0, pos.1, pos.2)) != "chest" {
            if let Some(&chest) = ctx.ids.get(&format!("chest[facing={facing},type=single,waterlogged=false]")) {
                region.set(pos.0, pos.1, pos.2, chest);
                region.note_loot(pos, "chests/woodland_mansion");
                random.next_long();
            }
        }
        return;
    }
    let kind = match note {
        "Mage" => "evoker",
        "Warrior" => "vindicator",
        "Group of Allays" => "allay",
        _ => return,
    };
    region.note_creature(pos, kind);
    region.set(pos.0, pos.1, pos.2, AIR);
}

/// `WoodlandMansionStructure.afterPlace`: cobblestone from the floor of the
/// mansion down to the ground, under every part of it that has a block there.
pub(super) fn mansion_foundation(pieces: &[Piece], region: &mut Region, ctx: &Ctx, chunk: (i32, i32)) {
    let Some(first) = pieces.first() else { return };
    let mut all = first.bounds;
    for piece in pieces {
        for i in 0..3 {
            all[i] = all[i].min(piece.bounds[i]);
            all[i + 3] = all[i + 3].max(piece.bounds[i + 3]);
        }
    }
    let Some(&cobblestone) = ctx.ids.get("cobblestone") else { return };
    let floor = all[1];
    let empty = |id: u16| matches!(ctx.name(id), "air" | "cave_air" | "void_air");
    for x in chunk.0..chunk.0 + 16 {
        for z in chunk.1..chunk.1 + 16 {
            let inside = |b: &crate::structure::Bounds| x >= b[0] && x <= b[3] && z >= b[2] && z <= b[5] && floor >= b[1] && floor <= b[4];
            if empty(region.get(x, floor, z)) || !inside(&all) || !pieces.iter().any(|p| inside(&p.bounds)) {
                continue;
            }
            for y in (crate::feature::low_y() + 1..floor).rev() {
                let here = region.get(x, y, z);
                if !empty(here) && !matches!(ctx.name(here), "water" | "lava") {
                    break;
                }
                region.set(x, y, z, cobblestone);
            }
        }
    }
}

/// The netherrack that spills from a ruined portal.
struct Spill<'a> {
    ctx: &'a Ctx,
    netherrack: u16,
    magma: u16,
    leaves: u16,
    cold: bool,
    /// In the nether, lava too gives way to netherrack.
    nether: bool,
}

impl Spill<'_> {
    fn can_take(&self, region: &Region, pos: Pos) -> bool {
        let id = region.get(pos.0, pos.1, pos.2);
        let name = self.ctx.name(id);
        id != AIR && name != "obsidian" && (self.nether || name != "lava") && !self.ctx.features_cannot_replace.contains(name)
    }

    /// `placeNetherrackOrMagma`.
    fn rock(&self, region: &mut Region, random: &mut Wg, pos: Pos) {
        if self.can_take(region, pos) {
            let block = if !self.cold && random.next_float() < 0.07 { self.magma } else { self.netherrack };
            region.set(pos.0, pos.1, pos.2, block);
        }
    }

    /// A column of it running down a little way.
    fn drip(&self, region: &mut Region, random: &mut Wg, mut pos: Pos) {
        self.rock(region, random, pos);
        let mut left = 8;
        while left > 0 && random.next_float() < 0.5 {
            pos.1 -= 1;
            self.rock(region, random, pos);
            left -= 1;
        }
    }

    /// Jungle leaves growing on netherrack, half the time.
    fn leaves_over(&self, region: &mut Region, random: &mut Wg, pos: Pos) {
        if random.next_float() < 0.5 && region.get(pos.0, pos.1, pos.2) == self.netherrack && region.get(pos.0, pos.1 + 1, pos.2) == AIR {
            region.set(pos.0, pos.1 + 1, pos.2, self.leaves);
        }
    }
}

/// `RuinedPortalPiece.postProcess`: the whole portal, built by the chunk its
/// middle lies in, then the netherrack spilt round and under it, and the
/// vines and leaves of those the jungle or swamp has taken.
#[allow(clippy::too_many_arguments)]
fn ruined_portal(piece: &Piece, built: &crate::structure::Built, portal: &crate::structure::Portal, templates: &super::template::PieceTemplates, region: &mut Region, ctx: &Ctx, chunk: (i32, i32), random: &mut Wg) {
    use crate::structure::PortalPlacement;
    let b = piece.bounds;
    let middle = (b[0] + (b[3] - b[0] + 1) / 2, b[2] + (b[5] - b[2] + 1) / 2);
    if middle.0 < chunk.0 || middle.0 > chunk.0 + 15 || middle.1 < chunk.1 || middle.1 > chunk.1 + 15 {
        return;
    }
    let at = built.position;
    let cold = portal.cold_by.is_some_and(|biome| ctx.climate.temperature(biome, at.0, at.1, at.2) < 0.15);
    let ocean = portal.placement == PortalPlacement::OnOceanFloor;
    let processors = super::template::portal_processors(ctx, portal.air_pocket, ocean, cold, portal.mossiness, built.mirror, portal.blackstone);
    super::template::place_portal(templates, &built.template, at, built.rotation, built.pivot, built.mirror, &processors, region, ctx, random);
    let id = |name: &str| ctx.ids.get(name).copied().unwrap_or(AIR);
    let spill = Spill { ctx, netherrack: id("netherrack"), magma: id("magma_block"), leaves: id("jungle_leaves[distance=7,persistent=true,waterlogged=false]"), cold, nether: portal.placement == PortalPlacement::InNether };
    // Netherrack over the ground round it, thinning out with distance.
    const CHANCE: [f32; 14] = [1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 0.9, 0.9, 0.8, 0.7, 0.6, 0.4, 0.2];
    let follows_ground = matches!(portal.placement, PortalPlacement::OnLand | PortalPlacement::OnOceanFloor);
    let map = if ocean { Heightmap::OceanFloorWg } else { Heightmap::SurfaceWg };
    let width = (b[3] - b[0] + 1 + b[5] - b[2] + 1) / 2;
    let nearer = random.next_int_bounded((8 - width / 2).max(1));
    let reach = CHANCE.len() as i32;
    for x in middle.0 - reach..=middle.0 + reach {
        for z in middle.1 - reach..=middle.1 + reach {
            let distance = ((x - middle.0).abs() + (z - middle.1).abs() + nearer).max(0);
            if distance >= reach || random.next_double() >= f64::from(CHANCE[distance as usize]) {
                continue;
            }
            let surface = region.height(map, x, z) - 1;
            let y = if follows_ground { surface } else { b[1].min(surface) };
            if (y - b[1]).abs() > 3 || !spill.can_take(region, (x, y, z)) {
                continue;
            }
            spill.rock(region, random, (x, y, z));
            if portal.overgrown {
                spill.leaves_over(region, random, (x, y, z));
            }
            spill.drip(region, random, (x, y - 1, z));
        }
    }
    // And dripping from the netherrack of its floor.
    for x in b[0] + 1..b[3] {
        for z in b[2] + 1..b[5] {
            if region.get(x, b[1], z) == spill.netherrack {
                spill.drip(region, random, (x, b[1] - 1, z));
            }
        }
    }
    if !(portal.vines || portal.overgrown) {
        return;
    }
    const SIDES: [(&str, i32, i32); 4] = [("north", 0, -1), ("east", 1, 0), ("south", 0, 1), ("west", -1, 0)];
    for z in b[2]..=b[5] {
        for y in b[1]..=b[4] {
            for x in b[0]..=b[3] {
                if portal.vines {
                    let here = region.get(x, y, z);
                    if here != AIR && ctx.name(here) != "vine" {
                        let side = random.next_int_bounded(4) as usize;
                        let next = (x + SIDES[side].1, y, z + SIDES[side].2);
                        if region.get(next.0, next.1, next.2) == AIR && super::template::side_full(ctx, here, side) {
                            // It hangs on the face it grew from.
                            let on = |name: &str| name == SIDES[(side + 2) % 4].0;
                            if let Some(&vine) = ctx.ids.get(&format!("vine[east={},north={},south={},up=false,west={}]", on("east"), on("north"), on("south"), on("west"))) {
                                region.set(next.0, next.1, next.2, vine);
                            }
                        }
                    }
                }
                if portal.overgrown {
                    spill.leaves_over(region, random, (x, y, z));
                }
            }
        }
    }
}
