//! Features: what the game adds to the land after the terrain exists (ores
//! first; plants and trees follow in later versions).
//!
//! The game goes chunk by chunk. For each it works through ten "steps", and in
//! each step through the features its biomes list, in one fixed order
//! shared by all biomes. Every feature has its own random numbers, seeded from
//! the world seed, the chunk, the step and the feature's place in the order, so
//! one feature never changes what another one rolls.
//!
//! A feature is a place (a list of modifiers that turn the chunk's corner into
//! zero or more spots) and a thing to put there.

#![allow(clippy::needless_range_loop, clippy::int_plus_one, clippy::too_many_arguments, clippy::neg_cmp_op_on_partial_ord)]

mod blobs;
mod coral;
mod crevasse;
mod freeze;
mod geode;
mod growth;
mod javaset;
mod sculk;
mod moss;
mod mineshaft;
mod monument;
mod pieces;
mod pile;
mod end;
pub use crate::reach::{high_y, low_y, tall};
pub use end::{Spike, spikes as end_spikes};
mod fortress;
mod mushroom;
mod nether;
mod rooms;
mod speleothem;
mod stronghold;
mod template;
pub use template::turned_state;
mod tree;

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use serde_json::Value;

use crate::carver;
use crate::density::Data;
use crate::noise::{NoiseStack, NormalNoise};
use crate::random::{LegacyRandom, Random};

/// The game's `WorldgenRandom` over a Xoroshiro generator: it builds the
/// older generator's numbers (`nextInt`, `nextFloat` and so on) from the top
/// bits of each Xoroshiro number.
struct Wg(Random, Option<f64>);

impl crate::random::Rng for Wg {
    fn next_double(&mut self) -> f64 {
        self.0.next_double()
    }
    fn next_int_bounded(&mut self, bound: i32) -> i32 {
        Self::next_int_bounded(self, bound)
    }
    fn next_gaussian(&mut self) -> f64 {
        Self::next_gaussian(self)
    }
}

impl Wg {
    fn seeded(seed: i64) -> Self {
        Self(Random::from_world_seed(seed), None)
    }

    /// Starts over from a seed, as the game's `setSeed` does: a half-used pair of
    /// gaussians is kept, as it is there.
    fn reseed(&mut self, seed: i64) {
        self.0 = Random::from_world_seed(seed);
    }

    fn bits(&mut self, bits: u32) -> i32 {
        let value = ((self.0.next_long() as u64) >> (64 - bits)) as i32;
        #[cfg(test)]
        if std::env::var("DBGDRAWS").is_ok() {
            eprintln!("DRAW {bits} {value}");
        }
        value
    }

    fn next_int_bounded(&mut self, bound: i32) -> i32 {
        // (Only data that is wrong asks for a number below none.)
        if bound <= 0 {
            return 0;
        }
        if bound & (bound - 1) == 0 {
            return ((i64::from(bound) * i64::from(self.bits(31))) >> 31) as i32;
        }
        loop {
            let bits = self.bits(31);
            let value = bits % bound;
            if bits.wrapping_sub(value).wrapping_add(bound - 1) >= 0 {
                return value;
            }
        }
    }

    fn next_boolean(&mut self) -> bool {
        self.bits(1) != 0
    }

    fn next_float(&mut self) -> f32 {
        self.bits(24) as f32 * 5.960_464_5e-8_f32
    }

    fn next_double(&mut self) -> f64 {
        let high = i64::from(self.bits(26));
        let low = i64::from(self.bits(27));
        ((high << 27) + low) as f64 * 1.110_223_024_625_156_5e-16
    }

    /// A normally distributed number (the polar method; the second number of each
    /// pair is kept for the next call).
    fn next_gaussian(&mut self) -> f64 {
        if let Some(next) = self.1.take() {
            return next;
        }
        loop {
            let v1 = 2.0 * self.next_double() - 1.0;
            let v2 = 2.0 * self.next_double() - 1.0;
            let s = v1 * v1 + v2 * v2;
            if s < 1.0 && s != 0.0 {
                let multiplier = (-2.0 * s.ln() / s).sqrt();
                self.1 = Some(v2 * multiplier);
                return v1 * multiplier;
            }
        }
    }

    fn next_long(&mut self) -> i64 {
        let high = i64::from(self.bits(32));
        (high << 32).wrapping_add(i64::from(self.bits(32)))
    }
}
use crate::surface::{AIR, Palette};
use crate::zoom;


// --- providers ------------------------------------------------------------

/// A height given from the bottom or top of the world, or absolutely.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Anchor {
    /// Worked out when read (see `GEN_RANGE`).
    Absolute(i32),
}

thread_local! {
    /// The lowest and highest layers of the world features are being read for:
    /// heights given from the bottom or top are worked out from these as they are read.
    static GEN_RANGE: std::cell::Cell<(i32, i32)> = const { std::cell::Cell::new((-64, 319)) };
    /// The sea level of that world (heights may be given relative to it).
    static GEN_SEA: std::cell::Cell<i32> = const { std::cell::Cell::new(63) };
}

/// The heights of a world that features need: the layers generated (the
/// nether's 0 to 127), the world's own bottom and top (the nether's 0 to 255,
/// which the game's features stay within), and its sea level.
#[derive(Debug, Clone, Copy)]
pub struct Bounds {
    pub generated: (i32, i32),
    pub level: (i32, i32),
    pub sea_level: i32,
}

impl Bounds {
    pub const OVERWORLD: Self = Self { generated: (-64, 319), level: (-64, 319), sea_level: 63 };
    pub const NETHER: Self = Self { generated: (0, 127), level: (0, 255), sea_level: 32 };
    pub const END: Self = Self { generated: (0, 127), level: (0, 255), sea_level: 0 };
}

/// Reads something for a generator with these layers, which heights are measured by.
pub(crate) fn within<T>(layers: (i32, i32), sea_level: i32, read: impl FnOnce() -> T) -> T {
    let before = (GEN_RANGE.replace(layers), GEN_SEA.replace(sea_level));
    let made = read();
    GEN_RANGE.set(before.0);
    GEN_SEA.set(before.1);
    made
}

impl Anchor {
    fn parse(v: &Value) -> Option<Self> {
        let (bottom, top) = GEN_RANGE.get();
        if let Some(n) = v.get("absolute") {
            return Some(Self::Absolute(n.as_i64()? as i32));
        }
        if let Some(n) = v.get("above_bottom") {
            return Some(Self::Absolute(bottom + n.as_i64()? as i32));
        }
        if let Some(n) = v.get("relative_to_sea_level") {
            return Some(Self::Absolute(GEN_SEA.get() + n.as_i64()? as i32));
        }
        v.get("below_top").map(|n| Self::Absolute(top - n.as_i64().unwrap_or(0) as i32))
    }

    fn resolve(self) -> i32 {
        let Self::Absolute(y) = self;
        y
    }
}

fn type_of(v: &Value) -> &str {
    v["type"].as_str().map_or("", |t| t.strip_prefix("minecraft:").unwrap_or(t))
}

#[derive(Debug, Clone)]
pub(crate) enum IntProvider {
    Constant(i32),
    Uniform(i32, i32),
    BiasedToBottom(i32, i32),
    Trapezoid(i32, i32, i32),
    VeryBiasedToBottom(i32, i32),
    Clamped(Box<IntProvider>, i32, i32),
    ClampedNormal(f32, f32, f32, f32),
    /// Picks one of the providers by weight, then samples it.
    Weighted(Vec<(IntProvider, u32)>, u32),
}

impl IntProvider {
    pub(crate) fn parse(v: &Value) -> Option<Self> {
        crate::packs::known(Self::read(v), v)
    }

    fn read(v: &Value) -> Option<Self> {
        if let Some(n) = v.as_i64() {
            return Some(Self::Constant(n as i32));
        }
        match type_of(v) {
            "constant" => return Some(Self::Constant(v["value"].as_i64()? as i32)),
            "weighted_list" => {
                let list = v["distribution"]
                    .as_array()?
                    .iter()
                    .map(|e| Some((IntProvider::parse(&e["data"])?, e["weight"].as_u64()? as u32)))
                    .collect::<Option<Vec<_>>>()?;
                let total = list.iter().map(|e| e.1).sum();
                return (total > 0).then_some(Self::Weighted(list, total));
            }
            "clamped" => return Some(Self::Clamped(Box::new(IntProvider::parse(&v["source"])?), v["min_inclusive"].as_i64()? as i32, v["max_inclusive"].as_i64()? as i32)),
            "clamped_normal" => return Some(Self::ClampedNormal(v["mean"].as_f64()? as f32, v["deviation"].as_f64()? as f32, v["min_inclusive"].as_f64()? as f32, v["max_inclusive"].as_f64()? as f32)),
            "trapezoid" => return Some(Self::Trapezoid(v["min"].as_i64()? as i32, v["max"].as_i64()? as i32, v.get("plateau").and_then(Value::as_i64).unwrap_or(0) as i32)),
            _ => {}
        }
        let (min, max) = (v["min_inclusive"].as_i64()? as i32, v["max_inclusive"].as_i64()? as i32);
        match type_of(v) {
            "uniform" => Some(Self::Uniform(min, max)),
            "biased_to_bottom" => Some(Self::BiasedToBottom(min, max)),
            "very_biased_to_bottom" => Some(Self::VeryBiasedToBottom(min, max)),
            _ => None,
        }
    }

    /// The range of numbers it gives (a clamped one is cut to its limits).
    fn range(&self) -> Option<(i32, i32)> {
        match self {
            Self::Clamped(source, min, max) => {
                let (lo, hi) = source.range()?;
                Some(((*min).max(lo), (*max).min(hi)))
            }
            other => other.bounds(),
        }
    }

    /// The smallest and largest number it can give, for the simple kinds.
    fn bounds(&self) -> Option<(i32, i32)> {
        match self {
            Self::Constant(n) => Some((*n, *n)),
            Self::Uniform(a, b) | Self::BiasedToBottom(a, b) | Self::VeryBiasedToBottom(a, b) => Some((*a, *b)),
            _ => None,
        }
    }

    pub(crate) fn sample<R: crate::random::Rng>(&self, random: &mut R) -> i32 {
        if let Self::Weighted(list, total) = self {
            let mut pick = random.next_int_bounded(*total as i32);
            for (provider, weight) in list {
                pick -= *weight as i32;
                if pick < 0 {
                    return provider.sample(random);
                }
            }
            return list[0].0.sample(random);
        }
        match self {
            Self::Clamped(source, min, max) => return i64::from(source.sample(random)).clamp(i64::from(*min), i64::from(*max)) as i32,
            Self::ClampedNormal(mean, deviation, min, max) => {
                let value = mean + random.next_gaussian() as f32 * deviation;
                return value.clamp(*min, *max) as i32;
            }
            _ => {}
        }
        match *self {
            Self::Constant(n) => n,
            Self::Clamped(..) | Self::ClampedNormal(..) => unreachable!("handled above"),
            Self::VeryBiasedToBottom(min, max) => {
                let a = random.next_int_bounded(max - min + 1) + 1;
                let b = random.next_int_bounded(a) + 1;
                min + random.next_int_bounded(b)
            }
            Self::Uniform(min, max) => random.next_int_bounded(max - min + 1) + min,
            Self::BiasedToBottom(min, max) => {
                let inner = random.next_int_bounded(max - min + 1) + 1;
                min + random.next_int_bounded(inner)
            }
            Self::Weighted(..) => unreachable!("handled above"),
            Self::Trapezoid(min, max, plateau) => {
                if plateau == 0 && max == -min {
                    let first = random.next_int_bounded(max + 1);
                    return first - random.next_int_bounded(max + 1);
                }
                let range = max - min;
                if plateau == range {
                    return random.next_int_bounded(max - min + 1) + min;
                }
                let plateau_start = (range - plateau) / 2;
                let plateau_end = range - plateau_start;
                let first = random.next_int_bounded(plateau_end + 1);
                let second = random.next_int_bounded(plateau_start + 1);
                min + first + second
            }
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) enum HeightProvider {
    Constant(Anchor),
    Uniform(Anchor, Anchor),
    Trapezoid(Anchor, Anchor, i32),
    BiasedToBottom(Anchor, Anchor, i32),
    VeryBiasedToBottom(Anchor, Anchor, i32),
    /// Picks one of these by weight.
    Weighted(Vec<(HeightProvider, u32)>),
}

/// `Mth.nextInt`: a number from `min` to `max`, both included.
fn between<R: crate::random::Rng>(random: &mut R, min: i32, max: i32) -> i32 {
    if min >= max { min } else { random.next_int_bounded(max - min + 1) + min }
}

impl HeightProvider {
    pub(crate) fn parse(v: &Value) -> Option<Self> {
        crate::packs::known(Self::read(v), v)
    }

    fn read(v: &Value) -> Option<Self> {
        match type_of(v) {
            "constant" => return Some(Self::Constant(Anchor::parse(&v["value"])?)),
            "weighted_list" => {
                let list = v["distribution"].as_array()?.iter().map(|e| Some((Self::parse(&e["data"])?, e["weight"].as_u64()? as u32))).collect::<Option<Vec<_>>>()?;
                return list.iter().any(|e| e.1 > 0).then_some(Self::Weighted(list));
            }
            _ => {}
        }
        if let Some(anchor) = Anchor::parse(v) {
            return Some(Self::Constant(anchor));
        }
        let (min, max) = (Anchor::parse(&v["min_inclusive"])?, Anchor::parse(&v["max_inclusive"])?);
        let number = |key: &str, default: i32| v.get(key).and_then(Value::as_i64).map_or(default, |n| n as i32);
        match type_of(v) {
            "uniform" => Some(Self::Uniform(min, max)),
            "trapezoid" => Some(Self::Trapezoid(min, max, number("plateau", 0))),
            "biased_to_bottom" => Some(Self::BiasedToBottom(min, max, number("inner", 1))),
            "very_biased_to_bottom" => Some(Self::VeryBiasedToBottom(min, max, number("inner", 1))),
            _ => None,
        }
    }

    pub(crate) fn sample<R: crate::random::Rng>(&self, random: &mut R) -> i32 {
        if let Self::Weighted(list) = self {
            let mut pick = random.next_int_bounded(list.iter().map(|e| e.1).sum::<u32>() as i32);
            for (provider, weight) in list {
                pick -= *weight as i32;
                if pick < 0 {
                    return provider.sample(random);
                }
            }
        }
        match *self {
            Self::Weighted(ref list) => list[0].0.sample(random),
            Self::Constant(a) => a.resolve(),
            Self::Uniform(a, b) => {
                let (min, max) = (a.resolve(), b.resolve());
                if min > max { min } else { random.next_int_bounded(max - min + 1) + min }
            }
            Self::Trapezoid(a, b, plateau) => {
                let (min, max) = (a.resolve(), b.resolve());
                if min > max {
                    return min;
                }
                let range = max - min;
                if plateau >= range {
                    return random.next_int_bounded(max - min + 1) + min;
                }
                let plateau_start = (range - plateau) / 2;
                let plateau_end = range - plateau_start;
                let first = random.next_int_bounded(plateau_end + 1);
                let second = random.next_int_bounded(plateau_start + 1);
                min + first + second
            }
            Self::BiasedToBottom(a, b, inner) => {
                let (min, max) = (a.resolve(), b.resolve());
                if max - min - inner + 1 <= 0 {
                    return min;
                }
                let limit = random.next_int_bounded(max - min - inner + 1);
                random.next_int_bounded(limit + inner) + min
            }
            Self::VeryBiasedToBottom(a, b, inner) => {
                let (min, max) = (a.resolve(), b.resolve());
                if max - min - inner + 1 <= 0 {
                    return min;
                }
                let upper = between(random, min + inner, max);
                let biased_upper = between(random, min, upper - 1);
                between(random, min, biased_upper - 1 + inner)
            }
        }
    }
}

// --- block tests ------------------------------------------------------------

fn bare(name: &str) -> &str {
    name.strip_prefix("minecraft:").unwrap_or(name)
}

/// All the blocks of a tag, following tags that include other tags.
fn tag_members(data: &Data, tag: &str, out: &mut HashSet<String>) {
    let Some(entry) = data.block_tag(tag) else { return };
    for value in entry["values"].as_array().into_iter().flatten() {
        let name = value.as_str().unwrap_or("");
        if let Some(inner) = name.strip_prefix('#') {
            tag_members(data, inner, out);
        } else {
            out.insert(bare(name).to_owned());
        }
    }
}

/// The blocks of a tag in the order the game holds them.
fn tag_list(data: &Data, tag: &str, out: &mut Vec<String>) {
    let Some(entry) = data.block_tag(tag) else { return };
    for value in entry["values"].as_array().into_iter().flatten() {
        let name = value.as_str().unwrap_or("");
        if let Some(inner) = name.strip_prefix('#') {
            tag_list(data, inner, out);
        } else if !out.iter().any(|n| n == bare(name)) {
            out.push(bare(name).to_owned());
        }
    }
}

/// A step in one of the six directions, by its name.
fn direction(v: &Value) -> Option<(i32, i32, i32)> {
    Some(match v.as_str()? {
        "down" => (0, -1, 0),
        "up" => (0, 1, 0),
        "north" => (0, 0, -1),
        "south" => (0, 0, 1),
        "west" => (-1, 0, 0),
        "east" => (1, 0, 0),
        _ => return None,
    })
}

/// Blocks by name or tag, one or a list (`HolderSet`).
fn block_set(data: &Data, v: &Value) -> HashSet<String> {
    let mut set = HashSet::new();
    for name in v.as_array().into_iter().flatten().chain(v.is_string().then_some(v)).filter_map(Value::as_str) {
        match name.strip_prefix('#') {
            Some(tag) => tag_members(data, tag, &mut set),
            None => {
                set.insert(bare(name).to_owned());
            }
        }
    }
    set
}

#[derive(Debug)]
enum Rule {
    AlwaysTrue,
    Tag(HashSet<String>),
    Block(String),
    AnyOf(Vec<Rule>),
    AllOf(Vec<Rule>),
    Not(Box<Rule>),
    Height(i32, i32),
    /// Exactly this state.
    State(String),
    /// The inner one, a share of the time.
    Sometimes(Box<Rule>, f32),
}

impl Rule {
    fn parse(data: &Data, v: &Value) -> Option<Self> {
        crate::packs::known(Self::read(data, v), v)
    }

    fn read(data: &Data, v: &Value) -> Option<Self> {
        let kind = v["predicate_type"].as_str()?;
        let rules = |key: &str| -> Option<Vec<Rule>> { v[key].as_array()?.iter().map(|r| Rule::parse(data, r)).collect() };
        Some(match bare(kind) {
            "always_true" => Self::AlwaysTrue,
            "tag_match" => {
                let mut set = HashSet::new();
                tag_members(data, v["tag"].as_str()?, &mut set);
                Self::Tag(set)
            }
            "block_match" => Self::Block(bare(v["block"].as_str()?).to_owned()),
            "any_of" => Self::AnyOf(rules("rules")?),
            "all_of" => Self::AllOf(rules("rules")?),
            "not" => Self::Not(Box::new(Rule::parse(data, &v["rule"])?)),
            "blockstate_match" => Self::State(spec_of_state(&v["block_state"])?),
            "random_block_match" => Self::Sometimes(Box::new(Self::Block(bare(v["block"].as_str()?).to_owned())), v["probability"].as_f64()? as f32),
            "random_blockstate_match" => Self::Sometimes(Box::new(Self::State(spec_of_state(&v["block_state"])?)), v["probability"].as_f64()? as f32),
            "height_match" => Self::Height(v["min_inclusive"].as_i64()? as i32, v["max_inclusive"].as_i64()? as i32),
            _ => return None,
        })
    }

    fn test(&self, ctx: &Ctx, id: u16, y: i32, random: &mut Wg) -> bool {
        match self {
            Self::AlwaysTrue => true,
            Self::Tag(set) => set.contains(ctx.name(id)),
            Self::Block(name) => name == ctx.name(id),
            Self::AnyOf(rules) => rules.iter().any(|r| r.test(ctx, id, y, random)),
            Self::AllOf(rules) => rules.iter().all(|r| r.test(ctx, id, y, random)),
            Self::Not(rule) => !rule.test(ctx, id, y, random),
            Self::State(spec) => ctx.names.get(usize::from(id)) == Some(spec),
            Self::Sometimes(rule, share) => rule.test(ctx, id, y, random) && random.next_float() < *share,
            Self::Height(min, max) => *min <= y && y <= *max,
        }
    }
}

// --- the world a feature sees ----------------------------------------------

/// Bits describing a block, per palette entry.
const FLAG_NOT_AIR: u8 = 1;
/// Stops movement (the ground).
const FLAG_GROUND: u8 = 2;
/// Stops movement or holds a fluid.
const FLAG_MOTION: u8 = 4;
/// Stops movement, not counting leaves.
const FLAG_GROUND_NO_LEAVES: u8 = 8;
/// Stops movement or holds a fluid, not counting leaves.
const FLAG_MOTION_NO_LEAVES: u8 = 16;

/// A chunk's live heights: one above the highest block each of the two height
/// maps world generation keeps up to date counts, per column (`z * 16 + x`).
pub type Heights = [[i32; 256]; 2];

/// A chunk as a region takes it. The blocks are shared until a feature writes
/// into them, so chunks no feature touches are never copied.
#[derive(Clone)]
pub struct ChunkInput {
    pub blocks: std::sync::Arc<Vec<u16>>,
    pub biomes: std::sync::Arc<Vec<[u16; 64]>>,
    pub heights: Heights,
}

struct Chunk {
    blocks: std::sync::Arc<Vec<u16>>,
    biomes: std::sync::Arc<Vec<[u16; 64]>>,
    heights: Heights,
    /// The other height maps are worked out the first time something asks and
    /// then not kept up to date, as in the game while a chunk is generated.
    snapshots: [std::cell::OnceCell<[i32; 256]>; 4],
}

/// Which heights a feature may ask about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Heightmap {
    /// `OCEAN_FLOOR_WG`: the highest ground (blocks that stop movement; not water, not plants). Kept up to date.
    OceanFloorWg,
    /// `WORLD_SURFACE_WG`: the highest block that is not air. Kept up to date.
    SurfaceWg,
    /// `OCEAN_FLOOR`, as it was when first asked for.
    OceanFloor,
    /// `WORLD_SURFACE`, as it was when first asked for.
    Surface,
    /// `MOTION_BLOCKING`: ground or fluid, as it was when first asked for.
    MotionBlocking,
    /// `MOTION_BLOCKING_NO_LEAVES`, as it was when first asked for.
    MotionBlockingNoLeaves,
}

impl Heightmap {
    fn flag(self) -> u8 {
        match self {
            Self::OceanFloorWg | Self::OceanFloor => FLAG_GROUND,
            Self::SurfaceWg | Self::Surface => FLAG_NOT_AIR,
            Self::MotionBlocking => FLAG_MOTION,
            Self::MotionBlockingNoLeaves => FLAG_MOTION_NO_LEAVES,
        }
    }

    /// Where the live heights are, for the two the game keeps current.
    fn live(self) -> Option<usize> {
        match self {
            Self::OceanFloorWg => Some(0),
            Self::SurfaceWg => Some(1),
            _ => None,
        }
    }

    fn snapshot_index(self) -> usize {
        match self {
            Self::OceanFloor => 0,
            Self::Surface => 1,
            Self::MotionBlocking => 2,
            _ => 3,
        }
    }

    fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "OCEAN_FLOOR_WG" => Self::OceanFloorWg,
            "WORLD_SURFACE_WG" => Self::SurfaceWg,
            "OCEAN_FLOOR" => Self::OceanFloor,
            "WORLD_SURFACE" => Self::Surface,
            "MOTION_BLOCKING" => Self::MotionBlocking,
            "MOTION_BLOCKING_NO_LEAVES" => Self::MotionBlockingNoLeaves,
            _ => return None,
        })
    }
}

const MAPS: [Heightmap; 2] = [Heightmap::OceanFloorWg, Heightmap::SurfaceWg];

/// Three by three chunks of finished terrain, the part of the world a chunk's
/// features can read and change.
pub struct Region {
    center: (i32, i32),
    chunks: Vec<Chunk>,
    zoom_seed: i64,
    /// Per palette entry: what kind of block it is.
    flags: std::sync::Arc<Vec<u8>>,
    /// Every block written: `(chunk of the nine, index in the chunk, block)`, in order.
    changes: Vec<(u8, u32, u16)>,
    /// The world's own random for the chunk being made, which a few blocks ask instead of their feature's.
    level_random: Option<crate::random::Random>,
    /// Whether a structure is being placed, and the blocks structures wrote last: `(chunk of the nine, index)`.
    placing_structure: bool,
    /// The place the structure being placed is measured from (the middle of its
    /// first piece, at its bottom), for rules that go by distance from it.
    structure_reference: Option<(i32, i32, i32)>,
    by_structure: HashSet<(u8, u32)>,
    /// Containers placed, with the loot table each is to be filled from.
    loot: Vec<((i32, i32, i32), String)>,
    /// The creatures structures come with: where each stands and its kind.
    creatures: Vec<((i32, i32, i32), String)>,
}

fn column_index(x: i32, y: i32, z: i32) -> usize {
    ((z * 16 + x) * tall() + (y - low_y())) as usize
}

impl Region {
    /// The height maps of a chunk's blocks.
    pub fn heights_of(blocks: &[u16], flags: &[u8]) -> Heights {
        let mut heights = [[low_y(); 256]; 2];
        for col in 0..256 {
            let base = col * tall() as usize;
            let column = &blocks[base..base + tall() as usize];
            for map in MAPS {
                if let Some(top) = column.iter().rposition(|&b| flags[usize::from(b)] & map.flag() != 0) {
                    heights[map.live().unwrap_or(0)][col] = low_y() + top as i32 + 1;
                }
            }
        }
        heights
    }

    /// `chunks` are the nine chunks, row by row from the north west one,
    /// around chunk `center`.
    pub fn new(center: (i32, i32), chunks: Vec<ChunkInput>, zoom_seed: i64, flags: std::sync::Arc<Vec<u8>>) -> Self {
        assert_eq!(chunks.len(), 9);
        let chunks = chunks.into_iter().map(|c| Chunk { blocks: c.blocks, biomes: c.biomes, heights: c.heights, snapshots: Default::default() }).collect();
        Self { center, chunks, zoom_seed, flags, changes: Vec::new(), level_random: None, placing_structure: false, structure_reference: None, by_structure: HashSet::new(), loot: Vec::new(), creatures: Vec::new() }
    }

    /// Takes the chunk's own random out for use (made on first use, at the middle chunk's corner).
    fn take_level_random(&mut self, ctx: &Ctx) -> crate::random::Random {
        self.level_random.take().unwrap_or_else(|| ctx.region_factory.at(self.center.0 * 16, 0, self.center.1 * 16))
    }

    fn put_level_random(&mut self, random: crate::random::Random) {
        self.level_random = Some(random);
    }

    fn slot(&self, x: i32, z: i32) -> Option<usize> {
        let (dx, dz) = ((x >> 4) - self.center.0, (z >> 4) - self.center.1);
        ((-1..=1).contains(&dx) && (-1..=1).contains(&dz)).then(|| ((dz + 1) * 3 + dx + 1) as usize)
    }

    /// The block at a place, air above and below the world and outside the region.
    pub fn get(&self, x: i32, y: i32, z: i32) -> u16 {
        if !(low_y()..=high_y()).contains(&y) {
            return AIR;
        }
        match self.slot(x, z) {
            Some(slot) => self.chunks[slot].blocks[column_index(x & 15, y, z & 15)],
            None => AIR,
        }
    }

    /// Whether the game lets features write here: inside the region, within the world.
    pub fn can_write(&self, x: i32, y: i32, z: i32) -> bool {
        (low_y()..=high_y()).contains(&y) && self.slot(x, z).is_some()
    }

    /// Writes a block without touching the height maps (what the game does
    /// when a feature writes straight into a chunk section).
    pub fn set_in_section(&mut self, x: i32, y: i32, z: i32, block: u16) {
        #[cfg(test)]
        if std::env::var("DBGSET").is_ok_and(|v| v == format!("{x},{y},{z}")) {
            println!("RS SET {x} {y} {z} {block}");
        }
        if let Some(slot) = self.slot(x, z) {
            let index = column_index(x & 15, y, z & 15);
            std::sync::Arc::make_mut(&mut self.chunks[slot].blocks)[index] = block;
            self.changes.push((slot as u8, index as u32, block));
            self.note_writer(slot as u8, index as u32);
        }
    }

    /// Writes a block and keeps the height maps as the game does.
    pub fn set(&mut self, x: i32, y: i32, z: i32, block: u16) -> bool {
        if !self.can_write(x, y, z) {
            return false;
        }
        #[cfg(test)]
        if std::env::var("DBGWRITES").is_ok() {
            println!("RS W {x} {y} {z} {block}");
        }
        let Some(slot) = self.slot(x, z) else { return false };
        let (lx, lz) = (x & 15, z & 15);
        let index = column_index(lx, y, lz);
        std::sync::Arc::make_mut(&mut self.chunks[slot].blocks)[index] = block;
        self.changes.push((slot as u8, index as u32, block));
        self.note_writer(slot as u8, index as u32);
        let col = (lz * 16 + lx) as usize;
        for map in MAPS {
            let current = self.chunks[slot].heights[map.live().unwrap_or(0)][col];
            if y <= current - 2 {
                continue;
            }
            let counts = self.flags[usize::from(block)] & map.flag() != 0;
            let next = if counts {
                if y >= current { y + 1 } else { current }
            } else if current - 1 == y {
                let blocks = &self.chunks[slot].blocks;
                (low_y()..y)
                    .rev()
                    .find(|&below| self.flags[usize::from(blocks[column_index(lx, below, lz)])] & map.flag() != 0)
                    .map_or(low_y(), |below| below + 1)
            } else {
                current
            };
            self.chunks[slot].heights[map.live().unwrap_or(0)][col] = next;
        }
        true
    }

    /// The first free layer above the highest block the map counts (what the
    /// game's world generation region answers), `MIN_Y` for an empty column.
    pub fn height(&self, map: Heightmap, x: i32, z: i32) -> i32 {
        let Some(slot) = self.slot(x, z) else { return low_y() };
        let col = ((z & 15) * 16 + (x & 15)) as usize;
        let chunk = &self.chunks[slot];
        if let Some(live) = map.live() {
            return chunk.heights[live][col];
        }
        chunk.snapshots[map.snapshot_index()].get_or_init(|| {
            let mut heights = [low_y(); 256];
            for (c, height) in heights.iter_mut().enumerate() {
                let base = c * tall() as usize;
                let column = &chunk.blocks[base..base + tall() as usize];
                if let Some(top) = column.iter().rposition(|&b| self.flags[usize::from(b)] & map.flag() != 0) {
                    *height = low_y() + top as i32 + 1;
                }
            }
            heights
        })[col]
    }

    /// The biome (as a number) of a block, smoothed between the stored 4-block cells.
    pub fn biome_at(&self, x: i32, y: i32, z: i32) -> u16 {
        let (qx, qy, qz) = zoom::cell_for_block(self.zoom_seed, x, y, z);
        // The game clamps the height of the cell to the world.
        let qy = qy.clamp(low_y() >> 2, ((low_y() + tall()) >> 2) - 1);
        let slot = self.slot(qx * 4, qz * 4).unwrap_or(4);
        let section = (((qy - (low_y() >> 2)) >> 2).clamp(0, tall() / 16 - 1)) as usize;
        let local_y = (qy - (low_y() >> 2)).rem_euclid(4);
        self.chunks[slot].biomes[section][(local_y * 16 + (qz & 3) * 4 + (qx & 3)) as usize]
    }

    fn all_biomes(&self) -> BTreeSet<u16> {
        self.chunks.iter().flat_map(|c| c.biomes.iter().flatten().copied()).collect()
    }

    /// The blocks of one of the nine chunks (row by row from the north west one).
    pub fn blocks_of(&self, slot: usize) -> &[u16] {
        &self.chunks[slot].blocks
    }

    pub fn into_blocks(self) -> Vec<Vec<u16>> {
        self.chunks.into_iter().map(|c| std::sync::Arc::try_unwrap(c.blocks).unwrap_or_else(|shared| (*shared).clone())).collect()
    }

    /// Every block the features wrote, in order (a later write wins).
    fn note_writer(&mut self, slot: u8, index: u32) {
        if self.placing_structure {
            self.by_structure.insert((slot, index));
        } else if !self.by_structure.is_empty() {
            self.by_structure.remove(&(slot, index));
        }
    }

    /// The blocks whose last writer was a structure: `(chunk of the nine, index in the chunk)`.
    pub fn take_structure_writes(&mut self) -> HashSet<(u8, u32)> {
        std::mem::take(&mut self.by_structure)
    }

    /// Remembers that the container at a spot holds a loot table's loot.
    pub fn note_loot(&mut self, pos: (i32, i32, i32), table: &str) {
        self.loot.push((pos, table.to_owned()));
    }

    /// Remembers that a structure comes with a creature at a spot.
    pub fn note_creature(&mut self, pos: (i32, i32, i32), kind: &str) {
        self.creatures.push((pos, kind.to_owned()));
    }

    /// The creatures structures come with.
    pub fn take_creatures(&mut self) -> Vec<((i32, i32, i32), String)> {
        std::mem::take(&mut self.creatures)
    }

    /// The containers placed and their loot tables.
    pub fn take_loot(&mut self) -> Vec<((i32, i32, i32), String)> {
        std::mem::take(&mut self.loot)
    }

    pub fn into_changes(self) -> Vec<(u8, u32, u16)> {
        self.changes
    }
}

// --- what the features know about blocks -----------------------------------------

/// How a plant lives: what it needs under it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Needs {
    /// A block that supports vegetation (dirt, grass, ...).
    Vegetation,
    /// A block of the tag `supports_` and the plant's name (the nether's roots, fungi and sprouts).
    Supports(&'static str),
    /// Soul fire: on soul sand or soul soil.
    SoulFireBase,
    /// A block that supports dry vegetation (sand, terracotta, dirt, ...).
    Dry,
    /// Any full block under it.
    Sturdy,
    /// Nothing.
    Nothing,
    /// Sugar cane: a soil with water beside it, or more cane.
    Cane,
    /// Cactus: sand, with nothing solid beside it.
    Cactus,
    /// A lily pad: on water with nothing on top of it.
    LilyPad,
    /// Snow: on anything with a full top but ice and barriers.
    Snow,
    /// Hangs from a sturdy block, not in water.
    Ceiling,
    /// On a sturdy block below.
    SturdyBelow,
    /// A small dripleaf: on clay or moss, or in water on anything plants grow on.
    SmallDripleaf,
    /// An azalea bush: on what supports azaleas.
    Azalea,
    /// A carpet: on anything but air.
    OnSomething,
    /// A mangrove propagule: on anything that supports vegetation, or clay.
    Propagule,
    /// Seagrass: on a sturdy block that is not magma, in water.
    Seagrass,
    /// Tall seagrass: like seagrass, with a source of water at the spot.
    TallSeagrass,
    /// A sea pickle: on anything with a top face.
    SeaPickle,
    /// A mushroom: on a full block (the game also wants it dark, which
    /// it always is while the world is made).
    Mushroom,
}

#[derive(Debug, Clone, Copy)]
struct Plant {
    needs: Needs,
    /// Two blocks tall: placed as a lower and an upper half.
    double: bool,
}

/// The plants the features here can place, by block name (without properties).
impl Plant {
    /// Any other block: it stands wherever it is put.
    const ANY: Self = Self { needs: Needs::Nothing, double: false };
}

fn plant_named(base: &str) -> Option<Plant> {
    let single = |needs| Some(Plant { needs, double: false });
    let double = Some(Plant { needs: Needs::Vegetation, double: true });
    match base {
        "tall_grass" | "large_fern" | "sunflower" | "lilac" | "rose_bush" | "peony" => double,
        "short_grass" | "fern" | "dandelion" | "poppy" | "blue_orchid" | "allium" | "azure_bluet" | "red_tulip" | "orange_tulip" | "white_tulip" | "pink_tulip" | "oxeye_daisy" | "cornflower" | "lily_of_the_valley" | "bush" | "sweet_berry_bush" | "wildflowers" | "red_shrub" | "closed_eyeblossom" | "open_eyeblossom" | "pink_petals" => single(Needs::Vegetation),
        "dead_bush" | "short_dry_grass" | "tall_dry_grass" => single(Needs::Dry),
        "leaf_litter" => single(Needs::Sturdy),
        "melon" | "pumpkin" | "sculk_catalyst" | "sculk_shrieker" | "potent_sulfur" | "tuff" | "basalt" => single(Needs::Nothing),
        coral if coral.ends_with("_coral_block") || coral.ends_with("_coral_wall_fan") => single(Needs::Nothing),
        coral if coral.ends_with("_coral") || coral.ends_with("_coral_fan") => single(Needs::SturdyBelow),
        "sugar_cane" => single(Needs::Cane),
        "cactus" => single(Needs::Cactus),
        "lily_pad" => single(Needs::LilyPad),
        "brown_mushroom" | "red_mushroom" => single(Needs::Mushroom),
        "firefly_bush" => single(Needs::Vegetation),
        "seagrass" => single(Needs::Seagrass),
        "snow" => single(Needs::Snow),
        "spore_blossom" => single(Needs::Ceiling),
        "ice_crystal" | "fire" => single(Needs::SturdyBelow),
        "soul_fire" => single(Needs::SoulFireBase),
        "crimson_roots" => single(Needs::Supports("crimson_roots")),
        "warped_roots" => single(Needs::Supports("warped_roots")),
        "crimson_fungus" => single(Needs::Supports("crimson_fungus")),
        "warped_fungus" => single(Needs::Supports("warped_fungus")),
        "nether_sprouts" => single(Needs::Supports("nether_sprouts")),
        "tall_seagrass" => Some(Plant { needs: Needs::TallSeagrass, double: true }),
        "sea_pickle" => single(Needs::SeaPickle),
        sapling if sapling.ends_with("_sapling") => single(Needs::Vegetation),
        "mangrove_propagule" => single(Needs::Propagule),
        "pale_moss_carpet" | "moss_carpet" => single(Needs::OnSomething),
        "azalea" | "flowering_azalea" => single(Needs::Azalea),
        "small_dripleaf" => Some(Plant { needs: Needs::SmallDripleaf, double: true }),
        _ => None,
    }
}

fn base_name(name: &str) -> &str {
    name.split('[').next().unwrap_or(name)
}

/// What the features need to know about blocks, by palette entry.
struct Ctx {
    /// Per palette entry: whether the game calls the block solid.
    solid: Vec<bool>,
    /// The block number of water.
    water: u16,
    /// The world's seed.
    seed: i64,
    climate: freeze::Climate,
    freeze_blocks: freeze::Blocks,
    /// The full name of each palette entry, with properties.
    names: Vec<String>,
    flags: std::sync::Arc<Vec<u8>>,
    plants: Vec<Option<Plant>>,
    supports_vegetation: HashSet<String>,
    supports_dry_vegetation: HashSet<String>,
    supports_azalea: HashSet<String>,
    replaceable: HashSet<String>,
    supports_sugar_cane: HashSet<String>,
    supports_cactus: HashSet<String>,
    replaceable_by_trees: HashSet<String>,
    logs: HashSet<String>,
    leaves: HashSet<String>,
    replaceable_by_mushrooms: HashSet<String>,
    cannot_support_seagrass: HashSet<String>,
    cannot_replace_below: HashSet<String>,
    features_cannot_replace: HashSet<String>,
    /// The biome no mineshaft is dug through (the deep dark).
    mineshaft_blocking: Option<u16>,
    /// The leaf blocks trees make, by palette entry.
    leaf_info: tree::LeafInfo,
    carpet: moss::Carpet,
    /// Palette entry by full name, for turning one state into another.
    ids: HashMap<String, u16>,
    supports_small_dripleaf: HashSet<String>,
    /// The nether plants' `supports_` tags, by plant.
    supports: HashMap<&'static str, HashSet<String>>,
    soul_fire_base: HashSet<String>,
    /// What chorus plants grow on.
    supports_chorus: HashSet<String>,
    /// The world's lowest and highest layer, and how many layers are generated.
    level: (i32, i32),
    gen_depth: i32,
    /// Makes each chunk's own random.
    region_factory: crate::random::PositionalFactory,
}

impl Ctx {
    fn name(&self, id: u16) -> &str {
        self.names.get(usize::from(id)).map_or("", |n| base_name(n))
    }

    /// The game's `isSolid`: a block with a big collision box.
    fn is_solid(&self, id: u16) -> bool {
        self.solid.get(usize::from(id)).copied().unwrap_or(false)
    }

    /// A block with a full collision box (growths cling to it).
    fn full_collision(&self, id: u16) -> bool {
        if self.flags[usize::from(id)] & FLAG_GROUND == 0 {
            return false;
        }
        let name = self.name(id);
        !(name.ends_with("_slab") || name.ends_with("_stairs") || name.ends_with("_fence") || name.ends_with("_wall") || name == "cactus" || name == "bamboo" || name == "snow" || name == "pointed_dripstone" || name == "sea_pickle" || name == "lily_pad" || name == "sculk_sensor" || name == "sculk_shrieker" || name == "sculk_vein" || name == "glow_lichen" || name == "amethyst_cluster" || name.ends_with("_amethyst_bud") || name.ends_with("chain") || name == "iron_bars" || name.ends_with("_pane") || name.ends_with("lantern"))
    }

    /// Whether one face of a block is whole (0 down, 1 up, then the sides).
    fn face_full(&self, id: u16, face: usize) -> bool {
        match self.name(id) {
            "sculk_sensor" | "sculk_shrieker" => face == 0,
            // Not a whole cube to the game's collision, but whole to lean on.
            "soul_sand" | "mud" | "shulker_box" => true,
            "composter" => face != 1,
            name if name.ends_with("_stairs") || name.ends_with("_slab") => self.part_face_full(id, face),
            name => template::full_block(name) && self.full_collision(id),
        }
    }

    /// The same for stairs and slabs: the bottom or top they lie on, and the back of a stair.
    fn part_face_full(&self, id: u16, face: usize) -> bool {
        let full = self.names.get(usize::from(id)).map_or("", String::as_str);
        let has = |prop: &str| full.contains(prop);
        if face < 2 {
            let (half, kind) = [("half=bottom", "type=bottom"), ("half=top", "type=top")][face];
            return has("type=double") || has(half) || has(kind);
        }
        // Round the compass, so that the next one is to the right.
        const ROUND: [&str; 4] = ["facing=north", "facing=east", "facing=south", "facing=west"];
        let Some(back) = ROUND.iter().position(|f| has(f)) else { return has("type=double") };
        let side = [0, 2, 3, 1][face - 2];
        if has("shape=outer") {
            return false;
        }
        side == back || has("shape=inner_left") && side == (back + 3) % 4 || has("shape=inner_right") && side == (back + 1) % 4
    }

    /// A block with a full top face (kelp, seagrass and the like stand on it).
    fn sturdy(&self, id: u16) -> bool {
        if self.flags[usize::from(id)] & FLAG_GROUND == 0 {
            return false;
        }
        let name = self.name(id);
        !(name.ends_with("leaves") || name.ends_with("_slab") || name.ends_with("_stairs") || name.ends_with("_fence") || name.ends_with("_wall") || name.contains("glass") || name == "cactus" || name == "bamboo" || name == "pointed_dripstone" || name == "sculk_vein" || name == "glow_lichen" || name == "sculk_sensor" || name == "sculk_shrieker" || name == "amethyst_cluster" || name.ends_with("_amethyst_bud"))
    }

    /// Water that is a full block of it (a source or falling).
    fn is_source_water(&self, id: u16) -> bool {
        self.name(id) == "water" && self.names.get(usize::from(id)).is_some_and(|n| !n.contains('[') || n.contains("level=0") || n.contains("level=8"))
    }

    /// What fluid a block holds: 0 none, 1 water source, 2 other water, 3 lava.
    fn fluid_of(&self, id: u16) -> u8 {
        let name = self.name(id);
        let full = self.names.get(usize::from(id)).map_or("", String::as_str);
        match name {
            "water" => if self.is_source_water(id) { 1 } else { 2 },
            "lava" => 3,
            "seagrass" | "tall_seagrass" | "kelp" | "kelp_plant" | "bubble_column" => 1,
            _ if full.contains("waterlogged=true") => 1,
            _ => 0,
        }
    }

    /// A water or lava block that is a source (the plain block, or level 0).
    fn is_source(&self, id: u16) -> bool {
        self.names.get(usize::from(id)).is_some_and(|n| !n.contains('[') || n.contains("level=0"))
    }

    fn is_fluid(&self, id: u16) -> bool {
        matches!(self.name(id), "water" | "lava")
    }

    /// The same block with water in it (or without), if it comes both ways.
    fn waterlogged(&self, id: u16, wet: bool) -> u16 {
        let name = self.names.get(usize::from(id)).map_or("", String::as_str);
        let (from, to) = if wet { ("waterlogged=false", "waterlogged=true") } else { ("waterlogged=true", "waterlogged=false") };
        if !name.contains(from) {
            return id;
        }
        self.ids.get(&name.replace(from, to)).copied().unwrap_or(id)
    }

    /// Whether a plant could stay where it is put (the block under it holds it up).
    fn survives(&self, plant: Plant, region: &Region, x: i32, y: i32, z: i32) -> bool {
        let below = region.get(x, y - 1, z);
        match plant.needs {
            Needs::Vegetation => self.supports_vegetation.contains(self.name(below)),
            Needs::Dry => self.supports_dry_vegetation.contains(self.name(below)),
            Needs::OnSomething => below != AIR,
            Needs::Azalea => self.supports_azalea.contains(self.name(below)),
            Needs::SmallDripleaf => self.supports_small_dripleaf.contains(self.name(below)) || self.is_source_water(region.get(x, y, z)) && self.supports_vegetation.contains(self.name(below)),
            Needs::Propagule => self.supports_vegetation.contains(self.name(below)) || self.name(below) == "clay",
            Needs::Sturdy => self.flags[usize::from(below)] & FLAG_GROUND != 0,
            Needs::Nothing => true,
            Needs::Cane => {
                let name = self.name(below);
                name == "sugar_cane"
                    || (self.supports_sugar_cane.contains(name)
                        && [(1, 0), (-1, 0), (0, 1), (0, -1)].iter().any(|(dx, dz)| {
                            let side = self.name(region.get(x + dx, y - 1, z + dz));
                            side == "water" || side == "frosted_ice"
                        }))
            }
            Needs::Cactus => {
                let solid = |id: u16| self.flags[usize::from(id)] & FLAG_GROUND != 0;
                let beside = [(1, 0), (-1, 0), (0, 1), (0, -1)].iter().all(|(dx, dz)| {
                    let id = region.get(x + dx, y, z + dz);
                    !solid(id) && self.name(id) != "lava"
                });
                let name = self.name(below);
                beside && (name == "cactus" || self.supports_cactus.contains(name)) && !self.is_fluid(region.get(x, y + 1, z))
            }
            Needs::LilyPad => {
                let name = self.name(below);
                let source_water = name == "water" && self.is_source(below);
                (source_water || matches!(name, "ice" | "frosted_ice")) && !self.is_fluid(region.get(x, y, z))
            }
            Needs::Snow => !matches!(self.name(below), "ice" | "barrier") && (self.sturdy(below) || self.name(below) == "snow_block" || matches!(self.name(below), "honey_block" | "soul_sand" | "mud") || (self.name(below) == "snow" && self.names.get(usize::from(below)).is_some_and(|n| n.contains("layers=8")))),
            Needs::Ceiling => self.sturdy(region.get(x, y + 1, z)) && self.name(region.get(x, y, z)) != "water",
            Needs::SturdyBelow => self.sturdy(below),
            Needs::Supports(plant) => self.supports.get(plant).is_some_and(|set| set.contains(self.name(below))),
            Needs::SoulFireBase => self.soul_fire_base.contains(self.name(below)),
            Needs::Seagrass => self.sturdy(below) && !self.cannot_support_seagrass.contains(self.name(below)),
            Needs::TallSeagrass => self.sturdy(below) && !self.cannot_support_seagrass.contains(self.name(below)) && self.is_source_water(region.get(x, y, z)),
            Needs::SeaPickle => self.flags[usize::from(below)] & FLAG_GROUND != 0 && !self.name(below).ends_with("leaves") || self.sturdy(below),
            Needs::Mushroom => matches!(self.name(below), "podzol" | "mycelium") || tree::solid_render(self, below),
        }
    }
}

/// What each palette entry is, for the height maps: `ground` holds the names of
/// the blocks that count as stopping movement.
fn palette_flags(palette: &Palette, ground: &HashSet<String>, no_leaves: &HashSet<String>) -> Vec<u8> {
    (0..palette.len())
        .map(|i| {
            let base = base_name(palette.name(i as u16));
            let mut flags = 0;
            if base != "air" {
                flags |= FLAG_NOT_AIR;
            }
            if ground.contains(base) {
                flags |= FLAG_GROUND | FLAG_MOTION;
            }
            if no_leaves.contains(base) {
                flags |= FLAG_GROUND_NO_LEAVES | FLAG_MOTION_NO_LEAVES;
            }
            if matches!(base, "water" | "lava" | "seagrass" | "tall_seagrass" | "kelp" | "kelp_plant" | "bubble_column") || palette.name(i as u16).contains("waterlogged=true") {
                flags |= FLAG_MOTION | FLAG_MOTION_NO_LEAVES;
            }
            flags
        })
        .collect()
}

/// Whether a block of the palette stops movement or is a fluid, as the game's height maps have it.
pub(crate) fn moves_in(flags: &[u8], block: u16) -> bool {
    flags[usize::from(block)] & FLAG_MOTION != 0
}

// --- block predicates ---------------------------------------------------------------

type Offset = (i32, i32, i32);

#[derive(Debug)]
enum Pred {
    Tag(HashSet<String>, Offset),
    Blocks(HashSet<String>, Offset),
    Fluids { water: bool, lava: bool, empty: bool, source: bool, offset: Offset },
    Not(Box<Pred>),
    AllOf(Vec<Pred>),
    AnyOf(Vec<Pred>),
    WouldSurvive(Plant, Offset),
    /// A block that stops movement.
    Solid(Offset),
    /// Air or a block that gives way (plants, snow, water).
    Replaceable(HashSet<String>, Offset),
    /// Lower than the highest block the height map counts.
    BelowHeightmap(Heightmap),
    /// A block with a full face on top (what plants and growths stand on).
    HasSturdyFace(Offset),
    /// Every block of a box (offsets from the spot) matches.
    VolumeMatch(Offset, Offset, Box<Pred>),
    InsideWorldBounds(Offset),
    AlwaysTrue,
    /// Between two heights.
    HeightRange(i32, i32),
}

fn offset_of(v: &Value) -> Offset {
    match v.get("offset").and_then(Value::as_array) {
        Some(a) if a.len() == 3 => (a[0].as_i64().unwrap_or(0) as i32, a[1].as_i64().unwrap_or(0) as i32, a[2].as_i64().unwrap_or(0) as i32),
        _ => (0, 0, 0),
    }
}

fn name_list(v: &Value) -> Vec<String> {
    match v {
        Value::String(s) => vec![bare(s).to_owned()],
        Value::Array(items) => items.iter().filter_map(|i| i.as_str().map(|s| bare(s).to_owned())).collect(),
        _ => Vec::new(),
    }
}

impl Pred {
    fn parse(data: &Data, v: &Value) -> Option<Self> {
        crate::packs::known(Self::read(data, v), v)
    }

    fn read(data: &Data, v: &Value) -> Option<Self> {
        let offset = offset_of(v);
        let list = |key: &str| -> Option<Vec<Pred>> { v[key].as_array()?.iter().map(|p| Pred::parse(data, p)).collect() };
        Some(match type_of(v) {
            "matching_block_tag" => {
                let mut set = HashSet::new();
                tag_members(data, v["tag"].as_str()?, &mut set);
                Self::Tag(set, offset)
            }
            "matching_blocks" => Self::Blocks(block_set(data, &v["blocks"]), offset),
            "matching_fluids" => {
                let fluids = name_list(&v["fluids"]);
                Self::Fluids {
                    water: fluids.iter().any(|f| f == "water" || f == "flowing_water"),
                    lava: fluids.iter().any(|f| f == "lava" || f == "flowing_lava"),
                    empty: fluids.iter().any(|f| f == "empty"),
                    source: v.get("state").and_then(|s| s.get("source")).is_some_and(|s| s == "true" || s == &Value::Bool(true)),
                    offset,
                }
            }
            "not" => Self::Not(Box::new(Pred::parse(data, &v["predicate"])?)),
            "all_of" => Self::AllOf(list("predicates")?),
            "any_of" => Self::AnyOf(list("predicates")?),
            "solid" => Self::Solid(offset),
            "replaceable" => {
                let mut set = HashSet::new();
                tag_members(data, "replaceable", &mut set);
                Self::Replaceable(set, offset)
            }
            "has_sturdy_face" => Self::HasSturdyFace(offset),
            "inside_world_bounds" => Self::InsideWorldBounds(offset),
            // (Nothing stands in the way in land being made.)
            "true" | "unobstructed" => Self::AlwaysTrue,
            "height_range" => Self::HeightRange(Anchor::parse(&v["min_inclusive"])?.resolve(), Anchor::parse(&v["max_inclusive"])?.resolve()),
            "volume_match" => {
                let corner = |key: &str| -> Option<Offset> {
                    let a = v[key].as_array()?;
                    Some((a.first()?.as_i64()? as i32, a.get(1)?.as_i64()? as i32, a.get(2)?.as_i64()? as i32))
                };
                Self::VolumeMatch(corner("min")?, corner("max")?, Box::new(Pred::parse(data, &v["match"])?))
            }
            "below_heightmap" => Self::BelowHeightmap(Heightmap::parse(v["heightmap"].as_str()?)?),
            "would_survive" => Self::WouldSurvive(plant_named(bare(block_name(&v["state"])?)).unwrap_or(Plant::ANY), offset),
            _ => return None,
        })
    }

    fn test(&self, ctx: &Ctx, region: &Region, x: i32, y: i32, z: i32) -> bool {
        match self {
            Self::Tag(set, o) => set.contains(ctx.name(region.get(x + o.0, y + o.1, z + o.2))),
            Self::Blocks(set, o) => set.contains(ctx.name(region.get(x + o.0, y + o.1, z + o.2))),
            Self::Fluids { water, lava, empty, source, offset: o } => {
                let id = region.get(x + o.0, y + o.1, z + o.2);
                let is_source = || ctx.is_source(id);
                match ctx.name(id) {
                    "water" => *water && (!*source || is_source()),
                    "lava" => *lava && (!*source || is_source()),
                    _ => *empty && !*source,
                }
            }
            Self::Not(inner) => !inner.test(ctx, region, x, y, z),
            Self::AllOf(all) => all.iter().all(|p| p.test(ctx, region, x, y, z)),
            Self::AnyOf(any) => any.iter().any(|p| p.test(ctx, region, x, y, z)),
            Self::Replaceable(set, o) => {
                let id = region.get(x + o.0, y + o.1, z + o.2);
                id == AIR || set.contains(ctx.name(id))
            }
            Self::Solid(o) => ctx.is_solid(region.get(x + o.0, y + o.1, z + o.2)),
            Self::BelowHeightmap(map) => y < region.height(*map, x, z),
            Self::HasSturdyFace(o) => ctx.sturdy(region.get(x + o.0, y + o.1, z + o.2)),
            Self::InsideWorldBounds(o) => (ctx.level.0..=ctx.level.1).contains(&(y + o.1)),
            Self::AlwaysTrue => true,
            Self::HeightRange(min, max) => (*min..=*max).contains(&y),
            Self::VolumeMatch(min, max, inner) => {
                for dx in min.0..=max.0 {
                    for dz in min.2..=max.2 {
                        for dy in min.1..=max.1 {
                            if !inner.test(ctx, region, x + dx, y + dy, z + dz) {
                                return false;
                            }
                        }
                    }
                }
                true
            }
            Self::WouldSurvive(plant, o) => ctx.survives(*plant, region, x + o.0, y + o.1, z + o.2),
        }
    }
}

// --- features -----------------------------------------------------------------

struct Ore {
    size: i32,
    discard_chance_on_air_exposure: f32,
    targets: Vec<(Rule, u16)>,
}

/// One plant to place: its block, or the lower and upper halves of a tall one.
type Pick = (u16, Option<u16>);

/// Where a simple block feature gets its block from.
#[derive(Debug)]
enum Source {
    /// One plant, or a weighted choice.
    Choices { choices: Vec<(Pick, u32)>, weighted: bool, total: u32 },
    /// By a slow noise: low values give one of the low plants, high values mostly
    /// the default and sometimes one of the high plants.
    Threshold { noise: NoiseStack, scale: f32, threshold: f32, high_chance: f32, default: Pick, low: Vec<Pick>, high: Vec<Pick> },
    /// One plant of a list by the noise at the spot.
    Noise { noise: NoiseStack, scale: f32, states: Vec<Pick> },
    /// Like `Noise`, but a second, slower noise decides how many of the plants of
    /// the list are in use around the spot.
    Dual { noise: NoiseStack, slow: NoiseStack, scale: f32, slow_scale: f32, variety: (i32, i32), states: Vec<Pick> },
    /// A block with a property rolled each time.
    Rolled(StateSource),
    /// Any one of a list, each as likely.
    Any(Vec<Pick>),
}

struct SimpleBlock {
    source: Source,
}

/// A flat patch of one block replacing others (sand, clay, gravel on shores).
struct Disk {
    source: StateSource,
    target: Pred,
    radius: IntProvider,
    half_height: i32,
}

/// A block, a weighted choice of blocks, or one whose property is rolled each time it is placed.
#[derive(Debug)]
enum StateSource {
    One(u16),
    Weighted(Vec<(u16, u32)>, u32),
    /// `randomized_int`: for each possible source block (by weight), the blocks for the values `first..`.
    Rolled { first: i32, entries: Vec<(Vec<u16>, u32)>, total: u32, weighted: bool, values: IntProvider },
    /// One that goes by the place.
    Placed(Box<Source>),
    /// The first whose test holds where it goes, or else the last; with neither, what is there stays.
    Ruled(Vec<(Pred, StateSource)>, Option<Box<StateSource>>),
}

impl StateSource {
    fn parse(data: &Data, v: &Value, palette: &mut Palette) -> Option<Self> {
        crate::packs::known(Self::read(data, v, palette), v)
    }

    fn read(data: &Data, v: &Value, palette: &mut Palette) -> Option<Self> {
        if let Some(name) = v.as_str() {
            if let Some(provider) = data.state_provider(name) {
                return Self::parse(data, &provider.clone(), palette);
            }
        }
        match type_of(v) {
            "randomized_int" => {
                let property = v["property"].as_str()?;
                let values = IntProvider::parse(&v["values"])?;
                let (first, last) = values.bounds()?;
                let source = &v["source"];
                let (list, weighted): (Vec<(&Value, u32)>, bool) = if type_of(source) == "weighted" {
                    (source["entries"].as_array()?.iter().map(|e| Some((&e["data"], e["weight"].as_u64()? as u32))).collect::<Option<Vec<_>>>()?, true)
                } else {
                    (vec![(source, 1)], false)
                };
                let mut entries = Vec::new();
                for (entry, weight) in list {
                    let name = block_name(entry)?;
                    let mut props: BTreeMap<String, String> = entry.get("Properties").or_else(|| entry.get("properties")).and_then(Value::as_object).map(|o| o.iter().map(|(k, v)| (k.clone(), v.as_str().unwrap_or_default().to_owned())).collect()).unwrap_or_default();
                    let mut states = Vec::new();
                    for value in first..=last {
                        props.insert(property.to_owned(), value.to_string());
                        let list: Vec<String> = props.iter().map(|(k, v)| format!("{k}={v}")).collect();
                        states.push(palette.id(&format!("{name}[{}]", list.join(","))));
                    }
                    entries.push((states, weight));
                }
                let total = entries.iter().map(|e| e.1).sum();
                Some(Self::Rolled { first, entries, total, weighted, values })
            }
            "weighted" => {
                let entries = v["entries"].as_array()?.iter().map(|e| Some((palette.id(&state_spec(&e["data"])?), e["weight"].as_u64()? as u32))).collect::<Option<Vec<_>>>()?;
                let total = entries.iter().map(|e| e.1).sum();
                Some(Self::Weighted(entries, total))
            }
            "simple" => Self::parse(data, &v["state"], palette),
            "rule_based" => {
                let rules = v["rules"].as_array()?.iter().map(|r| Some((Pred::parse(data, &r["if_true"])?, Self::parse(data, &r["then"], palette)?))).collect::<Option<Vec<_>>>()?;
                let fallback = match v.get("fallback") {
                    Some(f) => Some(Box::new(Self::parse(data, f, palette)?)),
                    None => None,
                };
                Some(Self::Ruled(rules, fallback))
            }
            "noise" | "dual_noise" | "noise_threshold" | "random_block" | "rotated" => Some(Self::Placed(Box::new(parse_source(data, v, palette)?))),
            _ => Some(Self::One(palette.id(&state_spec(v)?))),
        }
    }

    /// The block for a place, if there is one (`getOptionalState`).
    fn pick(&self, random: &mut Wg, region: &Region, ctx: &Ctx, pos: (i32, i32, i32)) -> Option<u16> {
        match self {
            Self::Ruled(rules, fallback) => rules
                .iter()
                .filter(|(test, _)| test.test(ctx, region, pos.0, pos.1, pos.2))
                .find_map(|(_, source)| source.pick(random, region, ctx, pos))
                .or_else(|| fallback.as_ref()?.pick(random, region, ctx, pos)),
            other => Some(other.get(random, region, ctx, pos)),
        }
    }

    fn get(&self, random: &mut Wg, region: &Region, ctx: &Ctx, pos: (i32, i32, i32)) -> u16 {
        match self {
            Self::Placed(source) => choose(source, random, region, ctx, pos).0,
            Self::Ruled(..) => self.pick(random, region, ctx, pos).unwrap_or_else(|| region.get(pos.0, pos.1, pos.2)),
            Self::One(id) => *id,
            Self::Weighted(entries, total) => {
                let mut pick = random.next_int_bounded(*total as i32);
                for (id, weight) in entries {
                    pick -= *weight as i32;
                    if pick < 0 {
                        return *id;
                    }
                }
                entries[0].0
            }
            Self::Rolled { first, entries, total, weighted, values } => {
                let mut chosen = &entries[0].0;
                if *weighted {
                    let mut pick = random.next_int_bounded(*total as i32);
                    for (states, weight) in entries {
                        pick -= *weight as i32;
                        if pick < 0 {
                            chosen = states;
                            break;
                        }
                    }
                }
                chosen[(values.sample(random) - first) as usize]
            }
        }
    }
}

/// The game's `BlockColumnFeature`: a column of blocks growing upwards.
struct Column {
    direction: (i32, i32, i32),
    layers: Vec<(IntProvider, StateSource)>,
    allowed: Pred,
    prioritize_tip: bool,
}

/// The game's `SpringFeature`: a trickle of water or lava from a rock face.
struct Spring {
    block: u16,
    requires_block_below: bool,
    rock_count: i32,
    hole_count: i32,
    valid: HashSet<String>,
}

enum Feature {
    Column(Column),
    Spring(Spring),
    FreezeTop,
    Disk(Disk),
    Ore(Ore),
    /// One block for another.
    ReplaceOne(Vec<(Rule, u16)>),
    /// A layer so far above the world's bottom, where there is air.
    FillLayer(i32, u16),
    ScatteredOre(Ore),
    Simple(SimpleBlock),
    Patch(Box<moss::Patch>),
    Roots(Box<moss::RootSystem>),
    Tree(Box<tree::Tree>),
    Mushroom(mushroom::Mushroom),
    Fallen(tree::Fallen),
    /// Tries each entry's chance in turn; otherwise places the default.
    Selector { entries: Vec<(f32, Placed)>, default: Box<Placed> },
    /// Places each feature in turn at the same spot; stops at the first that does not place.
    Sequence(Vec<Placed>),
    Geode(Box<geode::Geode>),
    Speleothem(speleothem::Single),
    SpeleothemCluster(Box<speleothem::Cluster>),
    LargeSpeleothem(Box<speleothem::Large>),
    Room(rooms::MonsterRoom),
    Bamboo(growth::Bamboo),
    Lake(blobs::Lake),
    Blob(blobs::Blob),
    Spike(blobs::Spike),
    BlueIce(blobs::BlueIce),
    Iceberg(blobs::Iceberg),
    Vines(growth::Vines),
    Multiface(growth::Multiface),
    Crevasse(Box<crevasse::Crevasse>),
    Pile(pile::Pile),
    Template(Box<template::TemplateFeature>),
    Fossil(Box<template::Fossil>),
    /// Several features at one spot, whether or not each takes.
    Overlay(Vec<Placed>),
    NoOp,
    CoralTree(Box<Placed>),
    CoralClaw(Box<Placed>),
    Sculk(Box<sculk::SculkPatch>),
    UnderwaterMagma(growth::UnderwaterMagma),
    /// One of the features, at random.
    Random(Vec<Placed>),
    /// One of two features, by a coin toss.
    Boolean(Box<(Placed, Placed)>),
    /// One of the features, by weight.
    Weighted(Vec<(Placed, u32)>, u32),
    Pillar(Box<nether::Pillar>),
    PatchySquare(Box<nether::PatchySquare>),
    Spread(Box<nether::Spread>),
    Columns(Box<nether::Columns>),
    Delta(nether::Delta),
    ReplaceBlobs(nether::ReplaceBlobs),
    HugeFungus(Box<nether::HugeFungus>),
    EndIsland,
    EndPlatform,
    /// The platform an empty world starts players on: stone, and what is in the middle of it.
    VoidStart(u16),
    EndGateway,
    EndSpikes,
    Chorus,
}

enum Modifier {
    Biome,
    InSquare,
    Count(IntProvider),
    HeightRange(HeightProvider),
    Rarity(i32),
    Heightmap(Heightmap),
    Offset(IntProvider, IntProvider, IntProvider),
    Filter(Pred),
    /// Only where the water above the sea floor is at most this deep.
    SurfaceWater(i32),
    /// Count depending on a slow noise over the world: below the level one
    /// count, above it another.
    NoiseCount { level: f64, below: i32, above: i32 },
    /// Count from the slow noise over the world: `ceil((noise + offset) * ratio)`.
    NoiseBasedCount { ratio: i32, factor: f64, offset: f64 },
    /// Only between the given heights above or below the height map.
    SurfaceRelative(Heightmap, i32, i32),
    /// Walks up or down from the spot to the first block that matches.
    EnvScan { dir: i32, target: Pred, allowed: Pred, steps: i32 },
    /// On every layer of solid ground and open space, from the top down.
    CountOnEveryLayer(IntProvider),
    RandomChance(f32),
    /// One of several others, picked each time.
    OneOf(Vec<Modifier>),
    /// Fixed spots, those in the chunk being made (`fixed_placement`).
    Fixed(Vec<(i32, i32, i32)>),
    /// Every spot of a box, or only its faces.
    Cuboid { xz: IntProvider, y: IntProvider, edges: bool, interior: bool },
}

impl Feature {
    /// The features it may place in its stead.
    fn within(&self) -> Vec<&Placed> {
        match self {
            Self::Selector { entries, default } => entries.iter().map(|e| &e.1).chain([&**default]).collect(),
            Self::Sequence(list) | Self::Overlay(list) | Self::Random(list) => list.iter().collect(),
            Self::Boolean(pair) => vec![&pair.0, &pair.1],
            Self::Weighted(list, _) => list.iter().map(|e| &e.0).collect(),
            Self::CoralTree(one) | Self::CoralClaw(one) => vec![one],
            _ => Vec::new(),
        }
    }
}

struct Placed {
    name: String,
    /// The feature it places, by name, where that is named rather than written out.
    configured: String,
    modifiers: Vec<Modifier>,
    feature: Feature,
}

/// A provider that always gives the same block, as that block.
fn plainly(v: &Value) -> &Value {
    match v.get("type").and_then(Value::as_str).map(bare) {
        Some("simple") => &v["state"],
        _ => v,
    }
}

fn block_name(v: &Value) -> Option<&str> {
    match plainly(v) {
        Value::String(s) => Some(bare(s)),
        other => other.get("Name").or_else(|| other.get("id")).and_then(Value::as_str).map(bare),
    }
}

/// A block state written by name or in full, the plain fluid block as the source it is.
fn spec_of_state(v: &Value) -> Option<String> {
    let spec = match v {
        Value::String(name) => bare(name).to_owned(),
        v => state_spec(v)?,
    };
    Some(spec.strip_suffix("[level=0]").map_or(spec.clone(), str::to_owned))
}

/// A block a rule of the surface makes, or air (noted) if there is none.
pub(crate) fn spec_of(v: &Value) -> String {
    spec_of_state(v).unwrap_or_else(|| {
        crate::packs::fault(format!("no block in {}", crate::packs::short(v)));
        "air".to_owned()
    })
}

/// A block as the palette names it: `name` or `name[property=value,...]`.
fn state_spec(v: &Value) -> Option<String> {
    let v = plainly(v);
    let name = block_name(v)?;
    let props = v.get("Properties").or_else(|| v.get("properties")).and_then(Value::as_object);
    match props {
        Some(props) if !props.is_empty() => {
            let sorted: BTreeMap<&String, &Value> = props.iter().collect();
            let list: Vec<String> = sorted.iter().map(|(k, v)| format!("{k}={}", v.as_str().unwrap_or_default())).collect();
            Some(format!("{name}[{}]", list.join(",")))
        }
        _ => Some(name.to_owned()),
    }
}

/// What is replaced, and by what.
fn parse_replacements(data: &Data, list: &Value, palette: &mut Palette) -> Option<Vec<(Rule, u16)>> {
    list.as_array()?.iter().map(|t| Some((Rule::parse(data, &t["target"])?, palette.id(&state_spec(&t["state"])?)))).collect()
}

fn parse_ore(data: &Data, config: &Value, palette: &mut Palette) -> Option<Ore> {
    let targets = parse_replacements(data, &config["targets"], palette)?;
    Some(Ore { size: config["size"].as_i64()? as i32, discard_chance_on_air_exposure: config["discard_chance_on_air_exposure"].as_f64().unwrap_or(0.0) as f32, targets })
}

/// One plant to place, as the lower and upper palette entries.
fn parse_plant(state: &Value, palette: &mut Palette) -> Option<(u16, Option<u16>)> {
    let spec = state_spec(state)?;
    let base = base_name(&spec).to_owned();
    let plant = plant_named(&base).unwrap_or(Plant::ANY);
    if base == "small_dripleaf" {
        // It keeps the way it faces, and comes with water in it or without.
        let facing = state.get("properties").or_else(|| state.get("Properties")).and_then(|p| p.get("facing")).and_then(Value::as_str).unwrap_or("north");
        let id = |palette: &mut Palette, half: &str, wet: bool| palette.id(&format!("small_dripleaf[facing={facing},half={half},waterlogged={wet}]"));
        for half in ["lower", "upper"] {
            id(palette, half, true);
        }
        Some((id(palette, "lower", false), Some(id(palette, "upper", false))))
    } else if plant.double {
        Some((palette.id(&format!("{base}[half=lower]")), Some(palette.id(&format!("{base}[half=upper]")))))
    } else {
        Some((palette.id(&spec), None))
    }
}

fn parse_list(v: &Value, palette: &mut Palette) -> Option<Vec<Pick>> {
    v.as_array()?.iter().map(|s| parse_plant(s, palette)).collect()
}

/// A noise as the providers define it, made from the older generator with their seed.
fn legacy_noise(config: &Value, noise_key: &str, seed: i64) -> NoiseStack {
    NormalNoise::from_json(&config[noise_key]).create_legacy(&mut LegacyRandom::new(seed))
}

fn parse_simple_block(data: &Data, config: &Value, palette: &mut Palette) -> Option<SimpleBlock> {
    Some(SimpleBlock { source: parse_source(data, &config["to_place"], palette)? })
}

/// What gives a block for a place (`BlockStateProvider`), tall plants as both their halves.
fn parse_source(data: &Data, provider: &Value, palette: &mut Palette) -> Option<Source> {
    crate::packs::known(read_source(data, provider, palette), provider)
}

fn read_source<'a>(data: &'a Data, mut provider: &'a Value, palette: &mut Palette) -> Option<Source> {
    if let Some(name) = provider.as_str() {
        // (Or a block, by its name alone.)
        provider = data.state_provider(name).unwrap_or(provider);
    }
    let seed = provider.get("seed").and_then(Value::as_i64).unwrap_or(0);
    let scale = || provider["scale"].as_f64().map(|s| s as f32);
    Some(match type_of(provider) {
        "weighted" => {
            let choices = provider["entries"]
                .as_array()?
                .iter()
                .map(|e| Some((parse_plant(&e["data"], palette)?, e["weight"].as_u64()? as u32)))
                .collect::<Option<Vec<_>>>()?;
            let total = choices.iter().map(|c| c.1).sum();
            if total == 0 {
                return None;
            }
            Source::Choices { choices, weighted: true, total }
        }
        "noise_threshold" => Source::Threshold {
            noise: legacy_noise(provider, "noise", seed),
            scale: scale()?,
            threshold: provider["threshold"].as_f64()? as f32,
            high_chance: provider["high_chance"].as_f64()? as f32,
            default: parse_plant(&provider["default_state"], palette)?,
            low: parse_list(&provider["low_states"], palette)?,
            high: parse_list(&provider["high_states"], palette)?,
        },
        "random_block" | "rotated" => {
            // Corals: any block of a tag, as it comes (with water in it), turned to face one way.
            let (inner, facing) = if type_of(provider) == "rotated" { (&provider["state"], Some(provider["direction"].as_str()?)) } else { (provider, None) };
            if type_of(inner) != "random_block" {
                return None;
            }
            let mut names = Vec::new();
            for name in inner["blocks"].as_array().into_iter().flatten().chain(inner["blocks"].is_string().then_some(&inner["blocks"])).filter_map(Value::as_str) {
                match name.strip_prefix('#') {
                    Some(tag) => tag_list(data, tag, &mut names),
                    None => names.push(bare(name).to_owned()),
                }
            }
            let list: Vec<Pick> = names
                .iter()
                .map(|name| {
                    let spec = match facing {
                        Some(facing) => format!("{name}[facing={facing},waterlogged=true]"),
                        // (Corals stand in water; other blocks have no such property.)
                        None if name.contains("coral") => format!("{name}[waterlogged=true]"),
                        None => (*name).clone(),
                    };
                    Some((palette.id(&spec), None))
                })
                .collect::<Option<_>>()?;
            if list.is_empty() {
                return None;
            }
            Source::Any(list)
        }
        "randomized_int" => Source::Rolled(StateSource::parse(data, provider, palette)?),
        "noise" => Source::Noise { noise: legacy_noise(provider, "noise", seed), scale: scale()?, states: parse_list(&provider["states"], palette)? },
        "dual_noise" => {
            // (Written as a list or by name.)
            let variety = &provider["variety"];
            let bound = |at: usize, key: &str| variety.get(at).or_else(|| variety.get(key)).or(variety.is_number().then_some(variety)).and_then(Value::as_i64).map(|n| n as i32);
            Source::Dual {
                noise: legacy_noise(provider, "noise", seed),
                slow: legacy_noise(provider, "slow_noise", seed),
                scale: scale()?,
                slow_scale: provider["slow_scale"].as_f64()? as f32,
                variety: (bound(0, "min_inclusive")?, bound(1, "max_inclusive")?),
                states: parse_list(&provider["states"], palette)?,
            }
        }
        "" => Source::Choices { choices: vec![(parse_plant(provider, palette)?, 1)], weighted: false, total: 1 },
        "simple" => read_source(data, &provider["state"], palette)?,
        "rule_based" => Source::Rolled(StateSource::parse(data, provider, palette)?),
        _ => return None,
    })
}

fn parse_placed(data: &Data, name: &str, palette: &mut Palette) -> Option<Placed> {
    let _ = crate::packs::why();
    let def = data.placed_feature(name)?;
    parse_placed_def(data, name, def, palette)
}

/// A feature named in another feature's list: a placed feature by name, a
/// placed feature written out, or a plain feature with no placement.
fn parse_reference(data: &Data, value: &Value, palette: &mut Palette) -> Option<Placed> {
    match value {
        Value::String(name) => match data.placed_feature(name) {
            Some(def) => parse_placed_def(data, bare(name), def, palette),
            None => parse_placed_def(data, bare(name), &serde_json::json!({ "feature": name, "placement": [] }), palette),
        },
        inline => parse_placed_def(data, "", inline, palette),
    }
}

fn parse_placed_def(data: &Data, name: &str, def: &Value, palette: &mut Palette) -> Option<Placed> {
    crate::packs::known(read_placed(data, name, def, palette), if def["feature"].is_object() { &def["feature"] } else { def })
}

fn read_placed(data: &Data, name: &str, def: &Value, palette: &mut Palette) -> Option<Placed> {
    let modifiers = def["placement"].as_array()?.iter().map(|m| crate::packs::known(read_modifier(data, m), m)).collect::<Option<Vec<_>>>()?;
    let configured = match &def["feature"] {
        Value::String(reference) => data.configured_feature(reference)?,
        inline => inline,
    };
    let feature = crate::packs::known(read_feature(data, configured, palette), configured)?;
    let configured = def["feature"].as_str().map(|n| bare(n).to_owned()).unwrap_or_default();
    Some(Placed { name: name.to_owned(), configured, modifiers, feature })
}

fn read_modifier(data: &Data, m: &Value) -> Option<Modifier> {
    Some(match type_of(m) {
        "biome" => Modifier::Biome,
        "in_square" => Modifier::InSquare,
        "count" => Modifier::Count(IntProvider::parse(&m["count"])?),
        "height_range" => Modifier::HeightRange(HeightProvider::parse(&m["height"])?),
        "rarity_filter" => Modifier::Rarity(m["chance"].as_i64()? as i32),
        "surface_water_depth_filter" => Modifier::SurfaceWater(m["max_water_depth"].as_i64()? as i32),
        "heightmap" => Modifier::Heightmap(Heightmap::parse(m["heightmap"].as_str()?)?),
        "offset" => {
            let axis = |key: &str| m.get(key).map_or(Some(IntProvider::Constant(0)), IntProvider::parse);
            Modifier::Offset(axis("x")?, axis("y")?, axis("z")?)
        }
        "block_predicate_filter" => Modifier::Filter(Pred::parse(data, &m["predicate"])?),
        "noise_based_count" => Modifier::NoiseBasedCount { ratio: m["noise_to_count_ratio"].as_i64()? as i32, factor: m["noise_factor"].as_f64()?, offset: m.get("noise_offset").and_then(Value::as_f64).unwrap_or(0.0) },
        "surface_relative_threshold_filter" => Modifier::SurfaceRelative(
            Heightmap::parse(m["heightmap"].as_str()?)?,
            m.get("min_inclusive").and_then(Value::as_i64).unwrap_or(i64::from(i32::MIN)) as i32,
            m.get("max_inclusive").and_then(Value::as_i64).unwrap_or(i64::from(i32::MAX)) as i32,
        ),
        "environment_scan" => Modifier::EnvScan {
            dir: match m["direction_of_search"].as_str()? {
                "up" => 1,
                "down" => -1,
                _ => return None,
            },
            target: Pred::parse(data, &m["target_condition"])?,
            allowed: match m.get("allowed_search_condition") {
                Some(a) => Pred::parse(data, a)?,
                None => Pred::AlwaysTrue,
            },
            steps: m["max_steps"].as_i64()? as i32,
        },
        "count_on_every_layer" => Modifier::CountOnEveryLayer(IntProvider::parse(&m["count"])?),
        "fixed_placement" => Modifier::Fixed(
            m["positions"].as_array()?.iter().map(|p| Some((p.get(0)?.as_i64()? as i32, p.get(1)?.as_i64()? as i32, p.get(2)?.as_i64()? as i32))).collect::<Option<Vec<_>>>()?,
        ),
        "randomly_selected" => Modifier::OneOf(m["placements"].as_array().filter(|l| !l.is_empty())?.iter().map(|p| read_modifier(data, p)).collect::<Option<Vec<_>>>()?),
        "cuboid" => Modifier::Cuboid {
            xz: IntProvider::parse(&m["xz_size"])?,
            y: IntProvider::parse(&m["y_size"])?,
            edges: m.get("include_edges").and_then(Value::as_bool).unwrap_or(true),
            interior: m.get("include_interior").and_then(Value::as_bool).unwrap_or(true),
        },
        "random_chance" => Modifier::RandomChance(m["chance"].as_f64()? as f32),
        "noise_threshold_count" => Modifier::NoiseCount { level: m["noise_level"].as_f64()?, below: m["below_noise"].as_i64()? as i32, above: m["above_noise"].as_i64()? as i32 },
        _ => return None,
    })
}

/// A list, or one thing on its own in place of it.
fn one_or_more(v: &Value) -> std::slice::Iter<'_, Value> {
    v.as_array().map_or(std::slice::from_ref(v), Vec::as_slice).iter()
}

fn read_feature(data: &Data, configured: &Value, palette: &mut Palette) -> Option<Feature> {
    Some(match type_of(configured) {
        "ore" => Feature::Ore(parse_ore(data, configured, palette)?),
        "replace_single_block" => Feature::ReplaceOne(parse_replacements(data, &configured["targets"], palette)?),
        "fill_layer" => Feature::FillLayer(configured["height"].as_i64()? as i32, palette.id(&spec_of_state(&configured["state"])?)),
        "scattered_ore" => Feature::ScatteredOre(parse_ore(data, configured, palette)?),
        "simple_block" => Feature::Simple(parse_simple_block(data, configured, palette)?),
        "sculk_patch" => Feature::Sculk(Box::new(sculk::parse(data, configured, palette)?)),
        "root_system" => Feature::Roots(Box::new(moss::parse_roots(data, configured, palette)?)),
        "vegetation_patch" => Feature::Patch(Box::new(moss::parse_patch(data, configured, palette, false)?)),
        "waterlogged_vegetation_patch" => Feature::Patch(Box::new(moss::parse_patch(data, configured, palette, true)?)),
        "freeze_top_layer" => Feature::FreezeTop,
        "block_column" => {
            let direction = direction(&configured["direction"])?;
            let mut layers = Vec::new();
            for layer in configured["layers"].as_array()? {
                layers.push((IntProvider::parse(&layer["height"])?, StateSource::parse(data, &layer["provider"], palette)?));
            }
            Feature::Column(Column { direction, layers, allowed: Pred::parse(data, &configured["allowed_placement"])?, prioritize_tip: configured["prioritize_tip"].as_bool()? })
        }
        "spring_feature" => {
            let state = &configured["state"];
            let fluid = block_name(state)?;
            let mut valid = HashSet::new();
            // A list, or one name (or tag) on its own.
            let names: Vec<&Value> = match &configured["valid_blocks"] {
                Value::Array(list) => list.iter().collect(),
                one => vec![one],
            };
            for name in names {
                let name = name.as_str()?;
                match name.strip_prefix('#') {
                    Some(tag) => tag_members(data, tag, &mut valid),
                    None => {
                        valid.insert(bare(name).to_owned());
                    }
                }
            }
            Feature::Spring(Spring {
                // A source is the fluid block at level 0; a falling one at level 8.
                block: if state.get("properties").and_then(|p| p.get("source")).and_then(Value::as_str) == Some("true") { palette.id(fluid) } else { palette.id(&format!("{fluid}[level=8]")) },
                requires_block_below: configured.get("requires_block_below").and_then(Value::as_bool).unwrap_or(true),
                rock_count: configured.get("rock_count").and_then(Value::as_i64).unwrap_or(4) as i32,
                hole_count: configured.get("hole_count").and_then(Value::as_i64).unwrap_or(1) as i32,
                valid,
            })
        }
        "disk" => {
            Feature::Disk(Disk { source: StateSource::parse(data, &configured["state_provider"], palette)?, target: Pred::parse(data, &configured["target"])?, radius: IntProvider::parse(&configured["radius"])?, half_height: configured["half_height"].as_i64()? as i32 })
        }
        "tree" => Feature::Tree(Box::new(tree::parse_tree(data, configured, palette)?)),
        "huge_brown_mushroom" | "huge_red_mushroom" => Feature::Mushroom(mushroom::parse(data, configured, palette)?),
        "fallen_tree" => Feature::Fallen(tree::parse_fallen(data, configured, palette)?),
        "random_selector" => {
            let entries = configured["features"]
                .as_array()?
                .iter()
                .map(|e| Some((e["chance"].as_f64()? as f32, parse_reference(data, &e["feature"], palette)?)))
                .collect::<Option<Vec<_>>>()?;
            Feature::Selector { entries, default: Box::new(parse_reference(data, &configured["default"], palette)?) }
        }
        "lake" => Feature::Lake(blobs::parse_lake(data, configured, palette)?),
        "block_blob" => Feature::Blob(blobs::parse_blob(data, configured, palette)?),
        "spike" => Feature::Spike(blobs::parse_spike(data, configured, palette)?),
        "blue_ice" => Feature::BlueIce(blobs::parse_blue_ice(palette)),
        "iceberg" => Feature::Iceberg(blobs::parse_iceberg(configured, palette)?),
        "monster_room" => Feature::Room(rooms::parse_room(data, palette)),
        "speleothem" => Feature::Speleothem(speleothem::parse_single(data, configured, palette)?),
        "speleothem_cluster" => Feature::SpeleothemCluster(Box::new(speleothem::parse_cluster(data, configured, palette)?)),
        "large_speleothem" => Feature::LargeSpeleothem(Box::new(speleothem::parse_large(data, configured, palette)?)),
        "geode" => Feature::Geode(Box::new(geode::parse_geode(data, configured, palette)?)),
        "bamboo" => Feature::Bamboo(growth::parse_bamboo(data, configured, palette)?),
        "vines" => Feature::Vines(growth::parse_vines(palette)),
        "multiface_growth" => Feature::Multiface(growth::parse_multiface(data, configured, palette)?),
        "underwater_magma" => Feature::UnderwaterMagma(growth::parse_underwater_magma(configured, palette)?),
        "simple_random_selector" => {
            let list = configured["features"].as_array()?.iter().map(|e| parse_reference(data, e, palette)).collect::<Option<Vec<_>>>()?;
            if list.is_empty() {
                return None;
            }
            Feature::Random(list)
        }
        "random_boolean_selector" => Feature::Boolean(Box::new((parse_reference(data, &configured["feature_true"], palette)?, parse_reference(data, &configured["feature_false"], palette)?))),
        "weighted_random_selector" => {
            let list = configured["features"].as_array()?.iter().map(|e| Some((parse_reference(data, &e["data"], palette)?, e["weight"].as_u64()? as u32))).collect::<Option<Vec<_>>>()?;
            let total = list.iter().map(|e| e.1).sum();
            if total == 0 {
                return None;
            }
            Feature::Weighted(list, total)
        }
        "template" => Feature::Template(Box::new(template::parse(data, configured, palette)?)),
        "fossil" => Feature::Fossil(Box::new(template::parse_fossil(data, configured, palette)?)),
        "block_pile" => Feature::Pile(pile::parse(configured, palette)?),
        "crevasse" => Feature::Crevasse(Box::new(crevasse::parse(data, configured, palette)?)),
        "overlay" => Feature::Overlay(one_or_more(&configured["features"]).map(|e| parse_reference(data, e, palette)).collect::<Option<Vec<_>>>()?),
        "no_op" => Feature::NoOp,
        "single_block_pillar" => Feature::Pillar(Box::new(nether::parse_pillar(data, configured, palette)?)),
        "projected_random_patchy_square" => Feature::PatchySquare(Box::new(nether::parse_patchy(data, configured, palette)?)),
        "random_neighbor_spread" => Feature::Spread(Box::new(nether::parse_spread(data, configured, palette)?)),
        "stepped_column_cluster" => Feature::Columns(Box::new(nether::parse_columns(data, configured, palette)?)),
        "delta_feature" => Feature::Delta(nether::parse_delta(configured, palette)?),
        "netherrack_replace_blobs" => Feature::ReplaceBlobs(nether::parse_replace_blobs(configured, palette)?),
        "huge_fungus" => Feature::HugeFungus(Box::new(nether::parse_huge_fungus(data, configured, palette)?)),
        "end_island" => Feature::EndIsland,
        "end_platform" => Feature::EndPlatform,
        "void_start_platform" => Feature::VoidStart(palette.id("cobblestone")),
        "end_gateway" => Feature::EndGateway,
        // Only the spikes the game works out from the seed (none of the data's own lists).
        "end_spike" if configured["spikes"].as_array().is_none_or(Vec::is_empty) => Feature::EndSpikes,
        "chorus_plant" => Feature::Chorus,
        "coral_tree" => Feature::CoralTree(Box::new(parse_reference(data, &configured["feature"], palette)?)),
        "coral_claw" => Feature::CoralClaw(Box::new(parse_reference(data, &configured["feature"], palette)?)),
        "sequence" => {
            let list = one_or_more(&configured["features"]).map(|e| parse_reference(data, e, palette)).collect::<Option<Vec<_>>>()?;
            Feature::Sequence(list)
        }
        _ => return None,
    })
}

// --- ordering ---------------------------------------------------------------------

/// Puts the features of all biomes in one order, step by step, such that each
/// biome's own order is kept (the game's `FeatureSorter`).
fn sort_features(lists: &[Vec<Vec<String>>]) -> Vec<Vec<String>> {
    let mut index: HashMap<String, usize> = HashMap::new();
    let mut names: BTreeMap<(usize, usize), String> = BTreeMap::new();
    let mut edges: BTreeMap<(usize, usize), BTreeSet<(usize, usize)>> = BTreeMap::new();
    let mut max_step = 0;
    for source in lists {
        max_step = max_step.max(source.len());
        let mut flat: Vec<(usize, usize)> = Vec::new();
        for (step, features) in source.iter().enumerate() {
            for name in features {
                let next = index.len();
                let id = *index.entry(name.clone()).or_insert(next);
                names.insert((step, id), name.clone());
                flat.push((step, id));
            }
        }
        for i in 0..flat.len() {
            let set = edges.entry(flat[i]).or_default();
            if i + 1 < flat.len() {
                set.insert(flat[i + 1]);
            }
        }
    }
    fn visit(node: (usize, usize), edges: &BTreeMap<(usize, usize), BTreeSet<(usize, usize)>>, discovered: &mut BTreeSet<(usize, usize)>, visiting: &mut BTreeSet<(usize, usize)>, out: &mut Vec<(usize, usize)>) {
        if discovered.contains(&node) {
            return;
        }
        if !visiting.insert(node) {
            crate::packs::fault("the biomes' features come in orders that cannot be brought together".to_owned());
            return;
        }
        if let Some(next) = edges.get(&node) {
            for &n in next {
                visit(n, edges, discovered, visiting, out);
            }
        }
        visiting.remove(&node);
        discovered.insert(node);
        out.push(node);
    }
    let (mut discovered, mut visiting, mut sorted) = (BTreeSet::new(), BTreeSet::new(), Vec::new());
    for &node in edges.keys() {
        visit(node, &edges, &mut discovered, &mut visiting, &mut sorted);
    }
    sorted.reverse();
    (0..max_step).map(|step| sorted.iter().filter(|(s, _)| *s == step).map(|k| names[k].clone()).collect()).collect()
}

/// Everything needed to decorate chunks of one world.
pub struct Decorator {
    seed: i64,
    /// Per step, the features in the game's order (`None` for kinds not made yet).
    steps: Vec<Vec<(String, Option<Placed>)>>,
    /// Per biome, per step: the positions in that step's order of the biome's features.
    biome_steps: Vec<Vec<Vec<usize>>>,
    /// Per biome: the names of all its features.
    biome_features: Vec<HashSet<String>>,
    zoom_seed: i64,
    ctx: Ctx,
    /// The slow noise the game uses to vary counts over the world.
    info_noise: crate::legacy_noise::Simplex,
    /// For the pieces of assembled structures: their templates, the lists of
    /// processors pools name, and the features some pieces are.
    piece_templates: template::PieceTemplates,
    processor_lists: HashMap<String, Vec<template::Processor>>,
    pool_features: HashMap<String, Placed>,
    /// What saplings, mushrooms and bone meal bring forth, beside what the land is made with.
    grown: Vec<Placed>,
    /// Features outside any biome's list, made only for the comparison tests.
    #[cfg(test)]
    extra: Vec<(String, Option<Placed>)>,
}

/// The features that things grow into, which may be in no biome's list.
const GROWN: [&str; 29] = [
    "oak", "oak_bees_005", "fancy_oak", "fancy_oak_bees_005", "spruce", "mega_spruce", "mega_pine", "mangrove", "tall_mangrove", "azalea_tree",
    "birch", "birch_bees_005", "jungle_tree_no_vine", "mega_jungle_tree", "acacia", "cherry", "cherry_bees_005", "dark_oak", "pale_oak_bonemeal",
    "red_poplar", "orange_poplar", "yellow_poplar", "huge_red_mushroom", "huge_brown_mushroom", "crimson_fungus_planted", "warped_fungus_planted",
    "moss_patch_bonemeal", "pale_moss_patch_bonemeal", "nylium_bonemeal",
];

impl Decorator {
    /// `biomes` are the biome names in the order of the biome table. Features
    /// are made for the biomes' lists; blocks the features place are added to `palette`.
    pub fn new(data: &Data, seed: i64, zoom_seed: i64, biomes: &[String], palette: &mut Palette) -> Self {
        Self::in_range(data, seed, zoom_seed, biomes, &Self::lists_of(data, biomes), palette, Bounds::OVERWORLD)
    }

    /// Like [`new`](Self::new), for a world generated from `range.0` to
    /// `range.1` (the nether's 0 to 127): heights from its bottom or top are
    /// measured from there. `lists` are the features of each biome, step by step.
    pub fn in_range(data: &Data, seed: i64, zoom_seed: i64, biomes: &[String], lists: &[Vec<Vec<String>>], palette: &mut Palette, bounds: Bounds) -> Self {
        let before = (GEN_RANGE.replace(bounds.generated), GEN_SEA.replace(bounds.sea_level));
        let mut made = Self::build(data, seed, zoom_seed, biomes, lists, palette);
        GEN_RANGE.set(before.0);
        GEN_SEA.set(before.1);
        made.ctx.level = bounds.level;
        made.ctx.gen_depth = bounds.generated.1 - bounds.generated.0 + 1;
        made
    }

    /// The features of each biome's own, step by step.
    pub fn lists_of(data: &Data, biomes: &[String]) -> Vec<Vec<Vec<String>>> {
        biomes
            .iter()
            .map(|b| {
                data.biome_features(b)
                    .and_then(Value::as_array)
                    .map(|steps| steps.iter().map(|s| s.as_array().into_iter().flatten().filter_map(|n| n.as_str().map(|n| bare(n).to_owned())).collect()).collect())
                    .unwrap_or_default()
            })
            .collect()
    }

    fn build(data: &Data, seed: i64, zoom_seed: i64, biomes: &[String], lists: &[Vec<Vec<String>>], palette: &mut Palette) -> Self {
        let order = sort_features(lists);
        #[cfg(test)]
        let only: Option<Vec<String>> = std::env::var("ALLOWONLY").ok().map(|v| v.split(',').map(str::to_owned).collect());
        #[cfg(not(test))]
        let only: Option<Vec<String>> = None;
        let ours = |name: &str| name.contains(':') || crate::packs::has("placed_feature", name) || crate::packs::has("configured_feature", name);
        let mut read = |name: &str| {
            let made = parse_placed(data, name, palette);
            if made.is_none() && ours(name) {
                crate::packs::fault(format!("the feature {name} ({})", crate::packs::why()));
            }
            made
        };
        let steps: Vec<Vec<(String, Option<Placed>)>> = order
            .iter()
            .map(|names| names.iter().map(|n| (n.clone(), if only.as_ref().is_none_or(|o| o.contains(n)) { read(n) } else { None })).collect())
            .collect();
        #[cfg(test)]
        let extra: Vec<(String, Option<Placed>)> = std::env::var("EXTRA_FEATURES")
            .unwrap_or_default()
            .split(',')
            .filter(|n| !n.is_empty())
            .map(|n| (n.to_owned(), match n.strip_prefix("cf:") {
                Some(configured) => parse_placed_def(data, configured, &serde_json::json!({ "feature": configured, "placement": [] }), palette),
                None => parse_placed(data, n, palette),
            }))
            .collect();
        let biome_steps = lists
            .iter()
            .map(|per_step| {
                (0..steps.len())
                    .map(|step| {
                        per_step.get(step).into_iter().flatten().filter_map(|name| steps[step].iter().position(|(n, _)| n == name)).collect::<Vec<usize>>()
                    })
                    .collect()
            })
            .collect();
        let biome_features = lists.iter().map(|per_step| per_step.iter().flatten().cloned().collect()).collect();
        let tag = |name: &str| {
            let mut set = HashSet::new();
            tag_members(data, name, &mut set);
            set
        };
        let freeze_blocks = {
            let ice = palette.id("ice");
            let snow = palette.id("snow[layers=1]");
            let mut snowy = HashMap::new();
            for base in ["grass_block", "podzol", "mycelium"] {
                let twin = palette.id(&format!("{base}[snowy=true]"));
                for i in 0..palette.len() {
                    if base_name(palette.name(i as u16)) == base && i as u16 != twin {
                        snowy.insert(i as u16, twin);
                    }
                }
            }
            freeze::Blocks { ice, snow, snowy }
        };
        let mut leaf_info = tree::LeafInfo::new();
        pieces::register(palette);
        fortress::register(palette);
        end::register(palette);
        template::register_states(palette);
        let mut processor_lists: HashMap<String, Vec<template::Processor>> = data
            .processor_lists()
            .iter()
            .filter_map(|(name, list)| {
                let _ = crate::packs::why();
                let made = template::parse_processors(data, list, palette);
                if made.is_none() {
                    crate::packs::fault(format!("the processor list {name} ({})", crate::packs::why()));
                }
                Some((bare(name).to_owned(), made?))
            })
            .collect();
        // Lists written out in a pool's element instead of named.
        for pool in data.template_pools().values() {
            for entry in pool["elements"].as_array().into_iter().flatten() {
                let mut elements = vec![&entry["element"]];
                while let Some(element) = elements.pop() {
                    elements.extend(element.get("elements").and_then(Value::as_array).into_iter().flatten());
                    if let Some(inline @ (Value::Object(_) | Value::Array(_))) = element.get("processors") {
                        if let std::collections::hash_map::Entry::Vacant(slot) = processor_lists.entry(inline_key(inline)) {
                            let _ = crate::packs::why();
                            match template::parse_processors(data, inline, palette) {
                                Some(list) => {
                                    slot.insert(list);
                                }
                                None => crate::packs::fault(format!("a pool's own processors ({})", crate::packs::why())),
                            }
                        }
                    }
                }
            }
        }
        // Processors that pick by the world's seed.
        for processor in processor_lists.values_mut().flatten() {
            if let template::Processor::Capped { seed: s, .. } = processor {
                *s = seed;
            }
        }
        let mut pool_features = HashMap::new();
        for pool in data.template_pools().values() {
            for entry in pool["elements"].as_array().into_iter().flatten() {
                let Some(name) = entry["element"].get("feature").and_then(Value::as_str).map(bare) else { continue };
                if !pool_features.contains_key(name) {
                    if let Some(placed) = parse_placed(data, name, palette) {
                        pool_features.insert(name.to_owned(), placed);
                    }
                }
            }
        }
        let grown = GROWN
            .iter()
            .filter_map(|name| {
                let feature = read_feature(data, data.configured_feature(name)?, palette)?;
                Some(Placed { name: (*name).to_owned(), configured: (*name).to_owned(), modifiers: Vec::new(), feature })
            })
            .collect();
        let leaf_bases: BTreeSet<String> = (0..palette.len()).filter_map(|i| palette.name(i as u16).split_once("[distance=").map(|(base, _)| base.to_owned())).collect();
        for base in leaf_bases {
            if let Some(leaves) = tree::Leaves::register(&Value::String(base), palette) {
                tree::register_leaf_info(&mut leaf_info, leaves);
            }
        }
        // Before anything is measured off the palette: every shape of the moss carpet.
        let carpet = moss::Carpet::register(palette);
        let water = palette.id("water");
        let solid_names = data.solid_blocks();
        let ctx = Ctx {
            solid: (0..palette.len()).map(|i| solid_names.contains(base_name(palette.name(i as u16)))).collect(),
            water,
            seed,
            names: (0..palette.len()).map(|i| palette.name(i as u16).to_owned()).collect(),
            flags: std::sync::Arc::new(palette_flags(palette, &tag("blocks_motion_in_heightmap"), &tag("blocks_motion_in_heightmap_no_leaves"))),
            plants: (0..palette.len()).map(|i| plant_named(base_name(palette.name(i as u16)))).collect(),
            supports_vegetation: tag("supports_vegetation"),
            supports_dry_vegetation: tag("supports_dry_vegetation"),
            supports_azalea: tag("supports_azalea"),
            replaceable: tag("replaceable"),
            supports_sugar_cane: tag("supports_sugar_cane"),
            supports_cactus: tag("supports_cactus"),
            replaceable_by_trees: tag("replaceable_by_trees"),
            logs: tag("logs"),
            leaves: tag("leaves"),
            replaceable_by_mushrooms: tag("replaceable_by_mushrooms"),
            cannot_support_seagrass: tag("cannot_support_seagrass"),
            cannot_replace_below: tag("cannot_replace_below_tree_trunk"),
            features_cannot_replace: tag("features_cannot_replace"),
            mineshaft_blocking: biomes.iter().position(|b| b.trim_start_matches("minecraft:") == "deep_dark").map(|i| i as u16),
            leaf_info,
            carpet,
            ids: (0..palette.len()).map(|i| (palette.name(i as u16).to_owned(), i as u16)).collect(),
            supports_small_dripleaf: tag("supports_small_dripleaf"),
            supports: ["crimson_roots", "warped_roots", "crimson_fungus", "warped_fungus", "nether_sprouts"].into_iter().map(|p| (p, tag(&format!("supports_{p}")))).collect(),
            soul_fire_base: tag("soul_fire_base_blocks"),
            supports_chorus: tag("supports_chorus_plant"),
            level: (low_y(), high_y()),
            gen_depth: tall(),
            region_factory: crate::random::Random::from_world_seed(seed).fork_positional().from_hash_of("minecraft:worldgen_region_random").fork_positional(),
            climate: freeze::Climate { temps: biomes.iter().map(|b| data.biome_temperature(b).unwrap_or((0.8, false))).collect(), noise: crate::legacy_noise::Simplex::new(&mut crate::random::LegacyRandom::new(1234)), frozen: crate::legacy_noise::FrozenTemperature::new() },
            freeze_blocks,
        };
        let info_noise = crate::legacy_noise::Simplex::new(&mut crate::random::LegacyRandom::new(2345));
        Self { seed, steps, biome_steps, biome_features, zoom_seed, ctx, info_noise, piece_templates: template::PieceTemplates::default(), processor_lists, pool_features, grown, #[cfg(test)] extra }
    }

    pub fn zoom_seed(&self) -> i64 {
        self.zoom_seed
    }

    /// The flags [`Region::new`] needs: what kind of block each palette entry is.
    pub fn flags(&self) -> std::sync::Arc<Vec<u8>> {
        self.ctx.flags.clone()
    }

    /// The names of the features of a step, in the game's order.
    pub fn step_names(&self, step: usize) -> Vec<&str> {
        self.steps[step].iter().map(|(n, _)| n.as_str()).collect()
    }

    /// Names of the features this decorator can place (the rest are skipped).
    pub fn supported(&self) -> Vec<&str> {
        self.steps.iter().flatten().filter(|(_, p)| p.is_some()).map(|(n, _)| n.as_str()).collect()
    }

    pub fn step_count(&self) -> usize {
        self.steps.len()
    }

    /// Places one feature by name at `origin`, with the generator seeded by
    /// `seed` (for checking features one at a time).
    /// Places the part in a chunk of one element of a pool piece.
    #[allow(clippy::too_many_arguments)]
    fn place_pool_element(&self, element: &crate::jigsaw::Element, position: (i32, i32, i32), rotation: u8, dry: bool, region: &mut Region, random: &mut Wg, chunk: (i32, i32)) {
        match element {
            crate::jigsaw::Element::Template { location, processors, rigid, legacy, dry: own } => {
                let list = match processors {
                    Value::String(name) => self.processor_lists.get(bare(name)).map_or(&[][..], Vec::as_slice),
                    // Written out in the pool: kept under its own text.
                    inline @ (Value::Object(_) | Value::Array(_)) => self.processor_lists.get(&inline_key(inline)).map_or(&[][..], Vec::as_slice),
                    _ => &[][..],
                };
                template::place_piece(&self.piece_templates, location, list, *rigid, *legacy, !own.unwrap_or(dry), position, rotation, region, &self.ctx, chunk, random);
                // The game keeps pillagers about an outpost; a few stand at the foot of the tower.
                if location.starts_with("pillager_outpost/watchtower") {
                    if let Some(size) = crate::templates::raw(location).map(|r| r.size) {
                        let middle = template::turned_about((size.0 / 2, 1, size.2 / 2), rotation, (0, 0));
                        let at = (position.0 + middle.0, position.1 + 1, position.2 + middle.2);
                        if at.0 >> 4 == chunk.0 >> 4 && at.2 >> 4 == chunk.1 >> 4 {
                            for _ in 0..3 {
                                region.note_creature(at, "pillager");
                            }
                        }
                    }
                }
            }
            crate::jigsaw::Element::Feature { feature, .. } => {
                if let Some(placed) = self.pool_features.get(feature) {
                    self.run(placed, 0, region, random, position);
                }
            }
            crate::jigsaw::Element::List { elements, .. } => {
                for element in elements {
                    self.place_pool_element(element, position, rotation, dry, region, random, chunk);
                }
            }
            crate::jigsaw::Element::Empty => {}
        }
    }

    /// Whether all that things can grow into is known.
    #[cfg(test)]
    pub fn knows_all_that_grows(&self) -> bool {
        self.grown.len() == GROWN.len()
    }

    /// The features pieces of assembled structures can be, by name.
    pub fn pool_feature_names(&self) -> Vec<&str> {
        let mut names: Vec<&str> = self.pool_features.keys().map(String::as_str).collect();
        names.sort_unstable();
        names
    }

    pub fn place_named(&self, name: &str, region: &mut Region, seed: i64, origin: (i32, i32, i32)) -> bool {
        #[cfg(test)]
        let found = self.steps.iter().flatten().chain(self.extra.iter()).find(|(n, _)| n == name);
        #[cfg(not(test))]
        let found = self.steps.iter().flatten().find(|(n, _)| n == name);
        let Some(placed) = found.and_then(|(_, p)| p.as_ref()) else { return false };
        let mut random = Wg::seeded(seed);
        self.run(placed, 0, region, &mut random, origin)
    }

    /// Adds the features of the chunk at the middle of `region`.
    pub fn decorate(&self, region: &mut Region) {
        self.decorate_with(region, &[]);
    }

    /// Places one feature by name at a spot, whatever would keep it from there when the
    /// world is made (`/place feature`). `None` if none of this world's is called that.
    pub fn place_one(&self, name: &str, region: &mut Region, seed: i64, at: (i32, i32, i32)) -> Option<bool> {
        fn find<'a>(name: &str, placed: &'a Placed) -> Option<&'a Placed> {
            if placed.configured == name || placed.name == name {
                return Some(placed);
            }
            placed.feature.within().into_iter().find_map(|p| find(name, p))
        }
        let all = self.steps.iter().flatten().filter_map(|(_, p)| p.as_ref()).chain(self.pool_features.values()).chain(&self.grown);
        // One that is the feature itself, before one that only goes by its name.
        let found = all.filter_map(|p| find(name, p)).min_by_key(|p| p.configured != name)?;
        Some(self.run(found, found.modifiers.len(), region, &mut Wg::seeded(seed), at))
    }

    /// The names of the features [`place_one`](Self::place_one) knows.
    pub fn feature_names(&self) -> BTreeSet<&str> {
        let mut names = BTreeSet::new();
        let mut left: Vec<&Placed> = self.steps.iter().flatten().filter_map(|(_, p)| p.as_ref()).chain(self.pool_features.values()).chain(&self.grown).collect();
        while let Some(p) = left.pop() {
            names.extend([p.configured.as_str()].into_iter().filter(|n| !n.is_empty()));
            left.extend(p.feature.within());
        }
        names
    }

    /// Adds the features of the chunk at the middle of `region`, and the parts
    /// in it of the structures given (those with a piece reaching the chunk).
    pub fn decorate_with(&self, region: &mut Region, structures: &[std::sync::Arc<crate::structure::Start>]) {
        self.decorate_by(region, structures, true);
    }

    /// Adds only the parts of structures that lie in the chunk at the middle of `region`.
    pub fn place_structures(&self, region: &mut Region, structures: &[std::sync::Arc<crate::structure::Start>]) {
        self.decorate_by(region, structures, false);
    }

    fn decorate_by(&self, region: &mut Region, structures: &[std::sync::Arc<crate::structure::Start>], features: bool) {
        let (origin_x, origin_z) = (region.center.0 * 16, region.center.1 * 16);
        let mut random = Wg::seeded(self.seed);
        let x_scale = random.next_long() | 1;
        let z_scale = random.next_long() | 1;
        let decoration_seed = i64::from(origin_x).wrapping_mul(x_scale).wrapping_add(i64::from(origin_z).wrapping_mul(z_scale)) ^ self.seed;
        let possible = region.all_biomes();
        for step in 0..self.steps.len().max(11) {
            // Structures come first in each step.
            region.placing_structure = true;
            // One random for each kind of structure, carried on from one of its starts to the next.
            let mut seeded_for = None;
            for start in structures.iter().filter(|s| s.step == step) {
                if seeded_for != Some(start.index) {
                    random.reseed(decoration_seed.wrapping_add(start.index as i64).wrapping_add(10_000 * step as i64));
                    seeded_for = Some(start.index);
                }
                region.structure_reference = start.pieces.first().map(|p| {
                    let b = p.bounds;
                    (b[0] + (b[3] - b[0] + 1) / 2, b[1], b[2] + (b[5] - b[2] + 1) / 2)
                });
                for piece in &start.pieces {
                    let mut piece = piece.clone();
                    if let Some(ground) = piece.lowest_ground {
                        // The game sinks it up to two blocks, by the roll of the first
                        // chunk made; here that is always the chunk it starts in.
                        if !piece.quiet_roll {
                            random.next_int_bounded(3);
                        }
                        let (start_x, start_z) = (start.chunk.0 * 16, start.chunk.1 * 16);
                        let start_seed = i64::from(start_x).wrapping_mul(x_scale).wrapping_add(i64::from(start_z).wrapping_mul(z_scale)) ^ self.seed;
                        let mut roll = Wg::seeded(start_seed.wrapping_add(start.index as i64).wrapping_add(10_000 * step as i64));
                        let lift = ground - piece.bounds[1] - roll.next_int_bounded(3);
                        piece.bounds[1] += lift;
                        piece.bounds[4] += lift;
                        if let Some(built) = &mut piece.built {
                            built.position.1 += lift;
                        }
                    }
                    #[cfg(test)]
                    if std::env::var("STRUCTURES").is_ok() {
                        println!("RS PIECEY {}", piece.bounds[1]);
                    }
                    let b = &piece.bounds;
                    if !(b[3] >= origin_x && b[0] <= origin_x + 15 && b[5] >= origin_z && b[2] <= origin_z + 15) {
                        continue;
                    }
                    #[cfg(test)]
                    if std::env::var("TRACE").is_ok() {
                        println!("TR {} {} {} {}", b[0], b[1], b[2], random.0.lo_for_trace());
                        if std::env::var("TRACE").is_ok_and(|v| v == "2") {
                            println!("TRP {:?} {:?} {:?} {:?} {:?}", piece.kind, piece.bounds, piece.hall, piece.shaft, piece.built.as_ref().map(|b| (&b.template, b.position, b.rotation, b.mirror)).map(|b| format!("{b:?}")).or_else(|| piece.pool.as_ref().map(|p| match &*p.element { crate::jigsaw::Element::Template { location, .. } => format!("{location} {:?} {}", p.position, p.rotation), _ => String::new() })));
                        }
                    }
                    match piece.pool.as_deref() {
                        None if piece.built.is_some() => pieces::place_built(&piece, &self.piece_templates, region, &self.ctx, (origin_x, origin_z), &mut random, self.seed),
                        None => pieces::place(&piece, region, &self.ctx, region.center, &mut random, self.seed),
                        Some(pool) => self.place_pool_element(&pool.element, pool.position, pool.rotation, pool.dry, region, &mut random, (origin_x, origin_z)),
                    }
                }
                if start.pieces.first().is_some_and(|p| p.kind == crate::structure::Kind::Mansion) {
                    pieces::mansion_foundation(&start.pieces, region, &self.ctx, (origin_x, origin_z));
                }
            }
            region.placing_structure = false;
            if step >= self.steps.len() || !features {
                continue;
            }
            let mut indices = BTreeSet::new();
            for &biome in &possible {
                if let Some(list) = self.biome_steps.get(usize::from(biome)).and_then(|s| s.get(step)) {
                    indices.extend(list.iter().copied());
                }
            }
            for index in indices {
                let (_, placed) = &self.steps[step][index];
                let Some(placed) = placed else { continue };
                random.reseed(decoration_seed.wrapping_add(index as i64).wrapping_add(10_000 * step as i64));
                #[cfg(test)]
                {
                    let ok = self.place(placed, region, &mut random, (origin_x, low_y(), origin_z));
                    if std::env::var("DBGPLACED").is_ok() {
                        println!("RS PLACED {step} {index} {ok} {}", placed.name);
                    }
                }
                #[cfg(not(test))]
                self.place(placed, region, &mut random, (origin_x, low_y(), origin_z));
            }
        }
    }

    /// Runs a placed feature's modifiers depth first, placing it at each spot left.
    fn place(&self, placed: &Placed, region: &mut Region, random: &mut Wg, origin: (i32, i32, i32)) -> bool {
        self.run(placed, 0, region, random, origin)
    }

    /// The game's `CountOnEveryLayerPlacement.findOnGroundYPosition`.
    fn ground_on_layer(&self, region: &Region, x: i32, y_start: i32, z: i32, layer_to_place_on: i32) -> i32 {
        let empty = |id: u16| id == AIR || matches!(self.ctx.name(id), "water" | "lava");
        let mut current_layer = 0;
        let mut current = region.get(x, y_start, z);
        let mut y = y_start;
        while y >= low_y() + 1 {
            let below = region.get(x, y - 1, z);
            if !empty(below) && empty(current) && self.ctx.name(below) != "bedrock" {
                if current_layer == layer_to_place_on {
                    return y;
                }
                current_layer += 1;
            }
            current = below;
            y -= 1;
        }
        i32::MAX
    }

    fn run(&self, placed: &Placed, at: usize, region: &mut Region, random: &mut Wg, pos: (i32, i32, i32)) -> bool {
        if at == placed.modifiers.len() {
            return match &placed.feature {
                Feature::Selector { entries, default } => {
                    for (chance, entry) in entries {
                        if random.next_float() < *chance {
                            return self.run(entry, 0, region, random, pos);
                        }
                    }
                    self.run(default, 0, region, random, pos)
                }
                Feature::Random(list) => {
                    let index = random.next_int_bounded(list.len() as i32) as usize;
                    self.run(&list[index], 0, region, random, pos)
                }
                Feature::Boolean(pair) => {
                    if random.next_boolean() {
                        self.run(&pair.0, 0, region, random, pos)
                    } else {
                        self.run(&pair.1, 0, region, random, pos)
                    }
                }
                Feature::Weighted(list, total) => {
                    let mut pick = random.next_int_bounded(*total as i32);
                    for (entry, weight) in list {
                        pick -= *weight as i32;
                        if pick < 0 {
                            return self.run(entry, 0, region, random, pos);
                        }
                    }
                    false
                }
                Feature::Sequence(list) => {
                    for entry in list {
                        if !self.run(entry, 0, region, random, pos) {
                            return false;
                        }
                    }
                    true
                }
                Feature::Overlay(list) => {
                    let mut placed_any = false;
                    for entry in list {
                        placed_any |= self.run(entry, 0, region, random, pos);
                    }
                    placed_any
                }
                Feature::NoOp => true,
                Feature::Pillar(pillar) => {
                    let cap = nether::place_pillar(pillar, region, random, pos, &self.ctx);
                    if let Some(feature) = &pillar.cap {
                        self.run(feature, 0, region, random, cap);
                    }
                    true
                }
                Feature::CoralTree(block) => coral::place_tree(region, random, pos, &mut |region, random, at| self.run(block, 0, region, random, at)),
                Feature::CoralClaw(block) => coral::place_claw(region, random, pos, &mut |region, random, at| self.run(block, 0, region, random, at)),
                Feature::Roots(roots) => moss::place_roots(roots, region, random, pos, &self.ctx, &mut |inner, region, random, at| self.run(inner, 0, region, random, at)),
                Feature::Patch(patch) => moss::place_patch(patch, region, random, pos, &self.ctx, &mut |inner, region, random, at| self.run(inner, 0, region, random, at)),
                other => place_plain_feature(other, region, random, pos, &self.ctx),
            };
        }
        self.modify(&placed.modifiers[at], placed, at, region, random, pos)
    }

    /// Does what one modifier says: goes on to the rest from each place it gives.
    fn modify(&self, modifier: &Modifier, placed: &Placed, at: usize, region: &mut Region, random: &mut Wg, pos: (i32, i32, i32)) -> bool {
        let mut any = false;
        let next = |region: &mut Region, random: &mut Wg, spot: (i32, i32, i32), any: &mut bool| {
            *any |= self.run(placed, at + 1, region, random, spot);
        };
        match modifier {
            Modifier::Biome => {
                let biome = region.biome_at(pos.0, pos.1, pos.2);
                #[cfg(test)]
                if std::env::var("DBGNAME").is_ok_and(|n| n == placed.name) {
                    println!("RS BIOME {} {} {} {}", pos.0, pos.1, pos.2, self.biome_features.get(usize::from(biome)).is_some_and(|f| f.contains(&placed.name)));
                }
                if self.biome_features.get(usize::from(biome)).is_some_and(|f| f.contains(&placed.name)) {
                    next(region, random, pos, &mut any);
                }
            }
            Modifier::InSquare => {
                let x = random.next_int_bounded(16) + pos.0;
                let z = random.next_int_bounded(16) + pos.2;
                next(region, random, (x, pos.1, z), &mut any);
            }
            Modifier::Count(count) => {
                for _ in 0..count.sample(random) {
                    next(region, random, pos, &mut any);
                }
            }
            Modifier::HeightRange(height) => {
                let y = height.sample(random);
                next(region, random, (pos.0, y, pos.2), &mut any);
            }
            Modifier::Rarity(chance) => {
                if random.next_float() < 1.0 / *chance as f32 {
                    next(region, random, pos, &mut any);
                }
            }
            Modifier::Heightmap(map) => {
                let height = region.height(*map, pos.0, pos.2);
                if height > low_y() {
                    next(region, random, (pos.0, height, pos.2), &mut any);
                }
            }
            Modifier::Offset(x, y, z) => {
                let (dx, dy, dz) = (x.sample(random), y.sample(random), z.sample(random));
                next(region, random, (pos.0 + dx, pos.1 + dy, pos.2 + dz), &mut any);
            }
            Modifier::Filter(predicate) => {
                if predicate.test(&self.ctx, region, pos.0, pos.1, pos.2) {
                    next(region, random, pos, &mut any);
                }
            }
            Modifier::SurfaceWater(max_depth) => {
                let floor = region.height(Heightmap::OceanFloor, pos.0, pos.2);
                let surface = region.height(Heightmap::Surface, pos.0, pos.2);
                if surface - floor <= *max_depth {
                    next(region, random, pos, &mut any);
                }
            }
            Modifier::NoiseBasedCount { ratio, factor, offset } => {
                let noise = f64::from(self.info_noise.get_2d(f64::from(pos.0) / factor, f64::from(pos.2) / factor));
                let count = ((noise + offset) * f64::from(*ratio)).ceil() as i32;
                for _ in 0..count {
                    next(region, random, pos, &mut any);
                }
            }
            Modifier::SurfaceRelative(map, min, max) => {
                let surface = i64::from(region.height(*map, pos.0, pos.2));
                if surface + i64::from(*min) <= i64::from(pos.1) && i64::from(pos.1) <= surface + i64::from(*max) {
                    next(region, random, pos, &mut any);
                }
            }
            Modifier::EnvScan { dir, target, allowed, steps } => {
                #[cfg(test)]
                if std::env::var("DBGSCAN").is_ok() {
                    println!("RS SCAN {} {} {} dir={} allowed={}", pos.0, pos.1, pos.2, dir, allowed.test(&self.ctx, region, pos.0, pos.1, pos.2));
                }
                let mut at = pos;
                if allowed.test(&self.ctx, region, at.0, at.1, at.2) {
                    let mut found = None;
                    for _ in 0..*steps {
                        if target.test(&self.ctx, region, at.0, at.1, at.2) {
                            found = Some(at);
                            break;
                        }
                        at.1 += dir;
                        if !(low_y()..=high_y()).contains(&at.1) {
                            break;
                        }
                        if !allowed.test(&self.ctx, region, at.0, at.1, at.2) {
                            if target.test(&self.ctx, region, at.0, at.1, at.2) {
                                found = Some(at);
                            }
                            break;
                        }
                    }
                    // The game's last check, after the loop ended on the step count.
                    if found.is_none() && (low_y()..=high_y()).contains(&at.1) && target.test(&self.ctx, region, at.0, at.1, at.2) {
                        found = Some(at);
                    }
                    if let Some(spot) = found {
                        next(region, random, spot, &mut any);
                    }
                }
            }
            Modifier::CountOnEveryLayer(count) => {
                // Every spot is found before anything is placed, as the game does.
                let mut spots = Vec::new();
                let mut layer = 0;
                loop {
                    let mut found_any = false;
                    let mut i = 0;
                    while i < count.sample(random) {
                        i += 1;
                        let x = random.next_int_bounded(16) + pos.0;
                        let z = random.next_int_bounded(16) + pos.2;
                        let start_y = region.height(Heightmap::MotionBlocking, x, z);
                        let y = self.ground_on_layer(region, x, start_y, z, layer);
                        if y == i32::MAX {
                            continue;
                        }
                        spots.push((x, y, z));
                        found_any = true;
                    }
                    layer += 1;
                    if !found_any {
                        break;
                    }
                }
                for spot in spots {
                    next(region, random, spot, &mut any);
                }
            }
            Modifier::Fixed(spots) => {
                for &spot in spots {
                    if spot.0 >> 4 == pos.0 >> 4 && spot.2 >> 4 == pos.2 >> 4 {
                        next(region, random, spot, &mut any);
                    }
                }
            }
            Modifier::RandomChance(chance) => {
                if random.next_float() < *chance {
                    next(region, random, pos, &mut any);
                }
            }
            Modifier::OneOf(list) => {
                let one = &list[random.next_int_bounded(list.len() as i32) as usize];
                any = self.modify(one, placed, at, region, random, pos);
            }
            Modifier::Cuboid { xz, y, edges, interior } => {
                let height = y.sample(random);
                let width = xz.sample(random);
                let length = xz.sample(random);
                for dx in 0..width {
                    let x_face = dx == 0 || dx == width - 1;
                    for dy in 0..height {
                        let y_face = dy == 0 || dy == height - 1;
                        for dz in 0..length {
                            let z_face = dz == 0 || dz == length - 1;
                            if !*edges && (x_face && y_face || z_face && y_face || x_face && z_face) || !*interior && !x_face && !y_face && !z_face {
                                continue;
                            }
                            next(region, random, (pos.0 + dx, pos.1 + dy, pos.2 + dz), &mut any);
                        }
                    }
                }
            }
            Modifier::NoiseCount { level, below, above } => {
                let noise = f64::from(self.info_noise.get_2d(f64::from(pos.0) / 200.0, f64::from(pos.2) / 200.0));
                let count = if noise < *level { *below } else { *above };
                for _ in 0..count {
                    next(region, random, pos, &mut any);
                }
            }
        }
        any
    }
}

/// The key a processor list written out in a pool is kept under.
fn inline_key(list: &Value) -> String {
    format!("inline:{list}")
}

fn place_plain_feature(feature: &Feature, region: &mut Region, random: &mut Wg, origin: (i32, i32, i32), ctx: &Ctx) -> bool {
    match feature {
        Feature::Tree(t) => tree::place_tree(t, region, random, origin, ctx),
        Feature::Fallen(t) => tree::place_fallen(t, region, random, origin, ctx),
        Feature::Mushroom(m) => mushroom::place(m, region, random, origin, ctx),
        Feature::Column(c) => place_column(c, region, random, origin, ctx),
        Feature::PatchySquare(p) => nether::place_patchy(p, region, random, origin, ctx),
        Feature::Spread(s) => nether::place_spread(s, region, random, origin, ctx),
        Feature::Columns(c) => nether::place_columns(c, region, random, origin, ctx),
        Feature::Delta(d) => nether::place_delta(d, region, random, origin, ctx),
        Feature::ReplaceBlobs(b) => nether::place_replace_blobs(b, region, random, origin, ctx),
        Feature::HugeFungus(f) => nether::place_huge_fungus(f, region, random, origin, ctx),
        Feature::EndIsland => end::place_island(region, random, origin, ctx),
        Feature::EndPlatform => end::place_platform(region, origin, ctx),
        Feature::VoidStart(middle) => {
            for (x, z) in (0..16).flat_map(|dx| (0..16).map(move |dz| (origin.0 + dx, origin.2 + dz))) {
                if (x - 8).abs().max((z - 8).abs()) <= 16 {
                    region.set(x, ctx.level.0 + 3, z, if (x, z) == (8, 8) { *middle } else { crate::surface::STONE });
                }
            }
            true
        }
        Feature::EndGateway => end::place_gateway(region, origin, ctx),
        Feature::EndSpikes => end::place_spikes(region, random, origin, ctx),
        Feature::Chorus => end::place_chorus(region, random, origin, ctx),
        Feature::Spring(sp) => place_spring(sp, region, origin, ctx),
        Feature::FreezeTop => freeze::place(region, origin, ctx),
        Feature::Disk(d) => place_disk(d, region, random, origin, ctx),
        Feature::Lake(l) => blobs::place_lake(l, region, random, origin, ctx),
        Feature::Blob(b) => blobs::place_blob(b, region, random, origin, ctx),
        Feature::Spike(sp) => blobs::place_spike(sp, region, random, origin, ctx),
        Feature::BlueIce(b) => blobs::place_blue_ice(b, region, random, origin, ctx),
        Feature::Iceberg(b) => blobs::place_iceberg(b, region, random, origin, ctx),
        Feature::Room(m) => rooms::place_room(m, region, random, origin, ctx),
        Feature::Speleothem(sp) => speleothem::place_single(sp, region, random, origin, ctx),
        Feature::SpeleothemCluster(cl) => speleothem::place_cluster(cl, region, random, origin, ctx),
        Feature::LargeSpeleothem(l) => speleothem::place_large(l, region, random, origin, ctx),
        Feature::Geode(g) => geode::place_geode(g, region, random, origin, ctx),
        Feature::Bamboo(b) => growth::place_bamboo(b, region, random, origin, ctx),
        Feature::Vines(v) => growth::place_vines(v, region, origin, ctx),
        Feature::Multiface(m) => growth::place_multiface(m, region, random, origin, ctx),
        Feature::Crevasse(c) => crevasse::place(c, region, random, origin, ctx),
        Feature::Pile(p) => pile::place(p, region, random, origin, ctx),
        Feature::Template(t) => template::place(t, region, random, origin, ctx),
        Feature::Fossil(f) => template::place_fossil(f, region, random, origin, ctx),
        Feature::Sculk(patch) => sculk::place(patch, region, random, origin, ctx),
        Feature::UnderwaterMagma(m) => growth::place_underwater_magma(m, region, random, origin, ctx),
        Feature::Selector { .. } | Feature::Sequence(_) | Feature::Random(_) | Feature::Boolean(_) | Feature::Weighted(..) => unreachable!("selectors and sequences are placed by the decorator"),
        Feature::Ore(ore) => place_ore(ore, region, random, origin, ctx),
        Feature::ReplaceOne(targets) => {
            let there = region.get(origin.0, origin.1, origin.2);
            if let Some((_, state)) = targets.iter().find(|(rule, _)| rule.test(ctx, there, origin.1, random)) {
                region.set(origin.0, origin.1, origin.2, *state);
            }
            true
        }
        Feature::FillLayer(height, state) => {
            let y = ctx.level.0 + height;
            for (dx, dz) in (0..16).flat_map(|dx| (0..16).map(move |dz| (dx, dz))) {
                if region.get(origin.0 + dx, y, origin.2 + dz) == AIR {
                    region.set(origin.0 + dx, y, origin.2 + dz, *state);
                }
            }
            true
        }
        Feature::ScatteredOre(ore) => place_scattered_ore(ore, region, random, origin, ctx),
        Feature::Simple(block) => place_simple_block(block, region, random, origin, ctx),
        // Patches place other features, so they are handled where features are run.
        Feature::Patch(_) | Feature::Roots(_) | Feature::Overlay(_) | Feature::NoOp | Feature::CoralTree(_) | Feature::CoralClaw(_) | Feature::Pillar(_) => false,
    }
}

fn place_column(column: &Column, region: &mut Region, random: &mut Wg, origin: (i32, i32, i32), ctx: &Ctx) -> bool {
    let (sx, sy, sz) = column.direction;
    let mut heights: Vec<i32> = column.layers.iter().map(|(h, _)| h.sample(random)).collect();
    let total: i32 = heights.iter().sum();
    if total == 0 {
        return false;
    }
    for y in 0..total {
        if !column.allowed.test(ctx, region, origin.0 + sx * (1 + y), origin.1 + sy * (1 + y), origin.2 + sz * (1 + y)) {
            // Cut the column short, from the top (or from the tip first).
            let mut remove = total - y;
            let order: Vec<usize> = if column.prioritize_tip { (0..heights.len()).collect() } else { (0..heights.len()).rev().collect() };
            for i in order {
                if remove <= 0 {
                    break;
                }
                let take = heights[i].min(remove);
                heights[i] -= take;
                remove -= take;
            }
            break;
        }
    }
    let mut at = origin;
    for (i, &count) in heights.iter().enumerate() {
        for _ in 0..count {
            let state = column.layers[i].1.get(random, region, ctx, at);
            region.set(at.0, at.1, at.2, state);
            at = (at.0 + sx, at.1 + sy, at.2 + sz);
        }
    }
    true
}

fn place_spring(spring: &Spring, region: &mut Region, origin: (i32, i32, i32), ctx: &Ctx) -> bool {
    let (x, y, z) = origin;
    let valid = |dx: i32, dy: i32, dz: i32| spring.valid.contains(ctx.name(region.get(x + dx, y + dy, z + dz)));
    if !valid(0, 1, 0) || (spring.requires_block_below && !valid(0, -1, 0)) {
        return false;
    }
    let here = region.get(x, y, z);
    if here != AIR && !spring.valid.contains(ctx.name(here)) {
        return false;
    }
    let rocks = [(-1, 0, 0), (1, 0, 0), (0, 0, -1), (0, 0, 1), (0, -1, 0)].iter().filter(|d| valid(d.0, d.1, d.2)).count() as i32;
    let holes = [(-1, 0, 0), (1, 0, 0), (0, 0, -1), (0, 0, 1), (0, -1, 0)].iter().filter(|d| region.get(x + d.0, y + d.1, z + d.2) == AIR).count() as i32;
    if rocks == spring.rock_count && holes == spring.hole_count {
        region.set(x, y, z, spring.block);
        return true;
    }
    false
}

fn place_disk(disk: &Disk, region: &mut Region, random: &mut Wg, origin: (i32, i32, i32), ctx: &Ctx) -> bool {
    let top = origin.1 + disk.half_height;
    let bottom = origin.1 - disk.half_height - 1;
    let r = disk.radius.sample(random);
    let mut placed_any = false;
    for z in origin.2 - r..=origin.2 + r {
        for x in origin.0 - r..=origin.0 + r {
            let (xd, zd) = (x - origin.0, z - origin.2);
            if xd * xd + zd * zd > r * r {
                continue;
            }
            for y in (bottom + 1..=top).rev() {
                if !disk.target.test(ctx, region, x, y, z) {
                    continue;
                }
                if let Some(block) = disk.source.pick(random, region, ctx, (x, y, z)) {
                    region.set(x, y, z, block);
                    placed_any = true;
                }
            }
        }
    }
    placed_any
}

fn place_ore(ore: &Ore, region: &mut Region, random: &mut Wg, origin: (i32, i32, i32), ctx: &Ctx) -> bool {
    let size = ore.size;
    let dir = random.next_float() * std::f32::consts::PI;
    let spread_xy = size as f32 / 8.0;
    let max_radius = (((size as f32 / 16.0 * 2.0 + 1.0) / 2.0) as f64).ceil() as i32;
    let (sin_dir, cos_dir) = (f64::from(dir).sin(), f64::from(dir).cos());
    let x0 = f64::from(origin.0) + sin_dir * f64::from(spread_xy);
    let x1 = f64::from(origin.0) - sin_dir * f64::from(spread_xy);
    let z0 = f64::from(origin.2) + cos_dir * f64::from(spread_xy);
    let z1 = f64::from(origin.2) - cos_dir * f64::from(spread_xy);
    let y0 = f64::from(origin.1 + random.next_int_bounded(3) - 2);
    let y1 = f64::from(origin.1 + random.next_int_bounded(3) - 2);
    let spread_ceil = f64::from(spread_xy).ceil() as i32;
    let x_start = origin.0 - spread_ceil - max_radius;
    let z_start = origin.2 - spread_ceil - max_radius;
    let size_xz = 2 * (spread_ceil + max_radius);
    let mut any = false;
    'probe: for xprobe in x_start..x_start + size_xz {
        for zprobe in z_start..z_start + size_xz {
            if origin.1 - 2 - max_radius <= region.height(Heightmap::OceanFloorWg, xprobe, zprobe) {
                any = true;
                break 'probe;
            }
        }
    }
    if !any {
        return false;
    }
    do_place_ore(ore, region, random, ctx, [x0, x1, z0, z1, y0, y1], (x_start, z_start), size_xz)
}

#[allow(clippy::too_many_arguments)]
fn do_place_ore(ore: &Ore, region: &mut Region, random: &mut Wg, ctx: &Ctx, [x0, x1, z0, z1, y0, y1]: [f64; 6], (x_start, z_start): (i32, i32), size_xz: i32) -> bool {
    let size = ore.size as usize;
    let mut placed = 0;
    let mut data = vec![0.0f64; size * 4];
    let mut max_radius = 0.0f64;
    for i in 0..size {
        let step = i as f32 / size as f32;
        let t = f64::from(step);
        let (xx, yy, zz) = (x0 + t * (x1 - x0), y0 + t * (y1 - y0), z0 + t * (z1 - z0));
        let ss = random.next_double() * f64::from(ore.size) / 16.0;
        let r = (f64::from(carver::sin(f64::from(std::f32::consts::PI * step)) + 1.0) * ss + 1.0) / 2.0;
        data[i * 4] = xx;
        data[i * 4 + 1] = yy;
        data[i * 4 + 2] = zz;
        data[i * 4 + 3] = r;
        max_radius = max_radius.max(r);
    }
    let step_dist = ((x1 - x0).powi(2) + (y1 - y0).powi(2) + (z1 - z0).powi(2)).sqrt() / size as f64;
    'outer: for i in 0..size.saturating_sub(1) {
        if data[i * 4 + 3] <= 0.0 {
            continue;
        }
        let radius = data[i * 4 + 3];
        for j in i + 1..size {
            let other = data[j * 4 + 3];
            if other <= 0.0 {
                continue;
            }
            let dr = radius - other;
            let dist = (j - i) as f64 * step_dist;
            if dr * dr > dist * dist {
                if dr > 0.0 {
                    data[j * 4 + 3] = -1.0;
                } else {
                    data[i * 4 + 3] = -1.0;
                    continue 'outer;
                }
            }
            if dist > max_radius {
                continue 'outer;
            }
        }
    }
    let (grid_max_x, grid_max_z) = (x_start + size_xz - 1, z_start + size_xz - 1);
    let n = (size_xz * size_xz).max(0) as usize;
    let mut col_min = vec![i32::MAX; n];
    let mut col_max = vec![i32::MIN; n];
    let (mut tx0, mut tx1, mut tz0, mut tz1) = (size_xz, -1, size_xz, -1);
    for i in 0..size {
        let r = data[i * 4 + 3];
        if r < 0.0 {
            continue;
        }
        let r_sq = r * r;
        let (xx, yy, zz) = (data[i * 4], data[i * 4 + 1], data[i * 4 + 2]);
        let x_min = ((xx - r).floor() as i32).max(x_start);
        let z_min = ((zz - r).floor() as i32).max(z_start);
        let x_max = (((xx + r).floor() as i64).clamp(i64::from(x_min), i64::from(grid_max_x.max(x_min)))) as i32;
        let z_max = (((zz + r).floor() as i64).clamp(i64::from(z_min), i64::from(grid_max_z.max(z_min)))) as i32;
        tx0 = tx0.min(x_min - x_start);
        tx1 = tx1.max(x_max - x_start);
        tz0 = tz0.min(z_min - z_start);
        tz1 = tz1.max(z_max - z_start);
        for x in x_min..=x_max {
            let dx = f64::from(x) + 0.5 - xx;
            let after_x = r_sq - dx * dx;
            if after_x <= 0.0 {
                continue;
            }
            for z in z_min..=z_max {
                let dz = f64::from(z) + 0.5 - zz;
                let remaining = after_x - dz * dz;
                if remaining <= 0.0 {
                    continue;
                }
                let half = remaining.sqrt();
                let y_low = ((yy - 0.5 - half).floor() as i32 + 1).max(low_y());
                let y_high = ((yy - 0.5 + half).ceil() as i32 - 1).min(high_y());
                if y_low > y_high {
                    continue;
                }
                let idx = ((x - x_start) * size_xz + (z - z_start)) as usize;
                col_min[idx] = col_min[idx].min(y_low);
                col_max[idx] = col_max[idx].max(y_high);
            }
        }
    }
    for gx in tx0..=tx1 {
        for gz in tz0..=tz1 {
            let idx = (gx * size_xz + gz) as usize;
            if col_min[idx] == i32::MAX {
                continue;
            }
            let (x, z) = (x_start + gx, z_start + gz);
            for y in col_min[idx]..=col_max[idx] {
                if !region.can_write(x, y, z) {
                    continue;
                }
                let state = region.get(x, y, z);
                for (rule, block) in &ore.targets {
                    if !rule.test(ctx, state, y, random) {
                        continue;
                    }
                    if air_exposure_ok(ore, region, random, x, y, z) {
                        region.set_in_section(x, y, z, *block);
                        placed += 1;
                    }
                    break;
                }
            }
        }
    }
    placed > 0
}

fn air_exposure_ok(ore: &Ore, region: &Region, random: &mut Wg, x: i32, y: i32, z: i32) -> bool {
    let chance = ore.discard_chance_on_air_exposure;
    if chance <= 0.0 || (chance < 1.0 && random.next_float() >= chance) {
        return true;
    }
    ![(1, 0, 0), (-1, 0, 0), (0, 1, 0), (0, -1, 0), (0, 0, 1), (0, 0, -1)].iter().any(|(dx, dy, dz)| region.get(x + dx, y + dy, z + dz) == AIR)
}

fn place_scattered_ore(ore: &Ore, region: &mut Region, random: &mut Wg, origin: (i32, i32, i32), ctx: &Ctx) -> bool {
    let tries = random.next_int_bounded(ore.size + 1);
    for i in 0..tries {
        let reach = i.min(7) as f32;
        let mut offset = || math_round((random.next_float() - random.next_float()) * reach);
        let (dx, dy, dz) = (offset(), offset(), offset());
        let (x, y, z) = (origin.0 + dx, origin.1 + dy, origin.2 + dz);
        let state = region.get(x, y, z);
        for (rule, block) in &ore.targets {
            if rule.test(ctx, state, y, random) {
                if air_exposure_ok(ore, region, random, x, y, z) {
                    region.set(x, y, z, *block);
                }
                break;
            }
        }
    }
    true
}

/// `Math.round(float)`: halves go up.
fn math_round(x: f32) -> i32 {
    (x + 0.5).floor() as i32
}

/// The game's pick from a list by a noise value.
fn pick_by_noise(states: &[Pick], noise: f32) -> Pick {
    let placement = ((1.0 + noise) / 2.0).clamp(0.0, 0.9999);
    states[(placement * states.len() as f32) as usize]
}

/// Which plant a simple block feature puts at a spot.
fn choose(source: &Source, random: &mut Wg, region: &Region, ctx: &Ctx, (x, y, z): (i32, i32, i32)) -> Pick {
    let noise_at = |noise: &NoiseStack, scale: f32| noise.get(f64::from(x) * f64::from(scale), f64::from(y) * f64::from(scale), f64::from(z) * f64::from(scale));
    match source {
        Source::Choices { choices, weighted, total } => {
            if !weighted {
                return choices[0].0;
            }
            let mut pick = random.next_int_bounded(*total as i32);
            for (plant, weight) in choices {
                pick -= *weight as i32;
                if pick < 0 {
                    return *plant;
                }
            }
            choices[0].0
        }
        Source::Threshold { noise, scale, threshold, high_chance, default, low, high } => {
            if noise_at(noise, *scale) < *threshold {
                return low[random.next_int_bounded(low.len() as i32) as usize];
            }
            if random.next_float() < *high_chance {
                return high[random.next_int_bounded(high.len() as i32) as usize];
            }
            *default
        }
        Source::Noise { noise, scale, states } => pick_by_noise(states, noise_at(noise, *scale)),
        Source::Rolled(state) => (state.get(random, region, ctx, (x, y, z)), None),
        Source::Any(list) => list[random.next_int_bounded(list.len() as i32) as usize],
        Source::Dual { noise, slow, scale, slow_scale, variety, states } => {
            let slow_at = |dx: i32, dz: i32| slow.get(f64::from((x + dx) as f32 * slow_scale), f64::from(y as f32 * slow_scale), f64::from((z + dz) as f32 * slow_scale));
            let factor = (f64::from(slow_at(0, 0)) + 1.0) / 2.0;
            let (low, high) = (f64::from(variety.0), f64::from(variety.1 + 1));
            let local = if factor < 0.0 { low } else if factor > 1.0 { high } else { low + factor * (high - low) } as i32;
            let possible: Vec<Pick> = (0..local).map(|i| pick_by_noise(states, slow_at(i.wrapping_mul(54545), i.wrapping_mul(34234)))).collect();
            pick_by_noise(&possible, noise_at(noise, *scale))
        }
    }
}

/// Puts a plant at a spot if it can stand there (the game's `SimpleBlockFeature`).
fn place_simple_block(block: &SimpleBlock, region: &mut Region, random: &mut Wg, (x, y, z): (i32, i32, i32), ctx: &Ctx) -> bool {
    let (lower, upper) = choose(&block.source, random, region, ctx, (x, y, z));
    let plant = ctx.plants[usize::from(lower)].unwrap_or(Plant::ANY);
    if !ctx.survives(plant, region, x, y, z) {
        return false;
    }
    if ctx.name(lower).ends_with("_wall_fan") {
        // A fan on a wall needs the block behind it.
        let full = &ctx.names[usize::from(lower)];
        let (bx, bz) = if full.contains("facing=north") { (0, 1) } else if full.contains("facing=south") { (0, -1) } else if full.contains("facing=east") { (-1, 0) } else { (1, 0) };
        if !ctx.full_collision(region.get(x + bx, y, z + bz)) {
            return false;
        }
    }
    if ctx.name(lower) == "pale_moss_carpet" {
        ctx.carpet.place(region, ctx, (x, y, z));
        return true;
    }
    match upper {
        Some(upper) => {
            let above = region.get(x, y + 1, z);
            if above != AIR && (ctx.fluid_of(above) != ctx.fluid_of(lower) || !(ctx.replaceable.contains(ctx.name(above)) || ctx.is_fluid(above))) {
                return false;
            }
            // Each half takes in the water it stands in, if it is a block that can.
            let wet = |region: &Region, y: i32| matches!(ctx.fluid_of(region.get(x, y, z)), 1 | 2);
            let (lower, upper) = (ctx.waterlogged(lower, wet(region, y)), ctx.waterlogged(upper, wet(region, y + 1)));
            region.set(x, y, z, lower);
            region.set(x, y + 1, z, upper);
        }
        None => {
            region.set(x, y, z, lower);
        }
    }
    true
}
