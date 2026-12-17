//! Caves and canyons: the tunnels the game digs out of a finished chunk.
//!
//! Every chunk within eight chunks of the one being built may start a
//! cave, an extra deep cave or a canyon, each seeded by that chunk's place and
//! the world seed. Only what reaches into the chunk at hand is dug. The three
//! carvers and their settings are the ones every overworld biome uses.
//!
//! The game's arithmetic is mostly 32-bit floats and a sine table; the order of
//! every random call matters, so the code follows the game's order exactly.

use crate::random::LegacyRandom;
use std::sync::LazyLock;

/// The lowest y blocks are dug at (the layer above the bottom of the world).
pub const MASK_MIN_Y: i32 = -63;
/// The highest y blocks are dug at: the top seven layers stay untouched.
pub const MASK_MAX_Y: i32 = 312;
const MASK_HEIGHT: usize = (MASK_MAX_Y - MASK_MIN_Y + 1) as usize;
const WORLD_MIN_Y: i32 = -64;
const WORLD_DEPTH: usize = 384;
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
struct Rng(LegacyRandom);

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
}

impl Skip for CanyonSkip<'_> {
    fn skip(&self, xd: f64, yd: f64, zd: f64, y: i32) -> bool {
        let index = (y - WORLD_MIN_Y) as usize;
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

/// A float the carver's settings give: fixed, or picked evenly from a range
/// (which takes a draw of the random).
#[derive(Clone, Copy)]
enum Float {
    Fixed(f32),
    Between(f32, f32),
}

impl Float {
    fn sample(self, random: &mut Rng) -> f32 {
        match self {
            Float::Fixed(v) => v,
            Float::Between(min, max) => random.between(min, max),
        }
    }
}

/// A cave carver (`CaveWorldCarver`) and its settings.
struct Cave {
    probability: f32,
    /// The most caves a chunk starts (`very_biased_to_bottom`).
    count_max: i32,
    /// The heights caves start between.
    y: (i32, i32),
    horizontal: Float,
    vertical: Float,
    start_vertical: Float,
    floor: Float,
    room_vertical: Float,
    /// The trapezoid thickness: min, max, plateau.
    thickness: (f32, f32, f32),
    weird_thickness: bool,
}

const CAVE: Cave = Cave {
    probability: 0.15,
    count_max: 14,
    y: (WORLD_MIN_Y + 8, 180),
    horizontal: Float::Between(0.7, 1.4),
    vertical: Float::Between(0.8, 1.3),
    start_vertical: Float::Fixed(1.0),
    floor: Float::Between(-1.0, -0.4),
    room_vertical: Float::Between(0.1, 0.9),
    thickness: (0.0, 3.0, 1.0),
    weird_thickness: true,
};
const CAVE_EXTRA_UNDERGROUND: Cave = Cave { probability: 0.07, y: (WORLD_MIN_Y + 8, 47), ..CAVE };
/// The nether's caves (`nether_cave`): wide, tall, and from the lava sea to the roof.
const NETHER_CAVE: Cave = Cave {
    probability: 0.2,
    count_max: 9,
    y: (0, 126),
    horizontal: Float::Fixed(1.0),
    vertical: Float::Fixed(1.0),
    start_vertical: Float::Fixed(5.0),
    floor: Float::Fixed(-0.7),
    room_vertical: Float::Fixed(0.5),
    thickness: (0.0, 6.0, 2.0),
    weird_thickness: false,
};

impl Cave {
    fn carve(&self, random: &mut Rng, target: &mut Target<'_>, source_x: i32, source_z: i32) {
        let max_distance = (RANGE * 2 - 1) * 16;
        // `very_biased_to_bottom`, 0 to the most.
        let count = {
            let a = random.next_int(self.count_max + 1) + 1;
            let b = random.next_int(a) + 1;
            random.next_int(b)
        };
        for _ in 0..count {
            let x = f64::from(source_x * 16 + random.next_int(16));
            let (min_y, max_y) = self.y;
            let y = f64::from(random.next_int(max_y - min_y + 1) + min_y);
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
                    let mut t = random.trapezoid(self.thickness.0, self.thickness.1, self.thickness.2);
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
    let mut random = Rng(LegacyRandom::new(seed));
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

/// A canyon: one long, deep, narrow cut.
fn canyon(random: &mut Rng, target: &mut Target<'_>, source_x: i32, source_z: i32) {
    let max_distance = (RANGE * 2 - 1) * 16;
    let x = f64::from(source_x * 16 + random.next_int(16));
    // `uniform` from 10 to 67.
    let y = f64::from(random.next_int(67 - 10 + 1) + 10);
    let z = f64::from(source_z * 16 + random.next_int(16));
    let horizontal_rotation = random.next_float() * TWO_PI;
    let vertical_rotation = random.between(-0.125, 0.125);
    let y_scale = 3.0;
    let thickness = random.trapezoid(0.0, 6.0, 2.0);
    let distance = (max_distance as f32 * random.between(0.75, 1.0)) as i32;
    let seed = random.next_long();
    canyon_cut(target, seed, (x, y, z), thickness, (horizontal_rotation, vertical_rotation), distance, y_scale);
}

fn canyon_cut(
    target: &mut Target<'_>,
    seed: i64,
    (mut x, mut y, mut z): (f64, f64, f64),
    thickness: f32,
    (mut horizontal_rotation, mut vertical_rotation): (f32, f32),
    distance: i32,
    y_scale: f64,
) {
    let mut random = Rng(LegacyRandom::new(seed));
    // How much wider the cut is at each height: sharing a value over a few layers.
    let mut width = vec![0.0f32; WORLD_DEPTH];
    let mut factor = 1.0f32;
    for (index, slot) in width.iter_mut().enumerate() {
        if index == 0 || random.next_int(3) == 0 {
            factor = 1.0 + random.next_float() * random.next_float();
        }
        *slot = factor * factor;
    }
    let skip = CanyonSkip { width: &width };
    let (mut y_rota, mut x_rota) = (0.0f32, 0.0f32);
    for current in 0..distance {
        let mut horizontal_radius = 1.5 + f64::from(sin(f64::from(current as f32 * PI / distance as f32)) * thickness);
        let vertical_radius = horizontal_radius * y_scale;
        horizontal_radius *= f64::from(random.between(0.75, 1.0));
        let vertical_radius = {
            let multiplier = 1.0 - (0.5 - current as f32 / distance as f32).abs() * 2.0;
            let factor = 1.0 + 0.0 * multiplier;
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

/// Digs the nether's caves that reach chunk `(chunk_x, chunk_z)`: from just
/// above the bottom to seven below the top of its 128 generated layers.
pub fn carve_nether_chunk(seed: i64, chunk_x: i32, chunk_z: i32) -> Mask {
    let mut mask = Mask::new();
    let mut random = Rng(LegacyRandom::new(0));
    let mut target = Target { chunk_x, chunk_z, mask: &mut mask, min_y: 1, max_y: 120 };
    for dx in -8..=8 {
        for dz in -8..=8 {
            let (source_x, source_z) = (chunk_x + dx, chunk_z + dz);
            // Every nether biome has the one carver, the first of its list.
            let base = seed;
            random.0.set_seed(base);
            let x_scale = random.next_long();
            let z_scale = random.next_long();
            random.0.set_seed(i64::from(source_x).wrapping_mul(x_scale) ^ i64::from(source_z).wrapping_mul(z_scale) ^ base);
            if random.next_float() <= NETHER_CAVE.probability {
                NETHER_CAVE.carve(&mut random, &mut target, source_x, source_z);
            }
        }
    }
    mask
}

/// Digs the caves and canyons that reach chunk `(chunk_x, chunk_z)`.
pub fn carve_chunk(seed: i64, chunk_x: i32, chunk_z: i32) -> Mask {
    let mut mask = Mask::new();
    let mut random = Rng(LegacyRandom::new(0));
    let mut target = Target { chunk_x, chunk_z, mask: &mut mask, min_y: MASK_MIN_Y, max_y: MASK_MAX_Y };
    for dx in -8..=8 {
        for dz in -8..=8 {
            let (source_x, source_z) = (chunk_x + dx, chunk_z + dz);
            for index in 0..3 {
                // The game's "large feature" seeding: the world seed and the
                // source chunk's place, mixed.
                let base = seed.wrapping_add(index);
                random.0.set_seed(base);
                let x_scale = random.next_long();
                let z_scale = random.next_long();
                random.0.set_seed(i64::from(source_x).wrapping_mul(x_scale) ^ i64::from(source_z).wrapping_mul(z_scale) ^ base);
                match index {
                    0 if random.next_float() <= CAVE.probability => CAVE.carve(&mut random, &mut target, source_x, source_z),
                    1 if random.next_float() <= CAVE_EXTRA_UNDERGROUND.probability => CAVE_EXTRA_UNDERGROUND.carve(&mut random, &mut target, source_x, source_z),
                    2 if random.next_float() <= 0.01 => canyon(&mut random, &mut target, source_x, source_z),
                    _ => {}
                }
            }
        }
    }
    mask
}
