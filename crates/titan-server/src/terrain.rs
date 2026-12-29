//! World generation.
//!
//! Terrain is a pure function of the seed and the position, so nothing needs
//! to be stored for chunks nobody has changed: they are generated again when
//! needed, and only edits are saved to disk. Heights come from layered value
//! noise (continents, hills and a few mountains), with sand and water below
//! sea level, tunnels carved from two more noise fields, and trees placed on a
//! jittered grid.

use crate::section::{SECTION_VOLUME, Section};
use crate::world::{tall, low_y, section_count, WorldBlocks};

/// Top block of the sea: water fills every column up to this height.
pub const SEA_LEVEL: i32 = 62;

/// The lowest layer of the flat world and of Titan's hills (other worlds may go deeper).
const FLOOR: i32 = -64;

/// Which world to make.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Bedrock, two layers of dirt, grass: the same everywhere.
    Flat,
    /// Hills, seas, caves and trees.
    Terrain,
    /// Minecraft's own generator (see `titan-worldgen`).
    Vanilla,
    /// Minecraft's own generator, for the nether.
    Nether,
    /// Minecraft's own generator, for the end.
    End,
    /// Minecraft's own generator with taller mountains and deeper valleys.
    Amplified,
    /// Minecraft's own generator with every biome four times as wide.
    LargeBiomes,
    /// A data pack's world of this number, by the game's generator (see [`crate::land`]).
    Pack(u8),
    /// A data pack's flat world of this number.
    Layers(u8),
    /// The game's own flat world: grass on dirt on bedrock, with villages and strongholds.
    Superflat,
    /// The game's debug world: one chunk showing every block, then flat land.
    Debug,
    /// Flat land in one biome, named after the colon: `single_biome:plains`.
    /// (Leaked once at parse time, so `Kind` stays `Copy`.)
    SingleBiome(&'static str),
    /// A data pack's flat level preset, named after the colon:
    /// `flat_level_preset:ns:name` (layers from `flat_level_preset/<name>.json`).
    /// (Leaked once at parse time, so `Kind` stays `Copy`.)
    FlatPreset(&'static str),
    /// A flat world of layers of its own, written out after the colon as the game's flat
    /// generator has them: `flat_settings:{"layers":[...]}`. (Leaked once at parse time.)
    Written(&'static str),
}

const WRITTEN: &str = "flat_settings:";

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Self::Flat => "flat",
            Self::Superflat => "superflat",
            Self::Terrain => "terrain",
            Self::Vanilla => "vanilla",
            Self::Nether => "nether",
            Self::End => "end",
            Self::Amplified => "amplified",
            Self::LargeBiomes => "large_biomes",
            Self::Pack(_) => "data pack's",
            Self::Layers(_) => "data pack's flat",
            Self::Debug => "debug",
            Self::SingleBiome(biome) => Box::leak(format!("single_biome:{biome}").into_boxed_str()),
            Self::Written(all) => all,
            Self::FlatPreset(preset) => Box::leak(format!("flat_level_preset:{preset}").into_boxed_str()),
        }
    }

    /// An overworld made by the game's own generator, of any of its world types.
    pub fn is_vanilla_overworld(self) -> bool {
        matches!(self, Self::Vanilla | Self::Amplified | Self::LargeBiomes)
    }

    /// Made by the game's own generator: its overworlds, the nether and the end.
    pub fn is_generated(self) -> bool {
        self.is_vanilla_overworld() || matches!(self, Self::Nether | Self::End | Self::Pack(_) | Self::Superflat | Self::Written(_))
    }

    /// The same layers everywhere.
    pub fn is_flat(self) -> bool {
        matches!(self, Self::Flat | Self::Layers(_) | Self::SingleBiome(_) | Self::FlatPreset(_))
    }

    /// The game's noise settings for an overworld of this kind.
    fn settings(self) -> &'static str {
        match self {
            Self::Amplified => "minecraft:amplified",
            Self::LargeBiomes => "minecraft:large_biomes",
            _ => "minecraft:overworld",
        }
    }

    /// The same, as `level.dat` names it (`overworld`, `amplified`, `large_biomes`).
    pub fn overworld_settings(self) -> &'static str {
        self.settings().strip_prefix("minecraft:").unwrap_or("overworld")
    }

    /// A flat world of these layers (`FlatLevelGeneratorSettings`), if they can be understood.
    pub fn written(json: &str) -> Option<Self> {
        let settings: serde_json::Value = serde_json::from_str(json).ok()?;
        let layers = settings["layers"].as_array()?;
        let known = |l: &serde_json::Value| l["block"].as_str().is_some_and(|b| b.ends_with(":air") || b == "air" || crate::anvil::States::get().default_of(b.strip_prefix("minecraft:").unwrap_or(b)).is_some()) && l["height"].as_u64().is_some_and(|h| h <= 4064);
        layers.iter().all(known).then(|| Self::Written(Box::leak(format!("{WRITTEN}{settings}").into_boxed_str())))
    }

    /// The layers a world is written with, as JSON.
    pub fn settings_written(self) -> Option<serde_json::Value> {
        match self {
            Self::Written(all) => serde_json::from_str(&all[WRITTEN.len()..]).ok(),
            _ => None,
        }
    }

    /// The kind for people to read.
    pub fn shown(self) -> &'static str {
        if matches!(self, Self::Written(_)) { "flat, with layers of its own" } else { self.name() }
    }

    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "flat" => Some(Self::Flat),
            "superflat" => Some(Self::Superflat),
            "terrain" => Some(Self::Terrain),
            "vanilla" => Some(Self::Vanilla),
            "nether" => Some(Self::Nether),
            "end" => Some(Self::End),
            "amplified" => Some(Self::Amplified),
            "large_biomes" => Some(Self::LargeBiomes),
            "debug" => Some(Self::Debug),
            text if text.starts_with(WRITTEN) => Self::written(&text[WRITTEN.len()..]),
            text if text.starts_with("single_biome:") && text.len() > "single_biome:".len() => {
                Some(Self::SingleBiome(Box::leak(text["single_biome:".len()..].to_owned().into_boxed_str())))
            }
            text if text.starts_with("flat_level_preset:") && text.len() > "flat_level_preset:".len() => {
                Some(Self::FlatPreset(Box::leak(text["flat_level_preset:".len()..].to_owned().into_boxed_str())))
            }
            text if text.starts_with("world_preset:") && text.len() > "world_preset:".len() => crate::land::preset_of(&text["world_preset:".len()..]),
            _ => None,
        }
    }
}

/// How high each column of a chunk reaches, by chunk.
type Tops = std::collections::HashMap<(i32, i32), std::sync::Arc<[u16; 256]>>;

/// What a place looks like: decides surface blocks, trees and the colours the
/// client paints.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Biome {
    Ocean,
    DeepOcean,
    Beach,
    Plains,
    Forest,
    Desert,
    Snowy,
    Hills,
}

/// Registry IDs of the biomes, in the order of [`Biome`].
#[derive(Debug, Clone, Copy)]
pub struct BiomeIds {
    ids: [i32; 8],
}

impl BiomeIds {
    pub fn load() -> Self {
        let id = |name| crate::config_data::registry_entry_id("worldgen/biome", name).unwrap_or(0);
        Self {
            ids: [
                id("ocean"),
                id("deep_ocean"),
                id("beach"),
                id("plains"),
                id("forest"),
                id("desert"),
                id("snowy_plains"),
                id("windswept_hills"),
            ],
        }
    }

    pub fn of(&self, biome: Biome) -> i32 {
        self.ids[biome as usize]
    }
}

/// Ores: how many tries per chunk, the height range, and the size of a vein.
const ORES: [(&str, u32, i32, i32, u32); 7] = [
    ("coal", 14, 0, 128, 8),
    ("iron", 10, -48, 64, 6),
    ("copper", 7, -16, 100, 7),
    ("gold", 3, -60, 30, 5),
    ("redstone", 4, -60, 12, 6),
    ("lapis", 2, -30, 30, 4),
    ("diamond", 2, -60, 12, 4),
];

/// Block states the generator places.
#[derive(Debug, Clone)]
struct Palette {
    air: u16,
    bedrock: u16,
    stone: u16,
    deepslate: u16,
    dirt: u16,
    grass: u16,
    grass_snowy: u16,
    sand: u16,
    sandstone: u16,
    gravel: u16,
    water: u16,
    ice: u16,
    snow_layer: u16,
    snow_block: u16,
    cactus: u16,
    log: u16,
    leaves: u16,
    spruce_log: u16,
    spruce_leaves: u16,
    /// Stone and deepslate versions of each ore, in the order of [`ORES`].
    ores: Vec<(u16, u16)>,
}

pub struct Generator {
    kind: Kind,
    seed: u64,
    /// Whether the game's land is made with structures.
    structures: bool,
    /// The game's generator, made the first time it is needed (the nether's
    /// and the end's often never are, and it takes several megabytes).
    vanilla: std::sync::RwLock<Option<std::sync::Arc<Vanilla>>>,
    /// Where players arrive, worked out once (it outlives the generator).
    spawn: std::sync::OnceLock<(i32, i32, i32)>,
    p: Palette,
    biomes: BiomeIds,
    /// What flat worlds are made of: one biome everywhere.
    flat_biome: i32,
    /// The layers of a data pack's flat world.
    layers: Option<crate::land::Layers>,
    /// How high the columns of chunks not made yet are reckoned to reach: each is asked for
    /// by all eight chunks round it, and reckoning it is slow.
    tops: std::sync::Mutex<Tops>,
}

/// The game's own generator, with what is needed to turn its blocks and
/// biomes into this server's block states and biome IDs.
/// Looks for structures in a world made by the game's generator (see [`Generator::finder`]).
pub struct Finder(std::sync::Arc<Vanilla>);

/// What `/place` is to put down.
pub enum Request<'a> {
    Feature(&'a str),
    Structure(&'a str),
    Jigsaw { pool: &'a str, target: &'a str, depth: i32 },
}

/// What it comes to: blocks, containers with their loot tables, and creatures.
#[derive(Default)]
pub struct Made {
    pub blocks: Vec<((i32, i32, i32), u16)>,
    pub loot: Vec<((i32, i32, i32), String)>,
    pub creatures: Vec<((i32, i32, i32), String)>,
    /// The connectors of the pieces put together, which are no longer among the blocks.
    pub jigsaws: Vec<titan_worldgen::templates::Jigsaw>,
}

/// Why nothing could be placed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unplaced {
    /// There is nothing of that name.
    Unknown,
    /// It does not go there.
    NoRoom,
    NotLoaded,
}

/// A chunk's blocks in the generator's numbers, with its biomes and heights.
type Land = (Vec<u16>, std::sync::Arc<Vec<[u16; 64]>>, titan_worldgen::feature::Heights);

/// The ground of a world the game's generator did not make, for what is built on it.
struct Ground<'a> {
    made: &'a titan_worldgen::overworld::Overworld,
    /// The highest block of a column.
    top: &'a dyn Fn(i32, i32) -> i32,
}

impl titan_worldgen::structure::Land for Ground<'_> {
    fn top_y(&self, x: i32, z: i32) -> i32 {
        (self.top)(x, z)
    }

    fn floor_y(&self, x: i32, z: i32) -> i32 {
        (self.top)(x, z)
    }

    fn heights(&self, chunk_x: i32, chunk_z: i32) -> [i32; 256] {
        std::array::from_fn(|i| (self.top)(chunk_x * 16 + (i as i32 & 15), chunk_z * 16 + (i as i32 >> 4)))
    }

    fn floor_heights(&self, chunk_x: i32, chunk_z: i32) -> [i32; 256] {
        self.heights(chunk_x, chunk_z)
    }

    fn ground_at_or_below(&self, x: i32, y: i32, z: i32) -> i32 {
        (self.top)(x, z).min(y)
    }

    fn bare_column(&self, x: i32, z: i32) -> Vec<u8> {
        let (top, (low, high)) = ((self.top)(x, z), self.level());
        (low..high).map(|y| if y <= top { 2 } else { 0 }).collect()
    }

    fn biome(&self, x: i32, y: i32, z: i32) -> u16 {
        self.made.biome(x, y, z)
    }

    fn noise_biome(&self, x: i32, y: i32, z: i32) -> u16 {
        self.made.noise_biome(x, y, z)
    }

    fn level(&self) -> (i32, i32) {
        self.made.level()
    }
}

impl Vanilla {
    /// Places a feature, a structure or a template in the world as it is (`sections` gives
    /// a chunk's blocks, where it is loaded).
    fn place(&self, what: &Request<'_>, at: (i32, i32, i32), seed: i64, sections: &dyn Fn(i32, i32) -> Option<Vec<Section>>, top: Option<&dyn Fn(i32, i32) -> i32>) -> Result<Made, Unplaced> {
        use titan_worldgen::feature::{ChunkInput, Region};
        let made = &self.overworld;
        let own = top.map(|top| Ground { made, top });
        let ground: &dyn titan_worldgen::structure::Land = own.as_ref().map_or(&**made, |g| g);
        let decorator = made.decorator();
        let flags = decorator.flags();
        let palette = made.palette();
        // The generator's number for each state. What it never makes counts as the same block
        // set another way (leaves a player put down, flowing water), else as other leaves for
        // leaves, stone for what is solid and air for what is not.
        let mut numbers: std::collections::HashMap<u16, u16> = std::collections::HashMap::new();
        for (i, state) in self.states.iter().enumerate() {
            numbers.entry(*state).or_insert(i as u16);
        }
        let names = crate::anvil::States::get();
        let mut named: std::collections::HashMap<&str, u16> = std::collections::HashMap::new();
        for (i, state) in self.states.iter().enumerate().filter(|(_, s)| **s != 0) {
            named.entry(names.name(*state)).or_insert(i as u16);
        }
        let stone = (0..palette.len()).find(|i| palette.name(*i as u16) == "stone").unwrap_or(0) as u16;
        let leaves = named.get("oak_leaves").copied().unwrap_or(stone);
        let number = |state: u16| {
            numbers.get(&state).copied().unwrap_or_else(|| match names.name(state) {
                name if named.contains_key(name) => named[name],
                name if name.ends_with("_leaves") => leaves,
                _ if crate::physics::boxes_of(state).is_empty() => 0,
                _ => stone,
            })
        };
        let mut land: std::collections::HashMap<(i32, i32), Land> = std::collections::HashMap::new();
        let read = |c: (i32, i32), land: &mut std::collections::HashMap<(i32, i32), Land>| {
            land.entry(c).or_insert_with(|| {
                let mut blocks = vec![0u16; 256 * tall() as usize];
                for (s, section) in sections(c.0, c.1).unwrap_or_default().iter().enumerate() {
                    for (i, state) in section.to_dense().iter().enumerate() {
                        let (y, z, x) = ((i >> 8) + s * 16, (i >> 4) & 15, i & 15);
                        blocks[(z * 16 + x) * tall() as usize + y] = number(*state);
                    }
                }
                let heights = Region::heights_of(&blocks, &flags);
                (blocks, std::sync::Arc::new(made.chunk_biomes(c.0, c.1)), heights)
            });
        };
        let mut out = Made::default();
        let mut put: std::collections::HashMap<(i32, i32, i32), u16> = std::collections::HashMap::new();
        // One chunk's share: what is written goes into the land the next chunk's share sees.
        let mut share = |c: (i32, i32), work: &mut dyn FnMut(&mut Region) -> bool| -> Result<bool, Unplaced> {
            let around: Vec<(i32, i32)> = (-1..=1).flat_map(|dz| (-1..=1).map(move |dx| (c.0 + dx, c.1 + dz))).collect();
            for a in &around {
                read(*a, &mut land);
            }
            let inputs = around.iter().map(|a| { let l = &land[a]; ChunkInput { blocks: std::sync::Arc::new(l.0.clone()), biomes: l.1.clone(), heights: l.2 } }).collect();
            let mut region = Region::new(c, inputs, decorator.zoom_seed(), flags.clone());
            let worked = work(&mut region);
            out.loot.extend(region.take_loot());
            out.creatures.extend(region.take_creatures());
            let mut touched = std::collections::HashSet::new();
            for (slot, index, block) in region.into_changes() {
                let chunk = around[usize::from(slot)];
                let (column, y) = (index as i32 / tall(), index as i32 % tall());
                put.insert((chunk.0 * 16 + (column & 15), low_y() + y, chunk.1 * 16 + (column >> 4)), self.states[usize::from(block)]);
                if let Some(l) = land.get_mut(&chunk) {
                    l.0[index as usize] = block;
                    touched.insert(chunk);
                }
            }
            for chunk in touched {
                if let Some(l) = land.get_mut(&chunk) {
                    l.2 = Region::heights_of(&l.0, &flags);
                }
            }
            Ok(worked)
        };
        let structures = made.structures();
        let start = match what {
            Request::Feature(name) => {
                let mut known = true;
                let took = share((at.0 >> 4, at.2 >> 4), &mut |region| match decorator.place_one(name, region, seed, at) {
                    Some(took) => took,
                    None => {
                        known = false;
                        false
                    }
                })?;
                if !known {
                    return Err(Unplaced::Unknown);
                }
                if !took {
                    return Err(Unplaced::NoRoom);
                }
                out.blocks = put.into_iter().collect();
                return Ok(out);
            }
            Request::Structure(name) => structures.start_anyway(name, at.0 >> 4, at.2 >> 4, ground),
            Request::Jigsaw { pool, target, depth } => structures.assembled(pool, target, *depth, at, seed, ground),
        };
        let start = start.map_err(|_| Unplaced::Unknown)?.ok_or(Unplaced::NoRoom)?;
        let edge = |i: usize, most: bool| { let all = start.pieces.iter().map(|p| p.bounds[i]); if most { all.max() } else { all.min() }.unwrap_or(0) >> 4 };
        let (x0, z0, x1, z1) = (edge(0, false), edge(2, false), edge(3, true), edge(5, true));
        if (x0..=x1).any(|x| (z0..=z1).any(|z| sections(x, z).is_none())) {
            return Err(Unplaced::NotLoaded);
        }
        for x in x0..=x1 {
            for z in z0..=z1 {
                share((x, z), &mut |region| {
                    decorator.place_structures(region, std::slice::from_ref(&start));
                    true
                })?;
            }
        }
        out.blocks = put.into_iter().collect();
        if matches!(what, Request::Jigsaw { .. }) {
            out.jigsaws = start.pieces.iter().filter_map(|p| p.pool.as_ref()).flat_map(|p| p.element.connectors(p.position, p.rotation)).collect();
        }
        Ok(out)
    }
}

impl Finder {
    /// The nearest structure of a kind, within about 6400 blocks: its middle, as x and z.
    pub fn nearest(&self, name: &str, x: i32, z: i32) -> Option<(i32, i32)> {
        self.0.overworld.nearest_structure(name, x, z, 6400)
    }

    /// The nearest place with one of `biomes` (without `minecraft:`), as the game looks for it:
    /// outwards in steps of 32 blocks as far as 6400, and up and down in steps of 64.
    pub fn nearest_biome(&self, biomes: &[&str], (x, y, z): (i32, i32, i32)) -> Option<(String, (i32, i32, i32))> {
        const STEP: i32 = 32;
        const RINGS: i32 = 200;
        let land = &self.0.overworld;
        let wanted: Vec<bool> = (0..land.biome_count()).map(|i| biomes.contains(&land.biome_name(i as u16).trim_start_matches("minecraft:"))).collect();
        if !wanted.contains(&true) {
            return None;
        }
        let y = y.clamp(low_y() + 1, low_y() + tall());
        let heights: Vec<i32> = (0..=tall() / 64).flat_map(|n| [y + n * 64, y - n * 64]).filter(|h| (low_y() + 1..=low_y() + tall()).contains(h)).collect();
        let look = |(dx, dz): (i32, i32)| {
            let (x, z) = (x + dx * STEP, z + dz * STEP);
            heights.iter().find_map(|&h| {
                let biome = titan_worldgen::structure::Land::noise_biome(&**land, x >> 2, h >> 2, z >> 2);
                wanted[usize::from(biome)].then(|| (land.biome_name(biome).trim_start_matches("minecraft:").to_owned(), (x, h, z)))
            })
        };
        // `BlockPos.spiralAround`: east, south, west and north by turns, each two legs a step longer.
        let mut at = (0, 0);
        if let Some(found) = look(at) {
            return Some(found);
        }
        for leg in 0..=4 * RINGS {
            let way = [(1, 0), (0, 1), (-1, 0), (0, -1)][leg as usize % 4];
            for _ in 0..leg / 2 + 1 {
                at = (at.0 + way.0, at.1 + way.1);
                if at.0.abs() <= RINGS && at.1.abs() <= RINGS && let Some(found) = look(at) {
                    return Some(found);
                }
            }
        }
        None
    }

    /// The chunk a structure of one of `names` whose bounds hold the block starts in, if any.
    pub fn start_around(&self, names: &[&str], (x, y, z): (i32, i32, i32)) -> Option<(i32, i32)> {
        self.0.overworld.structure_start_around(names, x, y, z)
    }

    /// The name of the biome at a block (without `minecraft:`).
    pub fn biome_name_at(&self, x: i32, y: i32, z: i32) -> String {
        self.0.overworld.biome_name_at(x, y, z).trim_start_matches("minecraft:").to_owned()
    }

    /// Where an explorer map of one of `names` drawn at block `(x, z)` leads: the first
    /// structure not `taken` already, ring by ring, out to `rings` cells of its grid. The
    /// chunk it starts in, and the block the game says it is at.
    pub fn for_map(&self, names: &[&str], x: i32, z: i32, rings: i32, taken: &dyn Fn((i32, i32)) -> bool) -> Option<((i32, i32), (i32, i32))> {
        self.0.overworld.structure_for_map(names, x, z, rings, taken)
    }
}

struct Vanilla {
    /// The overworld's land, or the nether's (the same generator, set for it).
    overworld: Box<titan_worldgen::overworld::Overworld>,
    /// The state of each block in the generator's palette.
    states: Vec<u16>,
    /// The registry ID of each biome the generator names.
    biome_ids: Vec<i32>,
    /// Fluid blocks of newly made chunks that should be ticked (see [`Generator::take_pending_fluids`]).
    pending_fluids: std::sync::Mutex<Vec<(i32, i32, i32)>>,
}

/// The state for `name[property=value,...]`, for any block: its usual state
/// with those properties set.
fn state_by_properties(spec: &str) -> Option<u16> {
    let states = crate::anvil::States::get();
    let (name, rest) = spec.split_once('[').map_or((spec, ""), |(n, r)| (n, r.trim_end_matches(']')));
    let changes: Vec<(&str, &str)> = rest.split(',').filter_map(|p| p.split_once('=')).collect();
    let usual = states.default_of(name)?;
    let state = states.with(usual, &changes);
    // Every property asked for must have taken.
    changes.iter().all(|(key, value)| states.property(state, key) == Some(*value)).then_some(state)
}

impl Vanilla {
    fn new(seed: u64, blocks: &WorldBlocks, kind: Kind, structures: bool) -> Self {
        let data = titan_worldgen::density::Data::load();
        let usual = |data: &titan_worldgen::density::Data| match kind {
            Kind::Nether => titan_worldgen::overworld::Overworld::nether(data, seed as i64),
            Kind::End => titan_worldgen::overworld::Overworld::end(data, seed as i64),
            Kind::Superflat => {
                // (`FlatLevelGeneratorSettings.getDefault`.)
                let named = |all: &[&str]| all.iter().map(|n| format!("minecraft:{n}")).collect::<Vec<_>>();
                let flat = titan_worldgen::overworld::Flat { layers: named(&["bedrock", "dirt", "grass_block"]).into_iter().zip([1, 2, 1]).collect(), biome: "plains".to_owned(), structures: Some(named(&["strongholds", "villages"])), features: false, lakes: false };
                titan_worldgen::overworld::Overworld::flat(data, seed as i64, &flat, (-64, 319))
            }
            _ => titan_worldgen::overworld::Overworld::with_settings(data, seed as i64, std::sync::Arc::new(titan_worldgen::biome::BiomeTable::load()), kind.settings()),
        };
        let mut overworld = Box::new(crate::land::generator(kind, &data, seed as i64).unwrap_or_else(|| usual(&data)));
        if !structures {
            overworld.leave_out_structures();
        }
        // (Each once: worlds share much of their data, and their generators come and go.)
        static TOLD: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
        for fault in titan_worldgen::packs::take_faults() {
            let mut told = TOLD.lock().unwrap_or_else(|e| e.into_inner());
            if told.contains(&fault) {
                continue;
            }
            told.push(fault.clone());
            tracing::warn!("Something in the data packs' land cannot be used: {fault}");
        }
        let palette = overworld.palette();
        // Air is not in the table of block names (it cannot be placed), so it
        // is mapped by hand; every other block the generator can make must exist.
        let states = (0..palette.len())
            .map(|i| match palette.name(i as u16) {
                "air" => 0,
                name => blocks.parse_state(name).or_else(|e| state_by_properties(name).ok_or(e)).unwrap_or_else(|e| {
                    // The game's own are all known (a test sees to it); a data pack may name anything.
                    // A block with something set on it that it does not have is that block all the same.
                    let known = crate::upgrade::written(name, i32::MAX);
                    if known != 0 || name.starts_with("cave_air") || name.starts_with("void_air") {
                        return known;
                    }
                    tracing::warn!("The land has blocks of {name}, which there are not ({e}): they are left out");
                    0
                }),
            })
            .collect();
        let biome_ids = (0..overworld.biome_count())
            .map(|i| crate::config_data::registry_entry_id("worldgen/biome", overworld.biome_name(i as u16)).unwrap_or(0))
            .collect();
        Self { overworld, states, biome_ids, pending_fluids: std::sync::Mutex::new(Vec::new()) }
    }

    /// A place to stand near `(x, z)`: open ground with nothing over it, read
    /// from the finished chunk (so a tree that grew on the spot is seen). Tries
    /// the columns around until one is clear.
    fn stand_at(&self, x: i32, z: i32) -> (i32, i32, i32) {
        let (cx, cz) = (x >> 4, z >> 4);
        let blocks = self.overworld.finished_chunk(cx, cz);
        let palette = self.overworld.palette();
        let volume = titan_worldgen::noise::Volume::new([16, tall(), 16], [cx * 16, low_y(), cz * 16], [1, 1, 1]);
        let name = |lx: i32, y: i32, lz: i32| palette.name(blocks[volume.index(lx, y, lz)]).split('[').next().unwrap_or_default();
        // The top block of a column, ignoring what can be walked through.
        let top = |lx: i32, lz: i32| (0..tall()).rev().find(|&y| {
            let n = name(lx, y, lz);
            n != "air" && !crate::mobs::walk_through(n)
        });
        let ground = |n: &str| !(n.ends_with("leaves") || n == "powder_snow" || n.contains("azalea") || n == "magma_block" || n == "pointed_dripstone" || n.ends_with("_log") || n.ends_with("_stem") || n.contains("mushroom_block") || n == "water" || n == "lava" || n == "ice" || n == "cactus" || n == "bamboo" || n == "vine");
        let (lx, lz) = (x & 15, z & 15);
        let mut around: Vec<(i32, i32)> = (0..16).flat_map(|a| (0..16).map(move |b| (a, b))).collect();
        around.sort_by_key(|(a, b)| (a - lx).pow(2) + (b - lz).pow(2));
        for (a, b) in around {
            if let Some(y) = top(a, b).filter(|&y| ground(name(a, y, b))) {
                return (cx * 16 + a, low_y() + y + 1, cz * 16 + b);
            }
        }
        (x, top(lx, lz).map_or(SEA_LEVEL, |y| low_y() + y + 1), z)
    }

    fn sections(&self, cx: i32, cz: i32) -> Vec<Section> {
        let blocks = self.overworld.finished_chunk(cx, cz);
        self.pending_fluids.lock().unwrap_or_else(|e| e.into_inner()).extend(self.overworld.fluid_updates(cx, cz));
        let volume = titan_worldgen::noise::Volume::new([16, tall(), 16], [cx * 16, low_y(), cz * 16], [1, 1, 1]);
        (0..section_count())
            .map(|s| {
                let mut dense = [0u16; SECTION_VOLUME];
                for ly in 0..16 {
                    for z in 0..16 {
                        for x in 0..16 {
                            let block = blocks[volume.index(x, (s * 16) as i32 + ly, z)];
                            dense[((ly as usize) << 8) | ((z as usize) << 4) | x as usize] = self.states[usize::from(block)];
                        }
                    }
                }
                Section::from_states(&dense)
            })
            .collect()
    }
}

// --- noise ---------------------------------------------------------------

fn mix(mut h: u64) -> u64 {
    h ^= h >> 33;
    h = h.wrapping_mul(0xff51_afd7_ed55_8ccd);
    h ^= h >> 33;
    h = h.wrapping_mul(0xc4ce_b9fe_1a85_ec53);
    h ^ (h >> 33)
}

/// A repeatable pseudo-random number for a lattice point, in -1 to 1.
fn lattice(seed: u64, x: i32, y: i32, z: i32) -> f64 {
    let h = mix(
        seed ^ (x as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
            ^ (y as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F).rotate_left(21)
            ^ (z as u64).wrapping_mul(0x1656_67B1_9E37_79F9).rotate_left(42),
    );
    (h >> 11) as f64 / (1u64 << 53) as f64 * 2.0 - 1.0
}

fn fade(t: f64) -> f64 {
    t * t * t * (t * (t * 6.0 - 15.0) + 10.0)
}

fn lerp(a: f64, b: f64, t: f64) -> f64 {
    a + (b - a) * t
}

fn noise2(seed: u64, x: f64, z: f64) -> f64 {
    let (x0, z0) = (x.floor(), z.floor());
    let (fx, fz) = (fade(x - x0), fade(z - z0));
    let (x0, z0) = (x0 as i32, z0 as i32);
    let v = |dx, dz| lattice(seed, x0 + dx, 0, z0 + dz);
    lerp(lerp(v(0, 0), v(1, 0), fx), lerp(v(0, 1), v(1, 1), fx), fz)
}

fn noise3(seed: u64, x: f64, y: f64, z: f64) -> f64 {
    let (x0, y0, z0) = (x.floor(), y.floor(), z.floor());
    let (fx, fy, fz) = (fade(x - x0), fade(y - y0), fade(z - z0));
    let (x0, y0, z0) = (x0 as i32, y0 as i32, z0 as i32);
    let v = |dx, dy, dz| lattice(seed, x0 + dx, y0 + dy, z0 + dz);
    let plane = |dy| {
        lerp(
            lerp(v(0, dy, 0), v(1, dy, 0), fx),
            lerp(v(0, dy, 1), v(1, dy, 1), fx),
            fz,
        )
    };
    lerp(plane(0), plane(1), fy)
}

/// Layers of 2D noise, each twice as fine and half as strong; about -1 to 1.
fn fbm2(seed: u64, x: f64, z: f64, octaves: u32) -> f64 {
    let (mut sum, mut amp, mut norm, mut freq) = (0.0, 1.0, 0.0, 1.0);
    for octave in 0..octaves {
        sum += amp * noise2(seed.wrapping_add(u64::from(octave) * 0x51), x * freq, z * freq);
        norm += amp;
        amp *= 0.5;
        freq *= 2.0;
    }
    sum / norm
}

// --- the generator ---------------------------------------------------------

const TREE_CELL: i32 = 8;
/// The height from which ground is bare rock.
const ROCK_LINE: i32 = 92;
/// The height from which rock is capped with snow.
const SNOW_LINE: i32 = 132;

impl Generator {
    pub fn new(kind: Kind, seed: u64, blocks: &WorldBlocks, flat_biome: i32) -> Self {
        let state = |spec: &str| blocks.parse_state(spec).unwrap_or_else(|e| panic!("generator block {spec}: {e}"));
        let ores = ORES
            .iter()
            .map(|(name, ..)| (state(&format!("{name}_ore")), state(&format!("deepslate_{name}_ore"))))
            .collect();
        let p = Palette {
            air: 0,
            bedrock: state("bedrock"),
            stone: state("stone"),
            deepslate: state("deepslate[axis=y]"),
            dirt: state("dirt"),
            grass: state("grass_block"),
            grass_snowy: state("grass_block[snowy=true]"),
            sand: state("sand"),
            sandstone: state("sandstone"),
            gravel: state("gravel"),
            water: state("water"),
            ice: state("ice"),
            snow_layer: state("snow"),
            snow_block: state("snow_block"),
            cactus: state("cactus"),
            log: state("oak_log[axis=y]"),
            leaves: state("oak_leaves[persistent=true]"),
            spruce_log: state("spruce_log[axis=y]"),
            spruce_leaves: state("spruce_leaves[persistent=true]"),
            ores,
        };
        let _ = blocks;
        Self { kind, seed, structures: true, vanilla: std::sync::RwLock::new(None), spawn: std::sync::OnceLock::new(), p, biomes: BiomeIds::load(), flat_biome, layers: crate::land::layers(kind), tops: Default::default() }
    }

    pub fn kind(&self) -> Kind {
        self.kind
    }

    /// Has the land made without structures (before any of it is).
    pub fn leave_out_structures(&mut self) {
        self.structures = false;
    }

    pub fn has_structures(&self) -> bool {
        self.structures
    }

    /// The game's generator, made now if it was not yet (worlds of the game's kinds only).
    fn vanilla(&self) -> Option<std::sync::Arc<Vanilla>> {
        if !self.kind.is_generated() {
            return None;
        }
        if let Some(made) = self.vanilla.read().unwrap_or_else(|e| e.into_inner()).as_ref() {
            return Some(made.clone());
        }
        let mut slot = self.vanilla.write().unwrap_or_else(|e| e.into_inner());
        let made = slot.get_or_insert_with(|| {
            let made = std::sync::Arc::new(Vanilla::new(self.seed, &WorldBlocks::load(), self.kind, self.structures));
            // What was only needed while building it goes back to the system.
            crate::stats::give_back_memory_while_playing();
            made
        });
        Some(made.clone())
    }

    /// The generator itself, if it is built, without building it.
    fn built(&self) -> Option<std::sync::Arc<Vanilla>> {
        self.vanilla.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// The same, but nothing while it is being built (which takes several ticks' time).
    fn at_hand(&self) -> Option<std::sync::Arc<Vanilla>> {
        match self.vanilla.try_read() {
            Ok(made) => made.clone(),
            Err(std::sync::TryLockError::Poisoned(e)) => e.into_inner().clone(),
            Err(std::sync::TryLockError::WouldBlock) => None,
        }
    }

    /// The nearest stronghold to a block (its middle, by x and z), in worlds of the game's kind.
    pub fn nearest_stronghold(&self, x: i32, z: i32) -> Option<(i32, i32)> {
        if !self.kind.is_vanilla_overworld() {
            return None;
        }
        self.vanilla()?.overworld.nearest_stronghold(x, z)
    }

    /// Lets go of the game's generator (its tables take several megabytes); it
    /// is built again if a chunk nobody has seen is needed.
    pub fn release(&self) {
        *self.vanilla.write().unwrap_or_else(|e| e.into_inner()) = None;
        self.tops.lock().unwrap_or_else(|e| e.into_inner()).clear();
    }

    /// The structure whose piece holds the block at a spot, if one does.
    pub fn structure_at(&self, pos: (i32, i32, i32)) -> Option<String> {
        self.vanilla()?.overworld.structure_at(pos.0, pos.1, pos.2)
    }

    /// Something to look for structures with, away from the generator's owner (it may take a while).
    pub fn finder(&self) -> Option<Finder> {
        self.vanilla().map(Finder)
    }

    /// The boxes of the pieces of each structure that starts in a chunk.
    pub fn structures_starting_in(&self, cx: i32, cz: i32) -> Vec<Vec<[i32; 6]>> {
        self.vanilla().map_or_else(Vec::new, |v| v.overworld.structures_starting_in(cx, cz).iter().filter(|s| !s.pieces.is_empty()).map(|s| s.pieces.iter().map(|p| p.bounds).collect()).collect())
    }

    /// The names of the structures whose boxes touch a chunk.
    pub fn structures_touching(&self, cx: i32, cz: i32) -> Vec<String> {
        self.vanilla().map_or_else(Vec::new, |v| v.overworld.structures_touching(cx, cz))
    }

    /// The creatures the structures in a chunk come with: where each stands and its kind.
    pub fn creatures_in(&self, cx: i32, cz: i32) -> Vec<((i32, i32, i32), String)> {
        self.vanilla().map_or_else(Vec::new, |v| v.overworld.chunk_creatures(cx, cz))
    }

    /// The loot table of the container a generated structure put at a spot, if one did.
    pub fn loot_table_at(&self, pos: (i32, i32, i32)) -> Option<String> {
        let vanilla = self.vanilla()?;
        vanilla.overworld.chunk_loot(pos.0 >> 4, pos.2 >> 4).into_iter().find(|(at, _)| *at == pos).map(|(_, table)| table)
    }

    pub fn seed(&self) -> u64 {
        self.seed
    }

    /// Height of the ground (top solid block) at a column.
    pub fn surface(&self, x: i32, z: i32) -> i32 {
        let (fx, fz) = (f64::from(x), f64::from(z));
        let continent = fbm2(self.seed, fx / 400.0, fz / 400.0, 3);
        let hills = fbm2(self.seed ^ 0xA5A5, fx / 80.0, fz / 80.0, 4);
        let ridge = fbm2(self.seed ^ 0x5A5A, fx / 220.0, fz / 220.0, 3);
        let mountain = (ridge - 0.12).max(0.0);
        let height = 68.0 + continent * 30.0 + hills * 12.0 + mountain * mountain * 120.0;
        (height.round() as i32).clamp(FLOOR + 8, FLOOR + 384 - 40)
    }

    /// Temperature and humidity at a place, each about -0.5 to 0.5.
    fn climate(&self, x: i32, z: i32) -> (f64, f64) {
        let (fx, fz) = (f64::from(x), f64::from(z));
        (
            fbm2(self.seed ^ 0x7E3F, fx / 500.0, fz / 500.0, 2),
            fbm2(self.seed ^ 0x4801, fx / 380.0, fz / 380.0, 2),
        )
    }

    /// The biome of the 4x4 cell containing a column, judged at its middle.
    pub fn biome_at(&self, x: i32, z: i32) -> Biome {
        let (mx, mz) = ((x & !3) + 2, (z & !3) + 2);
        let ground = self.surface(mx, mz);
        if ground < SEA_LEVEL - 14 {
            return Biome::DeepOcean;
        }
        if ground < SEA_LEVEL {
            return Biome::Ocean;
        }
        if ground <= SEA_LEVEL + 1 {
            return Biome::Beach;
        }
        if ground >= ROCK_LINE {
            return Biome::Hills;
        }
        let (temperature, humidity) = self.climate(mx, mz);
        if temperature > 0.16 && humidity < 0.06 {
            Biome::Desert
        } else if temperature < -0.26 {
            Biome::Snowy
        } else if humidity > 0.14 {
            Biome::Forest
        } else {
            Biome::Plains
        }
    }

    /// What `/place` would put at a spot (see [`Vanilla::place`]).
    pub fn place(&self, what: &Request<'_>, at: (i32, i32, i32), seed: i64, sections: &dyn Fn(i32, i32) -> Option<Vec<Section>>) -> Result<Made, Unplaced> {
        if let Some(made) = self.vanilla() {
            return made.place(what, at, seed, sections, None);
        }
        // A flat world has no use for the game's generator but this: it is made for the
        // occasion and kept no longer.
        let made = Vanilla::new(self.seed, &WorldBlocks::load(), Kind::Vanilla, true);
        made.place(what, at, seed, sections, Some(&|x, z| low_y() + i32::from(self.column_top(x, z)) - 1))
    }

    /// The biome of every block of a chunk, as registry IDs: for each of the 24
    /// sections, 4096 blocks layer by layer, then row by row (as 26.4 stores them).
    pub fn biomes(&self, cx: i32, cz: i32) -> Vec<Vec<i32>> {
        let columns: [i32; 256] = match self.kind {
            Kind::Flat | Kind::Debug | Kind::SingleBiome(_) => [self.flat_biome; 256],
            Kind::Layers(_) | Kind::FlatPreset(_) => [self.layers.as_ref().map_or(0, |l| l.biome); 256],
            Kind::Terrain => std::array::from_fn(|i| self.biomes.of(self.biome_at(cx * 16 + (i as i32 & 15), cz * 16 + (i as i32 >> 4)))),
            Kind::Vanilla | Kind::Amplified | Kind::LargeBiomes | Kind::Nether | Kind::End | Kind::Pack(_) | Kind::Superflat | Kind::Written(_) => {
                let vanilla = self.vanilla().expect("vanilla generator");
                return vanilla.overworld.chunk_block_biomes(cx, cz).iter().map(|section| section.iter().map(|&i| vanilla.biome_ids[usize::from(i)]).collect()).collect();
            }
        };
        vec![(0..4096).map(|i| columns[i & 255]).collect(); section_count()]
    }

    /// The first layer above the highest block in a column, counted from the
    /// bottom of the world, ignoring trees. For lighting the next chunk over.
    /// [`column_top`](Self::column_top) for every column of a chunk, row by row, kept for the
    /// next chunk beside it that asks.
    pub fn chunk_tops(&self, cx: i32, cz: i32) -> std::sync::Arc<[u16; 256]> {
        if let Some(known) = self.tops.lock().unwrap_or_else(|e| e.into_inner()).get(&(cx, cz)) {
            return known.clone();
        }
        // (Reckoned with nothing held: two askers at once only do the same work twice.)
        let tops: std::sync::Arc<[u16; 256]> = std::sync::Arc::new(std::array::from_fn(|i| self.column_top(cx * 16 + (i & 15) as i32, cz * 16 + (i >> 4) as i32)));
        let mut kept = self.tops.lock().unwrap_or_else(|e| e.into_inner());
        // Half a megabyte at the most: what a player flying on has left behind goes.
        if kept.len() >= 1024 {
            kept.clear();
        }
        kept.insert((cx, cz), tops.clone());
        tops
    }

    pub fn column_top(&self, x: i32, z: i32) -> u16 {
        match self.kind {
            Kind::Flat | Kind::Debug | Kind::SingleBiome(_) => (FLOOR - low_y() + 4) as u16,
            Kind::Terrain => (self.surface(x, z).max(SEA_LEVEL) - low_y() + 1) as u16,
            Kind::Layers(_) | Kind::FlatPreset(_) => self.layers.as_ref().map_or(0, |l| l.top),
            Kind::Vanilla | Kind::Amplified | Kind::LargeBiomes | Kind::Nether | Kind::End | Kind::Pack(_) | Kind::Superflat | Kind::Written(_) => {
                let vanilla = self.vanilla().expect("vanilla generator");
                let ground = vanilla.overworld.surface_estimate(x, z);
                (ground.max(vanilla.overworld.sea_level() - 1) - low_y() + 1).clamp(1, tall()) as u16
            }
        }
    }

    /// Where new players appear: a standing place on land near the origin.
    /// The fluid blocks of chunks made since the last call, to be ticked so
    /// water and lava that meet at the edge of aquifers settle.
    pub fn take_pending_fluids(&self) -> Vec<(i32, i32, i32)> {
        self.at_hand().map(|v| std::mem::take(&mut *v.pending_fluids.lock().unwrap_or_else(|e| e.into_inner()))).unwrap_or_default()
    }

    /// Puts back fluids not got to this tick, for the next.
    pub fn return_pending_fluids(&self, left: Vec<(i32, i32, i32)>) {
        if let Some(v) = self.built() {
            v.pending_fluids.lock().unwrap_or_else(|e| e.into_inner()).extend(left);
        }
    }

    /// How much the generator's caches hold, for measuring.
    #[cfg(test)]
    pub fn cache_bytes(&self) -> [(usize, usize); 3] {
        self.built().map(|v| v.overworld.cache_bytes()).unwrap_or_default()
    }

    /// Lets go of the generator's kept chunks when nothing was generated for `idle`.
    pub fn trim_if_idle(&self, idle: std::time::Duration) -> bool {
        self.at_hand().is_some_and(|vanilla| vanilla.overworld.trim_if_idle(idle))
    }

    /// Where new players appear, as the world remembers it.
    pub fn set_spawn(&self, at: (i32, i32, i32)) {
        let _ = self.spawn.set(at);
    }

    pub fn spawn_point(&self) -> (f64, f64, f64) {
        match self.kind {
            Kind::Flat | Kind::Debug | Kind::SingleBiome(_) => (0.5, f64::from(FLOOR + 4), 0.5),
            Kind::Pack(_) | Kind::Superflat | Kind::Written(_) => (0.5, self.vanilla().filter(|v| v.overworld.is_flat()).map_or(64.0, |v| f64::from(v.overworld.surface_estimate(0, 0) + 1)), 0.5),
            Kind::Nether => (0.5, 64.0, 0.5),
            Kind::Layers(_) | Kind::FlatPreset(_) => (0.5, f64::from(low_y() + self.layers.as_ref().map_or(0, |l| i32::from(l.top))), 0.5),
            Kind::End => (100.5, 49.0, 0.5),
            Kind::Terrain | Kind::Vanilla | Kind::Amplified | Kind::LargeBiomes => {
                if let Some(&(x, y, z)) = self.spawn.get() {
                    return (f64::from(x) + 0.5, f64::from(y), f64::from(z) + 0.5);
                }
                let ground_at = |x: i32, z: i32| match self.vanilla() {
                    Some(vanilla) => vanilla.overworld.surface_estimate(x, z),
                    None => self.surface(x, z),
                };
                let mut best = (0, 0);
                // Rings out from the middle: close ones finely, then (on a world of sea) far ones coarsely.
                let rings = (0..40).map(|ring| (ring, 8)).chain((11..=64).map(|ring| (ring, 32)));
                'search: for (ring, spacing) in rings {
                    let r = ring * spacing;
                    for step in 0..=(ring * 2).max(1) {
                        let t = step * spacing - r;
                        for (x, z) in [(t, -r), (t, r), (-r, t), (r, t)] {
                            let ground = ground_at(x, z);
                            if ground > SEA_LEVEL + 1 && ground < ROCK_LINE - 10 {
                                best = (x, z);
                                break 'search;
                            }
                        }
                    }
                }
                match self.vanilla() {
                    Some(v) => {
                        let (x, y, z) = *self.spawn.get_or_init(|| v.stand_at(best.0, best.1));
                        (f64::from(x) + 0.5, f64::from(y), f64::from(z) + 0.5)
                    }
                    None => (f64::from(best.0) + 0.5, f64::from(ground_at(best.0, best.1) + 1), f64::from(best.1) + 0.5),
                }
            }
        }
    }

    /// The blocks of the chunk at `(cx, cz)`, one section per 16 layers.
    pub fn chunk(&self, cx: i32, cz: i32) -> Vec<Section> {
        match self.kind {
            Kind::Flat | Kind::SingleBiome(_) => self.flat(),
            Kind::Debug => {
                if cx == 0 && cz == 0 { self.debug_chunk() } else { self.flat() }
            }
            Kind::Layers(_) | Kind::FlatPreset(_) => self.layers.as_ref().map_or_else(|| vec![Section::Uniform(0); section_count()], |l| l.sections.clone()),
            Kind::Terrain => self.terrain(cx, cz),
            Kind::Vanilla | Kind::Amplified | Kind::LargeBiomes | Kind::Nether | Kind::End | Kind::Pack(_) | Kind::Superflat | Kind::Written(_) => self.vanilla().expect("vanilla generator").sections(cx, cz),
        }
    }

    /// The one chunk the game's debug world shows: a grid of every block in
    /// the game, two blocks up from a stone floor, then flat land.
    fn debug_chunk(&self) -> Vec<Section> {
        let mut sections = self.flat();
        let blocks = WorldBlocks::load();
        let states: Vec<u16> = crate::anvil::States::get().names().filter_map(|name| blocks.state_of(name)).collect();
        // Just above the flat ground (bedrock, dirt, grass), the grid starts.
        let show = FLOOR + 4;
        let section = ((show - low_y()) >> 4) as usize;
        let mut dense = sections[section].to_dense();
        let mut at = 0usize;
        for y in show..show + 16 {
            for z in 0..16 {
                for x in 0..16 {
                    if at < states.len() {
                        dense[(((y - low_y()) & 15) << 8 | (z & 15) << 4 | (x & 15)) as usize] = states[at];
                        at += 1;
                    }
                }
            }
        }
        sections[section] = Section::from_states(&dense);
        sections
    }

    fn flat(&self) -> Vec<Section> {
        let mut ground = [self.p.air; SECTION_VOLUME];
        for (i, state) in ground.iter_mut().enumerate() {
            *state = match i >> 8 {
                0 => self.p.bedrock,
                1 | 2 => self.p.dirt,
                3 => self.p.grass,
                _ => self.p.air,
            };
        }
        let mut sections = vec![Section::Uniform(self.p.air); ((FLOOR - low_y()) >> 4) as usize];
        sections.push(Section::from_states(&ground));
        sections.resize(section_count(), Section::Uniform(self.p.air));
        sections
    }

    fn terrain(&self, cx: i32, cz: i32) -> Vec<Section> {
        let p = &self.p;
        let (bx, bz) = (cx * 16, cz * 16);
        let mut surface = [0i32; 256];
        let mut biome = [Biome::Plains; 256];
        for i in 0..256 {
            let (x, z) = (bx + (i & 15) as i32, bz + (i >> 4) as i32);
            surface[i] = self.surface(x, z);
            biome[i] = self.biome_at(x, z);
        }
        let tallest = surface.iter().copied().max().unwrap_or(0).max(SEA_LEVEL);
        // Sections that can hold anything, plus room for tree tops and snow.
        let used = (((tallest + 8 - low_y()) >> 4) as usize + 1).min(section_count());
        let mut dense: Vec<[u16; SECTION_VOLUME]> = vec![[p.air; SECTION_VOLUME]; used];
        let at = |x: i32, y: i32, z: i32| -> (usize, usize) {
            let layer = y - low_y();
            ((layer >> 4) as usize, (((layer & 15) << 8) | ((z & 15) << 4) | (x & 15)) as usize)
        };

        let caves = self.cave_field(bx, bz, tallest);
        for i in 0..256 {
            let (x, z) = ((i & 15) as i32, (i >> 4) as i32);
            let top = surface[i];
            let cold = biome[i] == Biome::Snowy;
            let low = top <= SEA_LEVEL + 1;
            for y in FLOOR..=top.max(SEA_LEVEL) {
                let state = if y > top {
                    // Cold seas freeze on top.
                    if y == SEA_LEVEL && self.frozen_water(bx + x, bz + z) { p.ice } else { p.water }
                } else if y == FLOOR {
                    p.bedrock
                } else if y == top {
                    match (low, biome[i]) {
                        (true, _) if top < SEA_LEVEL - 3 => p.gravel,
                        (true, _) => p.sand,
                        (_, Biome::Desert) => p.sand,
                        (_, Biome::Hills) if y >= SNOW_LINE => p.snow_block,
                        (_, Biome::Hills) => p.stone,
                        (_, Biome::Snowy) => p.grass_snowy,
                        _ => p.grass,
                    }
                } else if y >= top - 3 {
                    match (low, biome[i]) {
                        (true, _) | (_, Biome::Desert) => {
                            if y >= top - 2 || low { p.sand } else { p.sandstone }
                        }
                        (_, Biome::Hills) => p.stone,
                        _ => p.dirt,
                    }
                } else if biome[i] == Biome::Desert && y >= top - 7 {
                    p.sandstone
                } else {
                    self.rock(bx + x, y, bz + z)
                };
                // Tunnels stay well below the surface so they never drain the sea.
                let carve = y > FLOOR + 4 && y < top - 6 && caves.carved(x, y, z);
                let (section, index) = at(x, y, z);
                dense[section][index] = if carve { p.air } else { state };
            }
            // A thin blanket of snow on cold ground.
            if cold && top > SEA_LEVEL + 1 {
                let (section, index) = at(x, top + 1, z);
                if section < used {
                    dense[section][index] = p.snow_layer;
                }
            }
        }

        self.place_ores(cx, cz, &mut dense);

        self.plant_trees(cx, cz, &surface, &mut |x, y, z, state, only_air| {
            if !(0..16).contains(&x) || !(0..16).contains(&z) || y < low_y() {
                return;
            }
            let (section, index) = at(x, y, z);
            if section >= used {
                return;
            }
            let cell = &mut dense[section][index];
            let soft = *cell == p.air || *cell == p.leaves || *cell == p.spruce_leaves || *cell == p.snow_layer;
            if !only_air || soft {
                *cell = state;
            }
        });

        let mut sections: Vec<Section> = dense.iter().map(Section::from_states).collect();
        sections.resize(section_count(), Section::Uniform(p.air));
        sections
    }

    /// Whether the sea freezes at this column.
    fn frozen_water(&self, x: i32, z: i32) -> bool {
        self.climate(x, z).0 < -0.2
    }

    /// Stone above the deepslate line and deepslate below it, with a ragged edge.
    fn rock(&self, x: i32, y: i32, z: i32) -> u16 {
        let jitter = (mix(self.seed ^ 0xD5 ^ ((x as u64) << 20) ^ ((z as u64) << 40) ^ y as u64) & 7) as i32;
        if y < jitter - 8 { self.p.deepslate } else { self.p.stone }
    }

    /// Scatters veins of ore through the stone and deepslate of a chunk.
    fn place_ores(&self, cx: i32, cz: i32, dense: &mut [[u16; SECTION_VOLUME]]) {
        let p = &self.p;
        let mut state = mix(self.seed ^ 0x0AE5 ^ ((cx as u64) << 32) ^ (cz as u32 as u64));
        let mut next = move |bound: u32| {
            state = mix(state.wrapping_add(0x9E37_79B9_7F4A_7C15));
            (state % u64::from(bound)) as i32
        };
        for (ore, (_, tries, low, high, size)) in ORES.iter().enumerate() {
            for _ in 0..*tries {
                let (mut x, mut z) = (next(16), next(16));
                let mut y = low + next((high - low) as u32);
                for _ in 0..*size {
                    if (0..16).contains(&x) && (0..16).contains(&z) && y > FLOOR {
                        let layer = y - low_y();
                        if let Some(section) = dense.get_mut((layer >> 4) as usize) {
                            let cell = &mut section[(((layer & 15) << 8) | (z << 4) | x) as usize];
                            if *cell == p.stone {
                                *cell = p.ores[ore].0;
                            } else if *cell == p.deepslate {
                                *cell = p.ores[ore].1;
                            }
                        }
                    }
                    x += next(3) - 1;
                    y += next(3) - 1;
                    z += next(3) - 1;
                }
            }
        }
    }

    /// Tunnel noise sampled every 4 blocks and interpolated in between, which
    /// is about a fiftieth of the work of sampling every block.
    fn cave_field(&self, bx: i32, bz: i32, tallest: i32) -> Caves {
        let layers = (((tallest - low_y()) >> 2) + 2) as usize;
        let mut field = vec![0.0f32; 5 * 5 * layers];
        for gx in 0..5 {
            for gz in 0..5 {
                for gy in 0..layers {
                    let (x, y, z) = (f64::from(bx + gx as i32 * 4), f64::from(low_y() + gy as i32 * 4), f64::from(bz + gz as i32 * 4));
                    let a = noise3(self.seed ^ 0xCAFE, x / 48.0, y / 28.0, z / 48.0);
                    let b = noise3(self.seed ^ 0xBEEF, x / 48.0, y / 28.0, z / 48.0);
                    // Tunnels run where two independent fields are both near zero.
                    field[(gx * 5 + gz) * layers + gy] = (a * a + b * b) as f32;
                }
            }
        }
        Caves { field, layers }
    }

    /// Calls `put(x, y, z, state, only_air)` for every tree and cactus block
    /// that could land in chunk `(cx, cz)`, in chunk-relative x and z.
    fn plant_trees(&self, cx: i32, cz: i32, surface: &[i32; 256], put: &mut impl FnMut(i32, i32, i32, u16, bool)) {
        let p = &self.p;
        let (bx, bz) = (cx * 16, cz * 16);
        let (gx0, gx1) = ((bx - 2).div_euclid(TREE_CELL), (bx + 17).div_euclid(TREE_CELL));
        let (gz0, gz1) = ((bz - 2).div_euclid(TREE_CELL), (bz + 17).div_euclid(TREE_CELL));
        for gx in gx0..=gx1 {
            for gz in gz0..=gz1 {
                let h = mix(self.seed ^ 0x7733 ^ ((gx as u64) << 32) ^ (gz as u32 as u64));
                let (rx, rz) = (gx * TREE_CELL + (h & 7) as i32, gz * TREE_CELL + ((h >> 3) & 7) as i32);
                let ground = if (bx..bx + 16).contains(&rx) && (bz..bz + 16).contains(&rz) {
                    surface[((rz - bz) as usize) << 4 | (rx - bx) as usize]
                } else {
                    self.surface(rx, rz)
                };
                if ground <= SEA_LEVEL + 1 || ground >= ROCK_LINE {
                    continue;
                }
                let biome = self.biome_at(rx, rz);
                let chance = match biome {
                    Biome::Forest => 0.7,
                    Biome::Plains => 0.05,
                    Biome::Snowy => 0.12,
                    Biome::Desert => 0.08,
                    _ => 0.0,
                };
                if ((h >> 8) & 0xFFFF) as f64 / 65536.0 >= chance {
                    continue;
                }
                let (lx, lz) = (rx - bx, rz - bz);
                if biome == Biome::Desert {
                    for dy in 1..=(1 + ((h >> 28) % 3) as i32) {
                        put(lx, ground + dy, lz, p.cactus, true);
                    }
                    continue;
                }
                let (log, leaves) = if biome == Biome::Snowy { (p.spruce_log, p.spruce_leaves) } else { (p.log, p.leaves) };
                let tall = 4 + ((h >> 28) % 3) as i32;
                for dy in 1..=tall {
                    put(lx, ground + dy, lz, log, true);
                }
                for dy in (tall - 2)..=(tall + 1) {
                    let radius: i32 = if dy < tall { 2 } else { 1 };
                    for dx in -radius..=radius {
                        for dz in -radius..=radius {
                            let corner = dx.abs() == radius && dz.abs() == radius;
                            if corner && (radius == 2 || dy > tall) {
                                continue;
                            }
                            if dx == 0 && dz == 0 && dy <= tall {
                                continue; // the trunk
                            }
                            put(lx + dx, ground + dy, lz + dz, leaves, true);
                        }
                    }
                }
            }
        }
    }
}

struct Caves {
    field: Vec<f32>,
    layers: usize,
}

impl Caves {
    /// Whether the block at chunk-relative `x`, world `y`, `z` is inside a tunnel.
    fn carved(&self, x: i32, y: i32, z: i32) -> bool {
        let (fx, fz) = ((x & 15) as f32 / 4.0, (z & 15) as f32 / 4.0);
        let fy = (y - low_y()) as f32 / 4.0;
        let (x0, z0, y0) = (fx as usize, fz as usize, fy as usize);
        let (tx, tz, ty) = (fx - x0 as f32, fz - z0 as f32, fy - y0 as f32);
        let at = |dx: usize, dz: usize, dy: usize| self.field[((x0 + dx) * 5 + z0 + dz) * self.layers + (y0 + dy).min(self.layers - 1)];
        let mix = |a: f32, b: f32, t: f32| a + (b - a) * t;
        let plane = |dy| mix(mix(at(0, 0, dy), at(1, 0, dy), tx), mix(at(0, 1, dy), at(1, 1, dy), tx), tz);
        mix(plane(0), plane(1), ty) < 0.03
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn generator(kind: Kind, seed: u64) -> Generator {
        Generator::new(kind, seed, &WorldBlocks::load(), 0)
    }

    #[test]
    fn the_same_seed_makes_the_same_world_and_another_seed_a_different_one() {
        let (a, b, c) = (generator(Kind::Terrain, 7), generator(Kind::Terrain, 7), generator(Kind::Terrain, 8));
        for (x, z) in [(0, 0), (123, -456), (-9000, 700)] {
            assert_eq!(a.surface(x, z), b.surface(x, z));
        }
        assert!((0..20).any(|i| a.surface(i * 50, -i * 30) != c.surface(i * 50, -i * 30)));
        let blocks = |g: &Generator| (0..section_count()).map(|i| g.chunk(3, -2)[i].get(77)).collect::<Vec<_>>();
        assert_eq!(blocks(&a), blocks(&b));
    }

    #[test]
    fn the_land_has_hills_seas_and_a_dry_spawn() {
        let g = generator(Kind::Terrain, 12345);
        let mut heights = Vec::new();
        for x in (-2000..2000).step_by(40) {
            for z in (-2000..2000).step_by(40) {
                heights.push(g.surface(x, z));
            }
        }
        let n = heights.len() as f64;
        let sea = heights.iter().filter(|h| **h <= SEA_LEVEL).count() as f64 / n;
        let high = heights.iter().filter(|h| **h > 100).count() as f64 / n;
        println!("min {} max {} sea {sea:.2} high {high:.3}", heights.iter().min().unwrap(), heights.iter().max().unwrap());
        assert!((0.05..0.6).contains(&sea), "sea fraction {sea}");
        assert!(heights.iter().max().unwrap() - heights.iter().min().unwrap() > 40, "some relief");
        let (x, y, z) = g.spawn_point();
        assert!(y as i32 > SEA_LEVEL + 1 && g.surface(x as i32, z as i32) + 1 == y as i32, "spawn is on dry land: {y}");
    }

    #[test]
    fn chunks_have_bedrock_a_surface_and_hold_trees_and_caves() {
        let blocks = WorldBlocks::load();
        let g = Generator::new(Kind::Terrain, 99, &blocks, 0);
        let (mut logs, mut carved, mut underground, mut water) = (0, 0, 0, 0);
        for cx in -6..6 {
            for cz in -6..6 {
                let sections = g.chunk(cx, cz);
                assert_eq!(sections.len(), section_count());
                for i in 0..256usize {
                    assert_eq!(sections[0].get(i), g.p.bedrock, "bedrock floor at {i}");
                }
                let mut dense = [0u16; SECTION_VOLUME];
                for (s, section) in sections.iter().enumerate() {
                    section.read_into(&mut dense);
                    for (i, state) in dense.iter().enumerate() {
                        let y = low_y() + (s * 16) as i32 + (i >> 8) as i32;
                        let (x, z) = (cx * 16 + (i & 15) as i32, cz * 16 + ((i >> 4) & 15) as i32);
                        logs += usize::from(*state == g.p.log);
                        water += usize::from(*state == g.p.water);
                        if y > low_y() + 4 && y < g.surface(x, z) - 6 {
                            underground += 1;
                            carved += usize::from(*state == g.p.air);
                        }
                    }
                }
            }
        }
        let cave_share = carved as f64 / underground as f64;
        println!("logs {logs} water {water} cave share {cave_share:.3}");
        assert!(logs > 50, "trees grow ({logs} log blocks)");
        assert!((0.005..0.25).contains(&cave_share), "cave share {cave_share}");
        assert!(water > 0, "there is a sea");
    }

    #[test]
    fn trees_cross_chunk_borders_without_seams() {
        // A tree whose leaves reach into the next chunk must appear on both sides:
        // generate a 2x2 block of chunks and check every leaf has a log within 3 blocks.
        let mut dense = [0u16; SECTION_VOLUME];
        let mut leaves = Vec::new();
        let mut logs = std::collections::HashSet::new();
        let mut chosen = None;
        // Find a seed that has a wood near the origin.
        for seed in 1..60 {
            let g = generator(Kind::Terrain, seed);
            leaves.clear();
            logs.clear();
            for cx in 0..3 {
                for cz in 0..3 {
                    for (s, section) in g.chunk(cx, cz).iter().enumerate() {
                        section.read_into(&mut dense);
                        for (i, state) in dense.iter().enumerate() {
                            let pos = (cx * 16 + (i & 15) as i32, low_y() + (s * 16) as i32 + (i >> 8) as i32, cz * 16 + ((i >> 4) & 15) as i32);
                            if *state == g.p.leaves {
                                leaves.push(pos);
                            } else if *state == g.p.log {
                                logs.insert(pos);
                            }
                        }
                    }
                }
            }
            chosen = Some(g);
            if leaves.len() > 40 {
                break;
            }
        }
        assert!(chosen.is_some());
        assert!(!leaves.is_empty());
        let interior = |p: &(i32, i32, i32)| p.0 >= 8 && p.0 < 40 && p.2 >= 8 && p.2 < 40;
        for leaf in leaves.iter().filter(|p| interior(p)) {
            let near = (-3..=3).any(|dx| (-3..=3).any(|dz| (-7..=1).any(|dy| logs.contains(&(leaf.0 + dx, leaf.1 + dy, leaf.2 + dz)))));
            assert!(near, "leaf at {leaf:?} has no tree");
        }
    }

    #[test]
    fn climates_make_every_biome_in_sensible_shares() {
        let g = generator(Kind::Terrain, 31337);
        let mut count = std::collections::HashMap::new();
        for x in (-3000..3000).step_by(24) {
            for z in (-3000..3000).step_by(24) {
                *count.entry(g.biome_at(x, z)).or_insert(0usize) += 1;
            }
        }
        let total: usize = count.values().sum();
        let share = |b: Biome| *count.get(&b).unwrap_or(&0) as f64 / total as f64;
        println!("{:?}", [Biome::Ocean, Biome::DeepOcean, Biome::Beach, Biome::Plains, Biome::Forest, Biome::Desert, Biome::Snowy, Biome::Hills].map(|b| (b, (share(b) * 100.0).round())));
        for b in [Biome::Plains, Biome::Forest, Biome::Desert, Biome::Snowy, Biome::Hills, Biome::Ocean] {
            assert!(share(b) > 0.01, "{b:?} is too rare: {}", share(b));
        }
        assert!(share(Biome::Desert) < 0.4 && share(Biome::Snowy) < 0.4);
    }

    #[test]
    fn ores_hide_in_the_rock_and_deepslate_lies_below() {
        let g = generator(Kind::Terrain, 555);
        let mut counts = std::collections::HashMap::new();
        let mut dense = [0u16; SECTION_VOLUME];
        for cx in -4..4 {
            for cz in -4..4 {
                for section in g.chunk(cx, cz).iter().take(12) {
                    section.read_into(&mut dense);
                    for state in &dense {
                        *counts.entry(*state).or_insert(0usize) += 1;
                    }
                }
            }
        }
        for (i, (stone, deepslate)) in g.p.ores.iter().enumerate() {
            let found = counts.get(stone).unwrap_or(&0) + counts.get(deepslate).unwrap_or(&0);
            assert!(found > 0, "no {} ore", ORES[i].0);
        }
        assert!(counts[&g.p.deepslate] > 1000, "deepslate below");
        let ore_total: usize = g.p.ores.iter().map(|(a, b)| counts.get(a).unwrap_or(&0) + counts.get(b).unwrap_or(&0)).sum();
        let rock = counts[&g.p.stone] + counts[&g.p.deepslate];
        let share = ore_total as f64 / rock as f64;
        println!("ore share {share:.4}");
        assert!((0.002..0.05).contains(&share), "ore share {share}");
    }

    #[test]
    fn each_biome_has_its_own_ground() {
        let g = generator(Kind::Terrain, 31337);
        let (mut desert, mut snowy) = (None, None);
        'find: for x in (-3000..3000).step_by(8) {
            for z in (-3000..3000).step_by(8) {
                match g.biome_at(x, z) {
                    Biome::Desert if desert.is_none() => desert = Some((x, z)),
                    Biome::Snowy if snowy.is_none() => snowy = Some((x, z)),
                    _ => {}
                }
                if desert.is_some() && snowy.is_some() {
                    break 'find;
                }
            }
        }
        let top_blocks = |(x, z): (i32, i32)| {
            let (cx, cz) = (x >> 4, z >> 4);
            let sections = g.chunk(cx, cz);
            let ground = g.surface(x, z);
            let layer = ground - low_y();
            let index = |dy: i32| ((((layer + dy) & 15) << 8) | ((z & 15) << 4) | (x & 15)) as usize;
            let get = |dy: i32| sections[((layer + dy) >> 4) as usize].get(index(dy));
            (get(0), get(1))
        };
        let (surface, above) = top_blocks(desert.expect("a desert exists"));
        assert_eq!(surface, g.p.sand, "desert ground is sand");
        assert_ne!(above, g.p.snow_layer);
        let (surface, above) = top_blocks(snowy.expect("a snowy place exists"));
        assert_eq!(surface, g.p.grass_snowy, "snowy grass");
        assert_eq!(above, g.p.snow_layer, "with a layer of snow on it");
    }

    #[test]
    fn the_games_flat_world_has_its_layers_and_its_villages() {
        let blocks = WorldBlocks::load();
        let g = Generator::new(Kind::Superflat, 7, &blocks, 0);
        let name = |sections: &[Section], y: i32| blocks.name_of(sections[((y - low_y()) >> 4) as usize].get((((y & 15) << 8) | (5 << 4) | 5) as usize));
        let plain = g.chunk(0, 0);
        assert_eq!([-64, -63, -62, -61].map(|y| name(&plain, y)), ["bedrock", "dirt", "dirt", "grass_block"]);
        assert_eq!(g.spawn_point().1, -60.0);
        assert!(crate::land::is_flat(Kind::Superflat) && Kind::parse("superflat") == Some(Kind::Superflat));
        // Somewhere near there is a village, which stands on the grass.
        let (x, z) = g.vanilla().unwrap().overworld.nearest_structure("village", 0, 0, 1600).expect("a village");
        let built = (-2..=2).flat_map(|dx| (-2..=2).map(move |dz| (dx, dz))).any(|(dx, dz)| {
            let sections = g.chunk((x >> 4) + dx, (z >> 4) + dz);
            (0..SECTION_VOLUME).any(|i| sections[0].get(i) != 0 && i >> 8 > 4)
        });
        assert!(built, "nothing stands at the village at {x} {z}");
    }

    #[test]
    fn the_games_generator_makes_whole_chunks_with_their_biomes() {
        let blocks = WorldBlocks::load();
        let g = Generator::new(Kind::Vanilla, 1234, &blocks, 0);
        let sections = g.chunk(5, -7);
        assert_eq!(sections.len(), section_count());
        assert!(sections.iter().any(|s| (0..SECTION_VOLUME).any(|i| s.get(i) == 0)), "there is air above the ground");
        let bedrock = blocks.parse_state("bedrock").unwrap();
        let floor = (0..16 * 16).filter(|i| sections[0].get(*i) == bedrock).count();
        assert!(floor >= 200, "mostly bedrock on the bottom layer ({floor})");
        let biomes = g.biomes(5, -7);
        assert_eq!(biomes.len(), section_count());
        assert!(biomes.iter().flatten().all(|id| *id > 0));
        let (x, y, z) = g.spawn_point();
        assert!(y > 0.0 && x.abs() < 1000.0 && z.abs() < 1000.0, "spawn {x} {y} {z}");
    }

    /// Amplified and large biome worlds are the game's generator with other settings: whole
    /// chunks, a place to spawn, and land unlike the usual world's from the same seed.
    #[test]
    fn amplified_and_large_biome_worlds_are_made() {
        let blocks = WorldBlocks::load();
        let usual = Generator::new(Kind::Vanilla, 1234, &blocks, 0);
        for kind in [Kind::Amplified, Kind::LargeBiomes] {
            assert_eq!(Kind::parse(kind.name()), Some(kind));
            assert!(kind.is_vanilla_overworld() && kind.is_generated());
            let g = Generator::new(kind, 1234, &blocks, 0);
            let (x, y, z) = g.spawn_point();
            assert!(y > 0.0 && x.abs() < 3000.0 && z.abs() < 3000.0, "{kind:?} spawn {x} {y} {z}");
            let differs = (0..6).any(|i| {
                let (cx, cz) = (i * 7 - 20, 13 - i * 5);
                let (a, b) = (g.chunk(cx, cz), usual.chunk(cx, cz));
                (0..section_count()).any(|s| (0..SECTION_VOLUME).any(|j| a[s].get(j) != b[s].get(j)))
            });
            assert!(differs, "{kind:?} makes the usual land");
        }
    }

    /// Chunks come out the same whatever order, and on however many threads, they are made in.
    #[test]
    #[ignore = "slow: makes many chunks twice"]
    fn chunks_do_not_depend_on_the_order_they_are_made_in() {
        let blocks = WorldBlocks::load();
        let seed = std::env::var("SEED").ok().and_then(|s| s.parse().ok()).unwrap_or(7919u64);
        let r = 5;
        let keys: Vec<(i32, i32)> = (-r..=r).flat_map(|x| (-r..=r).map(move |z| (x, z))).collect();
        let one = Generator::new(Kind::Vanilla, seed, &blocks, 0);
        let _ = one.spawn_point();
        let first: Vec<Vec<Section>> = keys.iter().map(|&(x, z)| one.chunk(x, z)).collect();
        let other = std::sync::Arc::new(Generator::new(Kind::Vanilla, seed, &blocks, 0));
        let next = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let mut order = keys.clone();
        order.reverse();
        let order = std::sync::Arc::new(order);
        let made = std::sync::Arc::new(std::sync::Mutex::new(std::collections::HashMap::new()));
        let workers: Vec<_> = (0..4)
            .map(|_| {
                let (other, next, order, made) = (other.clone(), next.clone(), order.clone(), made.clone());
                std::thread::spawn(move || {
                    loop {
                        let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        let Some(&(x, z)) = order.get(i) else { break };
                        let sections = other.chunk(x, z);
                        made.lock().unwrap().insert((x, z), sections);
                    }
                })
            })
            .collect();
        for w in workers {
            w.join().unwrap();
        }
        let made = made.lock().unwrap();
        let mut differ = Vec::new();
        for (i, key) in keys.iter().enumerate() {
            let (a, b) = (&first[i], &made[key]);
            let cells = (0..section_count()).flat_map(|s| (0..SECTION_VOLUME).map(move |c| (s, c))).filter(|&(s, c)| a[s].get(c) != b[s].get(c)).count();
            if cells > 0 {
                differ.push((*key, cells));
            }
        }
        assert!(differ.is_empty(), "chunks that came out differently: {differ:?}");
    }

    /// New players stand in the open on new worlds, whatever the seed.
    #[test]
    #[ignore = "slow: makes many worlds"]
    fn spawn_is_in_the_open_for_many_seeds() {
        let blocks = WorldBlocks::load();
        let mut bad = Vec::new();
        for seed in 1..=std::env::var("SEEDS").ok().and_then(|s| s.parse().ok()).unwrap_or(12u64) {
            let g = Generator::new(Kind::Vanilla, seed * 7919, &blocks, 0);
            let (x, y, z) = g.spawn_point();
            let (bx, by, bz) = (x.floor() as i32, y.floor() as i32, z.floor() as i32);
            let sections = g.chunk(bx >> 4, bz >> 4);
            let at = |y: i32| blocks.name_of(sections[((y - low_y()) >> 4) as usize].get(((((y - low_y()) & 15) << 8) | ((bz & 15) << 4) | (bx & 15)) as usize)).to_owned();
            let (below, feet, head) = (at(by - 1), at(by), at(by + 1));
            println!("seed {} spawn {x} {y} {z}: below {below}, feet {feet}, head {head}", seed * 7919);
            let open = |n: &str| n == "air" || crate::mobs::walk_through(n);
            if !open(&feet) || !open(&head) {
                bad.push((seed * 7919, feet, head));
            }
        }
        assert!(bad.is_empty(), "{bad:?}");
    }

    #[test]
    fn flat_matches_the_classic_superflat() {
        let g = generator(Kind::Flat, 0);
        let sections = g.chunk(5, 5);
        let layer = |y: i32| sections[((y - low_y()) >> 4) as usize].get((((y - low_y()) & 15) << 8) as usize);
        assert_eq!([layer(-64), layer(-63), layer(-62), layer(-61), layer(-60)], [88, 10, 10, 9, 0]);
        assert_eq!(g.spawn_point(), (0.5, -60.0, 0.5));
    }

    /// Run with `cargo test --release -- --ignored --nocapture vanilla_speed`.
    #[test]
    #[ignore = "measurement"]
    fn vanilla_speed() {
        let blocks = WorldBlocks::load();
        let g = Generator::new(Kind::Vanilla, 1234, &blocks, 0);
        let n: i32 = std::env::var("N").ok().and_then(|v| v.parse().ok()).unwrap_or(8);
        let started = std::time::Instant::now();
        for x in 0..n {
            for z in 0..n {
                std::hint::black_box(g.chunk(x, z));
            }
        }
        let took = started.elapsed();
        println!("{} chunks in {took:?} ({:?} each)", n * n, took / (n * n) as u32);
    }

    #[test]
    fn a_world_may_be_made_without_structures_or_of_layers_of_its_own() {
        let blocks = WorldBlocks::load();
        let built = |g: &Generator| (-24..24).flat_map(|x| (-24..24).map(move |z| (x, z))).filter(|&(x, z)| !g.vanilla().unwrap().overworld.structures_touching(x, z).is_empty()).count();
        let mut g = Generator::new(Kind::Superflat, 7, &blocks, 0);
        assert!(built(&g) > 0);
        g = Generator::new(Kind::Superflat, 7, &blocks, 0);
        g.leave_out_structures();
        assert!(!g.has_structures() && built(&g) == 0);
        // Sand on bedrock in a desert, with nothing on it.
        let own = |more: &str| Kind::written(&format!(r#"{{"layers":[{{"block":"bedrock","height":1}},{{"block":"minecraft:sand","height":9}}],"biome":"desert"{more}}}"#)).unwrap();
        let g = Generator::new(own(r#","structure_overrides":[]"#), 7, &blocks, 0);
        assert!(built(&g) == 0 && crate::land::is_flat(g.kind()) && Kind::parse(g.kind().name()) == Some(g.kind()));
        let at = |dy: usize| g.chunk(3, 4)[dy >> 4].get((dy & 15) << 8);
        assert_eq!((at(1) == at(9), at(0) == at(1), at(9) == at(10)), (true, false, false));
        assert_eq!(at(9), g.p.sand);
        // A desert has villages and pyramids of its own accord, though it lies far below the sea
        // of other worlds; no village of other biomes is looked for in it.
        let g = Generator::new(own(""), 7, &blocks, 0);
        let nearest = |name: &str| g.vanilla().unwrap().overworld.nearest_structure(name, 0, 0, 1600);
        assert!(nearest("village").is_some() && nearest("desert_pyramid").is_some());
        assert!(nearest("village_plains").is_none() && nearest("jungle_pyramid").is_none());
    }
}
