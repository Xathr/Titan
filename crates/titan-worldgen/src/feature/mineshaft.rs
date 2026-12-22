//! The blocks of a mineshaft's pieces, as `MineshaftPieces` places them in a chunk.

use super::{Ctx, Heightmap, low_y, Region, Wg};
use crate::mineshaft::Part;
use crate::structure::{Bounds, Piece};
use crate::surface::{AIR, Palette};

type Pos = (i32, i32, i32);

const CAVE_AIR: &str = "cave_air";
const COBWEB: &str = "cobweb";

/// Makes every block state a mineshaft can place known.
pub(super) fn register(palette: &mut Palette) {
    for plain in [CAVE_AIR, COBWEB, "spawner", "iron_chain[axis=y,waterlogged=false]"] {
        palette.id(plain);
    }
    for wood in ["oak", "dark_oak"] {
        palette.id(&format!("{wood}_planks"));
        palette.id(&format!("{wood}_log[axis=y]"));
        for sides in 0..16u8 {
            palette.id(&super::pieces::fence_spec(&format!("{wood}_fence"), sides));
        }
    }
    for facing in ["north", "east", "south", "west"] {
        palette.id(&format!("wall_torch[facing={facing}]"));
    }
    for shape in ["north_south", "east_west"] {
        palette.id(&format!("rail[shape={shape},waterlogged=false]"));
    }
}

struct Draw<'a> {
    region: &'a mut Region,
    ctx: &'a Ctx,
    chunk: (i32, i32),
    bounds: Bounds,
    /// None: the piece is drawn in world places, unturned.
    orientation: Option<u8>,
    wood: &'static str,
    fences: Vec<Pos>,
}

impl Draw<'_> {
    fn world(&self, x: i32, y: i32, z: i32) -> Pos {
        let b = &self.bounds;
        match self.orientation {
            None => (x, y, z),
            Some(0) => (b[0] + x, b[1] + y, b[5] - z),
            Some(2) => (b[0] + x, b[1] + y, b[2] + z),
            Some(3) => (b[3] - z, b[1] + y, b[2] + x),
            Some(_) => (b[0] + z, b[1] + y, b[2] + x),
        }
    }

    fn inside(&self, pos: Pos) -> bool {
        pos.0 >> 4 == self.chunk.0 && pos.2 >> 4 == self.chunk.1 && pos.1 > low_y() && self.region.can_write(pos.0, pos.1, pos.2)
    }

    fn name(&self, id: u16) -> &str {
        self.ctx.name(id)
    }

    fn is_air(&self, id: u16) -> bool {
        id == AIR || matches!(self.name(id), "air" | "cave_air" | "void_air")
    }

    /// `getBlock`: what is at a spot of the piece (air outside the chunk).
    fn get(&self, x: i32, y: i32, z: i32) -> u16 {
        let pos = self.world(x, y, z);
        if self.inside(pos) { self.region.get(pos.0, pos.1, pos.2) } else { AIR }
    }

    fn id(&self, spec: &str) -> u16 {
        let turned = match self.orientation {
            Some(o) => super::pieces::turned(spec, o),
            None => spec.to_owned(),
        };
        let found = self.ctx.ids.get(&turned).copied();
        debug_assert!(found.is_some(), "the mineshaft block {turned} was not made known");
        found.unwrap_or(AIR)
    }

    fn planks(&self) -> String {
        format!("{}_planks", self.wood)
    }

    /// The wood of the mineshaft and its chains are kept from being dug through again.
    fn replaceable_by_piece(&self, id: u16) -> bool {
        let name = self.name(id);
        let wood = self.wood;
        !(name == format!("{wood}_planks") || name == format!("{wood}_log") || name == format!("{wood}_fence") || name == "iron_chain")
    }

    /// `placeBlock`.
    fn place(&mut self, spec: &str, x: i32, y: i32, z: i32) {
        let pos = self.world(x, y, z);
        if !self.inside(pos) || !self.replaceable_by_piece(self.region.get(pos.0, pos.1, pos.2)) {
            return;
        }
        let id = self.id(spec);
        self.region.set(pos.0, pos.1, pos.2, id);
        if spec.contains("_fence") {
            self.fences.push(pos);
        }
    }

    /// `generateBox`.
    fn fill(&mut self, from: Pos, to: Pos, edge: &str, inner: &str) {
        for y in from.1..=to.1 {
            for x in from.0..=to.0 {
                for z in from.2..=to.2 {
                    let on_edge = y == from.1 || y == to.1 || x == from.0 || x == to.0 || z == from.2 || z == to.2;
                    self.place(if on_edge { edge } else { inner }, x, y, z);
                }
            }
        }
    }

    /// `generateMaybeBox` (never skipping air).
    fn maybe_fill(&mut self, random: &mut Wg, chance: f32, from: Pos, to: Pos, edge: &str, inner: &str, only_inside: bool) {
        for y in from.1..=to.1 {
            for x in from.0..=to.0 {
                for z in from.2..=to.2 {
                    if random.next_float() > chance || only_inside && !self.interior(x, y, z) {
                        continue;
                    }
                    let on_edge = y == from.1 || y == to.1 || x == from.0 || x == to.0 || z == from.2 || z == to.2;
                    self.place(if on_edge { edge } else { inner }, x, y, z);
                }
            }
        }
    }

    fn maybe_place(&mut self, random: &mut Wg, chance: f32, x: i32, y: i32, z: i32, spec: &str) {
        if random.next_float() < chance {
            self.place(spec, x, y, z);
        }
    }

    /// `isInterior`: the spot above is in the chunk and under the ground.
    fn interior(&self, x: i32, y: i32, z: i32) -> bool {
        let pos = self.world(x, y + 1, z);
        self.inside(pos) && pos.1 < self.region.height(Heightmap::OceanFloorWg, pos.0, pos.2)
    }

    fn liquid(&self, id: u16) -> bool {
        matches!(self.name(id), "water" | "lava")
    }

    /// `isInInvalidLocation`: in the deep dark, or with water or lava on any face of its box (as far as it is in the chunk).
    fn invalid(&self) -> bool {
        let b = &self.bounds;
        let (cx, cz) = (self.chunk.0 * 16, self.chunk.1 * 16);
        let (x0, y0, z0) = ((b[0] - 1).max(cx), (b[1] - 1).max(low_y() + 1), (b[2] - 1).max(cz));
        let (x1, y1, z1) = ((b[3] + 1).min(cx + 15), (b[4] + 1).min(super::high_y()), (b[5] + 1).min(cz + 15));
        if self.ctx.mineshaft_blocking.is_some_and(|deep| self.region.biome_at((x0 + x1) / 2, (y0 + y1) / 2, (z0 + z1) / 2) == deep) {
            return true;
        }
        let wet = |x: i32, y: i32, z: i32| self.liquid(self.region.get(x, y, z));
        (x0..=x1).any(|x| (z0..=z1).any(|z| wet(x, y0, z) || wet(x, y1, z))) || (x0..=x1).any(|x| (y0..=y1).any(|y| wet(x, y, z0) || wet(x, y, z1))) || (z0..=z1).any(|z| (y0..=y1).any(|y| wet(x0, y, z) || wet(x1, y, z)))
    }

    /// Whether a face of a block (0 down, 1 up, 2 north, 3 south, 4 west, 5 east) is whole.
    fn sturdy(&self, id: u16, face: usize) -> bool {
        match face {
            0 | 1 => self.ctx.face_full(id, face),
            _ => super::template::side_full(self.ctx, id, [0, 2, 3, 1][face - 2]),
        }
    }

    /// `setPlanksBlock`: a floor board under the piece where nothing firm is.
    fn floor(&mut self, x: i32, y: i32, z: i32) {
        if !self.interior(x, y, z) {
            return;
        }
        let pos = self.world(x, y, z);
        if !self.sturdy(self.region.get(pos.0, pos.1, pos.2), 1) {
            let planks = self.id(&self.planks());
            self.region.set(pos.0, pos.1, pos.2, planks);
        }
    }

    fn replaceable_by_structures(&self, id: u16) -> bool {
        self.is_air(id) || self.liquid(id) || matches!(self.name(id), "glow_lichen" | "seagrass" | "tall_seagrass")
    }

    /// `fillPillarDownOrChainUp`: a log down to firm ground, or else a chain up to a ceiling, whichever is found first.
    fn pillar_or_chain(&mut self, x: i32, y: i32, z: i32) {
        let pos = self.world(x, y, z);
        if !self.inside(pos) {
            return;
        }
        let (log, fence, chain) = (self.id(&format!("{}_log[axis=y]", self.wood)), self.id(&super::pieces::fence_spec(&format!("{}_fence", self.wood), 0)), self.id("iron_chain[axis=y,waterlogged=false]"));
        let top = pos.1;
        let (mut down, mut up) = (true, true);
        let mut distance = 1;
        while down || up {
            if down {
                let y = top - distance;
                let below = self.region.get(pos.0, y, pos.2);
                let empty = self.replaceable_by_structures(below) && self.name(below) != "lava";
                if !empty && self.sturdy(below, 1) {
                    for fill in y + 1..top {
                        self.region.set(pos.0, fill, pos.2, log);
                    }
                    return;
                }
                down = distance <= 20 && empty && y > low_y() + 1;
            }
            if up {
                let y = top + distance;
                let above = self.region.get(pos.0, y, pos.2);
                let empty = self.replaceable_by_structures(above);
                let name = self.name(above);
                let falls = matches!(name, "sand" | "red_sand" | "gravel" | "suspicious_sand" | "suspicious_gravel" | "anvil" | "chipped_anvil" | "damaged_anvil" | "dragon_egg") || name.ends_with("concrete_powder");
                let holds = self.ctx.full_collision(above) || name.ends_with("_fence") || name.ends_with("_wall") || name.ends_with("chain");
                if !empty && holds && !falls {
                    self.region.set(pos.0, top + 1, pos.2, fence);
                    for fill in top + 2..y {
                        self.region.set(pos.0, fill, pos.2, chain);
                    }
                    return;
                }
                up = distance <= 50 && empty && y < super::high_y();
            }
            distance += 1;
        }
    }
}

/// Places the part of a mineshaft piece in the chunk at `chunk` (chunk numbers).
pub(super) fn place(piece: &Piece, region: &mut Region, ctx: &Ctx, chunk: (i32, i32), random: &mut Wg) {
    let Some(shaft) = piece.shaft.as_deref() else { return };
    let mut draw = Draw { region, ctx, chunk, bounds: piece.bounds, orientation: shaft.orientation, wood: if shaft.mesa { "dark_oak" } else { "oak" }, fences: Vec::new() };
    if draw.invalid() {
        return;
    }
    match &shaft.part {
        Part::Room { entrances } => room(&mut draw, entrances),
        Part::Corridor { rails, spider, sections } => corridor(&mut draw, *rails, *spider, *sections, random),
        Part::Crossing { two_floored } => crossing(&mut draw, *two_floored),
        Part::Stairs => stairs(&mut draw),
    }
    #[cfg(test)]
    if std::env::var("LOOSE_FENCES").is_ok() {
        return;
    }
    let fences = std::mem::take(&mut draw.fences);
    super::pieces::join_fences(draw.region, draw.ctx, fences);
}

fn room(d: &mut Draw, entrances: &[Bounds]) {
    let b = d.bounds;
    d.fill((b[0], b[1] + 1, b[2]), (b[3], (b[1] + 3).min(b[4]), b[5]), CAVE_AIR, CAVE_AIR);
    for e in entrances {
        d.fill((e[0], e[4] - 2, e[2]), (e[3], e[4], e[5]), CAVE_AIR, CAVE_AIR);
    }
    // A dome over the floor.
    let (x0, y0, z0, x1, y1, z1) = (b[0], b[1] + 4, b[2], b[3], b[4], b[5]);
    let (span_x, span_y, span_z) = ((x1 - x0 + 1) as f32, (y1 - y0 + 1) as f32, (z1 - z0 + 1) as f32);
    let (cx, cz) = (x0 as f32 + span_x / 2.0, z0 as f32 + span_z / 2.0);
    for y in y0..=y1 {
        let dy = (y - y0) as f32 / span_y;
        for x in x0..=x1 {
            let dx = (x as f32 - cx) / (span_x * 0.5);
            for z in z0..=z1 {
                let dz = (z as f32 - cz) / (span_z * 0.5);
                if dx * dx + dy * dy + dz * dz <= 1.05 {
                    d.place(CAVE_AIR, x, y, z);
                }
            }
        }
    }
}

fn crossing(d: &mut Draw, two_floored: bool) {
    let b = d.bounds;
    if two_floored {
        d.fill((b[0] + 1, b[1], b[2]), (b[3] - 1, b[1] + 2, b[5]), CAVE_AIR, CAVE_AIR);
        d.fill((b[0], b[1], b[2] + 1), (b[3], b[1] + 2, b[5] - 1), CAVE_AIR, CAVE_AIR);
        d.fill((b[0] + 1, b[4] - 2, b[2]), (b[3] - 1, b[4], b[5]), CAVE_AIR, CAVE_AIR);
        d.fill((b[0], b[4] - 2, b[2] + 1), (b[3], b[4], b[5] - 1), CAVE_AIR, CAVE_AIR);
        d.fill((b[0] + 1, b[1] + 3, b[2] + 1), (b[3] - 1, b[1] + 3, b[5] - 1), CAVE_AIR, CAVE_AIR);
    } else {
        d.fill((b[0] + 1, b[1], b[2]), (b[3] - 1, b[4], b[5]), CAVE_AIR, CAVE_AIR);
        d.fill((b[0], b[1], b[2] + 1), (b[3], b[4], b[5] - 1), CAVE_AIR, CAVE_AIR);
    }
    // Posts in the four corners, where there is a roof to hold up.
    let planks = d.planks();
    for (x, z) in [(b[0] + 1, b[2] + 1), (b[0] + 1, b[5] - 1), (b[3] - 1, b[2] + 1), (b[3] - 1, b[5] - 1)] {
        if !d.is_air(d.get(x, b[4] + 1, z)) {
            d.fill((x, b[1], z), (x, b[4], z), &planks, CAVE_AIR);
        }
    }
    for x in b[0]..=b[3] {
        for z in b[2]..=b[5] {
            d.floor(x, b[1] - 1, z);
        }
    }
}

fn stairs(d: &mut Draw) {
    d.fill((0, 5, 0), (2, 7, 1), CAVE_AIR, CAVE_AIR);
    d.fill((0, 0, 7), (2, 2, 8), CAVE_AIR, CAVE_AIR);
    for i in 0..5 {
        d.fill((0, 5 - i - i32::from(i < 4), 2 + i), (2, 7 - i, 2 + i), CAVE_AIR, CAVE_AIR);
    }
}

fn corridor(d: &mut Draw, rails: bool, spider: bool, sections: i32, random: &mut Wg) {
    let length = sections * 5 - 1;
    let planks = d.planks();
    d.fill((0, 0, 0), (2, 1, length), CAVE_AIR, CAVE_AIR);
    d.maybe_fill(random, 0.8, (0, 2, 0), (2, 2, length), CAVE_AIR, CAVE_AIR, false);
    if spider {
        d.maybe_fill(random, 0.6, (0, 0, 0), (2, 1, length), COBWEB, CAVE_AIR, true);
    }
    let mut spider_placed = false;
    for section in 0..sections {
        let z = 2 + section * 5;
        support(d, z, random);
        for (chance, x, dz) in [(0.1, 0, -1), (0.1, 2, -1), (0.1, 0, 1), (0.1, 2, 1), (0.05, 0, -2), (0.05, 2, -2), (0.05, 0, 2), (0.05, 2, 2)] {
            cobweb(d, random, chance, x, 2, z + dz);
        }
        if random.next_int_bounded(100) == 0 {
            minecart(d, random, 2, 0, z - 1);
        }
        if random.next_int_bounded(100) == 0 {
            minecart(d, random, 0, 0, z + 1);
        }
        if !spider || spider_placed {
            continue;
        }
        let spot = z - 1 + random.next_int_bounded(3);
        let pos = d.world(1, 0, spot);
        if d.inside(pos) && d.interior(1, 0, spot) {
            spider_placed = true;
            let spawner = d.id("spawner");
            d.region.set(pos.0, pos.1, pos.2, spawner);
            d.region.note_creature(pos, "cave_spider_spawner");
        }
    }
    for x in 0..=2 {
        for z in 0..=length {
            d.floor(x, -1, z);
        }
    }
    // Logs under the first and last props, down to the ground (or chains up to the roof).
    let mut posts = vec![2];
    if sections > 1 {
        posts.push(length - 2);
    }
    for z in posts {
        for x in [0, 2] {
            if d.name(d.get(x, -1, z)) == planks {
                d.pillar_or_chain(x, -1, z);
            }
        }
    }
    if rails {
        for z in 0..=length {
            let floor = d.get(1, -1, z);
            if d.is_air(floor) || !solid_render(d.ctx, floor) {
                continue;
            }
            let chance = if d.interior(1, 0, z) { 0.7 } else { 0.9 };
            d.maybe_place(random, chance, 1, 0, z, "rail[shape=north_south,waterlogged=false]");
        }
    }
}

/// A whole opaque cube.
fn solid_render(ctx: &Ctx, id: u16) -> bool {
    let name = ctx.name(id);
    ctx.full_collision(id) && !name.ends_with("leaves") && !name.contains("glass") && !matches!(name, "chest" | "trapped_chest" | "ice" | "spawner" | "slime_block" | "honey_block" | "barrier")
}

/// `placeSupport`: two fence posts and a beam across, where the roof above is whole.
fn support(d: &mut Draw, z: i32, random: &mut Wg) {
    if (0..=2).any(|x| d.is_air(d.get(x, 3, z))) {
        return;
    }
    let wood = d.wood;
    let fence = |side: u8| super::pieces::fence_spec(&format!("{wood}_fence"), side);
    d.fill((0, 0, z), (0, 1, z), &fence(1 << 3), CAVE_AIR);
    d.fill((2, 0, z), (2, 1, z), &fence(1 << 1), CAVE_AIR);
    let planks = d.planks();
    if random.next_int_bounded(4) == 0 {
        d.fill((0, 2, z), (0, 2, z), &planks, CAVE_AIR);
        d.fill((2, 2, z), (2, 2, z), &planks, CAVE_AIR);
    } else {
        d.fill((0, 2, z), (2, 2, z), &planks, CAVE_AIR);
        d.maybe_place(random, 0.05, 1, 2, z - 1, "wall_torch[facing=south]");
        d.maybe_place(random, 0.05, 1, 2, z + 1, "wall_torch[facing=north]");
    }
}

/// `maybePlaceCobWeb`: a cobweb in a corner held by at least two whole faces.
fn cobweb(d: &mut Draw, random: &mut Wg, chance: f32, x: i32, y: i32, z: i32) {
    if !d.interior(x, y, z) || random.next_float() >= chance {
        return;
    }
    let pos = d.world(x, y, z);
    let mut held = 0;
    // Below, above, north, south, west, east; each neighbour's face toward this block.
    for (dx, dy, dz, face) in [(0, -1, 0, 1), (0, 1, 0, 0), (0, 0, -1, 3), (0, 0, 1, 2), (-1, 0, 0, 5), (1, 0, 0, 4)] {
        let next = (pos.0 + dx, pos.1 + dy, pos.2 + dz);
        if d.inside(next) && d.sturdy(d.region.get(next.0, next.1, next.2), face) {
            held += 1;
            if held >= 2 {
                d.place(COBWEB, x, y, z);
                return;
            }
        }
    }
}

/// `createChest`: a minecart with a chest on a rail, on firm ground in an empty spot.
fn minecart(d: &mut Draw, random: &mut Wg, x: i32, y: i32, z: i32) {
    let pos = d.world(x, y, z);
    if !d.inside(pos) || !d.is_air(d.region.get(pos.0, pos.1, pos.2)) || d.is_air(d.region.get(pos.0, pos.1 - 1, pos.2)) {
        return;
    }
    let shape = if random.next_boolean() { "north_south" } else { "east_west" };
    d.place(&format!("rail[shape={shape},waterlogged=false]"), x, y, z);
    d.region.note_creature(pos, "chest_minecart");
    // The seed of what the chest holds. (The comparison harness makes no minecart, so it does not roll.)
    #[cfg(test)]
    if std::env::var("NO_CONTAINERS").is_ok() {
        return;
    }
    random.next_long();
}
