//! Underground water and lava: where seas, lakes and lava pools fill the
//! caves and where the rock between them holds them back.

use std::collections::HashMap;
use std::sync::Arc;

use crate::density::Node;
use crate::noise::Volume;
use crate::random::PositionalFactory;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fluid {
    Air,
    Water,
    Lava,
}

/// Fluid fills everything below `level`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FluidStatus {
    pub level: i32,
    pub fluid: Fluid,
}

impl FluidStatus {
    pub fn at(&self, y: i32) -> Fluid {
        if y < self.level { self.fluid } else { Fluid::Air }
    }
}

/// What the game puts in a block, as far as terrain goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fill {
    Air,
    Stone,
    Water,
    Lava,
}

/// The fluid that fills the world below sea level and (as lava) at the bottom.
#[derive(Debug, Clone, Copy)]
pub struct GlobalFluid {
    pub sea_level: i32,
    /// The sea is lava (the nether's `default_fluid`).
    pub lava_sea: bool,
}

impl GlobalFluid {
    pub fn at(&self, y: i32) -> FluidStatus {
        if y < (-54).min(self.sea_level) {
            FluidStatus { level: -54, fluid: Fluid::Lava }
        } else {
            FluidStatus { level: self.sea_level, fluid: if self.lava_sea { Fluid::Lava } else { Fluid::Water } }
        }
    }
}

/// The density functions an aquifer is made from.
pub struct AquiferConfig {
    pub barrier: Arc<Node>,
    pub floodedness: Arc<Node>,
    pub spread: Arc<Node>,
    pub lava: Arc<Node>,
    pub exclusion: Arc<Node>,
    pub surface_level: Arc<Node>,
}

/// How alike two aquifer distances must be for fluids between them to be left to flow.
const FLOWING_UPDATE_SIMILARITY: f64 = -0.76;

const WAY_BELOW_MIN_Y: i32 = -4064;
const SURFACE_OFFSETS: [(i32, i32); 13] = [(0, 0), (-2, -1), (-1, -1), (0, -1), (1, -1), (-3, 0), (-2, 0), (-1, 0), (1, 0), (-2, 1), (-1, 1), (0, 1), (1, 1)];

/// The aquifers of one chunk.
pub struct Aquifer<'a> {
    config: &'a AquiferConfig,
    random: PositionalFactory,
    global: GlobalFluid,
    skip_above_y: i32,
    surface_cache: FxMap<(i32, i32), i32>,
    /// Where each aquifer's centre is, and what it holds, by grid cell: both are
    /// fixed by the world, and every block near a cell asks for them again.
    locations: FxMap<(i32, i32, i32), (i32, i32, i32)>,
    statuses: FxMap<(i32, i32, i32), FluidStatus>,
    /// Whether the last block asked about should have its fluid ticked once the chunk is made.
    schedule: bool,
}

/// A fast hash for the small integer keys used here.
#[derive(Default, Clone, Copy)]
pub struct Fx(u64);

impl std::hash::Hasher for Fx {
    fn finish(&self) -> u64 {
        self.0
    }
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.write_u64(u64::from(b));
        }
    }
    fn write_i32(&mut self, n: i32) {
        self.write_u64(n as u32 as u64);
    }
    fn write_u64(&mut self, n: u64) {
        self.0 = (self.0.rotate_left(5) ^ n).wrapping_mul(0x517c_c1b7_2722_0a95);
    }
}

pub type FxMap<K, V> = HashMap<K, V, std::hash::BuildHasherDefault<Fx>>;

fn grid_xz(block: i32) -> i32 {
    block >> 4
}

fn from_grid_xz(grid: i32, offset: i32) -> i32 {
    (grid << 4) + offset
}

fn grid_y(block: i32) -> i32 {
    block.div_euclid(12)
}

fn from_grid_y(grid: i32, offset: i32) -> i32 {
    grid * 12 + offset
}

fn similarity(d1: i32, d2: i32) -> f64 {
    1.0 - f64::from(d2 - d1) / 25.0
}

fn inverse_lerp(value: f64, min: f64, max: f64) -> f64 {
    (value - min) / (max - min)
}

fn lerp(alpha: f64, a: f64, b: f64) -> f64 {
    a + alpha * (b - a)
}

fn clamped_lerp(factor: f64, min: f64, max: f64) -> f64 {
    if factor < 0.0 {
        min
    } else if factor > 1.0 {
        max
    } else {
        lerp(factor, min, max)
    }
}

fn map(value: f64, from_min: f64, from_max: f64, to_min: f64, to_max: f64) -> f64 {
    lerp(inverse_lerp(value, from_min, from_max), to_min, to_max)
}

impl<'a> Aquifer<'a> {
    /// `Aquifer.createDisabled`: only the world's sea, everywhere (the nether).
    pub fn disabled(config: &'a AquiferConfig, global: GlobalFluid) -> Self {
        Self { config, random: crate::random::Random::from_world_seed(0).fork_positional(), global, skip_above_y: i32::MIN, surface_cache: FxMap::default(), locations: FxMap::default(), statuses: FxMap::default(), schedule: false }
    }

    pub fn new(config: &'a AquiferConfig, random: PositionalFactory, global: GlobalFluid, volume: &Volume) -> Self {
        let mut aquifer = Self { config, random, global, skip_above_y: 0, surface_cache: FxMap::default(), locations: FxMap::default(), statuses: FxMap::default(), schedule: false };
        let min_grid_x = grid_xz(volume.min[0] - 5);
        let max_grid_x = grid_xz(volume.max_block(0) - 5) + 1;
        let min_grid_z = grid_xz(volume.min[2] - 5);
        let max_grid_z = grid_xz(volume.max_block(2) - 5) + 1;
        let max_surface = aquifer.max_surface_level(from_grid_xz(min_grid_x, 0), from_grid_xz(min_grid_z, 0), from_grid_xz(max_grid_x, 9), from_grid_xz(max_grid_z, 9));
        let skip_grid_y = grid_y(max_surface + 8 + 12) + 1;
        aquifer.skip_above_y = from_grid_y(skip_grid_y, 11) - 1;
        aquifer
    }

    /// Works out the surface level over a block of columns in one go, as the
    /// game does when it sets up a chunk, and remembers each value.
    fn max_surface_level(&mut self, min_x: i32, min_z: i32, max_x: i32, max_z: i32) -> i32 {
        let (min_qx, max_qx, min_qz, max_qz) = (min_x >> 2, max_x >> 2, min_z >> 2, max_z >> 2);
        let volume = Volume::new([max_qx - min_qx + 1, 1, max_qz - min_qz + 1], [min_qx * 4, 0, min_qz * 4], [4, 1, 4]);
        let values = self.config.surface_level.sample_volume(&volume);
        let mut max_y = i32::MIN;
        for z in 0..volume.size[2] {
            for x in 0..volume.size[0] {
                let level = values[volume.index(x, 0, z)].floor() as i32;
                self.surface_cache.insert((volume.block(0, x), volume.block(2, z)), level);
                max_y = max_y.max(level);
            }
        }
        max_y
    }

    fn surface_level(&mut self, x: i32, z: i32) -> i32 {
        let (qx, qz) = ((x >> 2) << 2, (z >> 2) << 2);
        if let Some(found) = self.surface_cache.get(&(qx, qz)) {
            return *found;
        }
        let level = self.config.surface_level.sample(qx, 0, qz).floor() as i32;
        self.surface_cache.insert((qx, qz), level);
        level
    }

    fn location(&mut self, gx: i32, gy: i32, gz: i32) -> (i32, i32, i32) {
        if let Some(found) = self.locations.get(&(gx, gy, gz)) {
            return *found;
        }
        let found = self.make_location(gx, gy, gz);
        self.locations.insert((gx, gy, gz), found);
        found
    }

    fn make_location(&self, gx: i32, gy: i32, gz: i32) -> (i32, i32, i32) {
        let mut random = self.random.at(gx, gy, gz);
        let x = from_grid_xz(gx, random.next_int_bounded(10));
        let y = from_grid_y(gy, random.next_int_bounded(9));
        let z = from_grid_xz(gz, random.next_int_bounded(10));
        (x, y, z)
    }

    /// What block this is, given its density: `None` means the usual rock.
    /// Whether the fluid just returned by [`compute_substance`](Self::compute_substance)
    /// sits where two aquifers meet, so it may need to flow once the chunk exists.
    pub fn should_schedule(&self) -> bool {
        self.schedule
    }

    pub fn compute_substance(&mut self, x: i32, y: i32, z: i32, density: f64) -> Option<Fill> {
        self.schedule = false;
        if density > 0.0 {
            return None;
        }
        let global = self.global.at(y);
        let fill_of = |fluid: Fluid| match fluid {
            Fluid::Air => Fill::Air,
            Fluid::Water => Fill::Water,
            Fluid::Lava => Fill::Lava,
        };
        if y > self.skip_above_y {
            return Some(fill_of(global.at(y)));
        }
        if global.at(y) == Fluid::Lava {
            return Some(Fill::Lava);
        }
        let (ax, ay, az) = (grid_xz(x - 5), grid_y(y + 1), grid_xz(z - 5));
        // The four aquifer centres nearest to this block, nearest first.
        let mut best = [(i32::MAX, (0, 0, 0)); 4];
        for dx in 0..=1 {
            for dy in -1..=1 {
                for dz in 0..=1 {
                    let location = self.location(ax + dx, ay + dy, az + dz);
                    let d = (location.0 - x).pow(2) + (location.1 - y).pow(2) + (location.2 - z).pow(2);
                    if best[0].0 >= d {
                        best = [(d, location), best[0], best[1], best[2]];
                    } else if best[1].0 >= d {
                        best = [best[0], (d, location), best[1], best[2]];
                    } else if best[2].0 >= d {
                        best = [best[0], best[1], (d, location), best[2]];
                    } else if best[3].0 >= d {
                        best[3] = (d, location);
                    }
                }
            }
        }
        let status1 = self.status_at(best[0].1);
        let similarity12 = similarity(best[0].0, best[1].0);
        let fluid_here = status1.at(y);
        if similarity12 <= 0.0 {
            self.schedule = similarity12 >= FLOWING_UPDATE_SIMILARITY && status1 != self.status_at(best[1].1);
            return Some(fill_of(fluid_here));
        }
        if fluid_here == Fluid::Water && self.global.at(y - 1).at(y - 1) == Fluid::Lava {
            self.schedule = true;
            return Some(fill_of(fluid_here));
        }
        let mut barrier_noise = f64::NAN;
        let status2 = self.status_at(best[1].1);
        let barrier12 = similarity12 * self.pressure(x, y, z, &mut barrier_noise, status1, status2);
        if density + barrier12 > 0.0 {
            return None;
        }
        let status3 = self.status_at(best[2].1);
        let similarity13 = similarity(best[0].0, best[2].0);
        if similarity13 > 0.0 {
            let barrier13 = similarity12 * similarity13 * self.pressure(x, y, z, &mut barrier_noise, status1, status3);
            if density + barrier13 > 0.0 {
                return None;
            }
        }
        let similarity23 = similarity(best[1].0, best[2].0);
        if similarity23 > 0.0 {
            let barrier23 = similarity12 * similarity23 * self.pressure(x, y, z, &mut barrier_noise, status2, status3);
            if density + barrier23 > 0.0 {
                return None;
            }
        }
        let may_flow12 = status1 != status2;
        let may_flow23 = similarity23 >= FLOWING_UPDATE_SIMILARITY && status2 != status3;
        let may_flow13 = similarity13 >= FLOWING_UPDATE_SIMILARITY && status1 != status3;
        self.schedule = if may_flow12 || may_flow23 || may_flow13 {
            true
        } else {
            similarity13 >= FLOWING_UPDATE_SIMILARITY && similarity(best[0].0, best[3].0) >= FLOWING_UPDATE_SIMILARITY && status1 != self.status_at(best[3].1)
        };
        Some(fill_of(fluid_here))
    }

    fn pressure(&self, x: i32, y: i32, z: i32, barrier_noise: &mut f64, a: FluidStatus, b: FluidStatus) -> f64 {
        let (type_a, type_b) = (a.at(y), b.at(y));
        if (type_a == Fluid::Lava && type_b == Fluid::Water) || (type_a == Fluid::Water && type_b == Fluid::Lava) {
            return 2.0;
        }
        let level_difference = (a.level - b.level).abs();
        if level_difference == 0 {
            return 0.0;
        }
        let average = 0.5 * f64::from(a.level + b.level);
        let above_average = f64::from(y) + 0.5 - average;
        let base = f64::from(level_difference) / 2.0;
        let edge_distance = base - above_average.abs();
        let gradient = if above_average > 0.0 {
            let center = 0.0 + edge_distance;
            if center > 0.0 { center / 1.5 } else { center / 2.5 }
        } else {
            let center = 3.0 + edge_distance;
            if center > 0.0 { center / 3.0 } else { center / 10.0 }
        };
        let noise = if !(-2.0..=2.0).contains(&gradient) {
            0.0
        } else if barrier_noise.is_nan() {
            *barrier_noise = f64::from(self.config.barrier.sample(x, y, z));
            *barrier_noise
        } else {
            *barrier_noise
        };
        2.0 * (noise + gradient)
    }

    fn status_at(&mut self, at: (i32, i32, i32)) -> FluidStatus {
        if let Some(found) = self.statuses.get(&at) {
            return *found;
        }
        let found = self.make_status(at);
        self.statuses.insert(at, found);
        found
    }

    fn make_status(&mut self, (x, y, z): (i32, i32, i32)) -> FluidStatus {
        let global = self.global.at(y);
        let mut lowest_surface = i32::MAX;
        let (top, bottom) = (y + 12, y - 12);
        let mut center_under_global_fluid = false;
        for (ox, oz) in SURFACE_OFFSETS {
            let (sx, sz) = (x + (ox << 4), z + (oz << 4));
            let surface = self.surface_level(sx, sz);
            let adjusted = surface + 8;
            let start = ox == 0 && oz == 0;
            if start && bottom > adjusted {
                return global;
            }
            let pokes_above = top > adjusted;
            if pokes_above || start {
                let at_surface = self.global.at(adjusted);
                if at_surface.at(adjusted) != Fluid::Air {
                    if start {
                        center_under_global_fluid = true;
                    }
                    if pokes_above {
                        return at_surface;
                    }
                }
            }
            lowest_surface = lowest_surface.min(surface);
        }
        let level = self.fluid_surface_level(x, y, z, global, lowest_surface, center_under_global_fluid);
        FluidStatus { level, fluid: self.fluid_type(x, y, z, global, level) }
    }

    fn fluid_surface_level(&self, x: i32, y: i32, z: i32, global: FluidStatus, lowest_surface: i32, center_under_global_fluid: bool) -> i32 {
        let (partially, fully) = if f64::from(self.config.exclusion.sample(x, y, z)) > 0.0 {
            (-1.0, -1.0)
        } else {
            let below_surface = lowest_surface + 8 - y;
            let factor = if center_under_global_fluid { clamped_lerp(inverse_lerp(f64::from(below_surface), 0.0, 64.0), 1.0, 0.0) } else { 0.0 };
            let value = f64::from(self.config.floodedness.sample(x, y, z)).clamp(-1.0, 1.0);
            let fully_threshold = map(factor, 1.0, 0.0, -0.3, 0.8);
            let partially_threshold = map(factor, 1.0, 0.0, -0.8, 0.4);
            (value - partially_threshold, value - fully_threshold)
        };
        if fully > 0.0 {
            global.level
        } else if partially > 0.0 {
            self.randomized_level(x, y, z, lowest_surface)
        } else {
            WAY_BELOW_MIN_Y
        }
    }

    fn randomized_level(&self, x: i32, y: i32, z: i32, lowest_surface: i32) -> i32 {
        let (cell_x, cell_y, cell_z) = (x.div_euclid(16), y.div_euclid(40), z.div_euclid(16));
        let middle = cell_y * 40 + 20;
        let spread = f64::from(self.config.spread.sample(cell_x, cell_y, cell_z) * 10.0_f32);
        let quantized = (spread / 3.0).floor() as i32 * 3;
        lowest_surface.min(middle + quantized)
    }

    fn fluid_type(&self, x: i32, y: i32, z: i32, global: FluidStatus, level: i32) -> Fluid {
        if level <= -10 && level != WAY_BELOW_MIN_Y && global.fluid != Fluid::Lava {
            let lava = f64::from(self.config.lava.sample(x.div_euclid(64), y.div_euclid(40), z.div_euclid(64)));
            if lava.abs() > 0.3 {
                return Fluid::Lava;
            }
        }
        global.fluid
    }
}
