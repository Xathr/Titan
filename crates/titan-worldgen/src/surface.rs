//! Surface layers: what the top of the ground, the sea floor, the deep rock
//! and the ore veins are made of.
//!
//! The game describes this as a tree of rules and conditions in JSON
//! (`worldgen/material_rule`). Rules are tried from the top of a column down,
//! and the first one that applies gives the block.

pub use crate::reach::{high_y, low_y, tall};
use std::collections::HashMap;
use std::sync::Arc;

use serde_json::Value;

use crate::packs::{fault, list, number, short, text, whole};
use crate::aquifer::{Aquifer, Fill};
use crate::density::{Data, Node, World};
use crate::noise::{NoiseStack, Volume};
use crate::random::{AnyFactory, Random};

const WAY_BELOW_MIN_Y: i32 = -4064;

pub const AIR: u16 = 0;
pub const STONE: u16 = 1;
pub const WATER: u16 = 2;
pub const LAVA: u16 = 3;

/// The names of the blocks a chunk uses; a block is its number here.
/// How many layers from the bottom of the world the ore veins' noise is worked out for.
const ORE_LAYERS: i32 = 128;
/// The lowest of the layers veins of ore are looked for in.
const ORE_FLOOR: i32 = -64;

#[derive(Debug, Clone)]
pub struct Palette {
    names: Vec<Arc<str>>,
    index: HashMap<Arc<str>, u16>,
}

impl Palette {
    fn new() -> Self {
        let mut palette = Self { names: Vec::new(), index: HashMap::new() };
        for name in ["air", "stone", "water", "lava"] {
            palette.id(name);
        }
        palette
    }

    /// The number of a block (given without `minecraft:`), adding it if new.
    pub fn id(&mut self, name: &str) -> u16 {
        let name = name.strip_prefix("minecraft:").unwrap_or(name);
        if let Some(found) = self.index.get(name) {
            return *found;
        }
        let shared: Arc<str> = Arc::from(name);
        self.names.push(shared.clone());
        self.index.insert(shared, (self.names.len() - 1) as u16);
        (self.names.len() - 1) as u16
    }

    pub fn name(&self, id: u16) -> &str {
        &self.names[usize::from(id)]
    }

    pub fn len(&self) -> usize {
        self.names.len()
    }

    pub fn is_empty(&self) -> bool {
        self.names.is_empty()
    }
}

enum Cond {
    Biome(Vec<String>),
    NoiseThreshold { noise: Arc<NoiseStack>, min: f64, max: f64, is_3d: bool },
    YAbove { anchor: i32, multiplier: i32, add_stone_depth: bool },
    Water { offset: i32, multiplier: i32, add_stone_depth: bool },
    StoneDepth { offset: i32, add_surface_depth: bool, secondary: i32, ceiling: bool },
    VerticalGradient { random: AnyFactory, below: i32, above: i32 },
    Not(Box<Cond>),
    Steep,
    Hole,
    AbovePreliminarySurface,
}

struct OreVein {
    ore: u16,
    raw: u16,
    filler: u16,
    raw_chance: f32,
    density: Arc<Node>,
    richness: Arc<Node>,
    filler_gap: Arc<Node>,
}

enum Rule {
    Sequence(Vec<Rule>),
    If(Cond, Box<Rule>),
    Block(u16),
    Bandlands,
    OreVein(Box<OreVein>),
}

/// Where each biome is, asked by block position.
pub trait BiomeAt {
    fn biome_at(&self, x: i32, y: i32, z: i32) -> &str;
}

/// What the rules look at while one column is worked down.
struct Context<'a> {
    x: i32,
    z: i32,
    y: i32,
    gradient_x: i32,
    gradient_z: i32,
    surface_depth: i32,
    secondary: Option<f64>,
    min_surface_level: Option<i32>,
    stone_above: i32,
    stone_below: i32,
    water_height: i32,
    biome: Option<&'a str>,
    chunk_x: i32,
    chunk_z: i32,
    preliminary: &'a [f32],
    biomes: &'a dyn BiomeAt,
    ore_density: &'a [(usize, Vec<f32>)],
}

/// Builds the surface of chunks for one world.
pub struct SurfaceBuilder {
    rule: Rule,
    palette: Palette,
    surface_noise: Arc<NoiseStack>,
    surface_secondary: Arc<NoiseStack>,
    clay_offset: Arc<NoiseStack>,
    badlands_surface: Arc<NoiseStack>,
    badlands_pillar: Arc<NoiseStack>,
    badlands_roof: Arc<NoiseStack>,
    iceberg_surface: Arc<NoiseStack>,
    iceberg_pillar: Arc<NoiseStack>,
    iceberg_roof: Arc<NoiseStack>,
    frozen: crate::legacy_noise::FrozenTemperature,
    frozen_oceans: Vec<(&'static str, f32)>,
    snow_block: u16,
    packed_ice: u16,
    /// Blocks the carvers treat specially.
    carve_blocks: CarveBlocks,
    noise_random: AnyFactory,
    clay_bands: Vec<u16>,
    preliminary: Arc<Node>,
    ore_veins: Vec<Arc<Node>>,
    /// The lowest generated layer, as an index from the bottom of the grid:
    /// the game's columns start there.
    floor: i32,
    sea_level: i32,
}

/// The blocks caves and canyons care about, as palette numbers.
#[derive(Debug, Clone, Copy)]
pub struct CarveBlocks {
    pub bedrock: u16,
    pub grass: u16,
    pub mycelium: u16,
    pub dirt: u16,
}

/// What building the surface of a chunk worked out, for finding the top
/// material of a block later (when a cave opens the ground).
pub struct SurfaceInfo {
    preliminary: Vec<f32>,
    ore_density: Vec<(usize, Vec<f32>)>,
}

struct Compiler<'a, 'w> {
    data: &'a Data,
    world: &'a mut World<'w>,
    palette: &'a mut Palette,
    ore_nodes: &'a mut Vec<Arc<Node>>,
    /// The bottom and top of the generated world (0 and 127 for the nether).
    bottom: i32,
    top: i32,
    /// How many named rules this one is within.
    deep: u8,
}

impl Compiler<'_, '_> {
    fn anchor(&self, json: &Value) -> i32 {
        if json.get("above_bottom").is_some() {
            self.bottom + whole(json, "above_bottom")
        } else if json.get("below_top").is_some() {
            self.top - whole(json, "below_top")
        } else {
            whole(json, "absolute")
        }
    }
}

impl Compiler<'_, '_> {
    fn rule(&mut self, json: &Value) -> Rule {
        if let Some(name) = json.as_str() {
            let data = self.data;
            let Some(referenced) = data.rule(name).filter(|_| self.deep < 64) else {
                fault(format!("there is no material rule {name}, or it goes by itself"));
                return Rule::Sequence(Vec::new());
            };
            self.deep += 1;
            let made = self.rule(referenced);
            self.deep -= 1;
            return made;
        }
        let kind = text(json, "type").trim_start_matches("minecraft:");
        match kind {
            "sequence" => Rule::Sequence(list(json, "sequence").iter().map(|r| self.rule(r)).collect()),
            "condition" => Rule::If(self.condition(&json["if_true"]), Box::new(self.rule(&json["then_run"]))),
            "block" => Rule::Block(self.palette.id(&crate::feature::spec_of(&json["result_state"]))),
            "bandlands" => Rule::Bandlands,
            "ore_vein" => {
                let mut node = |key: &str| match &json[key] {
                    Value::String(name) => self.world.function(name),
                    other => self.world.inline(other),
                };
                let (density, richness, filler_gap) = (node("density"), node("richness"), node("filler_gap"));
                self.ore_nodes.push(density.clone());
                self.ore_nodes.push(richness.clone());
                Rule::OreVein(Box::new(OreVein {
                    ore: self.palette.id(text(json, "ore_block")),
                    raw: self.palette.id(text(json, "raw_ore_block")),
                    filler: self.palette.id(text(json, "filler_block")),
                    raw_chance: number(json, "raw_ore_chance") as f32,
                    density,
                    richness,
                    filler_gap,
                }))
            }
            other => {
                fault(format!("the material rule type '{other}' is not known"));
                Rule::Sequence(Vec::new())
            }
        }
    }

    fn condition(&mut self, json: &Value) -> Cond {
        if let Some(name) = json.as_str() {
            let data = self.data;
            let Some(referenced) = data.condition(name).filter(|_| self.deep < 64) else {
                fault(format!("there is no material condition {name}, or it goes by itself"));
                return Cond::Biome(Vec::new());
            };
            self.deep += 1;
            let made = self.condition(referenced);
            self.deep -= 1;
            return made;
        }
        let kind = text(json, "type").trim_start_matches("minecraft:");
        let int = |key: &str| whole(json, key);
        let flag = |key: &str| json[key].as_bool().unwrap_or(false);
        match kind {
            "biome" => {
                let names = match &json["biome_is"] {
                    Value::String(n) => vec![n.clone()],
                    Value::Array(list) => list.iter().filter_map(|n| n.as_str().map(str::to_owned)).collect(),
                    other => {
                        fault(format!("these are not biomes: {}", short(other)));
                        Vec::new()
                    }
                };
                Cond::Biome(names.iter().map(|n| n.trim_start_matches("minecraft:").to_owned()).collect())
            }
            "noise_threshold" => Cond::NoiseThreshold {
                noise: self.world.noise(text(json, "noise")),
                min: number(json, "min_threshold"),
                max: number(json, "max_threshold"),
                is_3d: json.get("is_3d").and_then(Value::as_bool).unwrap_or(false),
            },
            "y_above" => Cond::YAbove { anchor: self.anchor(&json["anchor"]), multiplier: int("surface_depth_multiplier"), add_stone_depth: flag("add_stone_depth") },
            "water" => Cond::Water { offset: int("offset"), multiplier: int("surface_depth_multiplier"), add_stone_depth: flag("add_stone_depth") },
            "stone_depth" => Cond::StoneDepth {
                offset: int("offset"),
                add_surface_depth: flag("add_surface_depth"),
                secondary: int("secondary_depth_range"),
                ceiling: json["surface_type"] == "ceiling",
            },
            "vertical_gradient" => Cond::VerticalGradient {
                random: self.world.random_factory(text(json, "random_name")),
                below: self.anchor(&json["true_at_and_below"]),
                above: self.anchor(&json["false_at_and_above"]),
            },
            "not" => Cond::Not(Box::new(self.condition(&json["invert"]))),
            "steep" => Cond::Steep,
            "hole" => Cond::Hole,
            "above_preliminary_surface" => Cond::AbovePreliminarySurface,
            other => {
                fault(format!("the material condition type '{other}' is not known"));
                Cond::Biome(Vec::new())
            }
        }
    }
}

fn map(value: f64, from_min: f64, from_max: f64, to_min: f64, to_max: f64) -> f64 {
    let alpha = (value - from_min) / (from_max - from_min);
    to_min + alpha * (to_max - to_min)
}

impl<'a> Context<'a> {
    fn secondary(&mut self, system: &SurfaceBuilder) -> f64 {
        *self.secondary.get_or_insert_with(|| f64::from(system.surface_secondary.get(f64::from(self.x), 0.0, f64::from(self.z))))
    }

    fn min_surface_level(&mut self, surface_depth: i32) -> i32 {
        *self.min_surface_level.get_or_insert_with(|| {
            let index = ((self.z - self.chunk_z * 16) * 16 + (self.x - self.chunk_x * 16)) as usize;
            self.preliminary[index].floor() as i32 + surface_depth - 8
        })
    }

    fn biome(&mut self) -> &'a str {
        if self.biome.is_none() {
            self.biome = Some(self.biomes.biome_at(self.x, self.y, self.z));
        }
        self.biome.unwrap_or("")
    }
}

impl SurfaceBuilder {
    pub fn new(data: &Data, world: &mut World<'_>, sea_level: i32) -> Self {
        Self::of(data, world, sea_level, "minecraft:overworld", (-64, 319))
    }

    /// The surface of the world made by the settings of this name, whose
    /// generated part reaches from `range.0` to `range.1`.
    pub fn of(data: &Data, world: &mut World<'_>, sea_level: i32, settings_name: &str, range: (i32, i32)) -> Self {
        let mut palette = Palette::new();
        let mut ore_nodes = Vec::new();
        let settings = data.settings_or_usual(settings_name);
        let rule = Compiler { data, world, palette: &mut palette, ore_nodes: &mut ore_nodes, bottom: range.0, top: range.1, deep: 0 }.rule(&settings["material_rule"]);
        let noise_random = world.random_factory_root();
        let band_names = ["terracotta", "orange_terracotta", "yellow_terracotta", "brown_terracotta", "red_terracotta", "white_terracotta", "light_gray_terracotta"];
        let ids: Vec<u16> = band_names.iter().map(|n| palette.id(n)).collect();
        let clay_bands = generate_bands(&mut noise_random.modern().from_hash_of("minecraft:clay_bands"), &ids);
        let snow_block = palette.id("snow_block");
        let packed_ice = palette.id("packed_ice");
        let carve_blocks = CarveBlocks { bedrock: palette.id("bedrock"), grass: palette.id("grass_block"), mycelium: palette.id("mycelium"), dirt: palette.id("dirt") };
        palette.id("ice");
        let frozen_oceans = ["frozen_ocean", "deep_frozen_ocean"].map(|name| (name, data.biome_temperature(name).map_or(0.0, |(t, _)| t))).to_vec();
        let preliminary = match &settings["noise_router"]["chunk_surface_level"] {
            Value::String(name) => world.function(name),
            inline => world.inline(inline),
        };
        Self {
            rule,
            palette,
            surface_noise: world.noise("minecraft:surface"),
            surface_secondary: world.noise("minecraft:surface_secondary"),
            clay_offset: world.noise("minecraft:clay_bands_offset"),
            badlands_surface: world.noise("minecraft:badlands_surface"),
            badlands_pillar: world.noise("minecraft:badlands_pillar"),
            badlands_roof: world.noise("minecraft:badlands_pillar_roof"),
            iceberg_surface: world.noise("minecraft:iceberg_surface"),
            iceberg_pillar: world.noise("minecraft:iceberg_pillar"),
            iceberg_roof: world.noise("minecraft:iceberg_pillar_roof"),
            frozen: crate::legacy_noise::FrozenTemperature::new(),
            frozen_oceans,
            snow_block,
            packed_ice,
            carve_blocks,
            noise_random,
            clay_bands,
            preliminary,
            ore_veins: ore_nodes,
            sea_level,
            floor: range.0 - low_y(),
        }
    }

    pub fn palette(&self) -> &Palette {
        &self.palette
    }

    pub fn palette_mut(&mut self) -> &mut Palette {
        &mut self.palette
    }

    pub fn carve_blocks(&self) -> CarveBlocks {
        self.carve_blocks
    }

    /// What the surface rules would put at `(x, y, z)` if it were the top of
    /// the ground (one block of stone above and below), as the game works out
    /// the dirt under a grass block a cave has just opened. `heights` are the
    /// chunk's column heights (one above the highest block), `z * 16 + x`.
    #[allow(clippy::too_many_arguments)]
    pub fn top_material(&self, info: &SurfaceInfo, chunk_x: i32, chunk_z: i32, heights: &[i32], x: i32, y: i32, z: i32, under_fluid: bool, biomes: &dyn BiomeAt) -> Option<u16> {
        let (lx, lz) = (x - chunk_x * 16, z - chunk_z * 16);
        let at = |x: i32, z: i32| heights[(z * 16 + x) as usize];
        let mut context = Context {
            x,
            z,
            y,
            gradient_x: at((lx + 1).min(15), lz) - at((lx - 1).max(0), lz),
            gradient_z: at(lx, (lz + 1).min(15)) - at(lx, (lz - 1).max(0)),
            surface_depth: self.surface_depth(x, z),
            secondary: None,
            min_surface_level: None,
            stone_above: 1,
            stone_below: 1,
            water_height: if under_fluid { y + 1 } else { i32::MIN },
            biome: None,
            chunk_x,
            chunk_z,
            preliminary: &info.preliminary,
            biomes,
            ore_density: &info.ore_density,
        };
        self.apply(&self.rule, &mut context, x, y, z)
    }

    fn surface_depth(&self, x: i32, z: i32) -> i32 {
        let noise = f64::from(self.surface_noise.get(f64::from(x), 0.0, f64::from(z)));
        (noise * 2.75 + 3.0 + self.noise_random.at(x, 0, z).next_double() * 0.25) as i32
    }

    fn band(&self, x: i32, y: i32, z: i32) -> u16 {
        let offset = (f64::from(self.clay_offset.get(f64::from(x), 0.0, f64::from(z)) * 4.0_f32) + 0.5).floor() as i32;
        let len = self.clay_bands.len() as i32;
        self.clay_bands[((y + offset + len) % len) as usize]
    }

    /// Builds a chunk's blocks from its shape (what the density and the aquifers
    /// decided: air, stone to be given its layers, or a fluid), the way 26.4
    /// does it in one pass over each column: the layers come from the surface
    /// rules, and where a cave or canyon was dug (`carved`, one flag per block
    /// of each column) the aquifers say what fills the hole.
    #[allow(clippy::too_many_arguments)]
    pub fn fill_chunk(&self, chunk_x: i32, chunk_z: i32, fills: &[Fill], carved: Option<&[bool]>, aquifer: &mut Aquifer<'_>, marked: &mut Vec<(i32, i32, i32)>, biomes: &dyn BiomeAt) -> Vec<u16> {
        let volume = Volume::new([16, tall(), 16], [chunk_x * 16, low_y(), chunk_z * 16], [1, 1, 1]);
        let (min_x, min_z) = (chunk_x * 16, chunk_z * 16);
        let mut blocks = vec![AIR; volume.len()];
        // The highest shaped block of each column (an index from the bottom).
        let mut tops = [-1i32; 256];
        for z in 0..16 {
            for x in 0..16 {
                for y in (0..tall()).rev() {
                    if fills[volume.index(x, y, z)] != Fill::Air {
                        tops[(z * 16 + x) as usize] = y;
                        break;
                    }
                }
            }
        }
        let top_at = |x: i32, z: i32| tops[(z * 16 + x) as usize];
        let preliminary_volume = Volume::new([16, 1, 16], [min_x, 0, min_z], [1, 1, 1]);
        let preliminary = self.preliminary.sample_volume(&preliminary_volume);
        let ore_volume = Volume::new([16, ORE_LAYERS, 16], [min_x, ORE_FLOOR, min_z], [1, 1, 1]);
        let ore_density: Vec<(usize, Vec<f32>)> = self.ore_veins.iter().map(|n| (Arc::as_ptr(n) as usize, n.sample_volume(&ore_volume))).collect();
        let fluid = |fill: Fill| if fill == Fill::Water { WATER } else { LAVA };
        for x in 0..16 {
            for z in 0..16 {
                let (block_x, block_z) = (min_x + x, min_z + z);
                let mut column: Vec<Fill> = (0..tall()).map(|y| fills[volume.index(x, y, z)]).collect();
                let mut top = top_at(x, z);
                let gradient_x = top_at((x + 1).min(15), z) - top_at((x - 1).max(0), z);
                let gradient_z = top_at(x, (z + 1).min(15)) - top_at(x, (z - 1).max(0));
                let initial_height = low_y() + top + 1;
                let surface_biome = biomes.biome_at(block_x, initial_height, block_z).to_owned();
                if surface_biome == "eroded_badlands" {
                    self.eroded_badlands_extension(&mut column, &mut top, block_x, block_z);
                }
                let carved_column = carved.map(|c| &c[((z * 16 + x) * tall()) as usize..][..tall() as usize]);
                let mut context = Context {
                    x: block_x,
                    z: block_z,
                    y: 0,
                    gradient_x,
                    gradient_z,
                    surface_depth: self.surface_depth(block_x, block_z),
                    secondary: None,
                    min_surface_level: None,
                    stone_above: 0,
                    stone_below: 0,
                    water_height: i32::MIN,
                    biome: None,
                    chunk_x,
                    chunk_z,
                    preliminary: &preliminary,
                    biomes,
                    ore_density: &ore_density,
                };
                let (mut solid_above, mut fluid_height, mut next_ceiling) = (0, i32::MIN, i32::MAX);
                let mut carved_top = false;
                for yi in (0..=top).rev() {
                    let block_y = low_y() + yi;
                    let at = volume.index(x, yi, z);
                    let is_carved = carved_column.is_some_and(|c| c[yi as usize]);
                    match column[yi as usize] {
                        Fill::Air => {
                            solid_above = 0;
                            fluid_height = i32::MIN;
                            carved_top &= is_carved;
                            continue;
                        }
                        fill @ (Fill::Water | Fill::Lava) => {
                            if fluid_height == i32::MIN {
                                fluid_height = block_y + 1;
                            }
                            blocks[at] = fluid(fill);
                            carved_top &= is_carved;
                            continue;
                        }
                        Fill::Stone => {}
                    }
                    if yi <= next_ceiling {
                        next_ceiling = WAY_BELOW_MIN_Y;
                        for probe in (self.floor..yi).rev() {
                            if column[probe as usize] != Fill::Stone {
                                next_ceiling = probe + 1;
                                break;
                            }
                        }
                    }
                    solid_above += 1;
                    let solid_below = yi - next_ceiling + 1;
                    context.y = block_y;
                    context.biome = None;
                    context.stone_above = solid_above;
                    context.stone_below = solid_below;
                    context.water_height = fluid_height;
                    let mut block = self.apply(&self.rule, &mut context, block_x, block_y, block_z);
                    if is_carved && block != Some(self.carve_blocks.bedrock) {
                        match aquifer.compute_substance(block_x, block_y, block_z, 0.0) {
                            Some(Fill::Air) => {
                                carved_top |= solid_above == 1;
                                continue;
                            }
                            Some(fill @ (Fill::Water | Fill::Lava)) => {
                                carved_top |= solid_above == 1;
                                blocks[at] = fluid(fill);
                                if aquifer.should_schedule() {
                                    marked.push((block_x, block_y, block_z));
                                }
                                continue;
                            }
                            _ => {}
                        }
                    }
                    if carved_top {
                        if block == Some(self.carve_blocks.dirt) {
                            context.stone_above = 1;
                            context.stone_below = solid_below;
                            context.water_height = fluid_height;
                            context.biome = None;
                            block = self.apply(&self.rule, &mut context, block_x, block_y, block_z);
                        }
                        carved_top = false;
                    }
                    if let Some(state) = block {
                        blocks[at] = state;
                    }
                }
                if let Some((_, base)) = self.frozen_oceans.iter().find(|(name, _)| *name == surface_biome) {
                    let depth = context.surface_depth;
                    let floor = context.min_surface_level(depth);
                    self.frozen_ocean_extension(&mut blocks, &volume, carved_column, floor, *base, block_x, block_z, initial_height);
                }
            }
        }
        blocks
    }

    fn apply(&self, rule: &Rule, ctx: &mut Context<'_>, x: i32, y: i32, z: i32) -> Option<u16> {
        match rule {
            Rule::Block(id) => Some(*id),
            Rule::Bandlands => Some(self.band(x, y, z)),
            Rule::Sequence(rules) => rules.iter().find_map(|r| self.apply(r, ctx, x, y, z)),
            Rule::If(condition, then) => {
                if self.test(condition, ctx) {
                    self.apply(then, ctx, x, y, z)
                } else {
                    None
                }
            }
            Rule::OreVein(vein) => {
                // Veins only exist below y = 51, so only the lower part is worked out.
                if !(0..ORE_LAYERS).contains(&(y - ORE_FLOOR)) {
                    return None;
                }
                let volume = Volume::new([16, ORE_LAYERS, 16], [ctx.chunk_x * 16, ORE_FLOOR, ctx.chunk_z * 16], [1, 1, 1]);
                let at = volume.index(x - ctx.chunk_x * 16, y - ORE_FLOOR, z - ctx.chunk_z * 16);
                let lookup = |node: &Arc<Node>| -> &[f32] {
                    let key = Arc::as_ptr(node) as usize;
                    ctx.ore_density.iter().find(|(k, _)| *k == key).map_or(&[][..], |(_, v)| v.as_slice())
                };
                let density = lookup(&vein.density)[at];
                if density <= 0.0 {
                    return None;
                }
                let mut random = self.ore_random().at(x, y, z);
                if random.next_float() > density {
                    return None;
                }
                let richness = lookup(&vein.richness)[at];
                if random.next_float() < richness && vein.filler_gap.sample(x, y, z) < 0.0 {
                    return Some(if random.next_float() < vein.raw_chance { vein.raw } else { vein.ore });
                }
                Some(vein.filler)
            }
        }
    }

    fn ore_random(&self) -> AnyFactory {
        self.noise_random.from_hash_of("minecraft:ore").fork_positional()
    }

    fn test(&self, condition: &Cond, ctx: &mut Context<'_>) -> bool {
        match condition {
            Cond::Biome(names) => {
                let biome = ctx.biome();
                !biome.is_empty() && names.iter().any(|n| n == biome)
            }
            Cond::NoiseThreshold { noise, min, max, is_3d } => {
                let y = if *is_3d { f64::from(ctx.y) } else { 0.0 };
                let value = f64::from(noise.get(f64::from(ctx.x), y, f64::from(ctx.z)));
                value >= *min && value <= *max
            }
            Cond::YAbove { anchor, multiplier, add_stone_depth } => {
                ctx.y + if *add_stone_depth { ctx.stone_above } else { 0 } >= anchor + ctx.surface_depth * multiplier
            }
            Cond::Water { offset, multiplier, add_stone_depth } => {
                ctx.water_height == i32::MIN
                    || ctx.y + if *add_stone_depth { ctx.stone_above } else { 0 } >= ctx.water_height + offset + ctx.surface_depth * multiplier
            }
            Cond::StoneDepth { offset, add_surface_depth, secondary, ceiling } => {
                let depth = if *ceiling { ctx.stone_below } else { ctx.stone_above };
                let surface = if *add_surface_depth { ctx.surface_depth } else { 0 };
                let secondary_depth = if *secondary == 0 { 0 } else { map(ctx.secondary(self), -1.0, 1.0, 0.0, f64::from(*secondary)) as i32 };
                depth <= 1 + offset + surface + secondary_depth
            }
            Cond::VerticalGradient { random, below, above } => {
                if ctx.y <= *below {
                    return true;
                }
                if ctx.y >= *above {
                    return false;
                }
                let probability = map(f64::from(ctx.y), f64::from(*below), f64::from(*above), 1.0, 0.0);
                f64::from(random.at(ctx.x, ctx.y, ctx.z).next_float()) < probability
            }
            Cond::Not(inner) => !self.test(inner, ctx),
            Cond::Steep => ctx.gradient_x <= -4 || ctx.gradient_z >= 4,
            Cond::Hole => ctx.surface_depth <= 0,
            Cond::AbovePreliminarySurface => {
                let depth = ctx.surface_depth;
                ctx.y >= ctx.min_surface_level(depth)
            }
        }
    }

    /// Icebergs: columns of packed ice and snow rising from frozen seas.
    #[allow(clippy::too_many_arguments)]
    fn frozen_ocean_extension(&self, blocks: &mut [u16], volume: &Volume, carved: Option<&[bool]>, min_surface_level: i32, base_temperature: f32, x: i32, z: i32, height: i32) {
        let (fx, fz) = (f64::from(x), f64::from(z));
        let surface = (f64::from(self.iceberg_surface.get(fx, 0.0, fz)) * 8.25).abs();
        let pillar = f64::from(self.iceberg_pillar.get(fx * 1.28, 0.0, fz * 1.28) * 15.0_f32);
        let iceberg = surface.min(pillar);
        if iceberg <= 1.8 {
            return;
        }
        let roof = (f64::from(self.iceberg_roof.get(fx * 1.17, 0.0, fz * 1.17)) * 1.5).abs();
        let mut top = (iceberg * iceberg * 1.2).min((roof * 40.0).ceil() + 14.0);
        if self.frozen.modify(x, z, base_temperature) > 0.1 {
            top -= 2.0;
        }
        if top <= 2.0 {
            return;
        }
        let sea = f64::from(self.sea_level);
        let bottom = (sea - top - 7.0) as i32;
        top += sea;
        let top = top as i32;
        let mut random = self.noise_random.at(x, 0, z);
        let max_snow_depth = 2 + random.next_int_bounded(4);
        let min_snow_height = self.sea_level + 18 + random.next_int_bounded(10);
        let mut snow_depth = 0;
        let (min_x, min_z) = (volume.min[0], volume.min[2]);
        let mut y = height.max(top + 1);
        while y >= min_surface_level {
            if (low_y()..=high_y()).contains(&y) {
                let index = volume.index(x - min_x, y - low_y(), z - min_z);
                let block = blocks[index];
                let is_carved = carved.is_some_and(|c| c[(y - low_y()) as usize]);
                let melt_air = block == AIR && y < top && random.next_double() > 0.01;
                let grow = melt_air || (block == WATER && y > bottom && y < self.sea_level && random.next_double() > 0.15);
                if grow {
                    // Snow a cave keeps out still counts towards how deep the snow is.
                    let snow = snow_depth <= max_snow_depth && y > min_snow_height;
                    snow_depth += i32::from(snow);
                    if !is_carved {
                        blocks[index] = if snow { self.snow_block } else { self.packed_ice };
                    }
                }
            }
            y -= 1;
        }
    }

    /// Pillars of stone rising from eroded badlands, added to the shaped column.
    fn eroded_badlands_extension(&self, column: &mut [Fill], top_index: &mut i32, x: i32, z: i32) {
        let (fx, fz) = (f64::from(x), f64::from(z));
        let surface = (f64::from(self.badlands_surface.get(fx, 0.0, fz)) * 8.25).abs();
        let pillar = f64::from(self.badlands_pillar.get(fx * 0.2, 0.0, fz * 0.2) * 15.0_f32);
        let buffer = surface.min(pillar);
        if buffer <= 0.0 {
            return;
        }
        let floor = (f64::from(self.badlands_roof.get(fx * 0.75, 0.0, fz * 0.75)) * 1.5).abs();
        let top = 64.0 + (buffer * buffer * 2.5).min((floor * 50.0).ceil() + 24.0);
        let start = (top.floor() as i32).min(high_y());
        if low_y() + *top_index + 1 > start {
            return;
        }
        let mut y = start;
        while y >= low_y() && column[(y - low_y()) as usize] != Fill::Stone {
            if column[(y - low_y()) as usize] == Fill::Water {
                return;
            }
            y -= 1;
        }
        let mut y = start;
        while y >= low_y() && column[(y - low_y()) as usize] == Fill::Air {
            column[(y - low_y()) as usize] = Fill::Stone;
            *top_index = (*top_index).max(y - low_y());
            y -= 1;
        }
    }
}

fn generate_bands(random: &mut Random, ids: &[u16]) -> Vec<u16> {
    let [terracotta, orange, yellow, brown, red, white, light_gray] = ids else { panic!("seven band blocks") };
    let mut bands = vec![*terracotta; 192];
    let mut i = 0;
    while i < bands.len() {
        i += random.next_int_bounded(5) as usize + 1;
        if i < bands.len() {
            bands[i] = *orange;
        }
        i += 1;
    }
    let make = |random: &mut Random, bands: &mut Vec<u16>, base_width: i32, state: u16| {
        let count = random.next_int_between_inclusive(6, 15);
        for _ in 0..count {
            let width = base_width + random.next_int_bounded(3);
            let start = random.next_int_bounded(bands.len() as i32);
            let mut p = 0;
            while (start + p) < bands.len() as i32 && p < width {
                bands[(start + p) as usize] = state;
                p += 1;
            }
        }
    };
    make(random, &mut bands, 1, *yellow);
    make(random, &mut bands, 2, *brown);
    make(random, &mut bands, 1, *red);
    let white_count = random.next_int_between_inclusive(9, 15);
    let (mut n, mut start) = (0, 0);
    while n < white_count && (start as usize) < bands.len() {
        bands[start as usize] = *white;
        if start - 1 > 0 && random.next_boolean() {
            bands[(start - 1) as usize] = *light_gray;
        }
        if (start + 1) < bands.len() as i32 && random.next_boolean() {
            bands[(start + 1) as usize] = *light_gray;
        }
        n += 1;
        start += random.next_int_bounded(16) + 4;
    }
    bands
}
