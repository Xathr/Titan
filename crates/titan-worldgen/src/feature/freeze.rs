//! The game's `SnowAndFreezeFeature`: ice on water and a layer of snow on the
//! ground in the places cold enough for it.

use std::collections::HashMap;

use super::{Ctx, Heightmap, Region, base_name};
use crate::legacy_noise::{FrozenTemperature, Simplex};
use crate::surface::AIR;

const SEA_LEVEL: i32 = 63;

/// What decides how cold it is at a place.
pub(super) struct Climate {
    /// Per biome: base temperature and whether the frozen adjustment applies.
    pub temps: Vec<(f32, bool)>,
    pub noise: Simplex,
    pub frozen: FrozenTemperature,
}

/// The blocks the feature makes.
pub(super) struct Blocks {
    pub ice: u16,
    pub snow: u16,
    /// A block that can carry snow, with its snowy twin.
    pub snowy: HashMap<u16, u16>,
}

impl Climate {
    fn temperature(&self, biome: u16, x: i32, y: i32, z: i32) -> f32 {
        let Some(&(base, frozen)) = self.temps.get(usize::from(biome)) else { return 0.8 };
        let adjusted = if frozen { self.frozen.modify(x, z, base) } else { base };
        let snow_level = SEA_LEVEL + 17;
        if y > snow_level {
            let v = self.noise.get_2d(f64::from(x as f32 / 8.0), f64::from(z as f32 / 8.0)) * 8.0_f32;
            return adjusted - (v + y as f32 - snow_level as f32) * 0.05_f32 / 40.0_f32;
        }
        adjusted
    }
}

/// Whether snow can lie on top of the block (a full top face, and not ice).
fn carries_snow(ctx: &Ctx, id: u16) -> bool {
    let name = base_name(ctx.name(id));
    if matches!(name, "ice" | "packed_ice" | "barrier") {
        return false;
    }
    name.ends_with("leaves") || super::tree::solid_render(ctx, id)
}

pub(super) fn place(region: &mut Region, origin: (i32, i32, i32), ctx: &Ctx) -> bool {
    let (climate, blocks) = (&ctx.climate, &ctx.freeze_blocks);
    for dx in 0..16 {
        for dz in 0..16 {
            let (x, z) = (origin.0 + dx, origin.2 + dz);
            let y = region.height(Heightmap::MotionBlocking, x, z);
            let biome = region.biome_at(x, y, z);
            let below = region.get(x, y - 1, z);
            // Water with nothing on it freezes.
            if ctx.name(below) == "water" && climate.temperature(biome, x, y - 1, z) < 0.15 {
                region.set(x, y - 1, z, blocks.ice);
            }
            if climate.temperature(biome, x, y, z) >= 0.15 {
                continue;
            }
            let here = region.get(x, y, z);
            let current = ctx.name(here);
            if !(here == AIR || current == "snow") {
                continue;
            }
            let support = region.get(x, y - 1, z);
            if !carries_snow(ctx, support) {
                continue;
            }
            region.set(x, y, z, blocks.snow);
            if let Some(&twin) = blocks.snowy.get(&support) {
                region.set(x, y - 1, z, twin);
            }
        }
    }
    true
}
