//! Older simplex noise, still used to decide where seas freeze.

use crate::random::LegacyRandom;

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

/// Simplex noise with no offset, as the game makes it from a legacy generator.
#[derive(Debug, Clone)]
pub struct Simplex {
    perms: [u8; 256],
}

impl Simplex {
    pub fn new(random: &mut LegacyRandom) -> Self {
        // The offsets are drawn (and then multiplied by zero), which advances
        // the generator.
        for _ in 0..3 {
            random.next_double();
        }
        let mut perms: [u8; 256] = std::array::from_fn(|i| i as u8);
        for i in 0..256 {
            let j = random.next_int_bounded(256 - i as i32) as usize;
            perms.swap(i, i + j);
        }
        Self { perms }
    }

    fn permute(&self, x: i32) -> i32 {
        i32::from(self.perms[(x & 0xFF) as usize])
    }

    fn corner(index: i32, x: f64, y: f64) -> f64 {
        let t = 0.5 - x * x - y * y;
        if t < 0.0 {
            return 0.0;
        }
        let t = t * t;
        let (gx, gy, _) = GRADIENTS[index as usize];
        t * t * (f64::from(gx) * x + f64::from(gy) * y)
    }

    pub fn get_2d(&self, x: f64, y: f64) -> f32 {
        let sqrt3 = 3.0_f64.sqrt();
        let f2 = 0.5 * (sqrt3 - 1.0);
        let g2 = (3.0 - sqrt3) / 6.0;
        let s = (x + y) * f2;
        let i = (x + s).floor() as i32;
        let j = (y + s).floor() as i32;
        let t = f64::from(i + j) * g2;
        let x0 = x - (f64::from(i) - t);
        let y0 = y - (f64::from(j) - t);
        let (i1, j1) = if x0 > y0 { (1, 0) } else { (0, 1) };
        let (x1, y1) = (x0 - f64::from(i1) + g2, y0 - f64::from(j1) + g2);
        let (x2, y2) = (x0 - 1.0 + 2.0 * g2, y0 - 1.0 + 2.0 * g2);
        let (ii, jj) = (i & 0xFF, j & 0xFF);
        let gi0 = self.permute(ii + self.permute(jj)) % 12;
        let gi1 = self.permute(ii + i1 + self.permute(jj + j1)) % 12;
        let gi2 = self.permute(ii + 1 + self.permute(jj + 1)) % 12;
        (70.0 * (Self::corner(gi0, x0, y0) + Self::corner(gi1, x1, y1) + Self::corner(gi2, x2, y2))) as f32
    }
}

/// How the game decides where frozen seas are warm enough to melt a little.
pub struct FrozenTemperature {
    info: Simplex,
    layers: [(Simplex, f64, f32); 3],
}

impl FrozenTemperature {
    pub fn new() -> Self {
        let info = Simplex::new(&mut LegacyRandom::new(2345));
        let mut random = LegacyRandom::new(3456);
        let layers = [
            (Simplex::new(&mut random), 1.0, 0.142_857_15_f32),
            (Simplex::new(&mut random), 0.5, 0.285_714_3_f32),
            (Simplex::new(&mut random), 0.25, 0.571_428_6_f32),
        ];
        Self { info, layers }
    }

    /// The game's "frozen" temperature adjustment at a position: 0.2 where the
    /// ice patches are thin, otherwise the biome's own temperature.
    pub fn modify(&self, x: i32, z: i32, base: f32) -> f32 {
        let (fx, fz) = (f64::from(x), f64::from(z));
        let mut stack = 0.0_f32;
        for (noise, frequency, amplitude) in &self.layers {
            stack += amplitude * noise.get_2d(fx * 0.05 * frequency, fz * 0.05 * frequency);
        }
        let large = f64::from(stack * 7.0_f32);
        let edge = f64::from(self.info.get_2d(fx * 0.2, fz * 0.2));
        if large + edge < 0.3 && f64::from(self.info.get_2d(fx * 0.09, fz * 0.09)) < 0.8 {
            return 0.2;
        }
        base
    }
}

impl Default for FrozenTemperature {
    fn default() -> Self {
        Self::new()
    }
}
