//! Gradient noise and the layered noise the generator is built from.
//!
//! The game computes most of this in 32-bit floats, and so does this code, in
//! the same order, so results agree to the last bit.

use crate::random::Random;

const GRADIENTS: [(i32, i32, i32); 16] = [
    (1, 1, 0),
    (-1, 1, 0),
    (1, -1, 0),
    (-1, -1, 0),
    (1, 0, 1),
    (-1, 0, 1),
    (1, 0, -1),
    (-1, 0, -1),
    (0, 1, 1),
    (0, -1, 1),
    (0, 1, -1),
    (0, -1, -1),
    (1, 1, 0),
    (0, -1, 1),
    (-1, 1, 0),
    (0, -1, -1),
];

fn smoothstep(x: f32) -> f32 {
    x * x * x * (x * (x * 6.0 - 15.0) + 10.0)
}

fn lerp(alpha: f32, a: f32, b: f32) -> f32 {
    a + alpha * (b - a)
}

#[allow(clippy::too_many_arguments)]
fn lerp3(a1: f32, a2: f32, a3: f32, x000: f32, x100: f32, x010: f32, x110: f32, x001: f32, x101: f32, x011: f32, x111: f32) -> f32 {
    let lerp2 = |a1, a2, x00, x10, x01, x11| lerp(a2, lerp(a1, x00, x10), lerp(a1, x01, x11));
    lerp(a3, lerp2(a1, a2, x000, x100, x010, x110), lerp2(a1, a2, x001, x101, x011, x111))
}

/// Brings a coordinate back into range the way the game does, so that very
/// large distances keep working.
/// `x.floor() as i32` without a call to the maths library.
#[inline(always)]
fn floor_i32(x: f64) -> i32 {
    let i = x as i32;
    i - i32::from(f64::from(i) > x)
}

fn wrap(x: f64) -> f64 {
    let half_round_off = f64::from_bits(16_777_216.0_f64.to_bits() - 1);
    if (-half_round_off..half_round_off).contains(&x) {
        return x;
    }
    x - (x / 33_554_432.0 + 0.5).floor() * 33_554_432.0
}

fn smear_offset(original_y: f64, relative_y: f64, scale: f64) -> f64 {
    let limit = if original_y >= 0.0 && original_y < relative_y { original_y } else { relative_y };
    (limit / scale + f64::from(1.0e-7_f32)).floor() * scale
}

/// A place in a block of space that is sampled all at once: counts, first
/// block and distance between blocks along each axis. Values are stored with
/// `y` changing fastest, then `x`, then `z`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Volume {
    pub size: [i32; 3],
    pub min: [i32; 3],
    pub step: [i32; 3],
}

impl Volume {
    pub fn new(size: [i32; 3], min: [i32; 3], step: [i32; 3]) -> Self {
        Self { size, min, step }
    }

    pub fn len(&self) -> usize {
        (self.size[0] * self.size[1] * self.size[2]) as usize
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn block(&self, axis: usize, index: i32) -> i32 {
        self.min[axis] + index * self.step[axis]
    }

    pub fn max_block(&self, axis: usize) -> i32 {
        self.block(axis, self.size[axis] - 1)
    }

    pub fn index(&self, x: i32, y: i32, z: i32) -> usize {
        ((z * self.size[0] + x) * self.size[1] + y) as usize
    }
}

/// One layer of Perlin noise.
#[derive(Debug, Clone)]
pub struct Perlin {
    perms: [u8; 256],
    offset: (f64, f64, f64),
    /// Set for the "smeared" variant used by the old terrain noise, which
    /// stretches the noise vertically in steps of this size.
    smear: Option<f64>,
}

impl Perlin {
    pub fn new(random: &mut impl crate::random::Rng) -> Self {
        let offset = (random.next_double() * 256.0, random.next_double() * 256.0, random.next_double() * 256.0);
        let mut perms: [u8; 256] = std::array::from_fn(|i| i as u8);
        for i in 0..256 {
            let j = random.next_int_bounded(256 - i as i32) as usize;
            perms.swap(i, i + j);
        }
        Self { perms, offset, smear: None }
    }

    /// The smeared variant, which draws from the generator in the same way.
    pub fn new_smeared(random: &mut impl crate::random::Rng, smear: f64) -> Self {
        let mut noise = Self::new(random);
        noise.smear = Some(smear);
        noise
    }

    fn permute(&self, x: i32) -> i32 {
        i32::from(self.perms[(x & 0xFF) as usize])
    }

    fn grad_dot(&self, hash: i32, x: f32, y: f32, z: f32) -> f32 {
        let (gx, gy, gz) = GRADIENTS[(hash & 0xF) as usize];
        gx as f32 * x + gy as f32 * y + gz as f32 * z
    }

    pub fn get(&self, x: f64, y: f64, z: f64) -> f32 {
        let (original_y, wrapped_y) = (y, wrap(y));
        let (x, y, z) = (wrap(x) + self.offset.0, wrapped_y + self.offset.1, wrap(z) + self.offset.2);
        let (fx, fy, fz) = (floor_i32(x), floor_i32(y), floor_i32(z));
        let (rx, rz) = ((x - f64::from(fx)) as f32, (z - f64::from(fz)) as f32);
        match self.smear {
            None => self.sample(fx, fy, fz, rx, (y - f64::from(fy)) as f32, rz),
            Some(scale) => {
                let ry = y - f64::from(fy);
                let fudged = (ry - smear_offset(original_y, ry, scale)) as f32;
                self.sample_with(fx, fy, fz, rx, fudged, rz, ry as f32)
            }
        }
    }

    pub fn get_2d(&self, x: f64, y: f64) -> f32 {
        self.get(wrap(x), 0.0, wrap(y))
    }

    fn sample(&self, x: i32, y: i32, z: i32, rx: f32, ry: f32, rz: f32) -> f32 {
        self.sample_with(x, y, z, rx, ry, rz, ry)
    }

    #[allow(clippy::too_many_arguments)]
    fn sample_with(&self, x: i32, y: i32, z: i32, rx: f32, ry: f32, rz: f32, alpha_y: f32) -> f32 {
        let x0 = self.permute(x);
        let x1 = self.permute(x + 1);
        let xy00 = self.permute(x0 + y);
        let xy01 = self.permute(x0 + y + 1);
        let xy10 = self.permute(x1 + y);
        let xy11 = self.permute(x1 + y + 1);
        let d000 = self.grad_dot(self.permute(xy00 + z), rx, ry, rz);
        let d100 = self.grad_dot(self.permute(xy10 + z), rx - 1.0, ry, rz);
        let d010 = self.grad_dot(self.permute(xy01 + z), rx, ry - 1.0, rz);
        let d110 = self.grad_dot(self.permute(xy11 + z), rx - 1.0, ry - 1.0, rz);
        let d001 = self.grad_dot(self.permute(xy00 + z + 1), rx, ry, rz - 1.0);
        let d101 = self.grad_dot(self.permute(xy10 + z + 1), rx - 1.0, ry, rz - 1.0);
        let d011 = self.grad_dot(self.permute(xy01 + z + 1), rx, ry - 1.0, rz - 1.0);
        let d111 = self.grad_dot(self.permute(xy11 + z + 1), rx - 1.0, ry - 1.0, rz - 1.0);
        lerp3(smoothstep(rx), smoothstep(alpha_y), smoothstep(rz), d000, d100, d010, d110, d001, d101, d011, d111)
    }
}

impl Perlin {
    /// Adds this noise, scaled, to every value of a volume, the way the game
    /// does it for whole volumes. It splits the gradient into its horizontal
    /// and vertical parts, so the last bits can differ from [`Perlin::get`].
    pub fn add_to_volume(&self, out: &mut [f32], volume: &Volume, xz_scale: f64, y_scale: f64, amplitude: f32) {
        // What depends only on the height is the same for every column: work it out once.
        let rows: Vec<(i32, f32, f32)> = (0..volume.size[1])
            .map(|iy| {
                let original_y = f64::from(volume.block(1, iy)) * y_scale;
                let y = wrap(original_y) + self.offset.1;
                let floor_y = floor_i32(y);
                let rel_y = y - f64::from(floor_y);
                let fudged = match self.smear {
                    None => rel_y as f32,
                    Some(scale) => (rel_y - smear_offset(original_y, rel_y, scale)) as f32,
                };
                (floor_y, smoothstep(rel_y as f32), fudged)
            })
            .collect();
        let mut index = 0;
        for iz in 0..volume.size[2] {
            let z = wrap(f64::from(volume.block(2, iz)) * xz_scale) + self.offset.2;
            let floor_z = floor_i32(z);
            let rel_z = (z - f64::from(floor_z)) as f32;
            let alpha_z = smoothstep(rel_z);
            for ix in 0..volume.size[0] {
                let x = wrap(f64::from(volume.block(0, ix)) * xz_scale) + self.offset.0;
                let floor_x = floor_i32(x);
                let rel_x = (x - f64::from(floor_x)) as f32;
                let (x0, x1) = (self.permute(floor_x), self.permute(floor_x + 1));
                let alpha_x = smoothstep(rel_x);
                for &(floor_y, alpha_y, fudged) in &rows {
                    let xy00 = self.permute(x0 + floor_y);
                    let xy01 = self.permute(x0 + floor_y + 1);
                    let xy10 = self.permute(x1 + floor_y);
                    let xy11 = self.permute(x1 + floor_y + 1);
                    let corner = |hash: i32, dx: f32, dz: f32| {
                        let (gx, gy, gz) = GRADIENTS[(self.permute(hash) & 0xF) as usize];
                        (gx as f32 * dx + gz as f32 * dz, gy as f32)
                    };
                    let (d000, g000) = corner(xy00 + floor_z, rel_x, rel_z);
                    let (d100, g100) = corner(xy10 + floor_z, rel_x - 1.0, rel_z);
                    let (d010, g010) = corner(xy01 + floor_z, rel_x, rel_z);
                    let (d110, g110) = corner(xy11 + floor_z, rel_x - 1.0, rel_z);
                    let (d001, g001) = corner(xy00 + floor_z + 1, rel_x, rel_z - 1.0);
                    let (d101, g101) = corner(xy10 + floor_z + 1, rel_x - 1.0, rel_z - 1.0);
                    let (d011, g011) = corner(xy01 + floor_z + 1, rel_x, rel_z - 1.0);
                    let (d111, g111) = corner(xy11 + floor_z + 1, rel_x - 1.0, rel_z - 1.0);
                    let value = lerp3(
                        alpha_x,
                        alpha_y,
                        alpha_z,
                        d000 + g000 * fudged,
                        d100 + g100 * fudged,
                        d010 + g010 * (fudged - 1.0),
                        d110 + g110 * (fudged - 1.0),
                        d001 + g001 * fudged,
                        d101 + g101 * fudged,
                        d011 + g011 * (fudged - 1.0),
                        d111 + g111 * (fudged - 1.0),
                    );
                    out[index] += amplitude * value;
                    index += 1;
                }
            }
        }
    }
}

/// Perlin layers added together, each at its own scale and strength.
#[derive(Debug, Clone)]
pub struct NoiseStack {
    layers: Vec<(Perlin, f64, f32)>,
}

impl NoiseStack {
    /// A stack of layers made the way the old terrain noise makes them.
    pub fn from_layers(layers: Vec<(Perlin, f64, f32)>) -> Self {
        Self { layers }
    }

    /// Adds the stack, scaled, to a volume (see [`Perlin::add_to_volume`]).
    pub fn add_to_volume(&self, out: &mut [f32], volume: &Volume, xz_scale: f64, y_scale: f64, amplitude: f32) {
        for (noise, frequency, layer_amplitude) in &self.layers {
            noise.add_to_volume(out, volume, xz_scale * frequency, y_scale * frequency, amplitude * layer_amplitude);
        }
    }

    pub fn get(&self, x: f64, y: f64, z: f64) -> f32 {
        let mut value = 0.0_f32;
        for (noise, frequency, amplitude) in &self.layers {
            value += amplitude * noise.get(x * frequency, y * frequency, z * frequency);
        }
        value
    }

    pub fn get_2d(&self, x: f64, y: f64) -> f32 {
        let mut value = 0.0_f32;
        for (noise, frequency, amplitude) in &self.layers {
            value += amplitude * noise.get_2d(x * frequency, y * frequency);
        }
        value
    }
}

/// How a named noise is described in the game's data files.
#[derive(Debug, Clone, PartialEq)]
pub struct NoiseParameters {
    pub first_octave: i32,
    pub amplitudes: Vec<f64>,
}

const INPUT_FACTOR: f64 = 1.018_126_888_217_522_7;
const TARGET_DEVIATION: f64 = 0.333_333_333_333_333_3;
const STANDARD_DEVIATION: f64 = 0.270_224_783_124_521_1;

struct Octave {
    index: i32,
    frequency: f64,
    amplitude: f64,
}

fn amplitude_modifier(modifiers: &[f64], index: usize) -> f64 {
    if modifiers.is_empty() { 1.0 } else { modifiers[index] }
}

fn build_octaves(base_octave: i32, base_amplitude: f64, count: usize, normalize: bool, modifiers: &[f64]) -> Vec<Octave> {
    let mut frequency = 2.0_f64.powi(base_octave);
    let mut amplitude = base_amplitude;
    if normalize {
        amplitude *= 0.5_f64.powi(-(count as i32 - 1)) / (0.5_f64.powi(-(count as i32)) - 1.0);
    }
    let mut octaves = Vec::new();
    for i in 0..count {
        let modifier = amplitude_modifier(modifiers, i);
        if modifier != 0.0 {
            octaves.push(Octave { index: base_octave + i as i32, frequency, amplitude: amplitude * modifier });
        }
        frequency *= 2.0;
        amplitude *= 0.5;
    }
    octaves
}

fn normalization_factor(target_amplitude: f64, octaves: &[Octave]) -> f64 {
    let variance: f64 = octaves.iter().map(|o| (STANDARD_DEVIATION * o.amplitude.abs()).powi(2)).sum();
    let deviation = variance.sqrt();
    if deviation == 0.0 {
        return 0.0;
    }
    target_amplitude * TARGET_DEVIATION / (deviation * 2.0_f64.sqrt())
}

fn parity_normalization_factor(base_amplitude: f64, count: usize, modifiers: &[f64]) -> f64 {
    let (mut min, mut max) = (usize::MAX, 0);
    for i in 0..count {
        if amplitude_modifier(modifiers, i) != 0.0 {
            min = min.min(i);
            max = max.max(i);
        }
    }
    let span = (max as i32 - min as i32) as f64;
    base_amplitude * 0.5 * TARGET_DEVIATION / (0.1 * (1.0 + 1.0 / (span + 1.0)))
}

/// Two interleaved noise stacks, scaled so the result has a fixed deviation.
/// This is the game's `NormalNoise`, in the way data files describe it
/// (`firstOctave` and a list of amplitudes, the "parity" constructor).
#[derive(Debug, Clone)]
pub struct NormalNoise {
    octaves: Vec<(i32, f64, f64)>,
    normalization: f64,
}

impl NormalNoise {
    /// Reads a noise definition as the game's data files give it: a base
    /// octave, an octave count, a base amplitude and optional amplitude
    /// modifiers, normalised unless the file says otherwise.
    pub fn from_json(json: &serde_json::Value) -> Self {
        let base_octave = json["base_octave"].as_i64().expect("base_octave") as i32;
        let count = json.get("octave_count").and_then(|v| v.as_u64()).unwrap_or(1) as usize;
        let base_amplitude = json.get("base_amplitude").and_then(|v| v.as_f64()).unwrap_or(1.0);
        let modifiers: Vec<f64> = json.get("amplitude_modifiers").and_then(|v| v.as_array()).map_or_else(Vec::new, |a| a.iter().filter_map(|v| v.as_f64()).collect());
        let normalize = !matches!(json.get("normalize"), Some(serde_json::Value::Bool(false)));
        let octaves = build_octaves(base_octave, base_amplitude, count, normalize, &modifiers);
        let target: f64 = octaves.iter().map(|o| o.amplitude.abs()).sum();
        let normalization = normalization_factor(target, &octaves);
        Self { octaves: octaves.iter().map(|o| (o.index, o.frequency, o.amplitude)).collect(), normalization }
    }

    pub fn from_parameters(p: &NoiseParameters) -> Self {
        let count = p.amplitudes.len();
        // The game's "parity" constructor works out a base amplitude that
        // reproduces the older normalisation.
        let modifiers: Vec<f64> = if p.amplitudes.iter().all(|a| *a == 1.0) { Vec::new() } else { p.amplitudes.clone() };
        let probe = build_octaves(p.first_octave, 1.0, count, true, &p.amplitudes);
        let probe_target: f64 = probe.iter().map(|o| o.amplitude.abs()).sum();
        let new_factor = normalization_factor(probe_target, &probe);
        let base_amplitude = if new_factor == 0.0 { 1.0 } else { parity_normalization_factor(1.0, count, &p.amplitudes) / new_factor };
        let octaves = build_octaves(p.first_octave, base_amplitude, count, true, &modifiers);
        let target: f64 = octaves.iter().map(|o| o.amplitude.abs()).sum();
        let normalization = normalization_factor(target, &octaves);
        Self { octaves: octaves.iter().map(|o| (o.index, o.frequency, o.amplitude)).collect(), normalization }
    }

    /// Builds the noise from a generator, drawing from it exactly as the game does.
    pub fn create(&self, random: &mut Random) -> NoiseStack {
        let first = random.fork_positional();
        let second = random.fork_positional();
        let mut layers = Vec::new();
        for (index, frequency, amplitude) in &self.octaves {
            let name = format!("octave_{index}");
            let a = Perlin::new(&mut first.from_hash_of(&name));
            let b = Perlin::new(&mut second.from_hash_of(&name));
            let value_factor = (self.normalization * amplitude) as f32;
            layers.push((a, *frequency, value_factor));
            layers.push((b, *frequency * INPUT_FACTOR, value_factor));
        }
        NoiseStack { layers }
    }

    /// The same, from an older-style generator (what feature noise uses).
    pub fn create_legacy(&self, random: &mut crate::random::LegacyRandom) -> NoiseStack {
        let first = random.fork_positional();
        let second = random.fork_positional();
        let mut layers = Vec::new();
        for (index, frequency, amplitude) in &self.octaves {
            let name = format!("octave_{index}");
            let a = Perlin::new(&mut first.from_hash_of(&name));
            let b = Perlin::new(&mut second.from_hash_of(&name));
            let value_factor = (self.normalization * amplitude) as f32;
            layers.push((a, *frequency, value_factor));
            layers.push((b, *frequency * INPUT_FACTOR, value_factor));
        }
        NoiseStack { layers }
    }
}

impl NormalNoise {
    /// `createForLegacyNetherBiome`: the nether's biome noises, made as they
    /// were before 1.18 (`LegacyFbmInitializer`), from one generator.
    pub fn create_legacy_nether_biome(&self, json: &serde_json::Value, random: &mut crate::random::LegacyRandom) -> NoiseStack {
        let first_octave = json["base_octave"].as_i64().expect("base_octave") as i32;
        let count = json.get("octave_count").and_then(serde_json::Value::as_u64).unwrap_or(1) as usize;
        let base_amplitude = json.get("base_amplitude").and_then(serde_json::Value::as_f64).unwrap_or(1.0);
        let mut amplitudes: Vec<f64> = json.get("amplitude_modifiers").and_then(serde_json::Value::as_array).map_or_else(Vec::new, |a| a.iter().filter_map(serde_json::Value::as_f64).collect());
        if amplitudes.is_empty() {
            amplitudes = vec![1.0; count];
        }
        let value_factor = (self.normalization * base_amplitude) as f32;
        let mut layers = Vec::new();
        for frequency_factor in [1.0, INPUT_FACTOR] {
            for (perlin, frequency, amplitude) in legacy_fbm(random, first_octave, &amplitudes) {
                layers.push((perlin, frequency * frequency_factor, amplitude * value_factor));
            }
        }
        NoiseStack { layers }
    }
}

/// `LegacyFbmInitializer.createForLegacyNetherBiome`: octaves made from the
/// highest down, skipping those with no amplitude by a fixed count of draws.
fn legacy_fbm(random: &mut crate::random::LegacyRandom, first_octave: i32, amplitudes: &[f64]) -> Vec<(Perlin, f64, f32)> {
    let octaves = amplitudes.len() as i32;
    let zero = -first_octave;
    let mut levels: Vec<Option<Perlin>> = (0..octaves).map(|_| None).collect();
    let zero_octave = Perlin::new(random);
    if (0..octaves).contains(&zero) && amplitudes[zero as usize] != 0.0 {
        levels[zero as usize] = Some(zero_octave);
    }
    for i in (0..zero).rev() {
        if i < octaves && amplitudes[i as usize] != 0.0 {
            levels[i as usize] = Some(Perlin::new(random));
        } else {
            random.consume(262);
        }
    }
    let mut factor = 2.0_f64.powi(-zero);
    let mut value_factor = 2.0_f64.powi(octaves - 1) / (2.0_f64.powi(octaves) - 1.0);
    let mut out = Vec::new();
    for (i, level) in levels.into_iter().enumerate() {
        if let Some(perlin) = level {
            out.push((perlin, factor, (value_factor * amplitudes[i]) as f32));
        }
        factor *= 2.0;
        value_factor /= 2.0;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const POINTS: [(f64, f64, f64); 5] =
        [(0.5, 0.5, 0.5), (10.25, -3.75, 100.125), (-1234.5, 64.0, 987.25), (0.0, 0.0, 0.0), (33554431.5, 1.0, -33554433.25)];

    // Expected values come from the game's own PerlinNoise and NormalNoise.
    #[test]
    fn perlin_matches_the_game_to_the_last_bit() {
        let p = Perlin::new(&mut Random::from_world_seed(424242));
        let expected = [0.06602153_f32, 0.22111574, 0.19278064, 0.21590927, -0.054397117];
        for (q, want) in POINTS.iter().zip(expected) {
            assert_eq!(p.get(q.0, q.1, q.2), want, "at {q:?}");
        }
        assert_eq!(p.get_2d(7.5, -9.25), 0.22755781);
    }

    #[test]
    fn normal_noise_matches_the_game_to_the_last_bit() {
        let params = NoiseParameters { first_octave: -9, amplitudes: vec![1.0, 1.0, 2.0, 2.0, 2.0, 1.0, 1.0, 1.0, 1.0] };
        let noise = NormalNoise::from_parameters(&params).create(&mut Random::from_world_seed(2024));
        let expected = [0.33699802_f32, -0.15490444, -0.24776544, 0.34115797, 0.19564547];
        for (q, want) in POINTS.iter().zip(expected) {
            assert_eq!(noise.get(q.0 * 3.0, q.1, q.2 * 3.0), want, "at {q:?}");
        }
        assert_eq!(noise.get_2d(100.5, -200.5), -0.13537666);
    }
}
