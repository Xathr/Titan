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

#![allow(clippy::int_plus_one, clippy::too_many_arguments, clippy::neg_cmp_op_on_partial_ord)]

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use serde_json::Value;

use crate::carver;
use crate::density::Data;
use crate::random::Random;

/// The game's `WorldgenRandom` over a Xoroshiro generator: it builds the
/// older generator's numbers (`nextInt`, `nextFloat` and so on) from the top
/// bits of each Xoroshiro number.
struct Wg(Random);

impl Wg {
    fn seeded(seed: i64) -> Self {
        Self(Random::from_world_seed(seed))
    }

    fn bits(&mut self, bits: u32) -> i32 {
        ((self.0.next_long() as u64) >> (64 - bits)) as i32
    }

    fn next_int_bounded(&mut self, bound: i32) -> i32 {
        assert!(bound > 0, "bound must be positive");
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

    fn next_float(&mut self) -> f32 {
        self.bits(24) as f32 * 5.960_464_5e-8_f32
    }

    fn next_double(&mut self) -> f64 {
        let high = i64::from(self.bits(26));
        let low = i64::from(self.bits(27));
        ((high << 27) + low) as f64 * 1.110_223_024_625_156_5e-16
    }

    fn next_long(&mut self) -> i64 {
        let high = i64::from(self.bits(32));
        (high << 32).wrapping_add(i64::from(self.bits(32)))
    }
}
use crate::surface::{AIR, Palette};
use crate::zoom;

pub const MIN_Y: i32 = -64;
pub const HEIGHT: i32 = 384;
const MAX_GEN_Y: i32 = MIN_Y + HEIGHT - 1;

// --- providers ------------------------------------------------------------

/// A height given from the bottom or top of the world, or absolutely.
#[derive(Debug, Clone, Copy)]
enum Anchor {
    Absolute(i32),
    AboveBottom(i32),
    BelowTop(i32),
}

impl Anchor {
    fn parse(v: &Value) -> Option<Self> {
        if let Some(n) = v.get("absolute") {
            return Some(Self::Absolute(n.as_i64()? as i32));
        }
        if let Some(n) = v.get("above_bottom") {
            return Some(Self::AboveBottom(n.as_i64()? as i32));
        }
        v.get("below_top").map(|n| Self::BelowTop(n.as_i64().unwrap_or(0) as i32))
    }

    fn resolve(self) -> i32 {
        match self {
            Self::Absolute(y) => y,
            Self::AboveBottom(n) => MIN_Y + n,
            Self::BelowTop(n) => MAX_GEN_Y - n,
        }
    }
}

fn type_of(v: &Value) -> &str {
    v["type"].as_str().map_or("", |t| t.strip_prefix("minecraft:").unwrap_or(t))
}

#[derive(Debug, Clone)]
enum IntProvider {
    Constant(i32),
    Uniform(i32, i32),
    BiasedToBottom(i32, i32),
}

impl IntProvider {
    fn parse(v: &Value) -> Option<Self> {
        if let Some(n) = v.as_i64() {
            return Some(Self::Constant(n as i32));
        }
        let (min, max) = (v["min_inclusive"].as_i64()? as i32, v["max_inclusive"].as_i64()? as i32);
        match type_of(v) {
            "uniform" => Some(Self::Uniform(min, max)),
            "biased_to_bottom" => Some(Self::BiasedToBottom(min, max)),
            _ => None,
        }
    }

    fn sample(&self, random: &mut Wg) -> i32 {
        match *self {
            Self::Constant(n) => n,
            Self::Uniform(min, max) => random.next_int_bounded(max - min + 1) + min,
            Self::BiasedToBottom(min, max) => {
                let inner = random.next_int_bounded(max - min + 1) + 1;
                min + random.next_int_bounded(inner)
            }
        }
    }
}

#[derive(Debug, Clone)]
enum HeightProvider {
    Constant(Anchor),
    Uniform(Anchor, Anchor),
    Trapezoid(Anchor, Anchor, i32),
    BiasedToBottom(Anchor, Anchor, i32),
    VeryBiasedToBottom(Anchor, Anchor, i32),
}

/// `Mth.nextInt`: a number from `min` to `max`, both included.
fn between(random: &mut Wg, min: i32, max: i32) -> i32 {
    if min >= max { min } else { random.next_int_bounded(max - min + 1) + min }
}

impl HeightProvider {
    fn parse(v: &Value) -> Option<Self> {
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

    fn sample(&self, random: &mut Wg) -> i32 {
        match *self {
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

#[derive(Debug)]
enum Rule {
    AlwaysTrue,
    Tag(HashSet<String>),
    Block(String),
    AnyOf(Vec<Rule>),
    AllOf(Vec<Rule>),
    Not(Box<Rule>),
    Height(i32, i32),
}

impl Rule {
    fn parse(data: &Data, v: &Value) -> Option<Self> {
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
            "height_match" => Self::Height(v["min_inclusive"].as_i64()? as i32, v["max_inclusive"].as_i64()? as i32),
            _ => return None,
        })
    }

    fn test(&self, block: &str, y: i32) -> bool {
        match self {
            Self::AlwaysTrue => true,
            Self::Tag(set) => set.contains(block),
            Self::Block(name) => name == block,
            Self::AnyOf(rules) => rules.iter().any(|r| r.test(block, y)),
            Self::AllOf(rules) => rules.iter().all(|r| r.test(block, y)),
            Self::Not(rule) => !rule.test(block, y),
            Self::Height(min, max) => *min <= y && y <= *max,
        }
    }
}

// --- the world a feature sees ----------------------------------------------

struct Chunk {
    blocks: Vec<u16>,
    biomes: Vec<[u16; 64]>,
    /// One above the highest block that stops movement, per column (`z * 16 + x`).
    ocean_floor: [i32; 256],
    /// One above the highest block that is not air.
    surface: [i32; 256],
}

/// Which heights a feature may ask about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Heightmap {
    OceanFloor,
    Surface,
}

/// Three by three chunks of finished terrain, the part of the world a chunk's
/// features can read and change.
pub struct Region {
    center: (i32, i32),
    chunks: Vec<Chunk>,
    zoom_seed: i64,
    /// Per palette entry: does it stop movement (is it ground)?
    ground: std::sync::Arc<Vec<bool>>,
}

fn column_index(x: i32, y: i32, z: i32) -> usize {
    ((z * 16 + x) * HEIGHT + (y - MIN_Y)) as usize
}

impl Region {
    /// `chunks` are the nine chunks' blocks (and the biome cells of each), row by
    /// row from the north west one, around chunk `center`.
    pub fn new(center: (i32, i32), chunks: Vec<(Vec<u16>, Vec<[u16; 64]>)>, zoom_seed: i64, ground: std::sync::Arc<Vec<bool>>) -> Self {
        assert_eq!(chunks.len(), 9);
        let chunks = chunks
            .into_iter()
            .map(|(blocks, biomes)| {
                let (mut ocean_floor, mut surface) = ([MIN_Y; 256], [MIN_Y; 256]);
                for col in 0..256 {
                    let base = col * HEIGHT as usize;
                    let column = &blocks[base..base + HEIGHT as usize];
                    if let Some(top) = column.iter().rposition(|&b| b != AIR) {
                        surface[col] = MIN_Y + top as i32 + 1;
                    }
                    if let Some(top) = column.iter().rposition(|&b| ground[usize::from(b)]) {
                        ocean_floor[col] = MIN_Y + top as i32 + 1;
                    }
                }
                Chunk { blocks, biomes, ocean_floor, surface }
            })
            .collect();
        Self { center, chunks, zoom_seed, ground }
    }

    fn slot(&self, x: i32, z: i32) -> Option<usize> {
        let (dx, dz) = ((x >> 4) - self.center.0, (z >> 4) - self.center.1);
        ((-1..=1).contains(&dx) && (-1..=1).contains(&dz)).then(|| ((dz + 1) * 3 + dx + 1) as usize)
    }

    /// The block at a place, air above and below the world and outside the region.
    pub fn get(&self, x: i32, y: i32, z: i32) -> u16 {
        if !(MIN_Y..=MAX_GEN_Y).contains(&y) {
            return AIR;
        }
        match self.slot(x, z) {
            Some(slot) => self.chunks[slot].blocks[column_index(x & 15, y, z & 15)],
            None => AIR,
        }
    }

    /// Whether the game lets features write here: inside the region, within the world.
    pub fn can_write(&self, x: i32, y: i32, z: i32) -> bool {
        (MIN_Y..=MAX_GEN_Y).contains(&y) && self.slot(x, z).is_some()
    }

    /// Writes a block without touching the height maps (what the game does
    /// when a feature writes straight into a chunk section).
    pub fn set_in_section(&mut self, x: i32, y: i32, z: i32, block: u16) {
        if let Some(slot) = self.slot(x, z) {
            self.chunks[slot].blocks[column_index(x & 15, y, z & 15)] = block;
        }
    }

    /// Writes a block and keeps the height maps as the game does.
    pub fn set(&mut self, x: i32, y: i32, z: i32, block: u16) -> bool {
        if !self.can_write(x, y, z) {
            return false;
        }
        let Some(slot) = self.slot(x, z) else { return false };
        let (lx, lz) = (x & 15, z & 15);
        self.chunks[slot].blocks[column_index(lx, y, lz)] = block;
        let col = (lz * 16 + lx) as usize;
        let ground = self.ground[usize::from(block)];
        for (is_set, map) in [(ground, 0), (block != AIR, 1)] {
            let current = if map == 0 { self.chunks[slot].ocean_floor[col] } else { self.chunks[slot].surface[col] };
            if y <= current - 2 {
                continue;
            }
            let next = if is_set {
                if y >= current { y + 1 } else { current }
            } else if current - 1 == y {
                let blocks = &self.chunks[slot].blocks;
                (MIN_Y..y)
                    .rev()
                    .find(|&below| {
                        let b = blocks[column_index(lx, below, lz)];
                        if map == 0 { self.ground[usize::from(b)] } else { b != AIR }
                    })
                    .map_or(MIN_Y, |below| below + 1)
            } else {
                current
            };
            if map == 0 {
                self.chunks[slot].ocean_floor[col] = next;
            } else {
                self.chunks[slot].surface[col] = next;
            }
        }
        true
    }

    /// The y of the highest block counted by the map (one below the first free
    /// layer), `MIN_Y - 1` for an empty column.
    pub fn height(&self, map: Heightmap, x: i32, z: i32) -> i32 {
        self.first_free(map, x, z) - 1
    }

    fn first_free(&self, map: Heightmap, x: i32, z: i32) -> i32 {
        match self.slot(x, z) {
            Some(slot) => {
                let col = ((z & 15) * 16 + (x & 15)) as usize;
                match map {
                    Heightmap::OceanFloor => self.chunks[slot].ocean_floor[col],
                    Heightmap::Surface => self.chunks[slot].surface[col],
                }
            }
            None => MIN_Y,
        }
    }

    /// The biome (as a number) of a block, smoothed between the stored 4-block cells.
    pub fn biome_at(&self, x: i32, y: i32, z: i32) -> u16 {
        let (qx, qy, qz) = zoom::cell_for_block(self.zoom_seed, x, y, z);
        let slot = self.slot(qx * 4, qz * 4).unwrap_or(4);
        let section = (((qy - (MIN_Y >> 2)) >> 2).clamp(0, 23)) as usize;
        let local_y = (qy - (MIN_Y >> 2)).rem_euclid(4);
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
        self.chunks.into_iter().map(|c| c.blocks).collect()
    }
}

// --- features -----------------------------------------------------------------

struct Ore {
    size: i32,
    discard_chance_on_air_exposure: f32,
    targets: Vec<(Rule, u16)>,
}

enum Feature {
    Ore(Ore),
    ScatteredOre(Ore),
}

enum Modifier {
    Biome,
    InSquare,
    Count(IntProvider),
    HeightRange(HeightProvider),
    Rarity(i32),
}

struct Placed {
    name: String,
    modifiers: Vec<Modifier>,
    feature: Feature,
}

fn block_name(v: &Value) -> Option<&str> {
    match v {
        Value::String(s) => Some(bare(s)),
        other => other["Name"].as_str().map(bare),
    }
}

fn parse_ore(data: &Data, config: &Value, palette: &mut Palette) -> Option<Ore> {
    let targets = config["targets"]
        .as_array()?
        .iter()
        .map(|t| {
            let state = &t["state"];
            if state.get("Properties").is_some() {
                return None;
            }
            Some((Rule::parse(data, &t["target"])?, palette.id(block_name(state)?)))
        })
        .collect::<Option<Vec<_>>>()?;
    Some(Ore { size: config["size"].as_i64()? as i32, discard_chance_on_air_exposure: config["discard_chance_on_air_exposure"].as_f64().unwrap_or(0.0) as f32, targets })
}

fn parse_placed(data: &Data, name: &str, palette: &mut Palette) -> Option<Placed> {
    let def = data.placed_feature(name)?;
    let modifiers = def["placement"]
        .as_array()?
        .iter()
        .map(|m| {
            Some(match type_of(m) {
                "biome" => Modifier::Biome,
                "in_square" => Modifier::InSquare,
                "count" => Modifier::Count(IntProvider::parse(&m["count"])?),
                "height_range" => Modifier::HeightRange(HeightProvider::parse(&m["height"])?),
                "rarity_filter" => Modifier::Rarity(m["chance"].as_i64()? as i32),
                _ => return None,
            })
        })
        .collect::<Option<Vec<_>>>()?;
    let configured = match &def["feature"] {
        Value::String(reference) => data.configured_feature(reference)?,
        inline => inline,
    };
    let feature = match type_of(configured) {
        "ore" => Feature::Ore(parse_ore(data, configured, palette)?),
        "scattered_ore" => Feature::ScatteredOre(parse_ore(data, configured, palette)?),
        _ => return None,
    };
    Some(Placed { name: name.to_owned(), modifiers, feature })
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
        assert!(visiting.insert(node), "feature order has a cycle");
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
    ground: std::sync::Arc<Vec<bool>>,
    /// The name of each palette entry, for block tests.
    names: Vec<String>,
}

impl Decorator {
    /// `biomes` are the biome names in the order of the biome table. Features
    /// are made for the biomes' lists; blocks the features place are added to `palette`.
    pub fn new(data: &Data, seed: i64, zoom_seed: i64, biomes: &[String], palette: &mut Palette) -> Self {
        let lists: Vec<Vec<Vec<String>>> = biomes
            .iter()
            .map(|b| {
                data.biome_features(b)
                    .and_then(Value::as_array)
                    .map(|steps| steps.iter().map(|s| s.as_array().into_iter().flatten().filter_map(|n| n.as_str().map(|n| bare(n).to_owned())).collect()).collect())
                    .unwrap_or_default()
            })
            .collect();
        let order = sort_features(&lists);
        let steps: Vec<Vec<(String, Option<Placed>)>> = order.iter().map(|names| names.iter().map(|n| (n.clone(), parse_placed(data, n, palette))).collect()).collect();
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
        let ground = (0..palette.len()).map(|i| is_ground(palette.name(i as u16))).collect();
        Self { seed, steps, biome_steps, biome_features, zoom_seed, ground: std::sync::Arc::new(ground), names: (0..palette.len()).map(|i| palette.name(i as u16).to_owned()).collect() }
    }

    pub fn zoom_seed(&self) -> i64 {
        self.zoom_seed
    }

    /// The flags [`Region::new`] needs: which palette entries are ground.
    pub fn ground(&self) -> std::sync::Arc<Vec<bool>> {
        self.ground.clone()
    }

    /// The names of the features of a step, in the game's order.
    pub fn step_names(&self, step: usize) -> Vec<&str> {
        self.steps[step].iter().map(|(n, _)| n.as_str()).collect()
    }

    pub fn step_count(&self) -> usize {
        self.steps.len()
    }

    /// Adds the features of the chunk at the middle of `region`.
    pub fn decorate(&self, region: &mut Region) {
        let (origin_x, origin_z) = (region.center.0 * 16, region.center.1 * 16);
        let mut random = Wg::seeded(self.seed);
        let x_scale = random.next_long() | 1;
        let z_scale = random.next_long() | 1;
        let decoration_seed = i64::from(origin_x).wrapping_mul(x_scale).wrapping_add(i64::from(origin_z).wrapping_mul(z_scale)) ^ self.seed;
        let possible = region.all_biomes();
        for step in 0..self.steps.len() {
            let mut indices = BTreeSet::new();
            for &biome in &possible {
                if let Some(list) = self.biome_steps.get(usize::from(biome)).and_then(|s| s.get(step)) {
                    indices.extend(list.iter().copied());
                }
            }
            for index in indices {
                let (_, placed) = &self.steps[step][index];
                let Some(placed) = placed else { continue };
                random = Wg::seeded(decoration_seed.wrapping_add(index as i64).wrapping_add(10_000 * step as i64));
                self.place(placed, region, &mut random, (origin_x, MIN_Y, origin_z));
            }
        }
    }

    /// Runs a placed feature's modifiers depth first, placing it at each spot left.
    fn place(&self, placed: &Placed, region: &mut Region, random: &mut Wg, origin: (i32, i32, i32)) -> bool {
        self.run(placed, 0, region, random, origin)
    }

    fn run(&self, placed: &Placed, at: usize, region: &mut Region, random: &mut Wg, pos: (i32, i32, i32)) -> bool {
        if at == placed.modifiers.len() {
            return place_feature(&placed.feature, region, random, pos, &self.names);
        }
        let mut any = false;
        let next = |region: &mut Region, random: &mut Wg, spot: (i32, i32, i32), any: &mut bool| {
            *any |= self.run(placed, at + 1, region, random, spot);
        };
        match &placed.modifiers[at] {
            Modifier::Biome => {
                let biome = region.biome_at(pos.0, pos.1, pos.2);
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
        }
        any
    }
}

/// Palette entries that stop movement: everything but air, water and lava
/// (and, later, plants).
fn is_ground(name: &str) -> bool {
    !matches!(name, "air" | "water" | "lava")
}

fn place_feature(feature: &Feature, region: &mut Region, random: &mut Wg, origin: (i32, i32, i32), names: &[String]) -> bool {
    match feature {
        Feature::Ore(ore) => place_ore(ore, region, random, origin, names),
        Feature::ScatteredOre(ore) => place_scattered_ore(ore, region, random, origin, names),
    }
}

fn can_place_ore(ore: &Ore, region: &Region, palette_names: &dyn Fn(u16) -> String, random: &mut Wg, state: u16, target: &Rule, x: i32, y: i32, z: i32) -> bool {
    if !target.test(&palette_names(state), y) {
        return false;
    }
    let chance = ore.discard_chance_on_air_exposure;
    if chance <= 0.0 || (chance < 1.0 && random.next_float() >= chance) {
        return true;
    }
    ![(1, 0, 0), (-1, 0, 0), (0, 1, 0), (0, -1, 0), (0, 0, 1), (0, 0, -1)].iter().any(|(dx, dy, dz)| region.get(x + dx, y + dy, z + dz) == AIR)
}

fn place_ore(ore: &Ore, region: &mut Region, random: &mut Wg, origin: (i32, i32, i32), names: &[String]) -> bool {
    let name_of = |id: u16| names.get(usize::from(id)).cloned().unwrap_or_default();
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
    let y_start = origin.1 - 2 - max_radius;
    let z_start = origin.2 - spread_ceil - max_radius;
    let size_xz = 2 * (spread_ceil + max_radius);
    let size_y = 2 * (2 + max_radius);
    for xprobe in x_start..=x_start + size_xz {
        for zprobe in z_start..=z_start + size_xz {
            if y_start > region.height(Heightmap::OceanFloor, xprobe, zprobe) {
                continue;
            }
            return do_place_ore(ore, region, random, &name_of, [x0, x1, z0, z1, y0, y1], (x_start, y_start, z_start), (size_xz, size_y));
        }
    }
    false
}

#[allow(clippy::too_many_arguments)]
fn do_place_ore(ore: &Ore, region: &mut Region, random: &mut Wg, name_of: &dyn Fn(u16) -> String, [x0, x1, z0, z1, y0, y1]: [f64; 6], (x_start, y_start, z_start): (i32, i32, i32), (size_xz, size_y): (i32, i32)) -> bool {
    let size = ore.size as usize;
    let mut placed = 0;
    let mut tested = vec![false; (size_xz * size_y * size_xz).max(0) as usize + 1];
    let mut data = vec![0.0f64; size * 4];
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
    }
    for i1 in 0..size.saturating_sub(1) {
        if data[i1 * 4 + 3] <= 0.0 {
            continue;
        }
        for i2 in i1 + 1..size {
            if data[i2 * 4 + 3] <= 0.0 {
                continue;
            }
            let dr = data[i1 * 4 + 3] - data[i2 * 4 + 3];
            let dx = data[i1 * 4] - data[i2 * 4];
            let dy = data[i1 * 4 + 1] - data[i2 * 4 + 1];
            let dz = data[i1 * 4 + 2] - data[i2 * 4 + 2];
            if !(dr * dr > dx * dx + dy * dy + dz * dz) {
                continue;
            }
            if dr > 0.0 {
                data[i2 * 4 + 3] = -1.0;
            } else {
                data[i1 * 4 + 3] = -1.0;
            }
        }
    }
    for i in 0..size {
        let r = data[i * 4 + 3];
        if r < 0.0 {
            continue;
        }
        let (xx, yy, zz) = (data[i * 4], data[i * 4 + 1], data[i * 4 + 2]);
        let x_min = ((xx - r).floor() as i32).max(x_start);
        let y_min = ((yy - r).floor() as i32).max(y_start);
        let z_min = ((zz - r).floor() as i32).max(z_start);
        let x_max = ((xx + r).floor() as i32).max(x_min);
        let y_max = ((yy + r).floor() as i32).max(y_min);
        let z_max = ((zz + r).floor() as i32).max(z_min);
        for x in x_min..=x_max {
            let xd = (f64::from(x) + 0.5 - xx) / r;
            if !(xd * xd < 1.0) {
                continue;
            }
            for y in y_min..=y_max {
                let yd = (f64::from(y) + 0.5 - yy) / r;
                if !(xd * xd + yd * yd < 1.0) {
                    continue;
                }
                for z in z_min..=z_max {
                    let zd = (f64::from(z) + 0.5 - zz) / r;
                    if !(xd * xd + yd * yd + zd * zd < 1.0) || !(MIN_Y..=MAX_GEN_Y).contains(&y) {
                        continue;
                    }
                    let bit = (x - x_start + (y - y_start) * size_xz + (z - z_start) * size_xz * size_y) as usize;
                    if tested[bit] {
                        continue;
                    }
                    tested[bit] = true;
                    if !region.can_write(x, y, z) {
                        continue;
                    }
                    let state = region.get(x, y, z);
                    for (rule, block) in &ore.targets {
                        if can_place_ore(ore, region, name_of, random, state, rule, x, y, z) {
                            region.set_in_section(x, y, z, *block);
                            placed += 1;
                            break;
                        }
                    }
                }
            }
        }
    }
    placed > 0
}

fn place_scattered_ore(ore: &Ore, region: &mut Region, random: &mut Wg, origin: (i32, i32, i32), names: &[String]) -> bool {
    let name_of = |id: u16| names.get(usize::from(id)).cloned().unwrap_or_default();
    let tries = random.next_int_bounded(ore.size + 1);
    for i in 0..tries {
        let reach = i.min(7) as f32;
        let mut offset = || math_round((random.next_float() - random.next_float()) * reach);
        let (dx, dy, dz) = (offset(), offset(), offset());
        let (x, y, z) = (origin.0 + dx, origin.1 + dy, origin.2 + dz);
        let state = region.get(x, y, z);
        for (rule, block) in &ore.targets {
            if can_place_ore(ore, region, &name_of, random, state, rule, x, y, z) {
                region.set(x, y, z, *block);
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
