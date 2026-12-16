//! Moss: patches of moss on the ground (and the plants on them), the pale
//! moss carpet that climbs the walls beside it, and what hangs from pale oaks.

use std::collections::{HashMap, HashSet};

use serde_json::Value;

use super::{Ctx, IntProvider, Region, SimpleBlock, StateSource, Wg, bare};
use crate::density::Data;
use crate::surface::{AIR, Palette};

type Pos = (i32, i32, i32);

/// The four sides a carpet can climb, in the game's order: north, east, south, west.
const SIDES: [(i32, i32); 4] = [(0, -1), (1, 0), (0, 1), (-1, 0)];
const HEIGHTS: [&str; 3] = ["none", "low", "tall"];

/// Every state of the pale moss carpet: whether it has its flat bottom, and
/// how far up each side it goes (0 none, 1 low, 2 tall).
#[derive(Debug)]
pub(super) struct Carpet {
    by_shape: HashMap<(bool, [u8; 4]), u16>,
    by_state: HashMap<u16, (bool, [u8; 4])>,
}

impl Carpet {
    pub(super) fn register(palette: &mut Palette) -> Self {
        let (mut by_shape, mut by_state) = (HashMap::new(), HashMap::new());
        for bottom in [true, false] {
            for code in 0..81u32 {
                let sides = [(code % 3) as u8, (code / 3 % 3) as u8, (code / 9 % 3) as u8, (code / 27) as u8];
                // North, east, south, west; the palette names properties in alphabetical order.
                let id = palette.id(&format!("pale_moss_carpet[bottom={bottom},east={},north={},south={},west={}]", HEIGHTS[usize::from(sides[1])], HEIGHTS[usize::from(sides[0])], HEIGHTS[usize::from(sides[2])], HEIGHTS[usize::from(sides[3])]));
                by_shape.insert((bottom, sides), id);
                by_state.insert(id, (bottom, sides));
            }
        }
        Self { by_shape, by_state }
    }

    fn shape(&self, id: u16) -> Option<(bool, [u8; 4])> {
        self.by_state.get(&id).copied()
    }

    fn state(&self, shape: (bool, [u8; 4])) -> u16 {
        self.by_shape[&shape]
    }

    /// `MossyCarpetBlock.getUpdatedState`: the sides follow the walls around.
    fn updated(&self, shape: (bool, [u8; 4]), region: &Region, ctx: &Ctx, pos: Pos, create_sides: bool) -> (bool, [u8; 4]) {
        let create_sides = create_sides || shape.0;
        let mut out = shape;
        for (i, (dx, dz)) in SIDES.iter().enumerate() {
            let wall = ctx.full_collision(region.get(pos.0 + dx, pos.1, pos.2 + dz));
            let mut side = if wall { if create_sides { 1 } else { shape.1[i] } } else { 0 };
            if side == 1 {
                if let Some((above_bottom, above_sides)) = self.shape(region.get(pos.0, pos.1 + 1, pos.2)) {
                    if above_sides[i] != 0 && !above_bottom {
                        side = 2;
                    }
                }
                if !shape.0 {
                    if let Some((_, below_sides)) = self.shape(region.get(pos.0, pos.1 - 1, pos.2)) {
                        if below_sides[i] == 0 {
                            side = 0;
                        }
                    }
                }
            }
            out.1[i] = side;
        }
        out
    }

    /// `createTopperWithSideChance`: the bottomless piece that climbs on above a carpet.
    fn topper(&self, region: &Region, ctx: &Ctx, pos: Pos, mut keep: impl FnMut() -> bool) -> Option<u16> {
        let above = (pos.0, pos.1 + 1, pos.2);
        let previous = region.get(above.0, above.1, above.2);
        match self.shape(previous) {
            Some((true, _)) => return None,
            None if previous != AIR && !ctx.replaceable.contains(ctx.name(previous)) => return None,
            _ => {}
        }
        let mut shape = self.updated((false, [0; 4]), region, ctx, above, true);
        for side in &mut shape.1 {
            if *side != 0 && !keep() {
                *side = 0;
            }
        }
        let state = self.state(shape);
        (shape.1.iter().any(|s| *s != 0) && state != previous).then_some(state)
    }

    /// `MossyCarpetBlock.placeAt`, which asks the world's own random (not the feature's) which sides climb.
    pub(super) fn place(&self, region: &mut Region, ctx: &Ctx, pos: Pos) {
        let adjusted = self.updated((true, [0; 4]), region, ctx, pos, true);
        region.set(pos.0, pos.1, pos.2, self.state(adjusted));
        let topper = {
            let mut random = region.take_level_random(ctx);
            let found = self.topper(region, ctx, pos, || random.next_boolean());
            region.put_level_random(random);
            found
        };
        if let Some(topper) = topper {
            region.set(pos.0, pos.1 + 1, pos.2, topper);
            let again = self.updated(adjusted, region, ctx, pos, true);
            region.set(pos.0, pos.1, pos.2, self.state(again));
        }
    }

    /// `MossyCarpetBlock.updateShape`: what a carpet becomes when something beside it changes.
    pub(super) fn reshaped(&self, state: u16, region: &Region, ctx: &Ctx, pos: Pos) -> Option<u16> {
        let shape = self.shape(state)?;
        if region.get(pos.0, pos.1 - 1, pos.2) == AIR {
            return Some(AIR);
        }
        let updated = self.updated(shape, region, ctx, pos, false);
        Some(if updated.0 || updated.1.iter().any(|s| *s != 0) { self.state(updated) } else { AIR })
    }
}

/// A patch of ground changed to something else (moss), with plants on some of it.
pub(super) struct Patch {
    replaceable: HashSet<String>,
    ground: StateSource,
    vegetation: SimpleBlock,
    ceiling: bool,
    depth: IntProvider,
    extra_bottom: f32,
    vertical_range: i32,
    vegetation_chance: f32,
    xz_radius: IntProvider,
    extra_edge: f32,
}

impl std::fmt::Debug for Patch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Patch")
    }
}

pub(super) fn parse_patch(data: &Data, config: &Value, palette: &mut Palette) -> Option<Patch> {
    let mut replaceable = HashSet::new();
    super::tag_members(data, bare(config["replaceable"].as_str()?.trim_start_matches('#')), &mut replaceable);
    // The plants: a feature with no placement rules of its own, which must be a single block.
    let inner = &config["vegetation_feature"];
    if inner["placement"].as_array().is_some_and(|p| !p.is_empty()) {
        return None;
    }
    let feature = match &inner["feature"] {
        Value::String(name) => data.configured_feature(name)?.clone(),
        other => other.clone(),
    };
    if super::type_of(&feature) != "simple_block" {
        return None;
    }
    Some(Patch {
        replaceable,
        ground: StateSource::parse(data, &config["ground_state"], palette)?,
        vegetation: super::parse_simple_block(data, &feature, palette)?,
        ceiling: match config["surface"].as_str()? {
            "floor" => false,
            "ceiling" => true,
            _ => return None,
        },
        depth: IntProvider::parse(&config["depth"])?,
        extra_bottom: config["extra_bottom_block_chance"].as_f64()? as f32,
        vertical_range: config["vertical_range"].as_i64()? as i32,
        vegetation_chance: config["vegetation_chance"].as_f64()? as f32,
        xz_radius: IntProvider::parse(&config["xz_radius"])?,
        extra_edge: config["extra_edge_column_chance"].as_f64()? as f32,
    })
}

/// The game's `VegetationPatchFeature`.
pub(super) fn place_patch(patch: &Patch, region: &mut Region, random: &mut Wg, origin: Pos, ctx: &Ctx) -> bool {
    let x_radius = patch.xz_radius.sample(random) + 1;
    let z_radius = patch.xz_radius.sample(random) + 1;
    // Towards the surface the patch lies on, and away from it.
    let inwards = if patch.ceiling { 1 } else { -1 };
    let mut surface = super::tree::JavaSet::default();
    for dx in -x_radius..=x_radius {
        let x_edge = dx == -x_radius || dx == x_radius;
        for dz in -z_radius..=z_radius {
            let z_edge = dz == -z_radius || dz == z_radius;
            let (edge, corner) = (x_edge || z_edge, x_edge && z_edge);
            if corner || (edge && (patch.extra_edge == 0.0 || random.next_float() > patch.extra_edge)) {
                continue;
            }
            let (x, z) = (origin.0 + dx, origin.2 + dz);
            let mut y = origin.1;
            let mut moved = 0;
            while region.get(x, y, z) == AIR && moved < patch.vertical_range {
                y += inwards;
                moved += 1;
            }
            moved = 0;
            while region.get(x, y, z) != AIR && moved < patch.vertical_range {
                y -= inwards;
                moved += 1;
            }
            let mut below = (x, y + inwards, z);
            if region.get(x, y, z) != AIR || !ctx.sturdy(region.get(below.0, below.1, below.2)) {
                continue;
            }
            let depth = patch.depth.sample(random) + i32::from(patch.extra_bottom > 0.0 && random.next_float() < patch.extra_bottom);
            let ground_pos = below;
            let mut placed = true;
            for i in 0..depth {
                let state = patch.ground.get(random);
                let existing = region.get(below.0, below.1, below.2);
                if ctx.name(state) == ctx.name(existing) {
                    continue;
                }
                if !patch.replaceable.contains(ctx.name(existing)) {
                    placed = i != 0;
                    break;
                }
                region.set(below.0, below.1, below.2, state);
                below.1 += inwards;
            }
            if placed {
                surface.insert(ground_pos);
            }
        }
    }
    let spots = surface.in_order();
    for spot in &spots {
        if patch.vegetation_chance > 0.0 && random.next_float() < patch.vegetation_chance {
            super::place_simple_block(&patch.vegetation, region, random, (spot.0, spot.1 - inwards, spot.2), ctx);
        }
    }
    !spots.is_empty()
}
