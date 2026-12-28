//! The random number generator world generation uses, and the way it is
//! seeded from names and positions.

use md5::{Digest, Md5};

const GOLDEN_RATIO_64: u64 = 0x9E37_79B9_7F4A_7C15;
const SILVER_RATIO_64: u64 = 0x6A09_E667_F3BC_C909;

/// Two 64-bit halves of a seed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Seed128 {
    pub lo: u64,
    pub hi: u64,
}

fn mix_stafford13(mut z: u64) -> u64 {
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

impl Seed128 {
    /// A world seed stretched to 128 bits and scrambled.
    pub fn from_world_seed(seed: i64) -> Self {
        let lo = (seed as u64) ^ SILVER_RATIO_64;
        let hi = lo.wrapping_add(GOLDEN_RATIO_64);
        Self { lo: mix_stafford13(lo), hi: mix_stafford13(hi) }
    }

    /// The first 16 bytes of the MD5 of a name, read as two big-endian numbers.
    pub fn from_hash_of(name: &str) -> Self {
        let digest = Md5::digest(name.as_bytes());
        let lo = u64::from_be_bytes(digest[0..8].try_into().expect("8 bytes"));
        let hi = u64::from_be_bytes(digest[8..16].try_into().expect("8 bytes"));
        Self { lo, hi }
    }

    pub fn xor(self, lo: u64, hi: u64) -> Self {
        Self { lo: self.lo ^ lo, hi: self.hi ^ hi }
    }
}

/// Xoroshiro128++, as the game's `XoroshiroRandomSource`.
#[derive(Debug, Clone)]
pub struct Random {
    lo: u64,
    hi: u64,
}

impl Random {
    #[cfg(test)]
    pub fn lo_for_trace(&self) -> i64 {
        self.lo as i64
    }

    pub fn new(seed: Seed128) -> Self {
        Self::from_halves(seed.lo, seed.hi)
    }

    pub fn from_world_seed(seed: i64) -> Self {
        Self::new(Seed128::from_world_seed(seed))
    }

    /// One of `/random`'s sequences (`RandomSequence.createSequence`).
    pub fn sequence(seed: i64, name: Option<&str>) -> Self {
        let lo = (seed as u64) ^ SILVER_RATIO_64;
        let mut both = Seed128 { lo, hi: lo.wrapping_add(GOLDEN_RATIO_64) };
        if let Some(name) = name.map(Seed128::from_hash_of) {
            both = both.xor(name.lo, name.hi);
        }
        Self::from_halves(mix_stafford13(both.lo), mix_stafford13(both.hi))
    }

    /// Where it stands, for [`from_halves`](Self::from_halves).
    pub fn halves(&self) -> (u64, u64) {
        (self.lo, self.hi)
    }

    pub fn from_halves(lo: u64, hi: u64) -> Self {
        if lo | hi == 0 {
            return Self { lo: 0, hi: 0 }.fixed();
        }
        Self { lo, hi }
    }

    /// The all-zero seed is replaced by fixed constants.
    fn fixed(self) -> Self {
        Self { lo: GOLDEN_RATIO_64, hi: 7_640_891_576_956_012_809 }
    }

    pub fn next_long(&mut self) -> i64 {
        let (s0, mut s1) = (self.lo, self.hi);
        let result = s0.wrapping_add(s1).rotate_left(17).wrapping_add(s0);
        s1 ^= s0;
        self.lo = s0.rotate_left(49) ^ s1 ^ (s1 << 21);
        self.hi = s1.rotate_left(28);
        result as i64
    }

    pub fn next_int(&mut self) -> i32 {
        self.next_long() as i32
    }

    /// A number from 0 up to (not including) `bound`, without bias.
    pub fn next_int_bounded(&mut self, bound: i32) -> i32 {
        // (Only data that is wrong asks for a number below none.)
        if bound <= 0 {
            return 0;
        }
        let bound = bound as u32;
        let mut bits = u64::from(self.next_int() as u32);
        let mut product = bits * u64::from(bound);
        let mut fraction = (product & 0xFFFF_FFFF) as u32;
        if fraction < bound {
            let threshold = bound.wrapping_neg() % bound;
            while fraction < threshold {
                bits = u64::from(self.next_int() as u32);
                product = bits * u64::from(bound);
                fraction = (product & 0xFFFF_FFFF) as u32;
            }
        }
        (product >> 32) as i32
    }

    fn next_bits(&mut self, bits: u32) -> u64 {
        (self.next_long() as u64) >> (64 - bits)
    }

    pub fn next_float(&mut self) -> f32 {
        self.next_bits(24) as f32 * 5.960_464_5e-8_f32
    }

    pub fn next_double(&mut self) -> f64 {
        self.next_bits(53) as f64 * f64::from(1.110_223e-16_f32)
    }

    /// A number from `min` to `max`, both included.
    pub fn next_int_between_inclusive(&mut self, min: i32, max: i32) -> i32 {
        self.next_int_bounded(max - min + 1) + min
    }

    pub fn next_boolean(&mut self) -> bool {
        self.next_long() & 1 != 0
    }

    /// Splits off a factory that makes generators from names and positions.
    pub fn fork_positional(&mut self) -> PositionalFactory {
        let lo = self.next_long() as u64;
        let hi = self.next_long() as u64;
        PositionalFactory { lo, hi }
    }

    pub fn fork(&mut self) -> Random {
        let lo = self.next_long() as u64;
        let hi = self.next_long() as u64;
        Random::from_halves(lo, hi)
    }
}

/// The older linear congruential generator some noise still uses (the one
/// behind `java.util.Random`).
#[derive(Debug, Clone)]
pub struct LegacyRandom {
    seed: u64,
}

impl LegacyRandom {
    pub fn new(seed: i64) -> Self {
        Self { seed: ((seed as u64) ^ 0x5_DEEC_E66D) & 0xFFFF_FFFF_FFFF }
    }

    fn next(&mut self, bits: u32) -> i32 {
        self.seed = (self.seed.wrapping_mul(25_214_903_917).wrapping_add(11)) & 0xFFFF_FFFF_FFFF;
        (self.seed >> (48 - bits)) as i64 as i32
    }

    pub fn next_int_bounded(&mut self, bound: i32) -> i32 {
        // (Only data that is wrong asks for a number below none.)
        if bound <= 0 {
            return 0;
        }
        if bound & (bound - 1) == 0 {
            return ((i64::from(bound) * i64::from(self.next(31))) >> 31) as i32;
        }
        loop {
            let sample = self.next(31);
            let modulo = sample % bound;
            if sample.wrapping_sub(modulo).wrapping_add(bound - 1) >= 0 {
                return modulo;
            }
        }
    }

    /// Java's `nextInt()`: any 32-bit number.
    pub fn next_int(&mut self) -> i32 {
        self.next(32)
    }

    pub fn set_seed(&mut self, seed: i64) {
        self.seed = ((seed as u64) ^ 0x5_DEEC_E66D) & 0xFFFF_FFFF_FFFF;
    }

    pub fn next_float(&mut self) -> f32 {
        self.next(24) as f32 * 5.960_464_5e-8_f32
    }

    pub fn next_boolean(&mut self) -> bool {
        self.next(1) != 0
    }

    pub fn next_long(&mut self) -> i64 {
        let high = i64::from(self.next(32));
        (high << 32).wrapping_add(i64::from(self.next(32)))
    }

    pub fn next_double(&mut self) -> f64 {
        let upper = i64::from(self.next(26));
        let lower = i64::from(self.next(27));
        ((upper << 27) + lower) as f64 * f64::from(1.110_223e-16_f32)
    }
}

/// Makes generators whose seeds depend on a name, a position or a number.
#[derive(Debug, Clone, Copy)]
pub struct PositionalFactory {
    lo: u64,
    hi: u64,
}

/// The game's position hash for random seeds.
pub fn position_seed(x: i32, y: i32, z: i32) -> i64 {
    let mut seed = (x.wrapping_mul(3_129_871) as i64) ^ i64::from(z).wrapping_mul(116_129_781) ^ i64::from(y);
    seed = seed.wrapping_mul(seed).wrapping_mul(42_317_861).wrapping_add(seed.wrapping_mul(11));
    seed >> 16
}

impl PositionalFactory {
    pub fn at(&self, x: i32, y: i32, z: i32) -> Random {
        Random::from_halves((position_seed(x, y, z) as u64) ^ self.lo, self.hi)
    }

    pub fn from_hash_of(&self, name: &str) -> Random {
        Random::new(Seed128::from_hash_of(name).xor(self.lo, self.hi))
    }

    pub fn from_seed(&self, seed: i64) -> Random {
        Random::from_halves((seed as u64) ^ self.lo, (seed as u64) ^ self.hi)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Values produced by the game's own XoroshiroRandomSource.
    #[test]
    fn matches_the_games_generator() {
        let mut r = Random::from_world_seed(12345);
        assert_eq!([r.next_long(), r.next_long(), r.next_long()], [-8118485274630516485, 8241557746459281790, 4143755034716878659]);
        assert_eq!(
            [r.next_int_bounded(100), r.next_int_bounded(7), r.next_int_bounded(256), r.next_int_bounded(1_000_000)],
            [1, 3, 177, 205549]
        );
        assert_eq!([r.next_double(), r.next_double()], [0.8112779975644395, 0.5992364008665086]);
        assert_eq!(r.next_float(), 0.33121532);
    }

    #[test]
    fn positional_factories_match_the_game() {
        let mut s = Random::from_world_seed(-987654321);
        let factory = s.fork_positional();
        let mut h = factory.from_hash_of("minecraft:continentalness");
        assert_eq!([h.next_long(), h.next_long()], [1684196523521682374, -8238472362365644499]);
        assert_eq!(factory.at(10, -20, 30).next_long(), -2794386262455941911);
        assert_eq!(factory.from_seed(77).next_long(), -2262816870919461870);
    }
}

/// What the noise code needs from a generator.
pub trait Rng {
    fn next_double(&mut self) -> f64;
    fn next_int_bounded(&mut self, bound: i32) -> i32;
    /// A number of the normal distribution (the polar method; a generator that keeps the
    /// second of each pair for later has its own).
    fn next_gaussian(&mut self) -> f64 {
        self.gaussian_pair().0
    }
    fn gaussian_pair(&mut self) -> (f64, f64) {
        loop {
            let (a, b) = (2.0 * self.next_double() - 1.0, 2.0 * self.next_double() - 1.0);
            let square = a * a + b * b;
            if square < 1.0 && square != 0.0 {
                let scale = (-2.0 * square.ln() / square).sqrt();
                return (a * scale, b * scale);
            }
        }
    }
}

impl Rng for Random {
    fn next_double(&mut self) -> f64 {
        Random::next_double(self)
    }
    fn next_int_bounded(&mut self, bound: i32) -> i32 {
        Random::next_int_bounded(self, bound)
    }
}

impl Rng for LegacyRandom {
    fn next_double(&mut self) -> f64 {
        LegacyRandom::next_double(self)
    }
    fn next_int_bounded(&mut self, bound: i32) -> i32 {
        LegacyRandom::next_int_bounded(self, bound)
    }
}

/// Either kind of positional factory: the overworld's worlds use the modern
/// one, the nether (`legacy_random_source`) the older one.
#[derive(Debug, Clone, Copy)]
pub enum AnyFactory {
    Modern(PositionalFactory),
    Legacy(LegacyFactory),
}

/// A generator of either kind.
#[derive(Debug, Clone)]
pub enum AnyRandom {
    Modern(Random),
    Legacy(LegacyRandom),
}

impl AnyFactory {
    pub fn at(&self, x: i32, y: i32, z: i32) -> AnyRandom {
        match self {
            Self::Modern(f) => AnyRandom::Modern(f.at(x, y, z)),
            Self::Legacy(f) => AnyRandom::Legacy(f.at(x, y, z)),
        }
    }

    pub fn from_hash_of(&self, name: &str) -> AnyRandom {
        match self {
            Self::Modern(f) => AnyRandom::Modern(f.from_hash_of(name)),
            Self::Legacy(f) => AnyRandom::Legacy(f.from_hash_of(name)),
        }
    }

    /// The modern factory (for the parts only the overworld has, such as aquifers).
    pub fn modern(&self) -> PositionalFactory {
        match self {
            Self::Modern(f) => *f,
            Self::Legacy(f) => Random::from_world_seed(f.seed).fork_positional(),
        }
    }
}

impl AnyRandom {
    pub fn next_float(&mut self) -> f32 {
        match self {
            Self::Modern(r) => r.next_float(),
            Self::Legacy(r) => r.next_float(),
        }
    }
    pub fn next_long(&mut self) -> i64 {
        match self {
            Self::Modern(r) => r.next_long(),
            Self::Legacy(r) => r.next_long(),
        }
    }
    pub fn fork_positional(&mut self) -> AnyFactory {
        match self {
            Self::Modern(r) => AnyFactory::Modern(r.fork_positional()),
            Self::Legacy(r) => AnyFactory::Legacy(r.fork_positional()),
        }
    }
}

impl Rng for AnyRandom {
    fn next_double(&mut self) -> f64 {
        match self {
            Self::Modern(r) => r.next_double(),
            Self::Legacy(r) => r.next_double(),
        }
    }
    fn next_int_bounded(&mut self, bound: i32) -> i32 {
        match self {
            Self::Modern(r) => r.next_int_bounded(bound),
            Self::Legacy(r) => r.next_int_bounded(bound),
        }
    }
}

impl AnyRandom {
    pub fn next_double(&mut self) -> f64 {
        Rng::next_double(self)
    }
    pub fn next_int_bounded(&mut self, bound: i32) -> i32 {
        Rng::next_int_bounded(self, bound)
    }
}

impl LegacyRandom {
    /// Skips `count` draws of the generator (`consumeCount`).
    pub fn consume(&mut self, count: usize) {
        for _ in 0..count {
            self.next_int();
        }
    }
}

/// Makes older-style generators from names, as `LegacyRandomSource` does.
#[derive(Debug, Clone, Copy)]
pub struct LegacyFactory {
    seed: i64,
}

impl LegacyRandom {
    pub fn fork_positional(&mut self) -> LegacyFactory {
        LegacyFactory { seed: self.next_long() }
    }
}

impl LegacyFactory {
    /// A generator for a block position.
    pub fn at(&self, x: i32, y: i32, z: i32) -> LegacyRandom {
        LegacyRandom::new(position_seed(x, y, z) ^ self.seed)
    }

    /// A generator seeded from a name: Java's `String.hashCode` xor the factory's seed.
    pub fn from_hash_of(&self, name: &str) -> LegacyRandom {
        let hash = name.encode_utf16().fold(0i32, |h, c| h.wrapping_mul(31).wrapping_add(i32::from(c)));
        LegacyRandom::new(i64::from(hash) ^ self.seed)
    }
}
