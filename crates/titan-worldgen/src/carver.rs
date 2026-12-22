//! Caves and canyons: the tunnels the game digs out of a finished chunk.
//!
//! Every chunk within eight chunks of the one being built may start a
//! cave, an extra deep cave or a canyon, each seeded by that chunk's place and
//! the world seed. Only what reaches into the chunk at hand is dug. Which carvers
//! a chunk starts, and their settings, come from its biome's list in the game's data
//! or a data pack's.
//!
//! The game's arithmetic is mostly 32-bit floats and a sine table; the order of
//! every random call matters, so the code follows the game's order exactly.

use crate::density::Data;
use crate::feature::{HeightProvider, IntProvider};
use crate::random::LegacyRandom;
use serde_json::Value;
use std::sync::LazyLock;

/// The lowest y blocks are dug at (the layer above the bottom of the world).
pub const MASK_MIN_Y: i32 = -63;
/// The highest y blocks are dug at: the top seven layers stay untouched.
pub const MASK_MAX_Y: i32 = 312;
const MASK_HEIGHT: usize = (MASK_MAX_Y - MASK_MIN_Y + 1) as usize;
/// How far, in chunks, a carver's tunnel can reach.
const RANGE: i32 = 4;

/// The game's table for sine and cosine, in 32-bit floats.
static SIN: LazyLock<Vec<f32>> = LazyLock::new(|| {
    let mut table: Vec<f32> = (0..65536).map(|i| (f64::from(i) / 10430.378350470453).sin() as f32).collect();
    // 26.4 makes the four quarter turns exact.
    table[0] = 0.0;
    table[16384] = 1.0;
    table[32768] = 0.0;
    table[49152] = -1.0;
    table
});

/// The game's table-based sine (26.4 rounds to the nearest entry and is odd).
pub(crate) fn sin(x: f64) -> f32 {
    if x >= 0.0 {
        SIN[(((x * 10430.378350470453 + 0.5) as i64) & 0xFFFF) as usize]
    } else {
        -SIN[(((-x * 10430.378350470453 + 0.5) as i64) & 0xFFFF) as usize]
    }
}

pub(crate) fn cos(x: f64) -> f32 {
    if x >= 0.0 {
        SIN[(((x * 10430.378350470453 + 16384.0 + 0.5) as i64) & 0xFFFF) as usize]
    } else {
        SIN[(((-x * 10430.378350470453 + 16384.0 + 0.5) as i64) & 0xFFFF) as usize]
    }
}

const PI: f32 = std::f32::consts::PI;
const TWO_PI: f32 = PI * 2.0;
const HALF_PI: f32 = 1.570_796_4;

/// The blocks a chunk's carvers dug: one flag per block.
pub struct Mask {
    bits: Vec<bool>,
    any: bool,
}

impl Mask {
    fn new() -> Self {
        Self { bits: vec![false; 256 * MASK_HEIGHT], any: false }
    }

    fn index(x: i32, y: i32, z: i32) -> usize {
        (z as usize + ((x as usize) << 4)) * MASK_HEIGHT + (y - MASK_MIN_Y) as usize
    }

    fn set(&mut self, x: i32, y: i32, z: i32) {
        self.bits[Self::index(x, y, z)] = true;
        self.any = true;
    }

    pub fn is_empty(&self) -> bool {
        !self.any
    }

    /// Every dug stretch of a column, as `(x, z, lowest y, highest y)`, in the
    /// order the game applies them: column by column, bottom stretch first.
    pub fn runs(&self) -> Vec<(i32, i32, i32, i32)> {
        let mut runs = Vec::new();
        for x in 0..16 {
            for z in 0..16 {
                let base = Self::index(x, MASK_MIN_Y, z);
                let column = &self.bits[base..base + MASK_HEIGHT];
                let mut i = 0;
                while i < MASK_HEIGHT {
                    if !column[i] {
                        i += 1;
                        continue;
                    }
                    let start = i;
                    while i < MASK_HEIGHT && column[i] {
                        i += 1;
                    }
                    runs.push((x, z, MASK_MIN_Y + start as i32, MASK_MIN_Y + i as i32 - 1));
                }
            }
        }
        runs
    }
}

/// The game's random source for world generation.
struct Rng(LegacyRandom, Option<f64>);

impl crate::random::Rng for Rng {
    fn next_double(&mut self) -> f64 {
        self.0.next_double()
    }
    fn next_int_bounded(&mut self, bound: i32) -> i32 {
        if bound <= 0 { 0 } else { self.0.next_int_bounded(bound) }
    }
    fn next_gaussian(&mut self) -> f64 {
        if let Some(kept) = self.1.take() {
            return kept;
        }
        let (a, b) = self.gaussian_pair();
        self.1 = Some(b);
        a
    }
}

impl Rng {
    fn next_float(&mut self) -> f32 {
        self.0.next_float()
    }
    fn next_int(&mut self, bound: i32) -> i32 {
        self.0.next_int_bounded(bound)
    }
    fn next_long(&mut self) -> i64 {
        self.0.next_long()
    }
    /// A float between `min` and `max` (exclusive) the way the game picks one.
    fn between(&mut self, min: f32, max: f32) -> f32 {
        self.next_float() * (max - min) + min
    }
    /// A trapezoid-shaped float: `min + a * plateau_end + b * plateau_start`.
    fn trapezoid(&mut self, min: f32, max: f32, plateau: f32) -> f32 {
        let range = max - min;
        let plateau_start = (range - plateau) / 2.0;
        let plateau_end = range - plateau_start;
        let a = self.next_float() * plateau_end;
        let b = self.next_float() * plateau_start;
        min + a + b
    }
}

/// The skipped part of an ellipsoid: which blocks inside it stay as they are.
trait Skip {
    fn skip(&self, xd: f64, yd: f64, zd: f64, y: i32) -> bool;
}

struct CaveSkip {
    floor_level: f64,
}

impl Skip for CaveSkip {
    fn skip(&self, xd: f64, yd: f64, zd: f64, _y: i32) -> bool {
        if yd <= self.floor_level {
            return true;
        }
        xd * xd + yd * yd + zd * zd >= 1.0
    }
}

struct CanyonSkip<'a> {
    width: &'a [f32],
    bottom: i32,
}

impl Skip for CanyonSkip<'_> {
    fn skip(&self, xd: f64, yd: f64, zd: f64, y: i32) -> bool {
        let index = (y - self.bottom) as usize;
        (xd * xd + zd * zd) * f64::from(self.width[index - 1]) + yd * yd / 6.0 >= 1.0
    }
}

struct Target<'a> {
    chunk_x: i32,
    chunk_z: i32,
    mask: &'a mut Mask,
    /// The lowest and highest y it digs at.
    min_y: i32,
    max_y: i32,
}

impl Target<'_> {
    fn can_reach(&self, x: f64, z: f64, step: i32, total: i32, thickness: f32) -> bool {
        let xd = x - f64::from(self.chunk_x * 16 + 8);
        let zd = z - f64::from(self.chunk_z * 16 + 8);
        let remaining = f64::from(total - step);
        let reach = f64::from(thickness + 2.0 + 16.0);
        xd * xd + zd * zd - remaining * remaining <= reach * reach
    }

    #[allow(clippy::too_many_arguments)]
    fn ellipsoid(&mut self, x: f64, y: f64, z: f64, horizontal: f64, vertical: f64, skip: &dyn Skip) {
        let center_x = f64::from(self.chunk_x * 16 + 8);
        let center_z = f64::from(self.chunk_z * 16 + 8);
        let max_delta = 16.0 + horizontal * 2.0;
        if (x - center_x).abs() > max_delta || (z - center_z).abs() > max_delta {
            return;
        }
        let (min_block_x, min_block_z) = (self.chunk_x * 16, self.chunk_z * 16);
        let min_xi = ((x - horizontal).floor() as i32 - min_block_x - 1).max(0);
        let max_xi = ((x + horizontal).floor() as i32 - min_block_x).min(15);
        let min_y = ((y - vertical).floor() as i32 - 1).max(self.min_y);
        let max_y = ((y + vertical).floor() as i32 + 1).min(self.max_y);
        let min_zi = ((z - horizontal).floor() as i32 - min_block_z - 1).max(0);
        let max_zi = ((z + horizontal).floor() as i32 - min_block_z).min(15);
        for xi in min_xi..=max_xi {
            let xd = (f64::from(min_block_x + xi) + 0.5 - x) / horizontal;
            for zi in min_zi..=max_zi {
                let zd = (f64::from(min_block_z + zi) + 0.5 - z) / horizontal;
                if xd * xd + zd * zd >= 1.0 {
                    continue;
                }
                for world_y in ((min_y + 1)..=max_y).rev() {
                    let yd = (f64::from(world_y) - 0.5 - y) / vertical;
                    if skip.skip(xd, yd, zd, world_y) {
                        continue;
                    }
                    self.mask.set(xi, world_y, zi);
                }
            }
        }
    }
}

/// A float the carver's settings give (`FloatProvider`).
#[derive(Clone, Copy)]
enum Float {
    Fixed(f32),
    Between(f32, f32),
    /// Lowest, highest, plateau.
    Trapezoid(f32, f32, f32),
    /// Mean, deviation, lowest, highest.
    Normal(f32, f32, f32, f32),
}

impl Float {
    fn sample(self, random: &mut Rng) -> f32 {
        match self {
            Float::Fixed(v) => v,
            Float::Between(min, max) => random.between(min, max),
            Float::Trapezoid(min, max, plateau) => random.trapezoid(min, max, plateau),
            Float::Normal(mean, deviation, min, max) => (mean + crate::random::Rng::next_gaussian(random) as f32 * deviation).max(min).min(max),
        }
    }

    fn parse(v: &Value) -> Option<Self> {
        if let Some(n) = v.as_f64() {
            return Some(Float::Fixed(n as f32));
        }
        let number = |key: &str| v[key].as_f64().map(|n| n as f32);
        let kind = v["type"].as_str()?;
        Some(match kind.strip_prefix("minecraft:").unwrap_or(kind) {
            "constant" => Float::Fixed(number("value")?),
            "uniform" => Float::Between(number("min_inclusive")?, number("max_exclusive")?),
            "trapezoid" => Float::Trapezoid(number("min")?, number("max")?, number("plateau")?),
            "clamped_normal" => Float::Normal(number("mean")?, number("deviation")?, number("min")?, number("max")?),
            _ => return None,
        })
    }
}

/// A cave carver (`CaveWorldCarver`) and its settings.
struct Cave {
    count: IntProvider,
    y: HeightProvider,
    horizontal: Float,
    vertical: Float,
    start_vertical: Float,
    floor: Float,
    room_vertical: Float,
    thickness: Float,
    weird_thickness: bool,
}

/// A canyon carver (`CanyonWorldCarver`) and its settings.
struct Canyon {
    y: HeightProvider,
    vertical_rotation: Float,
    distance: Float,
    thickness: Float,
    width_smoothness: i32,
    horizontal: Float,
    vertical_default: f32,
    vertical_center: f32,
    y_scale: Float,
}

enum Shape {
    Cave(Cave),
    Canyon(Canyon),
}

struct Carver {
    /// How often a chunk starts one.
    probability: f32,
    shape: Shape,
}

impl Carver {
    fn parse(v: &Value) -> Option<Self> {
        let float = |key: &str| Float::parse(&v[key]);
        let kind = v["type"].as_str()?;
        let y = HeightProvider::parse(&v["y"])?;
        let shape = match kind.strip_prefix("minecraft:").unwrap_or(kind) {
            "cave" => Shape::Cave(Cave {
                count: IntProvider::parse(&v["count"])?,
                y,
                horizontal: float("horizontal_radius_multiplier")?,
                vertical: float("vertical_radius_multiplier")?,
                start_vertical: if v.get("start_vertical_radius_multiplier").is_some() { float("start_vertical_radius_multiplier")? } else { Float::Fixed(1.0) },
                floor: float("floor_level")?,
                room_vertical: float("room_vertical_radius_multiplier")?,
                thickness: float("thickness")?,
                weird_thickness: v["weird_thickness_bias"] == true,
            }),
            "canyon" => {
                let shape = &v["shape"];
                Shape::Canyon(Canyon {
                    y,
                    vertical_rotation: float("vertical_rotation")?,
                    distance: Float::parse(&shape["distance_factor"])?,
                    thickness: Float::parse(&shape["thickness"])?,
                    width_smoothness: shape["width_smoothness"].as_i64()?.max(1) as i32,
                    horizontal: Float::parse(&shape["horizontal_radius_factor"])?,
                    vertical_default: shape["vertical_radius_default_factor"].as_f64()? as f32,
                    vertical_center: shape["vertical_radius_center_factor"].as_f64()? as f32,
                    y_scale: Float::parse(&shape["y_scale"])?,
                })
            }
            _ => return None,
        };
        Some(Self { probability: v["probability"].as_f64()? as f32, shape })
    }
}

/// The carvers of a world: which each of its biomes has, in order.
pub struct Carvers {
    all: Vec<Option<Carver>>,
    /// By biome, as places in `all`.
    lists: Vec<Vec<usize>>,
    /// The generator's lowest layer, and how many it has.
    range: (i32, i32),
}

impl Carvers {
    /// The carvers of these biomes, for a generator with these layers.
    pub fn new(data: &Data, biomes: &[String], range: (i32, i32), sea_level: i32) -> Self {
        let mut names: Vec<String> = Vec::new();
        let mut all = Vec::new();
        let lists = biomes
            .iter()
            .map(|biome| {
                data.biome_carvers(biome)
                    .into_iter()
                    .map(|entry| {
                        // By name, or written out in the biome.
                        let key = entry.as_str().map_or_else(|| entry.to_string(), str::to_owned);
                        names.iter().position(|n| *n == key).unwrap_or_else(|| {
                            let json = entry.as_str().map_or(Some(&entry), |name| data.carver(name));
                            let made = crate::feature::within((range.0, range.0 + range.1 - 1), sea_level, || Carver::parse(json?));
                            if made.is_none() {
                                crate::packs::fault(format!("the carver {} is not there, or has a part that is not known", crate::packs::short(&entry)));
                            }
                            names.push(key);
                            all.push(made);
                            all.len() - 1
                        })
                    })
                    .collect()
            })
            .collect();
        Self { all, lists, range }
    }

    pub fn is_empty(&self) -> bool {
        self.lists.iter().all(Vec::is_empty)
    }

    /// Digs the caves and canyons that reach chunk `(chunk_x, chunk_z)`. `biome_of` gives the
    /// biome a chunk's own carvers go by; it is asked only where the biomes differ in them.
    pub fn carve(&self, seed: i64, chunk_x: i32, chunk_z: i32, biome_of: &dyn Fn(i32, i32) -> u16) -> Mask {
        let mut mask = Mask::new();
        let Some(first) = self.lists.first() else { return mask };
        let alike = self.lists.iter().all(|l| l == first);
        let mut random = Rng(LegacyRandom::new(0), None);
        let (bottom, depth) = self.range;
        // The layer at the bottom and the seven at the top stay untouched.
        let (min_y, max_y) = ((bottom + 1).max(MASK_MIN_Y), (bottom + depth - 8).min(MASK_MAX_Y));
        let mut target = Target { chunk_x, chunk_z, mask: &mut mask, min_y, max_y };
        for dx in -8..=8 {
            for dz in -8..=8 {
                let (source_x, source_z) = (chunk_x + dx, chunk_z + dz);
                let list = if alike { first } else { self.lists.get(usize::from(biome_of(source_x, source_z))).unwrap_or(first) };
                for (index, carver) in list.iter().enumerate() {
                    // The game's "large feature" seeding: the world seed and the
                    // source chunk's place, mixed.
                    let base = seed.wrapping_add(index as i64);
                    random.0.set_seed(base);
                    random.1 = None;
                    let x_scale = random.next_long();
                    let z_scale = random.next_long();
                    random.0.set_seed(i64::from(source_x).wrapping_mul(x_scale) ^ i64::from(source_z).wrapping_mul(z_scale) ^ base);
                    let Some(carver) = &self.all[*carver] else { continue };
                    if random.next_float() <= carver.probability {
                        match &carver.shape {
                            Shape::Cave(cave) => cave.carve(&mut random, &mut target, source_x, source_z),
                            Shape::Canyon(canyon) => canyon.carve(&mut random, &mut target, source_x, source_z, self.range),
                        }
                    }
                }
            }
        }
        mask
    }
}

impl Cave {
    fn carve(&self, random: &mut Rng, target: &mut Target<'_>, source_x: i32, source_z: i32) {
        let max_distance = (RANGE * 2 - 1) * 16;
        let count = self.count.sample(random);
        for _ in 0..count {
            let x = f64::from(source_x * 16 + random.next_int(16));
            let y = f64::from(self.y.sample(random));
            let z = f64::from(source_z * 16 + random.next_int(16));
            let horizontal_multiplier = f64::from(self.horizontal.sample(random));
            let vertical_multiplier = f64::from(self.vertical.sample(random));
            let start_vertical_multiplier = f64::from(self.start_vertical.sample(random));
            let floor_level = f64::from(self.floor.sample(random));
            let skip = CaveSkip { floor_level };
            let mut tunnels = 1;
            if random.next_int(4) == 0 {
                let y_scale = f64::from(self.room_vertical.sample(random));
                let thickness = 1.0 + random.next_float() * 6.0;
                let horizontal = 1.5 + f64::from(sin(1.570_796_370_506_286_6) * thickness);
                let vertical = horizontal * y_scale;
                target.ellipsoid(x + 1.0, y, z, horizontal, vertical, &skip);
                tunnels += random.next_int(4);
            }
            for _ in 0..tunnels {
                let horizontal_rotation = random.next_float() * TWO_PI;
                let vertical_rotation = (random.next_float() - 0.5) / 4.0;
                let thickness = {
                    let mut t = self.thickness.sample(random);
                    if self.weird_thickness && random.next_int(10) == 0 {
                        t *= random.next_float() * random.next_float() * 3.0 + 1.0;
                    }
                    t
                };
                let distance = max_distance - random.next_int(max_distance / 4);
                let seed = random.next_long();
                tunnel(
                    target,
                    &skip,
                    &TunnelShape { horizontal_multiplier, vertical_multiplier, dist: distance },
                    seed,
                    (x, y, z),
                    thickness,
                    (horizontal_rotation, vertical_rotation),
                    0,
                    start_vertical_multiplier,
                );
            }
        }
    }
}

struct TunnelShape {
    horizontal_multiplier: f64,
    vertical_multiplier: f64,
    dist: i32,
}

#[allow(clippy::too_many_arguments)]
fn tunnel(
    target: &mut Target<'_>,
    skip: &CaveSkip,
    shape: &TunnelShape,
    seed: i64,
    (mut x, mut y, mut z): (f64, f64, f64),
    thickness: f32,
    (mut horizontal_rotation, mut vertical_rotation): (f32, f32),
    step: i32,
    y_scale: f64,
) {
    let mut random = Rng(LegacyRandom::new(seed), None);
    let dist = shape.dist;
    let split_point = random.next_int(dist / 2) + dist / 4;
    let steep = random.next_int(6) == 0;
    let (mut y_rota, mut x_rota) = (0.0f32, 0.0f32);
    for current in step..dist {
        let horizontal_radius = 1.5 + f64::from(sin(f64::from(PI * current as f32 / dist as f32)) * thickness);
        let vertical_radius = horizontal_radius * y_scale;
        let cos_x = cos(f64::from(vertical_rotation));
        x += f64::from(cos(f64::from(horizontal_rotation)) * cos_x);
        y += f64::from(sin(f64::from(vertical_rotation)));
        z += f64::from(sin(f64::from(horizontal_rotation)) * cos_x);
        vertical_rotation *= if steep { 0.92 } else { 0.7 };
        vertical_rotation += x_rota * 0.1;
        horizontal_rotation += y_rota * 0.1;
        x_rota *= 0.9;
        y_rota *= 0.75;
        x_rota += (random.next_float() - random.next_float()) * random.next_float() * 2.0;
        y_rota += (random.next_float() - random.next_float()) * random.next_float() * 4.0;
        if current == split_point && thickness > 1.0 {
            let seed_a = random.next_long();
            let thickness_a = random.next_float() * 0.5 + 0.5;
            tunnel(target, skip, shape, seed_a, (x, y, z), thickness_a, (horizontal_rotation - HALF_PI, vertical_rotation / 3.0), current, 1.0);
            let seed_b = random.next_long();
            let thickness_b = random.next_float() * 0.5 + 0.5;
            tunnel(target, skip, shape, seed_b, (x, y, z), thickness_b, (horizontal_rotation + HALF_PI, vertical_rotation / 3.0), current, 1.0);
            return;
        }
        if random.next_int(4) == 0 {
            continue;
        }
        if !target.can_reach(x, z, current, dist, thickness) {
            return;
        }
        target.ellipsoid(x, y, z, horizontal_radius * shape.horizontal_multiplier, vertical_radius * shape.vertical_multiplier, skip);
    }
}

impl Canyon {
    /// One long, deep, narrow cut.
    fn carve(&self, random: &mut Rng, target: &mut Target<'_>, source_x: i32, source_z: i32, range: (i32, i32)) {
        let max_distance = (RANGE * 2 - 1) * 16;
        let x = f64::from(source_x * 16 + random.next_int(16));
        let y = f64::from(self.y.sample(random));
        let z = f64::from(source_z * 16 + random.next_int(16));
        let horizontal_rotation = random.next_float() * TWO_PI;
        let vertical_rotation = self.vertical_rotation.sample(random);
        let y_scale = f64::from(self.y_scale.sample(random));
        let thickness = self.thickness.sample(random);
        let distance = (max_distance as f32 * self.distance.sample(random)) as i32;
        let seed = random.next_long();
        canyon_cut(self, target, seed, (x, y, z), thickness, (horizontal_rotation, vertical_rotation), distance, y_scale, range);
    }
}

#[allow(clippy::too_many_arguments)]
fn canyon_cut(
    canyon: &Canyon,
    target: &mut Target<'_>,
    seed: i64,
    (mut x, mut y, mut z): (f64, f64, f64),
    thickness: f32,
    (mut horizontal_rotation, mut vertical_rotation): (f32, f32),
    distance: i32,
    y_scale: f64,
    (bottom, depth): (i32, i32),
) {
    let mut random = Rng(LegacyRandom::new(seed), None);
    // How much wider the cut is at each height: sharing a value over a few layers.
    let mut width = vec![0.0f32; depth as usize];
    let mut factor = 1.0f32;
    for (index, slot) in width.iter_mut().enumerate() {
        if index == 0 || random.next_int(canyon.width_smoothness) == 0 {
            factor = 1.0 + random.next_float() * random.next_float();
        }
        *slot = factor * factor;
    }
    let skip = CanyonSkip { width: &width, bottom };
    let (mut y_rota, mut x_rota) = (0.0f32, 0.0f32);
    for current in 0..distance {
        let mut horizontal_radius = 1.5 + f64::from(sin(f64::from(current as f32 * PI / distance as f32)) * thickness);
        let vertical_radius = horizontal_radius * y_scale;
        horizontal_radius *= f64::from(canyon.horizontal.sample(&mut random));
        let vertical_radius = {
            let multiplier = 1.0 - (0.5 - current as f32 / distance as f32).abs() * 2.0;
            let factor = canyon.vertical_default + canyon.vertical_center * multiplier;
            f64::from(factor) * vertical_radius * f64::from(random.between(0.75, 1.0))
        };
        let xc = cos(f64::from(vertical_rotation));
        let xs = sin(f64::from(vertical_rotation));
        x += f64::from(cos(f64::from(horizontal_rotation)) * xc);
        y += f64::from(xs);
        z += f64::from(sin(f64::from(horizontal_rotation)) * xc);
        vertical_rotation *= 0.7;
        vertical_rotation += x_rota * 0.05;
        horizontal_rotation += y_rota * 0.05;
        x_rota *= 0.8;
        y_rota *= 0.5;
        x_rota += (random.next_float() - random.next_float()) * random.next_float() * 2.0;
        y_rota += (random.next_float() - random.next_float()) * random.next_float() * 4.0;
        if random.next_int(4) == 0 {
            continue;
        }
        if !target.can_reach(x, z, current, distance, thickness) {
            return;
        }
        target.ellipsoid(x, y, z, horizontal_radius, vertical_radius, &skip);
    }
}
