//! Structures: the larger things the game builds across several chunks.
//! This part decides where each one starts and lays out its pieces; the
//! features code puts the pieces' blocks into each chunk they reach.
//!
//! The game works out some heights when the first chunk of a structure is
//! made, so its result depends on the order chunks are made in. Here those
//! heights always come from the chunk the structure starts in, so a world
//! comes out the same whatever order it is explored in.

pub use crate::reach::{high_y, low_y};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

use serde_json::Value;

use crate::density::Data;
use crate::random::LegacyRandom;

/// A box of blocks: least x, y, z, then greatest.
pub type Bounds = [i32; 6];

/// What the layout of structures needs to know about the land.
pub trait Land {
    /// The highest block that is not air in a column of the bare land (no caves, no surface layers).
    fn top_y(&self, x: i32, z: i32) -> i32;
    /// The biome the game finds at a block when it places structures.
    fn biome(&self, x: i32, y: i32, z: i32) -> u16;
    /// The height of each column of a chunk's finished terrain, before features (row by row).
    fn heights(&self, chunk_x: i32, chunk_z: i32) -> [i32; 256];
    /// The highest solid block in a column of the bare land (under any water).
    fn floor_y(&self, x: i32, z: i32) -> i32;
    /// Like `heights`, but of the ground under any water.
    fn floor_heights(&self, chunk_x: i32, chunk_z: i32) -> [i32; 256];
    /// The first block at or below a height in a column of the finished terrain that is not air, water or ice.
    fn ground_at_or_below(&self, x: i32, y: i32, z: i32) -> i32;
    /// A column of the bare land from the bottom of the world up: 0 for air, 1 for water or lava, 2 for ground.
    fn bare_column(&self, x: i32, z: i32) -> Vec<u8>;
    /// The biome of one 4 by 4 by 4 cell, straight from the climate (no smoothing between cells).
    fn noise_biome(&self, quart_x: i32, quart_y: i32, quart_z: i32) -> u16;
    /// The lowest and the highest layer of the world.
    fn level(&self) -> (i32, i32);
}

/// The kinds of structure made so far.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Assembled from pools of templates (villages).
    Jigsaw,
    /// Made of templates placed by code written for the structure.
    Igloo,
    Shipwreck,
    OceanRuin,
    SwampHut,
    DesertPyramid,
    JungleTemple,
    RuinedPortal,
    Mineshaft,
    Stronghold,
    Monument,
    Mansion,
    BuriedTreasure,
    Fortress,
    NetherFossil,
    EndCity,
}

/// How a ruined portal is set in the land.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PortalPlacement {
    OnLand,
    PartlyBuried,
    OnOceanFloor,
    InMountain,
    Underground,
    InNether,
}

/// One of the ways a kind of ruined portal can come out.
#[derive(Clone)]
struct PortalSetup {
    placement: PortalPlacement,
    air_pocket: f32,
    mossiness: f32,
    overgrown: bool,
    vines: bool,
    can_be_cold: bool,
    blackstone: bool,
    weight: f32,
}

/// What is decided about a ruined portal where it starts.
#[derive(Clone, Copy, Debug)]
pub struct Portal {
    pub placement: PortalPlacement,
    pub mossiness: f32,
    /// Whether the air of its template is placed, hollowing out the ground round it.
    pub air_pocket: bool,
    pub overgrown: bool,
    pub vines: bool,
    /// The biome whose cold (at the portal's corner) puts its lava out, for portals that can be cold.
    pub cold_by: Option<u16>,
    /// Its stone made blackstone (the nether's).
    pub blackstone: bool,
}

/// One part of a structure.
#[derive(Clone, Debug)]
pub struct Piece {
    pub kind: Kind,
    pub bounds: Bounds,
    /// Which way it faces: 0 north, 1 east, 2 south, 3 west.
    pub orientation: u8,
    /// For a piece that settles on the lowest ground under it when placed: that height.
    pub lowest_ground: Option<i32>,
    /// Whether that settling rolls on its own, leaving the chunk's random alone.
    pub quiet_roll: bool,
    /// For a piece that is one template placed by the structure's own code.
    pub built: Option<Built>,
    /// For a piece from a pool: what it is and how it lies.
    pub pool: Option<Arc<crate::jigsaw::Placed>>,
    /// For a piece of a mineshaft: what it is.
    pub shaft: Option<Arc<crate::mineshaft::Shaft>>,
    /// For a piece of a stronghold: what it is.
    pub hall: Option<Arc<crate::stronghold::Hall>>,
    /// For an ocean monument: its rooms and the pieces inside it.
    pub monument: Option<Arc<crate::monument::Monument>>,
    /// For a piece of a nether fortress: what it is.
    pub fortress: Option<crate::fortress::Part>,
}

/// The nether's lava sea level, under which fossils are not set.
const NETHER_SEA_LEVEL: i32 = 32;

/// One template of a structure built in code: where its corner goes and how it is turned.
#[derive(Clone, Debug)]
pub struct Built {
    pub template: String,
    pub position: (i32, i32, i32),
    pub rotation: u8,
    /// The spot (x, z) of the template it is turned about.
    pub pivot: (i32, i32),
    /// Whether the template's air is placed too (clearing what was there).
    pub keep_air: bool,
    /// Whether its blocks take in the water they are put into.
    pub waterlog: bool,
    /// For a ruin: the share of its blocks that are left.
    pub integrity: Option<f32>,
    /// For a ruin: the block a few of which hide something (sand or gravel).
    pub hides_in: Option<&'static str>,
    /// A large ruin (its chest holds the better loot).
    pub large: bool,
    /// Whether the template is flipped (east for west) before it is turned.
    /// 0 none, 1 north for south, 2 east for west.
    pub mirror: u8,
    pub portal: Option<Portal>,
}

/// A spot of a template turned about a pivot.
pub fn turn_about(pos: (i32, i32, i32), rotation: u8, pivot: (i32, i32)) -> (i32, i32, i32) {
    let (px, pz) = pivot;
    match rotation {
        1 => (px + pz - pos.2, pos.1, pz - px + pos.0),
        2 => (px + px - pos.0, pos.1, pz + pz - pos.2),
        3 => (px - pz + pos.2, pos.1, px + pz - pos.0),
        _ => pos,
    }
}

impl Built {
    /// The box the template fills.
    fn bounds(&self) -> Option<Bounds> {
        let size = crate::templates::raw(&self.template)?.size;
        let far_x = if self.mirror == 2 { 1 - size.0 } else { size.0 - 1 };
        let far_z = if self.mirror == 1 { 1 - size.2 } else { size.2 - 1 };
        let a = turn_about((0, 0, 0), self.rotation, self.pivot);
        let b = turn_about((far_x, size.1 - 1, far_z), self.rotation, self.pivot);
        let p = self.position;
        Some([p.0 + a.0.min(b.0), p.1, p.2 + a.2.min(b.2), p.0 + a.0.max(b.0), p.1 + size.1 - 1, p.2 + a.2.max(b.2)])
    }

    fn piece(self, kind: Kind) -> Option<Piece> {
        Some(Piece { kind, bounds: self.bounds()?, orientation: self.rotation, lowest_ground: None, quiet_roll: false, pool: None, built: Some(self), shaft: None, hall: None, monument: None, fortress: None })
    }
}

const SHIPWRECKS_BEACHED: [&str; 11] = ["with_mast", "sideways_full", "sideways_fronthalf", "sideways_backhalf", "rightsideup_full", "rightsideup_fronthalf", "rightsideup_backhalf", "with_mast_degraded", "rightsideup_full_degraded", "rightsideup_fronthalf_degraded", "rightsideup_backhalf_degraded"];
const SHIPWRECKS_OCEAN: [&str; 20] = [
    "with_mast",
    "upsidedown_full",
    "upsidedown_fronthalf",
    "upsidedown_backhalf",
    "sideways_full",
    "sideways_fronthalf",
    "sideways_backhalf",
    "rightsideup_full",
    "rightsideup_fronthalf",
    "rightsideup_backhalf",
    "with_mast_degraded",
    "upsidedown_full_degraded",
    "upsidedown_fronthalf_degraded",
    "upsidedown_backhalf_degraded",
    "sideways_full_degraded",
    "sideways_fronthalf_degraded",
    "sideways_backhalf_degraded",
    "rightsideup_full_degraded",
    "rightsideup_fronthalf_degraded",
    "rightsideup_backhalf_degraded",
];

/// A part of an igloo: its template, the pivot it turns about, its offset and how deep it lies.
type IglooPart = (&'static str, (i32, i32), (i32, i32, i32), i32);

/// A structure, laid out.
#[derive(Debug, Default)]
pub struct Start {
    pub name: String,
    /// The step of chunk making its blocks are placed in, and its place among that step's structures.
    pub step: usize,
    pub index: usize,
    pub chunk: (i32, i32),
    pub pieces: Vec<Piece>,
    /// Whether the land is shaped to it (a thin beard of ground under each piece).
    pub shapes_land: bool,
    /// Whether, instead, ground is filled in round its pieces.
    /// How the land is shaped round it: [`BEARD_THIN`], [`BURY`], [`ENCAPSULATE`] or [`BEARD_BOX`].
    pub bury: u8,
}

impl Start {
    /// Whether the box round all its pieces touches a chunk.
    fn box_touches(&self, chunk_x: i32, chunk_z: i32) -> bool {
        // The game counts twelve blocks more round a structure that shapes the land.
        let grow = if self.shapes_land { 12 } else { 0 };
        let (x, z) = (chunk_x * 16 - grow, chunk_z * 16 - grow);
        let low = |i: usize| self.pieces.iter().map(|p| p.bounds[i]).min().unwrap_or(0);
        let high = |i: usize| self.pieces.iter().map(|p| p.bounds[i]).max().unwrap_or(0);
        high(3) >= x && low(0) <= x + 15 + 2 * grow && high(5) >= z && low(2) <= z + 15 + 2 * grow
    }

    fn reaches(&self, chunk_x: i32, chunk_z: i32) -> bool {
        let (x, z) = (chunk_x * 16, chunk_z * 16);
        self.pieces.iter().any(|p| p.bounds[3] >= x && p.bounds[0] <= x + 15 && p.bounds[5] >= z && p.bounds[2] <= z + 15)
    }
}

/// How a structure assembled from pools starts.
#[derive(Clone)]
struct JigsawStart {
    start_pool: String,
    size: i32,
    max_distance: i32,
    expansion_hack: bool,
    project_to_surface: bool,
    /// The heights it may start at (below the surface, for one projected to it).
    start_height: crate::feature::HeightProvider,
    dry: bool,
    /// The connector of the first piece it is set by, if it is set by one.
    start_jigsaw: Option<String>,
    /// Pools that stand for others, picked once for each start.
    aliases: Vec<Alias>,
    /// Room kept free at the bottom and top of the world.
    padding: (i32, i32),
}

/// `PoolAliasBinding`.
#[derive(Debug, Clone)]
enum Alias {
    Direct(String, String),
    Random(String, Vec<(String, i32)>),
    Group(Vec<(Vec<Alias>, i32)>),
}

impl Alias {
    fn parse(v: &Value) -> Option<Self> {
        let name = |v: &Value| v.as_str().map(|s| bare(s).to_owned());
        Some(match bare(v["type"].as_str()?) {
            "direct" => Self::Direct(name(&v["alias"])?, name(&v["target"])?),
            "random" => Self::Random(name(&v["alias"])?, v["targets"].as_array()?.iter().filter_map(|t| Some((name(&t["data"])?, t["weight"].as_i64().unwrap_or(1) as i32))).collect()),
            "random_group" => Self::Group(v["groups"].as_array()?.iter().filter_map(|g| Some((g["data"].as_array()?.iter().filter_map(Self::parse).collect(), g["weight"].as_i64().unwrap_or(1) as i32))).collect()),
            _ => return None,
        })
    }

    /// `forEachResolved`.
    fn resolve(&self, random: &mut LegacyRandom, out: &mut HashMap<String, String>) {
        fn pick<'a, T>(list: &'a [(T, i32)], random: &mut LegacyRandom) -> Option<&'a T> {
            let total: i32 = list.iter().map(|e| e.1).sum();
            if total <= 0 {
                return None;
            }
            let mut roll = random.next_int_bounded(total);
            list.iter().find(|e| {
                if roll < e.1 {
                    true
                } else {
                    roll -= e.1;
                    false
                }
            }).map(|e| &e.0)
        }
        match self {
            Self::Direct(alias, target) => {
                out.entry(alias.clone()).or_insert_with(|| target.clone());
            }
            Self::Random(alias, targets) => {
                if let Some(target) = pick(targets, random) {
                    out.entry(alias.clone()).or_insert_with(|| target.clone());
                }
            }
            Self::Group(groups) => {
                if let Some(group) = pick(groups, random) {
                    for binding in group {
                        binding.resolve(random, out);
                    }
                }
            }
        }
    }
}

struct Definition {
    name: String,
    /// A shipwreck washed up on land rather than sunk.
    beached: bool,
    /// For ocean ruins: of warm seas (sandstone) or cold (stone brick), and how often they are large and clustered.
    warm: bool,
    large_probability: f32,
    cluster_probability: f32,
    /// For mineshafts: of the badlands kind.
    mesa: bool,
    /// For ruined portals: the ways they can come out.
    setups: Vec<PortalSetup>,
    shapes_land: bool,
    /// The land is filled in round its pieces (strongholds), rather than shaped to meet them.
    bury: u8,
    jigsaw: Option<JigsawStart>,
    kind: Option<Kind>,
    step: usize,
    index: usize,
    biomes: HashSet<u16>,
}

struct Set {
    name: String,
    /// No structure within this many chunks of a place of another set (by its place in the list).
    exclusion: Option<(usize, i32)>,
    /// The older way of leaving places out, which pillager outposts keep.
    /// 1: the old way pillager outposts keep; 3: the old way mineshafts keep; 0 the usual one.
    reduction: u8,
    spacing: i32,
    separation: i32,
    salt: i32,
    triangular: bool,
    frequency: f32,
    /// Where in its chunk a structure of the set is said to be (`locate_offset`), from the chunk's corner.
    locate: (i32, i32),
    /// The structures of the set and their weights.
    entries: Vec<(usize, i32)>,
}

impl Set {
    /// The one chunk of a grid cell the set may put a structure in.
    fn chunk_of_cell(&self, seed: i64, cell_x: i32, cell_z: i32) -> (i32, i32) {
        let mut random = LegacyRandom::new(i64::from(cell_x).wrapping_mul(341_873_128_712).wrapping_add(i64::from(cell_z).wrapping_mul(132_897_987_541)).wrapping_add(seed).wrapping_add(i64::from(self.salt)));
        let limit = self.spacing - self.separation;
        let mut spread = || if self.triangular { (random.next_int_bounded(limit) + random.next_int_bounded(limit)) / 2 } else { random.next_int_bounded(limit) };
        let (dx, dz) = (spread(), spread());
        (cell_x * self.spacing + dx, cell_z * self.spacing + dz)
    }

    /// Some sets leave out a share of their places.
    fn kept(&self, seed: i64, chunk_x: i32, chunk_z: i32) -> bool {
        if self.frequency >= 1.0 {
            return true;
        }
        if self.reduction == 2 {
            // `legacyArbitrarySaltProbabilityReducer`: one fixed salt, whatever the set's.
            let seed = i64::from(chunk_x).wrapping_mul(341_873_128_712).wrapping_add(i64::from(chunk_z).wrapping_mul(132_897_987_541)).wrapping_add(seed).wrapping_add(10_387_320);
            return LegacyRandom::new(seed).next_float() < self.frequency;
        }
        if self.reduction == 3 {
            return large_feature_random(seed, chunk_x, chunk_z).next_double() < f64::from(self.frequency);
        }
        if self.reduction == 1 {
            let (cx, cz) = (chunk_x >> 4, chunk_z >> 4);
            let mut random = LegacyRandom::new(i64::from(cx ^ (cz << 4)) ^ seed);
            random.next_int();
            return random.next_int_bounded((1.0 / self.frequency) as i32) == 0;
        }
        let mut random = LegacyRandom::new(i64::from(self.salt).wrapping_mul(341_873_128_712).wrapping_add(i64::from(chunk_x).wrapping_mul(132_897_987_541)).wrapping_add(seed).wrapping_add(i64::from(chunk_z)));
        random.next_float() < self.frequency
    }
}

const STEPS: [&str; 11] = ["raw_generation", "lakes", "local_modifications", "underground_structures", "surface_structures", "strongholds", "underground_ores", "underground_decoration", "fluid_springs", "vegetal_decoration", "top_layer_modification"];

fn bare(name: &str) -> &str {
    name.strip_prefix("minecraft:").unwrap_or(name)
}

pub struct Structures {
    seed: i64,
    sea_level: i32,
    definitions: Vec<Definition>,
    sets: Vec<Set>,
    pools: HashMap<String, crate::jigsaw::Pool>,
    /// Structures placed in rings round the middle of the world (strongholds).
    rings: Option<Rings>,
    /// The biomes an ocean monument must have all round it.
    monument_surroundings: HashSet<u16>,
    /// The structures starting in a chunk, once worked out.
    starts: Mutex<HashMap<(i32, i32), Starts>>,
    /// The start of one set in a chunk (by the set's place in the list), once worked out:
    /// shaping the land asks only for the sets that shape it, never for the others (a
    /// shipwreck, whose height comes from the shaped land, would else ask for itself).
    set_starts: Mutex<HashMap<SetChunk, Option<Arc<Start>>>>,
}

/// There is no structure or pool of that name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Unknown;

/// The structures starting in one chunk.
pub type Starts = Arc<Vec<Arc<Start>>>;

/// A set (by its place in the list) and a chunk.
type SetChunk = (usize, i32, i32);

/// How many chunks away a structure's pieces may reach.
const REACH: i32 = 8;
const KEPT_STARTS: usize = 4096;

impl Structures {
    /// Whether a set may put a structure in a chunk: it is the chunk of its
    /// grid cell, it was not left out, and it is not too near another set's places.
    fn is_place(&self, set: &Set, chunk_x: i32, chunk_z: i32) -> bool {
        if set.chunk_of_cell(self.seed, chunk_x.div_euclid(set.spacing), chunk_z.div_euclid(set.spacing)) != (chunk_x, chunk_z) || !set.kept(self.seed, chunk_x, chunk_z) {
            return false;
        }
        match set.exclusion {
            None => true,
            Some((other, count)) => {
                let other = &self.sets[other];
                !(chunk_x - count..=chunk_x + count).any(|x| (chunk_z - count..=chunk_z + count).any(|z| other.chunk_of_cell(self.seed, x.div_euclid(other.spacing), z.div_euclid(other.spacing)) == (x, z) && other.kept(self.seed, x, z)))
            }
        }
    }

    /// `biomes` are the biome names in the order of the biome table.
    pub fn new(data: &Data, seed: i64, biomes: &[String], layers: (i32, i32), sea_level: i32) -> Self {
        // The game keeps structures in the order of their names; a structure's
        // place among those of its step seeds the random its blocks are placed with.
        let mut names: Vec<&String> = data.structures().keys().collect();
        names.sort();
        let pools = crate::jigsaw::pools(data);
        let mut counts = [0usize; STEPS.len()];
        let definitions: Vec<Definition> = names
            .iter()
            .map(|name| {
                let def = &data.structures()[*name];
                let step = STEPS.iter().position(|s| Some(*s) == def["step"].as_str()).unwrap_or(4);
                let index = counts[step];
                counts[step] += 1;
                let allowed: HashSet<&str> = data.structure_biomes(name).and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).map(bare).collect();
                let start_pool = bare(def["start_pool"].as_str().unwrap_or("")).to_owned();
                // Assemblies whose pools are in the data, starting at a height Titan understands.
                let start_height = crate::feature::within(layers, sea_level, || crate::feature::HeightProvider::parse(&def["start_height"]));
                let jigsaw = start_height.filter(|_| def["type"].as_str().map(bare) == Some("jigsaw") && pools.contains_key(&start_pool)).map(|start_height| JigsawStart {
                    start_pool,
                    size: def["size"].as_i64().unwrap_or(0) as i32,
                    max_distance: def["max_distance_from_center"].as_i64().unwrap_or(80) as i32,
                    expansion_hack: def["use_expansion_hack"].as_bool().unwrap_or(false),
                    project_to_surface: def.get("project_start_to_heightmap").is_some(),
                    start_height,
                    start_jigsaw: def.get("start_jigsaw_name").and_then(Value::as_str).map(str::to_owned),
                    aliases: def.get("pool_aliases").and_then(Value::as_array).into_iter().flatten().filter_map(Alias::parse).collect(),
                    dry: def.get("liquid_settings").is_some_and(|v| v == "ignore_waterlogging"),
                    padding: match def.get("dimension_padding") {
                        Some(Value::Object(m)) => (m.get("bottom").and_then(Value::as_i64).unwrap_or(0) as i32, m.get("top").and_then(Value::as_i64).unwrap_or(0) as i32),
                        Some(v) => (v.as_i64().unwrap_or(0) as i32, v.as_i64().unwrap_or(0) as i32),
                        None => (0, 0),
                    },
                });
                let kind = match bare(def["type"].as_str().unwrap_or("")) {
                    "jigsaw" if jigsaw.is_some() => Some(Kind::Jigsaw),
                    "igloo" => Some(Kind::Igloo),
                    "shipwreck" => Some(Kind::Shipwreck),
                    "ocean_ruin" => Some(Kind::OceanRuin),
                    "swamp_hut" => Some(Kind::SwampHut),
                    "desert_pyramid" => Some(Kind::DesertPyramid),
                    "jungle_temple" => Some(Kind::JungleTemple),
                    "ruined_portal" => Some(Kind::RuinedPortal),
                    "mineshaft" => Some(Kind::Mineshaft),
                    "stronghold" => Some(Kind::Stronghold),
                    "ocean_monument" => Some(Kind::Monument),
                    "woodland_mansion" => Some(Kind::Mansion),
                    "buried_treasure" => Some(Kind::BuriedTreasure),
                    "fortress" => Some(Kind::Fortress),
                    "nether_fossil" => Some(Kind::NetherFossil),
                    "end_city" => Some(Kind::EndCity),
                    _ => None,
                };
                let setups = def["setups"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|setup| PortalSetup {
                        placement: match setup["placement"].as_str().unwrap_or("") {
                            "partly_buried" => PortalPlacement::PartlyBuried,
                            "on_ocean_floor" => PortalPlacement::OnOceanFloor,
                            "in_mountain" => PortalPlacement::InMountain,
                            "underground" => PortalPlacement::Underground,
                            "in_nether" => PortalPlacement::InNether,
                            _ => PortalPlacement::OnLand,
                        },
                        air_pocket: setup["air_pocket_probability"].as_f64().unwrap_or(0.0) as f32,
                        mossiness: setup["mossiness"].as_f64().unwrap_or(0.0) as f32,
                        overgrown: setup["overgrown"].as_bool().unwrap_or(false),
                        vines: setup["vines"].as_bool().unwrap_or(false),
                        can_be_cold: setup["can_be_cold"].as_bool().unwrap_or(false),
                        blackstone: setup["replace_with_blackstone"].as_bool().unwrap_or(false),
                        weight: setup["weight"].as_f64().unwrap_or(1.0) as f32,
                    })
                    .collect();
                Definition { setups, mesa: def.get("mineshaft_type").is_some_and(|t| t == "mesa"), name: bare(name).to_owned(), warm: def.get("biome_temp").is_some_and(|t| t == "warm"), large_probability: def.get("large_probability").and_then(Value::as_f64).unwrap_or(0.0) as f32, cluster_probability: def.get("cluster_probability").and_then(Value::as_f64).unwrap_or(0.0) as f32, beached: def.get("is_beached").and_then(Value::as_bool).unwrap_or(false), shapes_land: def.get("terrain_adaptation").and_then(Value::as_str).is_some_and(|t| t != "none"), bury: match def.get("terrain_adaptation").and_then(Value::as_str) {
                    Some("bury") => BURY,
                    Some("encapsulate") => ENCAPSULATE,
                    Some("beard_box") => BEARD_BOX,
                    _ => BEARD_THIN,
                }, jigsaw, kind, step, index, biomes: biomes.iter().enumerate().filter(|(_, b)| allowed.contains(bare(b))).map(|(i, _)| i as u16).collect() }
            })
            .collect();
        for d in definitions.iter().filter(|d| d.kind.is_none() && crate::packs::has("structure", &d.name)) {
            crate::packs::fault(format!("the structure {} is of a kind, or has a part, that is not known", d.name));
        }
        let mut set_names: Vec<&String> = data.structure_sets().keys().collect();
        set_names.sort();
        let sets = set_names
            .iter()
            .filter_map(|name| {
                let set = &data.structure_sets()[*name];
                let placement = &set["placement"];
                // Sets placed in rings come later.
                let method = placement.get("frequency_reduction_method").and_then(Value::as_str).unwrap_or("default");
                if bare(placement["type"].as_str()?) != "random_spread" || !matches!(method, "default" | "legacy_type_1" | "legacy_type_2" | "legacy_type_3") {
                    return None;
                }
                let entries: Vec<(usize, i32)> = set["structures"].as_array()?.iter().map(|e| Some((definitions.iter().position(|d| Some(d.name.as_str()) == e["structure"].as_str().map(bare))?, e["weight"].as_i64()? as i32))).collect::<Option<_>>()?;
                // Nothing to do for a set none of whose structures can be made yet, or can
                // stand in this world's biomes (the nether's in the overworld, and the other way).
                entries.iter().any(|(d, _)| definitions[*d].kind.is_some() && !definitions[*d].biomes.is_empty()).then_some(Set {
                    name: bare(name).to_owned(),
                    exclusion: placement.get("exclusion_zone").and_then(|zone| Some((usize::MAX, zone["chunk_count"].as_i64()? as i32))),
                    reduction: match method {
                        "legacy_type_1" => 1,
                        "legacy_type_2" => 2,
                        "legacy_type_3" => 3,
                        _ => 0,
                    },
                    spacing: placement["spacing"].as_i64().filter(|n| (1..=4096).contains(n))? as i32,
                    separation: placement["separation"].as_i64().filter(|n| *n >= 0 && Some(*n) < placement["spacing"].as_i64())? as i32,
                    salt: placement["salt"].as_i64()? as i32,
                    triangular: placement.get("spread_type").is_some_and(|t| t == "triangular"),
                    frequency: placement.get("frequency").and_then(Value::as_f64).unwrap_or(1.0) as f32,
                    locate: placement.get("locate_offset").and_then(Value::as_array).map_or((0, 0), |o| (o.first().and_then(Value::as_i64).unwrap_or(0) as i32, o.get(2).and_then(Value::as_i64).unwrap_or(0) as i32)),
                    entries,
                })
            })
            .collect::<Vec<Set>>();
        // A set kept away from another names it; find each by name. (One whose other set is not made is left out.)
        let names: Vec<String> = sets.iter().map(|s| s.name.clone()).collect();
        let mut sets = sets;
        sets.retain_mut(|set| match set.exclusion {
            None => true,
            Some((_, count)) => {
                let other = data.structure_sets().iter().find(|(n, _)| bare(n) == set.name).and_then(|(_, def)| def["placement"]["exclusion_zone"]["other_set"].as_str()).map(bare);
                match other.and_then(|o| names.iter().position(|n| n == o)) {
                    Some(index) => {
                        set.exclusion = Some((index, count));
                        true
                    }
                    None => false,
                }
            }
        });
        // Leaving sets out moved the places the others were found at; find them again.
        let names: Vec<String> = sets.iter().map(|s| s.name.clone()).collect();
        for set in &mut sets {
            if let Some((_, count)) = set.exclusion {
                let other = data.structure_sets().iter().find(|(n, _)| bare(n) == set.name).and_then(|(_, def)| def["placement"]["exclusion_zone"]["other_set"].as_str()).map(bare).and_then(|o| names.iter().position(|n| n == o));
                set.exclusion = other.map(|o| (o, count));
            }
        }
        let rings = Rings::new(data, seed, &definitions, biomes);
        let around: HashSet<&str> = data.structure_biomes("minecraft:tag/required_ocean_monument_surrounding").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).map(bare).collect();
        let monument_surroundings = biomes.iter().enumerate().filter(|(_, b)| around.contains(bare(b))).map(|(i, _)| i as u16).collect();
        Self { seed, sea_level, definitions, sets, pools, rings, monument_surroundings, starts: Mutex::new(HashMap::new()), set_starts: Mutex::new(HashMap::new()) }
    }

    /// The structures of a flat world (`ChunkGeneratorStructureState.createForFlat`): only those
    /// of the sets named, if any are, and the rings laid out alike whatever the seed.
    pub fn of_flat(mut self, data: &Data, biomes: &[String], only: Option<&[String]>) -> Self {
        let wanted = |name: &str| only.is_none_or(|o| o.iter().any(|n| bare(n) == bare(name)));
        self.rings = Rings::new(data, 0, &self.definitions, biomes).filter(|r| wanted(&r.set));
        for set in self.sets.iter_mut().filter(|s| !wanted(&s.name)) {
            // (The set itself stays: another may have to keep away from its places.)
            set.entries.clear();
        }
        self
    }

    /// None at all, though each is still known by name.
    pub fn leave_out(&mut self) {
        self.rings = None;
        self.sets.iter_mut().for_each(|s| s.entries.clear());
    }

    /// The structures with a piece in a chunk.
    pub fn reaching(&self, chunk_x: i32, chunk_z: i32, land: &dyn Land) -> Vec<Arc<Start>> {
        // Every start whose box covers the chunk, from the chunks round it west to east, north to south in each.
        let mut near = Vec::new();
        for set in &self.sets {
            for cell_x in (chunk_x - REACH).div_euclid(set.spacing)..=(chunk_x + REACH).div_euclid(set.spacing) {
                for cell_z in (chunk_z - REACH).div_euclid(set.spacing)..=(chunk_z + REACH).div_euclid(set.spacing) {
                    let (x, z) = set.chunk_of_cell(self.seed, cell_x, cell_z);
                    if (x - chunk_x).abs() > REACH || (z - chunk_z).abs() > REACH || !set.kept(self.seed, x, z) {
                        continue;
                    }
                    near.extend(self.starting_in(x, z, land).iter().filter(|s| s.box_touches(chunk_x, chunk_z)).cloned());
                }
            }
        }
        for (x, z) in self.ring_places_near(chunk_x, chunk_z, land) {
            near.extend(self.starting_in(x, z, land).iter().filter(|s| s.box_touches(chunk_x, chunk_z)).cloned());
        }
        near.sort_by_key(|s| (s.step, s.index, s.chunk));
        near.dedup_by(|a, b| Arc::ptr_eq(a, b));
        // The game keeps the starts of each kind of structure in a hash set of
        // their chunks and places them in the order that set is walked in.
        let mut found = Vec::new();
        for group in near.chunk_by(|a, b| (a.step, a.index) == (b.step, b.index)) {
            let keys: Vec<i64> = group.iter().map(|s| chunk_key(s.chunk.0, s.chunk.1)).collect();
            for key in hash_set_order(&keys) {
                found.extend(group.iter().filter(|s| chunk_key(s.chunk.0, s.chunk.1) == key && s.reaches(chunk_x, chunk_z)).cloned());
            }
        }
        found
    }

    /// How the structures near a chunk shape the land in it, if any does.
    pub fn beard(&self, chunk_x: i32, chunk_z: i32, land: &dyn Land) -> Option<Beard> {
        let (min_x, min_z) = (chunk_x * 16, chunk_z * 16);
        let mut beard = Beard { rigid: Vec::new(), junctions: Vec::new(), affected: [i32::MAX, i32::MAX, i32::MAX, i32::MIN, i32::MIN, i32::MIN] };
        for (index, set) in self.sets.iter().enumerate() {
            if !set.entries.iter().any(|(d, _)| self.definitions[*d].shapes_land) {
                continue;
            }
            for cell_x in (chunk_x - REACH).div_euclid(set.spacing)..=(chunk_x + REACH).div_euclid(set.spacing) {
                for cell_z in (chunk_z - REACH).div_euclid(set.spacing)..=(chunk_z + REACH).div_euclid(set.spacing) {
                    let (x, z) = set.chunk_of_cell(self.seed, cell_x, cell_z);
                    if (x - chunk_x).abs() > REACH || (z - chunk_z).abs() > REACH || !set.kept(self.seed, x, z) {
                        continue;
                    }
                    // This set's start only: another set's in the same chunk may need the shaped land itself.
                    if let Some(start) = self.set_start(index, x, z, land).filter(|s| s.shapes_land && s.box_touches(chunk_x, chunk_z)) {
                        beard.add(&start, min_x, min_z);
                    }
                }
            }
        }
        for (x, z) in self.ring_places_near(chunk_x, chunk_z, land) {
            for start in self.starting_in(x, z, land).iter().filter(|s| s.shapes_land && s.box_touches(chunk_x, chunk_z)) {
                beard.add(start, min_x, min_z);
            }
        }
        if beard.affected[0] == i32::MAX {
            return None;
        }
        for i in 0..3 {
            beard.affected[i] -= 24;
            beard.affected[i + 3] += 24;
        }
        Some(beard)
    }

    /// The guess and the place of one of the ring structures (strongholds), for checking.
    #[cfg(test)]
    pub(crate) fn ring_place(&self, index: usize, land: &dyn Land) -> Option<((i32, i32), (i32, i32))> {
        let rings = self.rings.as_ref()?;
        Some((rings.guesses.get(index)?.0, rings.place(index, land)))
    }

    /// The ring structure (stronghold) nearest a chunk, as the chunk it starts in.
    pub fn nearest_ring_place(&self, chunk_x: i32, chunk_z: i32, land: &dyn Land) -> Option<(i32, i32)> {
        let rings = self.rings.as_ref()?;
        let far = |p: (i32, i32)| i64::from(p.0 - chunk_x).pow(2) + i64::from(p.1 - chunk_z).pow(2);
        // A place moves at most seven chunks from its guess: the three nearest guesses settle it.
        let mut order: Vec<usize> = (0..rings.guesses.len()).collect();
        order.sort_by_key(|&i| far(rings.guesses[i].0));
        order.into_iter().take(3).map(|i| rings.place(i, land)).min_by_key(|&p| far(p))
    }

    /// The places of ring structures (strongholds) within reach of a chunk.
    fn ring_places_near(&self, chunk_x: i32, chunk_z: i32, land: &dyn Land) -> Vec<(i32, i32)> {
        let Some(rings) = &self.rings else { return Vec::new() };
        // A place is searched for at most seven chunks from its first guess.
        (0..rings.guesses.len())
            .filter(|&i| {
                let (x, z) = rings.guesses[i].0;
                (x - chunk_x).abs() <= REACH + 8 && (z - chunk_z).abs() <= REACH + 8
            })
            .map(|i| rings.place(i, land))
            .filter(|(x, z)| (x - chunk_x).abs() <= REACH && (z - chunk_z).abs() <= REACH)
            .collect()
    }

    /// Whether the land has a biome a structure goes in.
    fn can_be(&self, name: &str) -> bool {
        self.definitions.iter().any(|d| d.name == name && !d.biomes.is_empty())
    }

    /// The nearest structure by a name (`village` finds any village,
    /// `village_desert` only those, `stronghold` the nearest stronghold), as the
    /// chunk it starts in: looked for in rings of its grid outward, no further
    /// than `most_chunks` away.
    pub fn nearest(&self, name: &str, chunk_x: i32, chunk_z: i32, most_chunks: i32, land: &dyn Land) -> Option<(i32, i32)> {
        // (One whose biomes this land has none of is not looked for at all.)
        let matches = |structure: &str| (structure == name || structure.strip_prefix(name).is_some_and(|rest| rest.starts_with('_'))) && self.can_be(structure);
        if name == "stronghold" {
            return self.nearest_ring_place(chunk_x, chunk_z, land);
        }
        let far = |p: (i32, i32)| i64::from(p.0 - chunk_x).pow(2) + i64::from(p.1 - chunk_z).pow(2);
        let mut best: Option<(i32, i32)> = None;
        for set in self.sets.iter().filter(|s| s.entries.iter().any(|(d, _)| matches(&self.definitions[*d].name))) {
            let (cell_x, cell_z) = (chunk_x.div_euclid(set.spacing), chunk_z.div_euclid(set.spacing));
            let rings = most_chunks / set.spacing.max(1) + 1;
            for ring in 0..=rings {
                // Anything in a further ring is at least this far: stop once one this near is found.
                let nearest_possible = i64::from((ring - 1).max(0) * set.spacing).pow(2);
                if best.is_some_and(|b| far(b) <= nearest_possible) {
                    break;
                }
                for dx in -ring..=ring {
                    for dz in -ring..=ring {
                        if dx.abs() != ring && dz.abs() != ring {
                            continue;
                        }
                        let (x, z) = set.chunk_of_cell(self.seed, cell_x + dx, cell_z + dz);
                        if !set.kept(self.seed, x, z) || best.is_some_and(|b| far(b) <= far((x, z))) {
                            continue;
                        }
                        if self.starting_in(x, z, land).iter().any(|s| matches(&s.name)) {
                            best = Some((x, z));
                        }
                    }
                }
            }
        }
        best.filter(|b| far(*b) <= i64::from(most_chunks).pow(2) * 2)
    }

    /// Where an explorer map leads (`ChunkGenerator.findNearestMapStructure`): ring by ring of
    /// each grid that places one of `names`, out to `rings` cells, the first start in the ring
    /// that is not `taken` (on a map already); of those a ring finds in different grids, the
    /// nearest to block `(x, z)`. The chunk it starts in, and the block the game says it is at
    /// (the chunk's corner, moved by the set's `locate_offset`).
    pub fn nearest_for_map(&self, names: &[&str], x: i32, z: i32, rings: i32, taken: &dyn Fn((i32, i32)) -> bool, land: &dyn Land) -> Option<((i32, i32), (i32, i32))> {
        let (chunk_x, chunk_z) = (x >> 4, z >> 4);
        let sets: Vec<&Set> = self.sets.iter().filter(|s| s.entries.iter().any(|(d, _)| names.contains(&self.definitions[*d].name.as_str()) && !self.definitions[*d].biomes.is_empty())).collect();
        let far = |p: (i32, i32)| i64::from(p.0 - x).pow(2) + i64::from(p.1 - z).pow(2);
        for ring in 0..=rings {
            let mut best: Option<((i32, i32), (i32, i32))> = None;
            for set in &sets {
                let (cell_x, cell_z) = (chunk_x.div_euclid(set.spacing), chunk_z.div_euclid(set.spacing));
                let first = (-ring..=ring).flat_map(|dx| (-ring..=ring).map(move |dz| (dx, dz))).filter(|(dx, dz)| dx.abs() == ring || dz.abs() == ring).find_map(|(dx, dz)| {
                    let (x, z) = set.chunk_of_cell(self.seed, cell_x + dx, cell_z + dz);
                    let starts = set.kept(self.seed, x, z) && !taken((x, z)) && self.starting_in(x, z, land).iter().any(|s| names.contains(&s.name.as_str()));
                    starts.then_some((x, z))
                });
                if let Some(found) = first {
                    let at = (found.0 * 16 + set.locate.0, found.1 * 16 + set.locate.1);
                    if best.is_none_or(|b| far(at) < far(b.1)) {
                        best = Some((found, at));
                    }
                }
            }
            if best.is_some() {
                return best;
            }
        }
        None
    }

    /// The structures that start in a chunk.
    pub fn starting_in(&self, chunk_x: i32, chunk_z: i32, land: &dyn Land) -> Starts {
        if let Some(known) = self.starts.lock().unwrap_or_else(|e| e.into_inner()).get(&(chunk_x, chunk_z)) {
            return known.clone();
        }
        let mut starts = Vec::new();
        for index in 0..self.sets.len() {
            starts.extend(self.set_start(index, chunk_x, chunk_z, land));
        }
        if let Some(rings) = &self.rings {
            if self.ring_places_near(chunk_x, chunk_z, land).contains(&(chunk_x, chunk_z)) {
                starts.extend(self.start(&self.definitions[rings.definition], chunk_x, chunk_z, land).map(Arc::new));
            }
        }
        let made = Arc::new(starts);
        let mut cache = self.starts.lock().unwrap_or_else(|e| e.into_inner());
        if cache.len() >= KEPT_STARTS {
            cache.clear();
        }
        cache.insert((chunk_x, chunk_z), made.clone());
        made
    }

    /// A structure starting in a chunk whatever the biome (`/place structure`). `Err` if there
    /// is none of that name, `Ok(None)` if it cannot stand there.
    pub fn start_anyway(&self, name: &str, chunk_x: i32, chunk_z: i32, land: &dyn Land) -> Result<Option<Arc<Start>>, Unknown> {
        let found = self.definitions.iter().find(|d| d.name == name).ok_or(Unknown)?;
        let anywhere = Definition { biomes: (0..=1024).collect(), name: found.name.clone(), setups: found.setups.clone(), jigsaw: found.jigsaw.clone(), ..*found };
        Ok(self.start(&anywhere, chunk_x, chunk_z, land).map(Arc::new))
    }

    /// The names of the structures there are.
    pub fn names(&self) -> Vec<&str> {
        self.definitions.iter().map(|d| d.name.as_str()).collect()
    }

    /// Pieces assembled from a pool at a spot (`/place jigsaw`): the one with the
    /// connector `target` first, set there.
    pub fn assembled(&self, pool: &str, target: &str, depth: i32, at: (i32, i32, i32), seed: i64, land: &dyn Land) -> Result<Option<Arc<Start>>, Unknown> {
        if !self.pools.contains_key(bare(pool)) {
            return Err(Unknown);
        }
        let aliases = HashMap::new();
        let settings = crate::jigsaw::Settings { pools: &self.pools, start_pool: pool, max_depth: depth, max_distance: 128, expansion_hack: false, project_to_surface: false, aliases: &aliases, start_jigsaw: Some(target), padding: (0, 0), dry: false };
        let made = crate::jigsaw::assemble(&settings, at, &mut LegacyRandom::new(seed), land, &|_, _, _| true);
        Ok(made.map(|(placed, _)| Arc::new(Self::of_pieces(placed, at))))
    }

    fn of_pieces(placed: Vec<crate::jigsaw::Placed>, at: (i32, i32, i32)) -> Start {
        let pieces = placed.into_iter().map(|p| Piece { kind: Kind::Jigsaw, bounds: p.bounds, orientation: p.rotation, lowest_ground: None, quiet_roll: false, built: None, pool: Some(Arc::new(p)), shaft: None, hall: None, monument: None, fortress: None }).collect();
        Start { chunk: (at.0 >> 4, at.2 >> 4), pieces, index: 0, step: 4, name: String::new(), ..Default::default() }
    }

    /// The start of the set at `index` in a chunk, if the set places one there (kept once worked out).
    fn set_start(&self, index: usize, chunk_x: i32, chunk_z: i32, land: &dyn Land) -> Option<Arc<Start>> {
        if let Some(known) = self.set_starts.lock().unwrap_or_else(|e| e.into_inner()).get(&(index, chunk_x, chunk_z)) {
            return known.clone();
        }
        let set = &self.sets[index];
        let made = if self.is_place(set, chunk_x, chunk_z) { self.start_of_set(set, chunk_x, chunk_z, land).map(Arc::new) } else { None };
        let mut cache = self.set_starts.lock().unwrap_or_else(|e| e.into_inner());
        if cache.len() >= KEPT_STARTS * 4 {
            cache.clear();
        }
        cache.insert((index, chunk_x, chunk_z), made.clone());
        made
    }

    /// `StructureSet.tryGenerateStartInChunk`: one of the set's structures, by weight, trying the others if it will not go here.
    fn start_of_set(&self, set: &Set, chunk_x: i32, chunk_z: i32, land: &dyn Land) -> Option<Start> {
        if let [(only, _)] = set.entries.as_slice() {
            return self.start(&self.definitions[*only], chunk_x, chunk_z, land);
        }
        let mut options = set.entries.clone();
        let mut random = large_feature_random(self.seed, chunk_x, chunk_z);
        // (`options` is empty for a set a flat world has no use for.)
        let mut total: i32 = options.iter().map(|o| o.1).sum();
        while !options.is_empty() {
            let mut choice = random.next_int_bounded(total);
            let mut index = 0;
            for option in &options {
                choice -= option.1;
                if choice < 0 {
                    break;
                }
                index += 1;
            }
            let (definition, weight) = options[index.min(options.len() - 1)];
            // A kind that cannot be made yet might have taken the place; leave it empty rather than guess.
            self.definitions[definition].kind?;
            if let Some(start) = self.start(&self.definitions[definition], chunk_x, chunk_z, land) {
                return Some(start);
            }
            options.remove(index.min(options.len() - 1));
            total -= weight;
        }
        None
    }

    fn start(&self, definition: &Definition, chunk_x: i32, chunk_z: i32, land: &dyn Land) -> Option<Start> {
        let mut random = large_feature_random(self.seed, chunk_x, chunk_z);
        let (min_x, min_z) = (chunk_x * 16, chunk_z * 16);
        let pieces = match definition.kind? {
            Kind::Jigsaw => {
                let start = definition.jigsaw.as_ref()?;
                // `JigsawStructure.findGenerationPoint`: the height first, then the pools' aliases for this start.
                let height = start.start_height.sample(&mut random);
                let mut aliases = HashMap::new();
                if !start.aliases.is_empty() {
                    let mut roll = LegacyRandom::new(self.seed).fork_positional().at(min_x, height, min_z);
                    for binding in &start.aliases {
                        binding.resolve(&mut roll, &mut aliases);
                    }
                }
                let settings = crate::jigsaw::Settings { pools: &self.pools, start_pool: &start.start_pool, max_depth: start.size, max_distance: start.max_distance, expansion_hack: start.expansion_hack, project_to_surface: start.project_to_surface, aliases: &aliases, start_jigsaw: start.start_jigsaw.as_deref(), padding: start.padding, dry: start.dry };
                let biome_ok = |x: i32, y: i32, z: i32| definition.biomes.contains(&land.biome(x, y, z));
                let (placed, judged_at) = crate::jigsaw::assemble(&settings, (min_x, height, min_z), &mut random, land, &biome_ok)?;
                if !biome_ok(judged_at.0, judged_at.1, judged_at.2) {
                    return None;
                }
                placed.into_iter().map(|p| Piece { kind: Kind::Jigsaw, bounds: p.bounds, orientation: p.rotation, lowest_ground: None, quiet_roll: false, built: None, pool: Some(Arc::new(p)), shaft: None, hall: None, monument: None, fortress: None }).collect()
            }
            Kind::Igloo => {
                let (x, z) = (min_x + 8, min_z + 8);
                if !definition.biomes.contains(&land.biome(x, land.top_y(x, z), z)) {
                    return None;
                }
                let rotation = random.next_int_bounded(4) as u8;
                // Half of them have a ladder down to a room far below. Each part: template, pivot, offset, depth.
                let mut parts: Vec<IglooPart> = Vec::new();
                if random.next_double() < 0.5 {
                    let depth = random.next_int_bounded(8) + 4;
                    parts.push(("igloo/bottom", (3, 7), (0, -3, -2), depth * 3));
                    for i in 0..depth - 1 {
                        parts.push(("igloo/middle", (1, 1), (2, -3, 4), i * 3));
                    }
                }
                parts.push(("igloo/top", (3, 5), (0, 0, 0), 0));
                let mut pieces = Vec::new();
                for (template, pivot, offset, depth) in parts {
                    let mut position = (min_x + offset.0, 90 + offset.1 - depth, min_z + offset.2);
                    // Set by the height of the ground at the igloo's door.
                    let door = turn_about((3 - offset.0, 0, -offset.2), rotation, pivot);
                    let (door_x, door_z) = (position.0 + door.0, position.2 + door.2);
                    let height = land.heights(door_x >> 4, door_z >> 4)[((door_z & 15) * 16 + (door_x & 15)) as usize];
                    position.1 += height - 90 - 1;
                    pieces.push(Built { template: template.to_owned(), position, rotation, pivot, keep_air: true, waterlog: false, integrity: None, hides_in: None, large: false, mirror: 0, portal: None }.piece(Kind::Igloo)?);
                }
                pieces
            }
            Kind::Shipwreck => {
                let (x, z) = (min_x + 8, min_z + 8);
                let y = if definition.beached { land.top_y(x, z) } else { land.floor_y(x, z) };
                if !definition.biomes.contains(&land.biome(x, y, z)) {
                    return None;
                }
                let rotation = random.next_int_bounded(4) as u8;
                let list: &[&str] = if definition.beached { &SHIPWRECKS_BEACHED } else { &SHIPWRECKS_OCEAN };
                let template = format!("shipwreck/{}", list[random.next_int_bounded(list.len() as i32) as usize]);
                let size = crate::templates::raw(&template)?.size;
                // Its height comes from the ground under the template's own footprint.
                let (mut total, mut lowest) = (0i32, i32::MAX);
                let mut chunks: HashMap<(i32, i32), [i32; 256]> = HashMap::new();
                for bx in min_x..min_x + size.0 {
                    for bz in min_z..min_z + size.2 {
                        let heights = chunks.entry((bx >> 4, bz >> 4)).or_insert_with(|| if definition.beached { land.heights(bx >> 4, bz >> 4) } else { land.floor_heights(bx >> 4, bz >> 4) });
                        let height = heights[((bz & 15) * 16 + (bx & 15)) as usize];
                        total += height;
                        lowest = lowest.min(height);
                    }
                }
                let y = if definition.beached { 90 } else { total / (size.0 * size.2).max(1) };
                let mut piece = Built { template, position: (min_x, y, min_z), rotation, pivot: (4, 15), keep_air: false, waterlog: true, integrity: None, hides_in: None, large: false, mirror: 0, portal: None }.piece(Kind::Shipwreck)?;
                if definition.beached {
                    // Half sunk into the beach, a little more or less by a roll made when it is placed.
                    piece.lowest_ground = Some(lowest - size.1 / 2);
                    piece.quiet_roll = true;
                }
                vec![piece]
            }
            Kind::Mineshaft => {
                let (laid, judged_y) = crate::mineshaft::layout(&mut random, chunk_x, chunk_z, definition.mesa, (land.level().0, self.sea_level), &|x, z| land.top_y(x, z) + 1);
                if !definition.biomes.contains(&land.biome(min_x + 7, judged_y, min_z)) {
                    return None;
                }
                laid.into_iter().map(|l| Piece { kind: Kind::Mineshaft, bounds: l.bounds, orientation: l.shaft.orientation.unwrap_or(0), lowest_ground: None, quiet_roll: false, built: None, pool: None, shaft: Some(Arc::new(l.shaft)), hall: None, monument: None, fortress: None }).collect()
            }
            Kind::Monument => {
                // Ocean, and only ocean, all round where it will stand.
                let (x, z) = (min_x + 9, min_z + 9);
                for qz in (z - 29) >> 2..=(z + 29) >> 2 {
                    for qx in (x - 29) >> 2..=(x + 29) >> 2 {
                        for qy in (SEA_LEVEL - 29) >> 2..=(SEA_LEVEL + 29) >> 2 {
                            if !self.monument_surroundings.contains(&land.noise_biome(qx, qy, qz)) {
                                return None;
                            }
                        }
                    }
                }
                let (mx, mz) = (min_x + 7, min_z + 7);
                if !definition.biomes.contains(&land.biome(mx, land.floor_y(mx, mz), mz)) {
                    return None;
                }
                let orientation = random.next_int_bounded(4) as u8;
                let monument = crate::monument::layout(&mut random, min_x - 29, min_z - 29, orientation);
                vec![Piece { kind: Kind::Monument, bounds: crate::monument::building_box(min_x - 29, min_z - 29), orientation, lowest_ground: None, quiet_roll: false, built: None, pool: None, shaft: None, hall: None, monument: Some(Arc::new(monument)), fortress: None }]
            }
            Kind::Mansion => {
                // Somewhere in the column the climate must make a dark forest.
                let (x, z) = (min_x + 7, min_z + 7);
                if !((land.level().0 - 1) >> 2..=land.level().1 >> 2).any(|qy| definition.biomes.contains(&land.noise_biome(x >> 2, qy, z >> 2))) {
                    return None;
                }
                let rotation = random.next_int_bounded(4) as u8;
                // The lowest ground of the four corners of a square five blocks across, on the side it turns to.
                let (ox, oz) = [(5, 5), (-5, 5), (-5, -5), (5, -5)][usize::from(rotation)];
                let y = [(x, z), (x, z + oz), (x + ox, z), (x + ox, z + oz)].into_iter().map(|(cx, cz)| land.top_y(cx, cz)).min().unwrap_or(0);
                if y < 60 || !definition.biomes.contains(&land.biome(x, y, z)) {
                    return None;
                }
                crate::mansion::layout(&mut random, (x, y, z), rotation)
                    .into_iter()
                    .map(|part| Built { template: part.template, position: part.position, rotation: part.rotation, pivot: (0, 0), keep_air: true, waterlog: true, integrity: None, hides_in: None, large: false, mirror: part.mirror, portal: None }.piece(Kind::Mansion))
                    .collect::<Option<Vec<_>>>()?
            }
            Kind::BuriedTreasure => {
                // `onTopOfChunkCenter`: the middle of the chunk is its eighth block.
                let (x, z) = (min_x + 8, min_z + 8);
                if !definition.biomes.contains(&land.biome(x, land.floor_y(x, z), z)) {
                    return None;
                }
                let at = (min_x + 9, min_z + 9);
                vec![Piece { kind: Kind::BuriedTreasure, bounds: [at.0, 90, at.1, at.0, 90, at.1], orientation: 2, lowest_ground: None, quiet_roll: false, built: None, pool: None, shaft: None, hall: None, monument: None, fortress: None }]
            }
            Kind::EndCity => {
                // At the chunk's seventh block, where the biome is right, on the
                // lowest of four corners of ground at least 60 high.
                let (x, z) = (min_x + 7, min_z + 7);
                if !definition.biomes.contains(&land.biome(x, 64, z)) {
                    return None;
                }
                let rotation = random.next_int_bounded(4) as u8;
                let (ox, oz) = match rotation {
                    1 => (-5, 5),
                    2 => (-5, -5),
                    3 => (5, -5),
                    _ => (5, 5),
                };
                let lowest = [(x, z), (x, z + oz), (x + ox, z), (x + ox, z + oz)].iter().map(|&(cx, cz)| land.top_y(cx, cz)).min()?;
                if lowest < 60 {
                    return None;
                }
                crate::endcity::layout((x, lowest, z), rotation, &mut random)
                    .into_iter()
                    .map(|p| Built { template: format!("end_city/{}", p.template), position: p.position, rotation: p.rotation, pivot: (0, 0), keep_air: p.overwrite, waterlog: true, integrity: None, hides_in: None, large: false, mirror: 0, portal: None }.piece(Kind::EndCity))
                    .collect::<Option<Vec<_>>>()?
            }
            Kind::NetherFossil => {
                // A spot in the chunk, a height between 32 and 125, then down to the first
                // open block over solid rock (of the bare land), above the lava sea.
                let x = min_x + random.next_int_bounded(16);
                let z = min_z + random.next_int_bounded(16);
                let mut y = 32 + random.next_int_bounded(125 - 32 + 1);
                let column = land.bare_column(x, z);
                let at = |y: i32| column.get((y - low_y()) as usize).copied().unwrap_or(0);
                loop {
                    if y <= NETHER_SEA_LEVEL {
                        return None;
                    }
                    y -= 1;
                    if at(y + 1) == 0 && at(y) == 2 {
                        break;
                    }
                }
                if !definition.biomes.contains(&land.biome(x, y, z)) {
                    return None;
                }
                let rotation = random.next_int_bounded(4) as u8;
                let template = format!("nether_fossils/fossil_{}", random.next_int_bounded(14) + 1);
                vec![Built { template, position: (x, y, z), rotation, pivot: (0, 0), keep_air: false, waterlog: true, integrity: None, hides_in: None, large: false, mirror: 0, portal: None }.piece(Kind::NetherFossil)?]
            }
            Kind::Fortress => {
                if !definition.biomes.contains(&land.biome(min_x, 64, min_z)) {
                    return None;
                }
                crate::fortress::layout(self.seed, chunk_x, chunk_z)
                    .into_iter()
                    .map(|l| Piece { kind: Kind::Fortress, bounds: l.bounds, orientation: l.orientation, lowest_ground: None, quiet_roll: false, built: None, pool: None, shaft: None, hall: None, monument: None, fortress: Some(l.part) })
                    .collect()
            }
            Kind::Stronghold => {
                if !definition.biomes.contains(&land.biome(min_x, 0, min_z)) {
                    return None;
                }
                crate::stronghold::layout(self.seed, chunk_x, chunk_z, land.level().0, self.sea_level)
                    .into_iter()
                    .map(|l| Piece { kind: Kind::Stronghold, bounds: l.bounds, orientation: l.hall.orientation, lowest_ground: None, quiet_roll: false, built: None, pool: None, shaft: None, hall: Some(Arc::new(l.hall)), monument: None, fortress: None })
                    .collect()
            }
            Kind::RuinedPortal => {
                let setup = if definition.setups.len() > 1 {
                    let total: f32 = definition.setups.iter().map(|s| s.weight).sum();
                    let mut pick = random.next_float();
                    definition.setups.iter().find(|s| {
                        pick -= s.weight / total;
                        pick < 0.0
                    })?
                } else {
                    definition.setups.first()?
                };
                let air_pocket = if setup.air_pocket == 0.0 {
                    false
                } else if setup.air_pocket == 1.0 {
                    true
                } else {
                    random.next_float() < setup.air_pocket
                };
                // One in twenty is a giant one.
                let template = if random.next_float() < 0.05 { format!("ruined_portal/giant_portal_{}", 1 + random.next_int_bounded(3)) } else { format!("ruined_portal/portal_{}", 1 + random.next_int_bounded(10)) };
                let size = crate::templates::raw(&template)?.size;
                let rotation = random.next_int_bounded(4) as u8;
                let mirror = if random.next_float() >= 0.5 { 2 } else { 0 };
                let mut built = Built { template, position: (min_x, 0, min_z), rotation, pivot: (size.0 / 2, size.2 / 2), keep_air: air_pocket, waterlog: true, integrity: None, hides_in: None, large: false, mirror, portal: None };
                let b = built.bounds()?;
                let middle = (b[0] + (b[3] - b[0] + 1) / 2, b[2] + (b[5] - b[2] + 1) / 2);
                let ocean = setup.placement == PortalPlacement::OnOceanFloor;
                let surface = if ocean { land.floor_y(middle.0, middle.1) } else { land.top_y(middle.0, middle.1) };
                let nether = setup.placement == PortalPlacement::InNether;
                // Fifteen above the bottom of the world (the nether's is at 0).
                let lowest = if nether { 15 } else { land.level().0 + 15 };
                let between = |random: &mut LegacyRandom, low: i32, high: i32| low + random.next_int_bounded(high - low + 1);
                let within = |random: &mut LegacyRandom, low: i32, high: i32| if low < high { between(random, low, high) } else { high };
                let mut y = match setup.placement {
                    PortalPlacement::InNether if air_pocket => between(&mut random, 32, 100),
                    PortalPlacement::InNether => {
                        if random.next_float() < 0.5 {
                            between(&mut random, 27, 29)
                        } else {
                            between(&mut random, 29, 100)
                        }
                    }
                    PortalPlacement::InMountain => within(&mut random, 70, surface - size.1),
                    PortalPlacement::Underground => within(&mut random, lowest, surface - size.1),
                    PortalPlacement::PartlyBuried => surface - size.1 + between(&mut random, 2, 8),
                    _ => surface,
                };
                // Then down until three of its corners have something under them.
                let columns = [(b[0], b[2]), (b[3], b[2]), (b[0], b[5]), (b[3], b[5])].map(|(x, z)| land.bare_column(x, z));
                while y > lowest {
                    let held = columns
                        .iter()
                        .filter(|column| {
                            let block = usize::try_from(y - low_y()).ok().and_then(|i| column.get(i)).copied().unwrap_or(0);
                            if ocean { block == 2 } else { block != 0 }
                        })
                        .count();
                    if held >= 3 {
                        break;
                    }
                    y -= 1;
                }
                let biome = land.biome(min_x, y, min_z);
                if !definition.biomes.contains(&biome) {
                    return None;
                }
                built.position.1 = y;
                built.portal = Some(Portal { placement: setup.placement, mossiness: setup.mossiness, air_pocket, overgrown: setup.overgrown, vines: setup.vines, cold_by: setup.can_be_cold.then_some(biome), blackstone: setup.blackstone });
                vec![built.piece(Kind::RuinedPortal)?]
            }
            Kind::OceanRuin => {
                let (x, z) = (min_x + 8, min_z + 8);
                if !definition.biomes.contains(&land.biome(x, land.floor_y(x, z), z)) {
                    return None;
                }
                let rotation = random.next_int_bounded(4) as u8;
                let mut pieces = Vec::new();
                // One ruin: in warm seas a single template, in cold ones three laid over each other (brick, cracked, mossy).
                // The game finds each layer's height once the layers before it are in the
                // world, so the blocks they leave are kept here to stand on.
                let mut laid: HashSet<(i32, i32, i32)> = HashSet::new();
                let mut add = |pieces: &mut Vec<Piece>, random: &mut LegacyRandom, at: (i32, i32), rotation: u8, large: bool, integrity: f32| -> Option<()> {
                    let layers: Vec<(String, f32)> = if definition.warm {
                        let names: &[&str] = if large { &["big_warm_4", "big_warm_5", "big_warm_6", "big_warm_7"] } else { &["warm_1", "warm_2", "warm_3", "warm_4", "warm_5", "warm_6", "warm_7", "warm_8"] };
                        vec![(names[random.next_int_bounded(names.len() as i32) as usize].to_owned(), integrity)]
                    } else {
                        let numbers: &[u8] = if large { &[1, 2, 3, 8] } else { &[1, 2, 3, 4, 5, 6, 7, 8] };
                        let number = numbers[random.next_int_bounded(numbers.len() as i32) as usize];
                        let big = if large { "big_" } else { "" };
                        vec![(format!("{big}brick_{number}"), integrity), (format!("{big}cracked_{number}"), 0.7), (format!("{big}mossy_{number}"), 0.5)]
                    };
                    for (name, integrity) in layers {
                        let template = format!("underwater_ruin/{name}");
                        let raw = crate::templates::raw(&template)?;
                        let size = raw.size;
                        // It lies on the sea floor at its corner, or lower where much of the ground under it is lower.
                        let terrain_floor = land.floor_heights(at.0 >> 4, at.1 >> 4)[((at.1 & 15) * 16 + (at.0 & 15)) as usize];
                        let floor = laid.iter().filter(|p| p.0 == at.0 && p.2 == at.1).map(|p| p.1 + 1).max().map_or(terrain_floor, |top| top.max(terrain_floor));
                        let far = crate::jigsaw::turn((size.0 - 1, 0, size.2 - 1), rotation);
                        let (corner_x, corner_z) = (at.0 + far.0, at.1 + far.2);
                        let top = floor - 1;
                        let (mut lowest, mut low_columns) = (512, 0);
                        for bz in at.1.min(corner_z)..=at.1.max(corner_z) {
                            for bx in at.0.min(corner_x)..=at.0.max(corner_x) {
                                let mut ground = land.ground_at_or_below(bx, floor - 1, bz);
                                if let Some(on_layer) = (ground + 1..floor).rev().find(|y| laid.contains(&(bx, *y, bz))) {
                                    ground = on_layer;
                                }
                                lowest = lowest.min(ground);
                                low_columns += i32::from(ground < top - 2);
                            }
                        }
                        let y = if top - lowest > 2 && low_columns > (at.0 - corner_x).abs() - 2 { lowest + 1 } else { floor };
                        // What this layer leaves after its rot (rolled by each block's place).
                        for &(pos, state, _) in &raw.blocks {
                            let name = raw.palette[state].split('[').next().unwrap_or("");
                            if matches!(name, "air" | "water" | "seagrass" | "tall_seagrass" | "kelp" | "kelp_plant") {
                                continue;
                            }
                            let turned = crate::jigsaw::turn(pos, rotation);
                            let world = (at.0 + turned.0, y + turned.1, at.1 + turned.2);
                            if LegacyRandom::new(crate::random::position_seed(world.0, world.1, world.2)).next_float() <= integrity {
                                laid.insert(world);
                            }
                        }
                        let built = Built { template, position: (at.0, y, at.1), rotation, pivot: (0, 0), keep_air: false, waterlog: true, integrity: Some(integrity), hides_in: Some(if definition.warm { "sand" } else { "gravel" }), large, mirror: 0, portal: None };
                        pieces.push(built.piece(Kind::OceanRuin)?);
                    }
                    Some(())
                };
                let large = random.next_float() <= definition.large_probability;
                add(&mut pieces, &mut random, (min_x, min_z), rotation, large, if large { 0.9 } else { 0.8 })?;
                if large && random.next_float() <= definition.cluster_probability {
                    // Small ruins scattered round the large one, where they do not touch it.
                    let far = crate::jigsaw::turn((15, 0, 15), rotation);
                    let parent = [min_x.min(min_x + far.0), min_z.min(min_z + far.2), min_x.max(min_x + far.0), min_z.max(min_z + far.2)];
                    let origin = (parent[0], parent[1]);
                    let between = |random: &mut LegacyRandom, low: i32, high: i32| low + random.next_int_bounded(high - low + 1);
                    let mut spots = Vec::new();
                    for (dx, x_range, dz, z_range) in [(-16, (1, 8), 16, (1, 7)), (-16, (1, 8), 0, (1, 7)), (-16, (1, 8), -16, (4, 8)), (0, (1, 7), 16, (1, 7)), (0, (1, 7), -16, (4, 6)), (16, (1, 7), 16, (3, 8)), (16, (1, 7), 0, (1, 7)), (16, (1, 7), -16, (4, 8))] {
                        let x = origin.0 + dx + between(&mut random, x_range.0, x_range.1);
                        let z = origin.1 + dz + between(&mut random, z_range.0, z_range.1);
                        spots.push((x, z));
                    }
                    for _ in 0..between(&mut random, 4, 8) {
                        if spots.is_empty() {
                            continue;
                        }
                        let spot = spots.remove(random.next_int_bounded(spots.len() as i32) as usize);
                        let turn = random.next_int_bounded(4) as u8;
                        let far = crate::jigsaw::turn((5, 0, 6), turn);
                        let next = [spot.0.min(spot.0 + far.0), spot.1.min(spot.1 + far.2), spot.0.max(spot.0 + far.0), spot.1.max(spot.1 + far.2)];
                        if next[2] >= parent[0] && next[0] <= parent[2] && next[3] >= parent[1] && next[1] <= parent[3] {
                            continue;
                        }
                        add(&mut pieces, &mut random, spot, turn, false, 0.8)?;
                    }
                }
                pieces
            }
            Kind::SwampHut => {
                // On top of the middle of the chunk, if the biome there is right.
                let (x, z) = (min_x + 8, min_z + 8);
                if !definition.biomes.contains(&land.biome(x, land.top_y(x, z), z)) {
                    return None;
                }
                let orientation = random.next_int_bounded(4) as u8;
                let mut piece = Piece { kind: Kind::SwampHut, bounds: scattered_bounds(min_x, min_z, orientation, 7, 7, 9), orientation, lowest_ground: None, quiet_roll: false, built: None, pool: None, shaft: None, hall: None, monument: None, fortress: None };
                settle_on_ground(&mut piece, chunk_x, chunk_z, land, 0);
                vec![piece]
            }
            kind @ (Kind::DesertPyramid | Kind::JungleTemple) => {
                let (width, height, depth) = if kind == Kind::DesertPyramid { (21, 15, 21) } else { (12, 10, 15) };
                // On top of the middle of the chunk, in the right biome, with all four corners above the sea.
                let (x, z) = (min_x + 8, min_z + 8);
                if !definition.biomes.contains(&land.biome(x, land.top_y(x, z), z)) {
                    return None;
                }
                let corners = [(min_x, min_z), (min_x, min_z + depth), (min_x + width, min_z), (min_x + width, min_z + depth)];
                if corners.iter().map(|&(x, z)| land.top_y(x, z)).min().unwrap_or(0) < self.sea_level {
                    return None;
                }
                let orientation = random.next_int_bounded(4) as u8;
                let mut piece = Piece { kind, bounds: scattered_bounds(min_x, min_z, orientation, width, height, depth), orientation, lowest_ground: None, quiet_roll: false, built: None, pool: None, shaft: None, hall: None, monument: None, fortress: None };
                if kind == Kind::DesertPyramid {
                    piece.lowest_ground = Some(lowest_ground(&piece, land));
                } else {
                    settle_on_ground(&mut piece, chunk_x, chunk_z, land, 0);
                }
                vec![piece]
            }
        };
        Some(Start { name: definition.name.clone(), step: definition.step, index: definition.index, chunk: (chunk_x, chunk_z), pieces, shapes_land: definition.shapes_land, bury: definition.bury })
    }
}

const SEA_LEVEL: i32 = 63;

/// The lowest ground under any column of a piece.
fn lowest_ground(piece: &Piece, land: &dyn Land) -> i32 {
    let mut lowest = i32::MAX;
    let mut chunks: HashMap<(i32, i32), [i32; 256]> = HashMap::new();
    for z in piece.bounds[2]..=piece.bounds[5] {
        for x in piece.bounds[0]..=piece.bounds[3] {
            let heights = chunks.entry((x >> 4, z >> 4)).or_insert_with(|| land.heights(x >> 4, z >> 4));
            lowest = lowest.min(heights[((z & 15) * 16 + (x & 15)) as usize]);
        }
    }
    lowest
}

/// `WorldgenRandom.setLargeFeatureSeed`.
/// `ChunkPos.pack`.
fn chunk_key(x: i32, z: i32) -> i64 {
    (i64::from(x) & 0xFFFF_FFFF) | ((i64::from(z) & 0xFFFF_FFFF) << 32)
}

/// The order a `LongOpenHashSet` (as the game's chunks hold their structure
/// references in) gives back numbers added to it in the order given.
fn hash_set_order(keys: &[i64]) -> Vec<i64> {
    let mix = |x: i64| {
        let h = x.wrapping_mul(-7_046_029_254_386_353_131);
        let h = h ^ ((h as u64) >> 32) as i64;
        (h ^ ((h as u64) >> 16) as i64) as i32
    };
    let array_size = |expected: usize| ((expected as f64 / 0.75).ceil() as usize).next_power_of_two().max(2);
    let mut n = array_size(16);
    let mut table = vec![0i64; n];
    let (mut size, mut has_zero) = (0usize, false);
    let place = |table: &mut Vec<i64>, n: usize, key: i64| -> bool {
        let mask = n - 1;
        let mut pos = mix(key) as usize & mask;
        while table[pos] != 0 {
            if table[pos] == key {
                return false;
            }
            pos = (pos + 1) & mask;
        }
        table[pos] = key;
        true
    };
    for &key in keys {
        if key == 0 {
            if has_zero {
                continue;
            }
            has_zero = true;
        } else if !place(&mut table, n, key) {
            continue;
        }
        let max_fill = ((n as f64 * 0.75).ceil() as usize).min(n - 1);
        size += 1;
        if size > max_fill {
            // Grown: the old entries go in again, walked from the top of the old table down.
            let old: Vec<i64> = table.iter().rev().copied().filter(|k| *k != 0).collect();
            n = array_size(size + 1);
            table = vec![0; n];
            for key in old {
                place(&mut table, n, key);
            }
        }
    }
    let mut order: Vec<i64> = Vec::with_capacity(size);
    if has_zero {
        order.push(0);
    }
    order.extend(table.iter().rev().copied().filter(|k| *k != 0));
    order
}

pub(crate) fn large_feature_random(seed: i64, chunk_x: i32, chunk_z: i32) -> LegacyRandom {
    let mut random = LegacyRandom::new(seed);
    let (x_scale, z_scale) = (random.next_long(), random.next_long());
    random.set_seed(i64::from(chunk_x).wrapping_mul(x_scale) ^ i64::from(chunk_z).wrapping_mul(z_scale) ^ seed);
    random
}

/// The box of a piece that stands alone, at height 64 until it is settled.
fn scattered_bounds(west: i32, north: i32, orientation: u8, width: i32, height: i32, depth: i32) -> Bounds {
    if orientation % 2 == 0 { [west, 64, north, west + width - 1, 63 + height, north + depth - 1] } else { [west, 64, north, west + depth - 1, 63 + height, north + width - 1] }
}

/// Moves a piece to the average height of the ground under the part of it in the chunk it starts in.
fn settle_on_ground(piece: &mut Piece, chunk_x: i32, chunk_z: i32, land: &dyn Land, offset: i32) {
    let heights = land.heights(chunk_x, chunk_z);
    let (mut total, mut count) = (0, 0);
    for z in piece.bounds[2]..=piece.bounds[5] {
        for x in piece.bounds[0]..=piece.bounds[3] {
            if x >> 4 == chunk_x && z >> 4 == chunk_z {
                total += heights[((z & 15) * 16 + (x & 15)) as usize];
                count += 1;
            }
        }
    }
    if count > 0 {
        let lift = total / count - piece.bounds[1] + offset;
        piece.bounds[1] += lift;
        piece.bounds[4] += lift;
    }
}

/// Structures placed in rings round the middle of the world (`ConcentricRingsStructurePlacement`):
/// each place is first guessed on its ring, then moved to a preferred biome nearby.
struct Rings {
    /// The name of the set.
    set: String,
    definition: usize,
    preferred: HashSet<u16>,
    /// Each place's first guess (a chunk) and the seed of the search round it.
    guesses: Vec<((i32, i32), i64)>,
    /// The places searched for so far.
    found: Mutex<HashMap<usize, (i32, i32)>>,
}

impl Rings {
    fn new(data: &Data, seed: i64, definitions: &[Definition], biomes: &[String]) -> Option<Self> {
        let (name, set) = data.structure_sets().iter().find(|(_, set)| set["placement"]["type"].as_str().map(bare) == Some("concentric_rings"))?;
        let placement = &set["placement"];
        let structure = bare(set["structures"].as_array()?.first()?["structure"].as_str()?);
        let definition = definitions.iter().position(|d| d.name == structure && d.kind.is_some())?;
        let names: HashSet<&str> = placement["preferred_biomes"].as_array().into_iter().flatten().filter_map(Value::as_str).map(bare).collect();
        let preferred = biomes.iter().enumerate().filter(|(_, b)| names.contains(bare(b))).map(|(i, _)| i as u16).collect();
        let (distance, count, mut spread) = (placement["distance"].as_i64()? as i32, placement["count"].as_i64()? as i32, placement["spread"].as_i64()? as i32);
        // `ChunkGeneratorStructureState.generateRingPositions`.
        let mut random = LegacyRandom::new(seed);
        let mut angle = random.next_double() * std::f64::consts::PI * 2.0;
        let (mut in_circle, mut circle) = (0, 0);
        let mut guesses = Vec::with_capacity(count.max(0) as usize);
        for i in 0..count {
            let dist = f64::from(4 * distance + distance * circle * 6) + (random.next_double() - 0.5) * (f64::from(distance) * 2.5);
            let round = |v: f64| (v + 0.5).floor() as i64 as i32;
            let guess = (round(angle.cos() * dist), round(angle.sin() * dist));
            guesses.push((guess, random.next_long()));
            angle += std::f64::consts::PI * 2.0 / f64::from(spread);
            in_circle += 1;
            if in_circle == spread {
                in_circle = 0;
                circle += 1;
                spread += 2 * spread / (circle + 1);
                spread = spread.min(count - i);
                angle += random.next_double() * std::f64::consts::PI * 2.0;
            }
        }
        Some(Self { set: name.clone(), definition, preferred, guesses, found: Mutex::new(HashMap::new()) })
    }

    /// `BiomeSource.findBiomeHorizontal` round a guess: one of the cells of a
    /// preferred biome within 112 blocks, each as likely as the others.
    fn place(&self, index: usize, land: &dyn Land) -> (i32, i32) {
        if let Some(found) = self.found.lock().unwrap_or_else(|e| e.into_inner()).get(&index) {
            return *found;
        }
        let ((gx, gz), fork) = self.guesses[index];
        let (center_x, center_z) = ((gx * 16 + 8) >> 2, (gz * 16 + 8) >> 2);
        let mut random = LegacyRandom::new(fork);
        let (mut result, mut found) = (None, 0);
        for z in -28..=28 {
            for x in -28..=28 {
                if !self.preferred.contains(&land.noise_biome(center_x + x, 0, center_z + z)) {
                    continue;
                }
                if result.is_none() || random.next_int_bounded(found + 1) == 0 {
                    result = Some(((center_x + x) << 2, (center_z + z) << 2));
                }
                found += 1;
            }
        }
        let place = result.map_or((gx, gz), |(x, z): (i32, i32)| (x >> 4, z >> 4));
        self.found.lock().unwrap_or_else(|e| e.into_inner()).insert(index, place);
        place
    }
}

/// The shaping of the land under and around a structure's pieces: ground is
/// added below the level each piece stands on and cleared above it, more
/// strongly the nearer the piece (the game's `Beardifier`).
pub struct Beard {
    /// Rigid pieces: their boxes, how far above the box's bottom their ground is, and whether they are buried.
    rigid: Vec<(Bounds, i32, u8)>,
    /// Where pieces join: block positions at ground level.
    junctions: Vec<(i32, i32, i32)>,
    affected: Bounds,
}

fn kernel() -> &'static [f32] {
    static KERNEL: std::sync::OnceLock<Vec<f32>> = std::sync::OnceLock::new();
    KERNEL.get_or_init(|| {
        let mut kernel = vec![0.0f32; 24 * 24 * 24];
        for zi in 0..24i32 {
            for xi in 0..24i32 {
                for yi in 0..24i32 {
                    let (dx, dy, dz) = (f64::from(xi - 12), f64::from(yi - 12) + 0.5, f64::from(zi - 12));
                    kernel[(zi * 24 * 24 + xi * 24 + yi) as usize] = (-(dx * dx + dy * dy + dz * dz) / 16.0).exp() as f32;
                }
            }
        }
        kernel
    })
}

/// The game's quick approximation of one over a square root.
fn fast_inverse_sqrt(x: f64) -> f64 {
    let half = 0.5 * x;
    let bits = 6_910_469_410_427_058_090_i64.wrapping_sub((x.to_bits() as i64) >> 1);
    let guess = f64::from_bits(bits as u64);
    guess * (1.5 - half * guess * guess)
}

fn beard_contribution(dx: i32, dy: i32, dz: i32, y_to_ground: i32) -> f32 {
    let (xi, yi, zi) = (dx + 12, dy + 12, dz + 12);
    if !((0..24).contains(&xi) && (0..24).contains(&yi) && (0..24).contains(&zi)) {
        return 0.0;
    }
    let dy_offset = y_to_ground as f32 + 0.5;
    let distance_sq = dx as f32 * dx as f32 + dy_offset * dy_offset + dz as f32 * dz as f32;
    let value = -dy_offset * fast_inverse_sqrt(f64::from(distance_sq / 2.0)) as f32 / 2.0;
    value * kernel()[(zi * 24 * 24 + xi * 24 + yi) as usize]
}

fn include(b: &Bounds, affected: &mut Bounds) {
    for i in 0..3 {
        affected[i] = affected[i].min(b[i]);
        affected[i + 3] = affected[i + 3].max(b[i + 3]);
    }
}

/// The ways the land is shaped round a structure (`TerrainAdjustment`).
pub const BEARD_THIN: u8 = 0;
pub const BURY: u8 = 1;
pub const ENCAPSULATE: u8 = 2;
pub const BEARD_BOX: u8 = 3;

/// `getBuryContribution`: ground filled in, most near the piece, none from six blocks off.
fn bury_contribution(dx: f32, dy: f32, dz: f32) -> f32 {
    let distance_sq = dx * dx + dy * dy + dz * dz;
    if distance_sq >= 36.0 {
        return 0.0;
    }
    1.0 - distance_sq.sqrt() / 6.0
}

impl Beard {
    /// Adds the pieces of a start near the chunk at `(min_x, min_z)` (its corner block).
    fn add(&mut self, start: &Start, min_x: i32, min_z: i32) {
        for piece in &start.pieces {
            let b = &piece.bounds;
            if !(b[3] >= min_x - 12 && b[0] <= min_x + 27 && b[5] >= min_z - 12 && b[2] <= min_z + 27) {
                continue;
            }
            let Some(pool) = &piece.pool else {
                self.rigid.push((*b, 0, start.bury));
                include(b, &mut self.affected);
                continue;
            };
            if pool.element.rigid() {
                self.rigid.push((*b, pool.ground_level_delta, start.bury));
                include(b, &mut self.affected);
            }
            for junction in &pool.junctions {
                if junction.x <= min_x - 12 || junction.z <= min_z - 12 || junction.x >= min_x + 27 || junction.z >= min_z + 27 {
                    continue;
                }
                self.junctions.push((junction.x, junction.ground_y, junction.z));
                include(&[junction.x, junction.ground_y, junction.z, junction.x, junction.ground_y, junction.z], &mut self.affected);
            }
        }
    }

    /// What is added to the land's density at a block.
    pub fn at(&self, x: i32, y: i32, z: i32) -> f32 {
        let a = &self.affected;
        if x < a[0] || y < a[1] || z < a[2] || x > a[3] || y > a[4] || z > a[5] {
            return 0.0;
        }
        let mut value = 0.0f32;
        for (b, ground_level_delta, bury) in &self.rigid {
            let dx = (b[0] - x).max(x - b[3]).max(0);
            let dz = (b[2] - z).max(z - b[5]).max(0);
            let ground = b[1] + ground_level_delta;
            let to_ground = y - ground;
            value += match *bury {
                BURY => bury_contribution(dx as f32, to_ground as f32 / 2.0, dz as f32),
                ENCAPSULATE => {
                    let dy = (b[1] - y).max(y - b[4]).max(0);
                    bury_contribution(dx as f32 / 2.0, dy as f32 / 2.0, dz as f32 / 2.0) * 0.8
                }
                BEARD_BOX => beard_contribution(dx, (ground - y).max(y - b[4]).max(0), dz, to_ground) * 0.8,
                _ => beard_contribution(dx, to_ground, dz, to_ground) * 0.8,
            };
        }
        for &(jx, jy, jz) in &self.junctions {
            value += beard_contribution(x - jx, y - jy, z - jz, y - jy) * 0.4;
        }
        value
    }
}

#[cfg(test)]
mod order_tests {
    /// Checked against the real `LongOpenHashSet`, with a key of 0 and enough keys to make it grow.
    #[test]
    fn hash_set_order_follows_the_game() {
        assert_eq!(super::hash_set_order(&[38654705661,17179869191,0,-25769803784,17179869181]), [0,17179869191,-25769803784,38654705661,17179869181]);
        assert_eq!(super::hash_set_order(&[-8589934585,21474836472,0,-21474836474,-17179869186,25769803779,-30064771071,-17179869180,-25769803780,-30064771074,-4294967299,-12884901892,-34359738360,38654705658,-30064771079,-25769803783,21474836474,-4,-30064771074,-12884901882,21474836472,21474836483,30064771073,12884901888,8589934598,-17179869191,17179869179,1,-4294967299,17179869180]), [0,-34359738360,17179869179,-21474836474,38654705658,21474836474,-12884901882,-30064771079,25769803779,21474836483,-17179869186,-12884901892,8589934598,12884901888,-17179869180,-8589934585,17179869180,-30064771071,30064771073,-17179869191,1,21474836472,-4294967299,-25769803783,-25769803780,-4,-30064771074]);
    }
}
