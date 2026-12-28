//! Growths that cling to or stand on other blocks: bamboo, vines, glow lichen
//! and the underwater magma of the ocean floor.

use std::collections::{HashMap, HashSet};

use serde_json::Value;

use super::{Ctx, Heightmap, Region, Wg, bare, tag_members};
use crate::density::Data;
use crate::surface::{AIR, Palette};

/// The six directions in the game's order: down, up, north, south, west, east.
pub(super) const DIRS: [(i32, i32, i32); 6] = [(0, -1, 0), (0, 1, 0), (0, 0, -1), (0, 0, 1), (-1, 0, 0), (1, 0, 0)];
const DOWN: usize = 0;
const UP: usize = 1;
/// The four sides in the game's order: north, east, south, west.
const HORIZONTAL: [usize; 4] = [2, 5, 3, 4];

pub(super) fn opposite(direction: usize) -> usize {
    direction ^ 1
}

pub(super) fn axis(direction: usize) -> usize {
    direction / 2
}

pub(super) fn step(pos: (i32, i32, i32), direction: usize) -> (i32, i32, i32) {
    (pos.0 + DIRS[direction].0, pos.1 + DIRS[direction].1, pos.2 + DIRS[direction].2)
}

/// The game's `Util.shuffle`.
pub(super) fn shuffle<T>(list: &mut [T], random: &mut Wg) {
    for i in (2..=list.len()).rev() {
        let swap_to = random.next_int_bounded(i as i32) as usize;
        list.swap(i - 1, swap_to);
    }
}

// --- bamboo ---------------------------------------------------------------------------

pub(super) struct Bamboo {
    probability: f32,
    trunk: u16,
    final_large: u16,
    top_large: u16,
    top_small: u16,
    podzol: u16,
    supports: HashSet<String>,
    podzol_replaceable: HashSet<String>,
}

pub(super) fn parse_bamboo(data: &Data, config: &Value, palette: &mut Palette) -> Option<Bamboo> {
    let (mut supports, mut podzol_replaceable) = (HashSet::new(), HashSet::new());
    tag_members(data, "supports_bamboo", &mut supports);
    tag_members(data, "beneath_bamboo_podzol_replaceable", &mut podzol_replaceable);
    Some(Bamboo {
        probability: config["probability"].as_f64()? as f32,
        trunk: palette.id("bamboo[age=1,leaves=none,stage=0]"),
        final_large: palette.id("bamboo[age=1,leaves=large,stage=1]"),
        top_large: palette.id("bamboo[age=1,leaves=large,stage=0]"),
        top_small: palette.id("bamboo[age=1,leaves=small,stage=0]"),
        podzol: palette.id("podzol"),
        supports,
        podzol_replaceable,
    })
}

pub(super) fn place_bamboo(b: &Bamboo, region: &mut Region, random: &mut Wg, origin: (i32, i32, i32), ctx: &Ctx) -> bool {
    if region.get(origin.0, origin.1, origin.2) != AIR {
        return false;
    }
    if b.supports.contains(ctx.name(region.get(origin.0, origin.1 - 1, origin.2))) {
        let height = random.next_int_bounded(12) + 5;
        if random.next_float() < b.probability {
            let r = random.next_int_bounded(4) + 1;
            for xx in origin.0 - r..=origin.0 + r {
                for zz in origin.2 - r..=origin.2 + r {
                    let (xd, zd) = (xx - origin.0, zz - origin.2);
                    if xd * xd + zd * zd > r * r {
                        continue;
                    }
                    let y = region.height(Heightmap::Surface, xx, zz) - 1;
                    if b.podzol_replaceable.contains(ctx.name(region.get(xx, y, zz))) {
                        region.set(xx, y, zz, b.podzol);
                    }
                }
            }
        }
        let mut y = origin.1;
        let mut i = 0;
        while i < height && region.get(origin.0, y, origin.2) == AIR {
            region.set(origin.0, y, origin.2, b.trunk);
            y += 1;
            i += 1;
        }
        if y - origin.1 >= 3 {
            region.set(origin.0, y, origin.2, b.final_large);
            y -= 1;
            region.set(origin.0, y, origin.2, b.top_large);
            y -= 1;
            region.set(origin.0, y, origin.2, b.top_small);
        }
    }
    true
}

// --- vines ----------------------------------------------------------------------------

pub(super) struct Vines {
    /// The vine with one face, by direction (none for down).
    faces: [u16; 6],
}

pub(super) fn parse_vines(palette: &mut Palette) -> Vines {
    let mut faces = [0u16; 6];
    for (direction, name) in [(UP, "up"), (2, "north"), (3, "south"), (4, "west"), (5, "east")] {
        faces[direction] = palette.id(&format!("vine[{name}=true]"));
    }
    Vines { faces }
}

pub(super) fn place_vines(v: &Vines, region: &mut Region, origin: (i32, i32, i32), ctx: &Ctx) -> bool {
    if region.get(origin.0, origin.1, origin.2) != AIR {
        return false;
    }
    for direction in 0..6 {
        if direction == DOWN {
            continue;
        }
        let neighbor = step(origin, direction);
        if ctx.full_collision(region.get(neighbor.0, neighbor.1, neighbor.2)) {
            region.set(origin.0, origin.1, origin.2, v.faces[direction]);
            return true;
        }
    }
    false
}

// --- glow lichen and other growths on several faces ---------------------------------

pub(super) struct Multiface {
    /// The block by which faces it has (bit per direction) and whether it holds water.
    states: Vec<u16>,
    by_state: HashMap<u16, (u8, bool)>,
    search_range: i32,
    directions: Vec<usize>,
    spread_chance: f32,
    placed_on: HashSet<String>,
    /// Sculk veins are fussier about where they creep to.
    sculk: bool,
}

pub(super) fn parse_multiface(data: &Data, config: &Value, palette: &mut Palette) -> Option<Multiface> {
    let block = bare(config["block"].as_str()?).to_owned();
    let flag = |key: &str| config.get(key).and_then(Value::as_bool).unwrap_or(false);
    let mut directions = Vec::new();
    if flag("can_place_on_ceiling") {
        directions.push(UP);
    }
    if flag("can_place_on_floor") {
        directions.push(DOWN);
    }
    if flag("can_place_on_wall") {
        directions.extend(HORIZONTAL);
    }
    let mut multiface = Multiface::of(&block, palette);
    multiface.placed_on = super::block_set(data, &config["can_be_placed_on"]);
    multiface.search_range = config["search_range"].as_i64().unwrap_or(10) as i32;
    multiface.directions = directions;
    multiface.spread_chance = config.get("chance_of_spreading").and_then(Value::as_f64).unwrap_or(0.5) as f32;
    Some(multiface)
}

impl Multiface {
    /// Every state of a block that clings to faces.
    pub(super) fn of(block: &str, palette: &mut Palette) -> Self {
        let names = ["down", "up", "north", "south", "west", "east"];
        let mut states = Vec::new();
        let mut by_state = HashMap::new();
        for waterlogged in [false, true] {
            for mask in 0..64u8 {
                let mut props: Vec<(&str, bool)> = names.iter().enumerate().map(|(i, n)| (*n, mask & (1 << i) != 0)).collect();
                props.push(("waterlogged", waterlogged));
                props.sort_by_key(|p| p.0);
                let list: Vec<String> = props.iter().map(|(k, v)| format!("{k}={v}")).collect();
                let id = palette.id(&format!("{block}[{}]", list.join(",")));
                states.push(id);
                by_state.insert(id, (mask, waterlogged));
            }
        }
        Self { states, by_state, search_range: 10, directions: Vec::new(), spread_chance: 0.5, placed_on: HashSet::new(), sculk: block == "sculk_vein" }
    }

    /// The faces a state has (a bit each) and whether it holds water, if it is this block.
    pub(super) fn faces(&self, id: u16) -> Option<(u8, bool)> {
        self.by_state.get(&id).copied()
    }

    pub(super) fn state(&self, mask: u8, waterlogged: bool) -> u16 {
        self.states[usize::from(mask) + if waterlogged { 64 } else { 0 }]
    }

    pub(super) fn has_face(&self, id: u16, direction: usize) -> bool {
        self.by_state.get(&id).is_some_and(|(mask, _)| mask & (1 << direction) != 0)
    }

    /// `MultifaceBlock.getStateForPlacement`: the block with a face added, if it can hold there.
    pub(super) fn state_for_placement(&self, old: u16, region: &Region, ctx: &Ctx, pos: (i32, i32, i32), direction: usize) -> Option<u16> {
        if self.has_face(old, direction) {
            return None;
        }
        let neighbor = step(pos, direction);
        if !ctx.face_full(region.get(neighbor.0, neighbor.1, neighbor.2), opposite(direction)) {
            return None;
        }
        let (mask, waterlogged) = match self.by_state.get(&old) {
            Some(&(mask, waterlogged)) => (mask, waterlogged),
            None => (0, ctx.is_source_water(old) || ctx.fluid_of(old) == 1 && old != AIR),
        };
        Some(self.state(mask | (1 << direction), waterlogged))
    }

    fn can_be_replaced(&self, id: u16, ctx: &Ctx) -> bool {
        id == AIR || self.by_state.contains_key(&id) || ctx.is_source_water(id)
    }

    /// `SculkVeinSpreaderConfig.stateCanBeReplaced`.
    pub(super) fn vein_can_replace(&self, region: &Region, ctx: &Ctx, source: (i32, i32, i32), target: (i32, i32, i32), face: usize) -> bool {
        let against = step(target, face);
        if matches!(ctx.name(region.get(against.0, against.1, against.2)), "sculk" | "sculk_catalyst" | "moving_piston") {
            return false;
        }
        let distance = (source.0 - target.0).abs() + (source.1 - target.1).abs() + (source.2 - target.2).abs();
        if distance == 2 {
            let corner = step(source, opposite(face));
            if ctx.face_full(region.get(corner.0, corner.1, corner.2), face) {
                return false;
            }
        }
        let existing = region.get(target.0, target.1, target.2);
        if ctx.fluid_of(existing) > 1 || ctx.name(existing).ends_with("fire") {
            return false;
        }
        ctx.replaceable.contains(ctx.name(existing)) || self.can_be_replaced(existing, ctx)
    }

    /// `SpreadConfig.canSpreadInto`.
    pub(super) fn can_spread_into(&self, region: &Region, ctx: &Ctx, source: (i32, i32, i32), target: (i32, i32, i32), face: usize) -> bool {
        let existing = region.get(target.0, target.1, target.2);
        let replace = if self.sculk { self.vein_can_replace(region, ctx, source, target, face) } else { self.can_be_replaced(existing, ctx) };
        replace && !self.has_face(existing, face) && {
            let neighbor = step(target, face);
            ctx.face_full(region.get(neighbor.0, neighbor.1, neighbor.2), opposite(face))
        }
    }

    /// `MultifaceSpreader.spreadFromFaceTowardRandomDirection`.
    fn spread_from_face(&self, region: &mut Region, ctx: &Ctx, random: &mut Wg, state: u16, pos: (i32, i32, i32), from_face: usize) {
        let mut order: Vec<usize> = (0..6).collect();
        shuffle(&mut order, random);
        for spread_direction in order {
            if axis(spread_direction) == axis(from_face) {
                continue;
            }
            if !(self.has_face(state, from_face) && !self.has_face(state, spread_direction)) {
                continue;
            }
            // The three places it can spread to, in order.
            let candidates = [
                (pos, spread_direction),
                (step(pos, spread_direction), from_face),
                (step(step(pos, spread_direction), from_face), opposite(spread_direction)),
            ];
            let Some(&(target, face)) = candidates.iter().find(|(target, face)| self.can_spread_into(region, ctx, pos, *target, *face)) else {
                continue;
            };
            let old = region.get(target.0, target.1, target.2);
            if let Some(new) = self.state_for_placement(old, region, ctx, target, face) {
                region.set(target.0, target.1, target.2, new);
                return;
            }
        }
    }

    fn place_growth_if_possible(&self, region: &mut Region, ctx: &Ctx, random: &mut Wg, pos: (i32, i32, i32), old: u16, directions: &[usize]) -> bool {
        for &direction in directions {
            let neighbor = step(pos, direction);
            if !self.placed_on.contains(ctx.name(region.get(neighbor.0, neighbor.1, neighbor.2))) {
                continue;
            }
            let Some(new) = self.state_for_placement(old, region, ctx, pos, direction) else { return false };
            region.set(pos.0, pos.1, pos.2, new);
            if random.next_float() < self.spread_chance {
                self.spread_from_face(region, ctx, random, new, pos, direction);
            }
            return true;
        }
        false
    }
}

pub(super) fn place_multiface(m: &Multiface, region: &mut Region, random: &mut Wg, origin: (i32, i32, i32), ctx: &Ctx) -> bool {
    let air_or_water = |id: u16| id == AIR || ctx.name(id) == "water";
    let here = region.get(origin.0, origin.1, origin.2);
    if !air_or_water(here) {
        return false;
    }
    let mut directions = m.directions.clone();
    shuffle(&mut directions, random);
    if m.place_growth_if_possible(region, ctx, random, origin, here, &directions) {
        return true;
    }
    for &search in &directions {
        let mut pos = origin;
        let mut placement: Vec<usize> = m.directions.iter().copied().filter(|&d| d != opposite(search)).collect();
        shuffle(&mut placement, random);
        for _ in 0..m.search_range {
            pos = step(pos, search);
            let state = region.get(pos.0, pos.1, pos.2);
            if !air_or_water(state) && !m.by_state.contains_key(&state) {
                break;
            }
            if m.place_growth_if_possible(region, ctx, random, pos, state, &placement) {
                return true;
            }
        }
    }
    false
}

// --- underwater magma -----------------------------------------------------------------

pub(super) struct UnderwaterMagma {
    floor_search_range: i32,
    radius: i32,
    probability: f32,
    magma: u16,
}

pub(super) fn parse_underwater_magma(config: &Value, palette: &mut Palette) -> Option<UnderwaterMagma> {
    Some(UnderwaterMagma {
        floor_search_range: config["floor_search_range"].as_i64()? as i32,
        radius: config["placement_radius_around_floor"].as_i64()? as i32,
        probability: config["placement_probability_per_valid_position"].as_f64()? as f32,
        magma: palette.id("magma_block"),
    })
}

pub(super) fn place_underwater_magma(m: &UnderwaterMagma, region: &mut Region, random: &mut Wg, origin: (i32, i32, i32), ctx: &Ctx) -> bool {
    let water = |region: &Region, x: i32, y: i32, z: i32| ctx.name(region.get(x, y, z)) == "water";
    if !water(region, origin.0, origin.1, origin.2) {
        return false;
    }
    // Scan down through the water for the first block that is not water.
    let mut y = origin.1;
    let mut i = 1;
    while i < m.floor_search_range && water(region, origin.0, y, origin.2) {
        y -= 1;
        i += 1;
    }
    if water(region, origin.0, y, origin.2) {
        return false;
    }
    let floor_y = y;
    let r = m.radius;
    let occludes = |region: &Region, x: i32, y: i32, z: i32| {
        let id = region.get(x, y, z);
        id != AIR && ctx.sturdy(id)
    };
    let mut placed = 0;
    for z in origin.2 - r..=origin.2 + r {
        for yy in floor_y - r..=floor_y + r {
            for x in origin.0 - r..=origin.0 + r {
                if random.next_float() >= m.probability {
                    continue;
                }
                let here = region.get(x, yy, z);
                if here == AIR || ctx.name(here) == "water" || !occludes(region, x, yy - 1, z) {
                    continue;
                }
                if [(0, 1), (0, -1), (1, 0), (-1, 0)].iter().any(|(dx, dz)| !occludes(region, x + dx, yy, z + dz)) {
                    continue;
                }
                region.set(x, yy, z, m.magma);
                placed += 1;
            }
        }
    }
    placed > 0
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    /// Glow lichen searches outward from the origin along a wall, rather than
    /// only looking at the one block next to it.
    #[test]
    fn multiface_growth_searches_along_the_wall() {
        let data = crate::density::Data::load();
        let world = crate::overworld::Overworld::new(&data, 1);
        let palette = world.palette();
        let id = |name: &str| (0..palette.len()).find(|&i| palette.name(i as u16) == name).unwrap() as u16;
        let (air, stone) = (id("air"), id("stone"));
        let flags = world.decorator().flags();
        let tall = crate::reach::tall();
        let mut chunks = Vec::new();
        for slot in 0..9 {
            let (cx, cz) = ((slot as i32 % 3) - 1, (slot as i32 / 3) - 1);
            let mut blocks = vec![air; (16 * 16 * tall) as usize];
            // A stone wall at x=0 from y=65 up, with only air beside it below.
            for lz in 0..16 {
                let z = cz * 16 + lz;
                if !(-8..=8).contains(&z) {
                    continue;
                }
                for y in 65..=80 {
                    if cx == 0 {
                        blocks[super::column_index(0, y, z.rem_euclid(16))] = stone;
                    }
                }
            }
            let heights = crate::feature::Region::heights_of(&blocks, &flags);
            chunks.push(crate::feature::ChunkInput { blocks: Arc::new(blocks), biomes: Arc::new(vec![[0; 64]; crate::reach::section_count()]), heights });
        }
        let mut region = crate::feature::Region::new((0, 0), chunks, 0, flags);
        assert_eq!(world.decorator().place_one("glow_lichen", &mut region, 1234, (1, 60, 0)), Some(true));
        assert!(palette.name(region.get(1, 65, 0)).starts_with("glow_lichen"), "lichen on the wall above the origin");
    }
}
