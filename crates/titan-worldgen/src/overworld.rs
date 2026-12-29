//! The overworld's terrain: which blocks are stone, air, water or lava.

pub use crate::reach::{low_y, tall};
use std::sync::Arc;

use crate::aquifer::{Aquifer, AquiferConfig, Fill, GlobalFluid};
use crate::biome::{BiomeTable, Climate};
use crate::carver;
use crate::surface::{BiomeAt, SurfaceBuilder};
use crate::zoom;
use crate::density::{Data, Node, World};
use crate::feature::Decorator;
use crate::noise::Volume;


/// Which biome is where, for the surface rules.
pub struct BiomeSource {
    climate: Climate,
    table: std::sync::Arc<BiomeTable>,
    zoom_seed: i64,
}

type Cell3 = (i32, i32, i32);

thread_local! {
    /// The last lookup this thread made: the zoom seed, the cell and the biome.
    /// Asking again for the same cell gives the same answer (the table prefers
    /// the biome it found last), so going down a column does not repeat the work.
    static CLIMATE_CACHE: std::cell::RefCell<(i64, std::collections::HashMap<Cell3, crate::biome::Target>)> = std::cell::RefCell::new((0, std::collections::HashMap::new()));
    static LAST_LOOKUP: std::cell::Cell<Option<(i64, Cell3, usize)>> = const { std::cell::Cell::new(None) };
}

impl BiomeSource {
}

impl BiomeAt for BiomeSource {
    fn biome_at(&self, x: i32, y: i32, z: i32) -> &str {
        let cell = zoom::cell_for_block(self.zoom_seed, x, y, z);
        if let Some((seed, last_cell, index)) = LAST_LOOKUP.get() {
            if seed == self.zoom_seed && last_cell == cell {
                return self.table.name(index);
            }
        }
        // Each lookup goes to the table, as the game's does: where two biomes
        // are equally near, its answer depends on the lookup before.
        // The climate of a cell never changes, and the columns around share it.
        let target = CLIMATE_CACHE.with_borrow_mut(|(seed, cache)| {
            if *seed != self.zoom_seed || cache.len() > 8_000 {
                cache.clear();
                *seed = self.zoom_seed;
            }
            cache.entry(cell).or_insert_with(|| self.climate.sample(cell.0, cell.1, cell.2))
                .to_owned()
        });
        let index = self.table.find_index(&target);
        LAST_LOOKUP.set(Some((self.zoom_seed, cell, index)));
        self.table.name(index)
    }
}

/// Where a world's biomes come from.
pub enum Biomes {
    /// The one whose climate is nearest.
    Climate(Arc<BiomeTable>),
    /// The end's, by the height of its islands.
    End,
    /// Squares of each in turn, of this size (as a power of two, in chunks).
    Checkered(Arc<BiomeTable>, u32),
}

/// How the biome of a cell is chosen.
enum Picker {
    Climate,
    End(Arc<Node>),
    Checkered(u32),
}

/// What a flat world is made of (`FlatLevelGeneratorSettings`).
#[derive(Default)]
pub struct Flat {
    /// From the bottom up: blocks and how many layers of each.
    pub layers: Vec<(String, u32)>,
    pub biome: String,
    /// The sets of structures it has; all that suit its biome if none are given.
    pub structures: Option<Vec<String>>,
    /// Whether it has the features of its biome.
    pub features: bool,
    /// Whether it has lakes of lava.
    pub lakes: bool,
}

/// A flat world's one column.
struct Column {
    /// Every block of it, from the lowest the server's worlds have.
    blocks: Vec<u16>,
    /// Layers of what is no ground (grass, torches), laid last, where nothing else is.
    late: Vec<(i32, u16)>,
}

impl Column {
    fn fill(&self, y: i32) -> Fill {
        match self.blocks[y as usize] {
            crate::surface::AIR => Fill::Air,
            crate::surface::WATER => Fill::Water,
            crate::surface::LAVA => Fill::Lava,
            _ => Fill::Stone,
        }
    }

    /// Where the first layer above it all is.
    fn top(&self) -> i32 {
        self.blocks.iter().rposition(|b| *b != crate::surface::AIR).map_or(low_y(), |y| low_y() + y as i32 + 1)
    }
}

pub struct Overworld {
    flat: Option<Column>,
    surface: SurfaceBuilder,
    biomes: BiomeSource,
    final_density: Arc<Node>,
    aquifer: AquiferConfig,
    aquifer_random: crate::random::PositionalFactory,
    global: GlobalFluid,
    seed: i64,
    carvers: carver::Carvers,
    /// Whether water and lava lie at different heights underground (the overworld).
    aquifers: bool,
    /// The lowest layer it is generated in, and how many there are.
    range: (i32, i32),
    /// The lowest and the highest layer of the world itself.
    level: (i32, i32),
    /// It has no sea at all (the end).
    dry: bool,
    picker: Picker,
    decorator: Decorator,
    /// Whether the land is shaped to the structures on it.
    shape_land: bool,
    /// The top of each column of a chunk's bare land, for laying out structures.
    bare_tops: std::sync::Mutex<BareTops>,
    /// The blocks of the last few chunks of terrain a structure's layout looked into.
    unpacked: std::sync::Mutex<Vec<UnpackedChunk>>,
    structures: crate::structure::Structures,
    terrain: std::sync::Mutex<TerrainCache>,
    noise_biomes: std::sync::Mutex<NoiseBiomeCache>,
    decorations: std::sync::Mutex<DecorationCache>,
    /// When chunks were last made (for letting go of the caches when idle).
    last_used: std::sync::Mutex<std::time::Instant>,
}

/// What one chunk's features changed, as runs going up a column: `(chunk of
/// the nine and first block index, block, how many)`. Features mostly write
/// columns of the same block (water, leaves, kelp), so runs are far smaller
/// than one entry per block.
type Changes = Vec<(u32, u16, u16)>;

/// How many bits of a change's first number are the block's index in its chunk.
const INDEX_BITS: u32 = 20;
const INDEX: u32 = (1 << INDEX_BITS) - 1;

/// Calls `f(index, block)` for every change that lands in chunk `slot` of the nine.
fn changes_in(changes: &Changes, slot: u8, mut f: impl FnMut(u32, u16)) {
    for &(key, block, run) in changes {
        if (key >> INDEX_BITS) as u8 == slot {
            for i in 0..u32::from(run) {
                f((key & INDEX) + i, block);
            }
        }
    }
}

/// Nine made-up chunks after the nine real ones of a chunk's changes: the
/// blocks its structures put in each (most only build in the chunk itself; a
/// ruined portal is built whole from the chunk its middle lies in).
const STRUCTURE_SLOT: u32 = 9;

/// The most chunks whose feature changes are kept.
const DECORATION_CACHE: usize = 512;

/// Where each creature (or spawner) a chunk was made with stands, and its kind.
type Creatures = Vec<((i32, i32, i32), String)>;

#[derive(Default)]
struct DecorationCache {
    map: std::collections::HashMap<(i32, i32), Arc<Changes>>,
    /// The creatures and spawners noted while decorating, for the chunks that have any.
    creatures: std::collections::HashMap<(i32, i32), Arc<Creatures>>,
    order: std::collections::VecDeque<(i32, i32)>,
}

/// A chunk's shape, surface and caves, with the biome of each of its cells.
pub struct Terrain {
    /// The blocks, column by column, as runs of `(block, how many)`: a chunk is
    /// mostly tall runs of air, stone and water, so this is a small fraction of
    /// the 196 KB the plain list takes.
    runs: Vec<(u16, u16)>,
    biomes: Arc<Vec<[u16; 64]>>,
    heights: crate::feature::Heights,
    /// Fluid blocks the game ticks once the chunk exists (where aquifers meet).
    fluids: Vec<(i32, i32, i32)>,
}

impl Terrain {
    fn pack(blocks: &[u16]) -> Vec<(u16, u16)> {
        let mut runs: Vec<(u16, u16)> = Vec::new();
        for &block in blocks {
            match runs.last_mut() {
                Some((b, n)) if *b == block && *n < u16::MAX => *n += 1,
                _ => runs.push((block, 1)),
            }
        }
        runs.shrink_to_fit();
        runs
    }

    /// The blocks as a plain list again.
    fn blocks(&self) -> Vec<u16> {
        let mut out = Vec::with_capacity(self.runs.iter().map(|r| usize::from(r.1)).sum());
        for &(block, n) in &self.runs {
            out.resize(out.len() + usize::from(n), block);
        }
        out
    }
}

/// The most terrain chunks kept: each finished chunk needs the 5 by 5 around it.
const TERRAIN_CACHE: usize = 128;

#[derive(Default)]
struct NoiseBiomeCache {
    map: std::collections::HashMap<(i32, i32), Arc<Vec<[u16; 64]>>>,
    order: std::collections::VecDeque<(i32, i32)>,
}

/// The most chunks' biome cells kept (each chunk's surface needs its eight neighbours').
const NOISE_BIOME_CACHE: usize = 600;

/// What the surface rules ask about biomes: the stored 4 by 4 by 4 cells of
/// the nine chunks around one, with the game's per-block smoothing between them.
pub(crate) struct StoredBiomes<'a> {
    pub(crate) zoom_seed: i64,
    pub(crate) chunk: (i32, i32),
    pub(crate) cells: [Arc<Vec<[u16; 64]>>; 9],
    pub(crate) table: &'a BiomeTable,
}

impl StoredBiomes<'_> {
    fn cell(&self, qx: i32, qy: i32, qz: i32) -> u16 {
        let slot = (((qz >> 2) - self.chunk.1 + 1).clamp(0, 2) * 3 + ((qx >> 2) - self.chunk.0 + 1).clamp(0, 2)) as usize;
        let rel = (qy - (low_y() >> 2)).clamp(0, tall() / 4 - 1);
        self.cells[slot][(rel >> 2) as usize][((rel & 3) * 16 + (qz & 3) * 4 + (qx & 3)) as usize]
    }
}

impl BiomeAt for StoredBiomes<'_> {
    fn biome_at(&self, x: i32, y: i32, z: i32) -> &str {
        // A block takes the biome of one of the eight cells around it; where
        // they are all the same there is nothing to choose between.
        let (px, py, pz) = ((x - 2) >> 2, (y - 2) >> 2, (z - 2) >> 2);
        let first = self.cell(px, py, pz);
        let index = if (1..8).all(|c| self.cell(px + (c >> 2 & 1), py + (c >> 1 & 1), pz + (c & 1)) == first) {
            first
        } else {
            let (qx, qy, qz) = zoom::cell_for_block(self.zoom_seed, x, y, z);
            self.cell(qx, qy, qz)
        };
        self.table.name(usize::from(index))
    }
}

#[derive(Default)]
struct TerrainCache {
    map: std::collections::HashMap<(i32, i32), Arc<Terrain>>,
    order: std::collections::VecDeque<(i32, i32)>,
}

/// A chunk of terrain with its blocks laid out one by one.
type UnpackedChunk = ((i32, i32), Arc<Vec<u16>>);

/// The tops of the columns of chunks of bare land, by chunk.
type BareTops = std::collections::HashMap<(i32, i32), Arc<[[i32; 256]; 2]>>;

impl crate::structure::Land for Overworld {
    fn level(&self) -> (i32, i32) {
        self.level
    }

    fn top_y(&self, x: i32, z: i32) -> i32 {
        self.bare_tops_of(x >> 4, z >> 4)[0][((z & 15) * 16 + (x & 15)) as usize]
    }

    fn floor_y(&self, x: i32, z: i32) -> i32 {
        self.bare_tops_of(x >> 4, z >> 4)[1][((z & 15) * 16 + (x & 15)) as usize]
    }

    fn floor_heights(&self, chunk_x: i32, chunk_z: i32) -> [i32; 256] {
        self.terrain(chunk_x, chunk_z).heights[0]
    }

    fn noise_biome(&self, quart_x: i32, quart_y: i32, quart_z: i32) -> u16 {
        if let Some(picked) = self.picked(quart_x, quart_y, quart_z) {
            return picked;
        }
        self.biomes.table.find_index(&self.biomes.climate.sample(quart_x, quart_y, quart_z)) as u16
    }

    fn bare_column(&self, x: i32, z: i32) -> Vec<u8> {
        let fill = self.fill_chunk(x >> 4, z >> 4);
        let volume = Volume::new([16, tall(), 16], [(x >> 4) * 16, low_y(), (z >> 4) * 16], [1, 1, 1]);
        (0..tall())
            .map(|y| match fill[volume.index(x & 15, y, z & 15)] {
                Fill::Air => 0,
                Fill::Stone => 2,
                _ => 1,
            })
            .collect()
    }

    fn ground_at_or_below(&self, x: i32, y: i32, z: i32) -> i32 {
        let key = (x >> 4, z >> 4);
        let blocks = {
            let mut kept = self.unpacked.lock().unwrap_or_else(|e| e.into_inner());
            match kept.iter().find(|(k, _)| *k == key) {
                Some((_, blocks)) => blocks.clone(),
                None => {
                    let blocks = Arc::new(self.terrain(key.0, key.1).blocks());
                    if kept.len() >= 6 {
                        kept.remove(0);
                    }
                    kept.push((key, blocks.clone()));
                    blocks
                }
            }
        };
        let palette = self.surface.palette();
        let column = (((z & 15) * 16 + (x & 15)) * tall()) as usize;
        let mut y = y.min(low_y() + tall() - 1);
        while y > low_y() + 1 {
            let name = palette.name(blocks[column + (y - low_y()) as usize]);
            if !(name == "air" || name.starts_with("water") || matches!(name, "ice" | "packed_ice" | "blue_ice" | "frosted_ice")) {
                break;
            }
            y -= 1;
        }
        y
    }

    fn biome(&self, x: i32, y: i32, z: i32) -> u16 {
        let sections = self.noise_biomes(x >> 4, z >> 4);
        let quart_y = ((y >> 2) - (low_y() >> 2)).clamp(0, sections.len() as i32 * 4 - 1);
        sections[(quart_y / 4) as usize][((quart_y % 4) * 16 + ((z >> 2) & 3) * 4 + ((x >> 2) & 3)) as usize]
    }

    fn heights(&self, chunk_x: i32, chunk_z: i32) -> [i32; 256] {
        self.terrain(chunk_x, chunk_z).heights[1]
    }
}

impl Overworld {
    pub fn new(data: &Data, seed: i64) -> Self {
        Self::with_table(data, seed, std::sync::Arc::new(BiomeTable::load()))
    }

    /// Like [`new`](Self::new), sharing the biome table (and so the game's
    /// habit of remembering its last lookup) with other worlds.
    pub fn with_table(data: &Data, seed: i64, table: std::sync::Arc<BiomeTable>) -> Self {
        Self::with_settings(data, seed, table, "minecraft:overworld")
    }

    /// The overworld of one of the game's world types: `minecraft:overworld`, or
    /// `minecraft:amplified` (taller mountains, deeper valleys) or `minecraft:large_biomes`
    /// (every biome four times as wide). They differ only in their noise settings.
    pub fn with_settings(data: &Data, seed: i64, table: std::sync::Arc<BiomeTable>, name: &str) -> Self {
        Self::of(data, seed, name, Biomes::Climate(table), (-64, 319))
    }

    /// The nether, made by the same steps with the nether's settings (see [`crate::nether`]).
    pub fn nether(data: &Data, seed: i64) -> Self {
        Self::of(data, seed, "minecraft:nether", Biomes::Climate(Arc::new(BiomeTable::nether())), (0, 255))
    }

    /// The end, made by the same steps with the end's settings: no caves, no
    /// sea, end stone, and the biomes by the height of the islands.
    pub fn end(data: &Data, seed: i64) -> Self {
        Self::of(data, seed, "minecraft:end", Biomes::End, (0, 255))
    }

    /// A world made by the noise settings of this name (the game's or a data pack's), with
    /// these biomes; `level` is the lowest and the highest layer there is to build in.
    pub fn of(data: &Data, seed: i64, settings: &str, biomes: Biomes, level: (i32, i32)) -> Self {
        Self::made(data, seed, settings, biomes, level, None)
    }

    /// A flat world: layers, the same everywhere, with the structures and features it says.
    pub fn flat(data: &Data, seed: i64, flat: &Flat, level: (i32, i32)) -> Self {
        let biomes = Biomes::Checkered(Arc::new(BiomeTable::of_names(std::slice::from_ref(&flat.biome))), 0);
        // (Of the settings only the least is wanted: there is no noise in it.)
        Self::made(data, seed, "minecraft:end", biomes, level, Some(flat))
    }

    /// The features of a flat world's biome (`FlatLevelGeneratorSettings.adjustGenerationSettings`).
    fn flat_features(data: &Data, flat: &Flat, biomes: &[String]) -> Vec<Vec<Vec<String>>> {
        const LAKES: usize = 1;
        const UNDERGROUND_STRUCTURES: usize = 3;
        const SURFACE_STRUCTURES: usize = 4;
        let empty = flat.layers.iter().all(|(name, _)| name.trim_start_matches("minecraft:") == "air");
        let mut lists = Decorator::lists_of(data, biomes);
        for (list, biome) in lists.iter_mut().zip(biomes) {
            if !flat.features || (empty && biome.trim_start_matches("minecraft:") != "the_void") {
                list.clear();
            }
            for (step, features) in list.iter_mut().enumerate() {
                if matches!(step, UNDERGROUND_STRUCTURES | SURFACE_STRUCTURES) || (flat.lakes && step == LAKES) {
                    features.clear();
                }
            }
            if flat.lakes {
                list.resize(list.len().max(LAKES + 1), Vec::new());
                list[LAKES] = vec!["lake_lava_underground".to_owned(), "lake_lava_surface".to_owned()];
            }
        }
        lists
    }

    fn made(data: &Data, seed: i64, settings: &str, biomes: Biomes, level: (i32, i32), flat: Option<&Flat>) -> Self {
        let name = settings;
        let settings = data.settings_or_usual(name);
        let legacy = settings["legacy_random_source"] == true;
        let mut world = if legacy { World::new_legacy(data, seed) } else { World::new(data, seed) };
        let router = &settings["noise_router"];
        let final_density = world.inline(&router["final_density"]);
        let config = &settings["aquifers"];
        let aquifers = config.is_object();
        let none = serde_json::json!(0.0);
        // (Without aquifers these are never asked.)
        let mut part = |key: &str| world.inline(if aquifers { &config[key] } else { &none });
        let aquifer = AquiferConfig {
            barrier: part("barrier"),
            floodedness: part("fluid_level_floodedness"),
            spread: part("fluid_level_spread"),
            lava: part("lava"),
            exclusion: part("exclusion"),
            surface_level: part("surface_level"),
        };
        let sea_level = if flat.is_some() { -63 } else { crate::packs::whole(settings, "sea_level") };
        // The layers it is generated in, as far as this server's worlds reach.
        let bottom = (crate::packs::whole(&settings["noise"], "min_y") & !15).clamp(low_y(), low_y() + tall() - 16);
        let top = (bottom + (crate::packs::size(&settings["noise"], "height") & !15).max(16)).min(low_y() + tall()) - 1;
        let mut surface = SurfaceBuilder::of(data, &mut world, sea_level, name, (bottom, top));
        let (table, picker) = match biomes {
            Biomes::Climate(table) => (table, Picker::Climate),
            Biomes::Checkered(table, scale) => (table, Picker::Checkered(scale.min(62))),
            Biomes::End => (Arc::new(BiomeTable::end()), Picker::End(world.inline(&router["erosion"]))),
        };
        let biome_names: Vec<String> = (0..table.name_count()).map(|i| table.name(i).to_owned()).collect();
        let carvers = carver::Carvers::new(data, &biome_names, (bottom, top - bottom + 1), sea_level);
        // A flat world counts its heights from 0 up, wherever it begins (`FlatLevelSource.getMinY`).
        let generated = if flat.is_some() { (level.0.max(0), level.0.max(0) + (level.1 - level.0 + 1).min(384) - 1) } else { (bottom, top) };
        let bounds = crate::feature::Bounds { generated, level: (level.0.max(low_y()), level.1.min(low_y() + tall() - 1)), sea_level };
        let lists = flat.map_or_else(|| Decorator::lists_of(data, &biome_names), |f| Self::flat_features(data, f, &biome_names));
        // (Named before the decorator looks at every block there is.)
        let layers: Vec<u16> = flat.map(|f| f.layers.iter().flat_map(|(name, many)| std::iter::repeat_n(surface.palette_mut().id(name.trim_start_matches("minecraft:")), (*many).min(4096) as usize)).collect()).unwrap_or_default();
        let decorator = Decorator::in_range(data, seed, zoom::zoom_seed(seed), &biome_names, &lists, surface.palette_mut(), bounds);
        let mut structures = crate::structure::Structures::new(data, seed, &biome_names, generated, sea_level);
        if let Some(flat) = flat {
            structures = structures.of_flat(data, &biome_names, flat.structures.as_deref());
        }
        let flat = flat.map(|_| {
            let mut column = Column { blocks: vec![crate::surface::AIR; tall() as usize], late: Vec::new() };
            let flags = decorator.flags();
            for (y, block) in (bounds.level.0..=bounds.level.1).zip(layers) {
                if crate::feature::moves_in(&flags, block) {
                    column.blocks[(y - low_y()) as usize] = block;
                } else if block != crate::surface::AIR {
                    column.late.push((y, block));
                }
            }
            column
        });
        let biomes = BiomeSource { climate: Climate::of(data, &mut world, name), table, zoom_seed: zoom::zoom_seed(seed) };
        let fluid = settings["default_fluid"].as_str().unwrap_or("");
        let global = GlobalFluid { sea_level, lava_sea: fluid.contains("lava") };
        Self { flat, surface, biomes, final_density, aquifer, aquifer_random: world.random_factory("minecraft:aquifer").modern(), global, seed, carvers, aquifers, range: (bottom, top - bottom + 1), level: bounds.level, dry: fluid.contains("air"), picker, decorator, shape_land: true, bare_tops: std::sync::Mutex::new(std::collections::HashMap::new()), unpacked: std::sync::Mutex::new(Vec::new()), structures, terrain: std::sync::Mutex::new(TerrainCache::default()), noise_biomes: std::sync::Mutex::new(NoiseBiomeCache::default()), decorations: std::sync::Mutex::new(DecorationCache::default()), last_used: std::sync::Mutex::new(std::time::Instant::now()) }
    }

    /// The biome of a cell where the climate does not choose it.
    fn picked(&self, quart_x: i32, quart_y: i32, quart_z: i32) -> Option<u16> {
        match &self.picker {
            Picker::Climate => None,
            Picker::End(erosion) => Some(Self::end_biome(erosion, quart_x, quart_y, quart_z)),
            // `CheckerboardColumnBiomeSource`.
            Picker::Checkered(scale) => {
                let shift = (scale + 2).min(31);
                Some((i64::from(quart_x >> shift) + i64::from(quart_z >> shift)).rem_euclid(self.biomes.table.name_count() as i64) as u16)
            }
        }
    }

    /// The end's biome of a cell (`TheEndBiomeSource`): the main island's in the
    /// middle, else by the islands' height at a spot of the cell's chunk.
    fn end_biome(erosion: &Node, quart_x: i32, quart_y: i32, quart_z: i32) -> u16 {
        let (block_x, block_y, block_z) = (quart_x << 2, quart_y << 2, quart_z << 2);
        let (chunk_x, chunk_z) = (block_x >> 4, block_z >> 4);
        if i64::from(chunk_x) * i64::from(chunk_x) + i64::from(chunk_z) * i64::from(chunk_z) <= 4096 {
            return 0;
        }
        let height = f64::from(erosion.sample((chunk_x * 2 + 1) * 8, block_y, (chunk_z * 2 + 1) * 8));
        if height > 0.25 {
            1
        } else if height >= -0.0625 {
            2
        } else if height < -0.21875 {
            3
        } else {
            4
        }
    }

    /// Leaves out the caves and canyons (the chunks are then only shaped and surfaced).
    #[must_use]
    pub fn without_caves(mut self) -> Self {
        self.carvers = carver::Carvers::new(&Data::load(), &[], self.range, 0);
        self
    }

    /// The top of each column of a chunk's bare land: the highest block of any
    /// kind, and the highest solid one. A village asks for many columns of
    /// the same few chunks, so each chunk's are kept.
    fn bare_tops_of(&self, cx: i32, cz: i32) -> Arc<[[i32; 256]; 2]> {
        if let Some(tops) = self.bare_tops.lock().unwrap_or_else(|e| e.into_inner()).get(&(cx, cz)) {
            return tops.clone();
        }
        let fill = self.fill_chunk(cx, cz);
        let volume = Volume::new([16, tall(), 16], [cx * 16, low_y(), cz * 16], [1, 1, 1]);
        let mut tops = [[0i32; 256]; 2];
        for lz in 0..16 {
            for lx in 0..16 {
                let top = |solid: bool| (0..tall()).rev().find(|&y| if solid { matches!(fill[volume.index(lx, y, lz)], Fill::Stone) } else { !matches!(fill[volume.index(lx, y, lz)], Fill::Air) }).map_or(low_y() - 1, |y| low_y() + y);
                tops[0][(lz * 16 + lx) as usize] = top(false);
                tops[1][(lz * 16 + lx) as usize] = top(true);
            }
        }
        let tops = Arc::new(tops);
        let mut kept = self.bare_tops.lock().unwrap_or_else(|e| e.into_inner());
        if kept.len() >= 64 {
            kept.clear();
        }
        kept.insert((cx, cz), tops.clone());
        tops
    }

    /// Leaves the land as it is under structures (as the comparisons with the game's bare terrain need).
    #[must_use]
    pub fn without_land_shaping(mut self) -> Self {
        self.shape_land = false;
        self
    }

    /// The blocks of a finished chunk (shape, fluids and surface layers) as
    /// numbers into [`Overworld::palette`], in the game's order.
    pub fn generate_chunk(&self, chunk_x: i32, chunk_z: i32) -> Vec<u16> {
        self.generate_chunk_marked(chunk_x, chunk_z).0
    }

    /// Like [`generate_chunk`](Self::generate_chunk), also giving the fluid
    /// blocks the game would tick once the chunk exists.
    pub fn generate_chunk_marked(&self, chunk_x: i32, chunk_z: i32) -> (Vec<u16>, Vec<(i32, i32, i32)>) {
        if let Some(flat) = &self.flat {
            return (flat.blocks.repeat(256), Vec::new());
        }
        let beard = if self.shape_land { self.structures.beard(chunk_x, chunk_z, self) } else { None };
        let (fills, mut aquifer, _, mut marked) = self.shape_chunk(chunk_x, chunk_z, beard.as_ref());
        // The caves and canyons are worked out first; the layers are then made
        // in one pass that knows which blocks were dug.
        let carved = if !self.carvers.is_empty() {
            let mask = self.carvers.carve(self.seed, chunk_x, chunk_z, &|x, z| crate::structure::Land::noise_biome(self, x * 4, 0, z * 4));
            (!mask.is_empty()).then(|| {
                let mut bits = vec![false; 256 * tall() as usize];
                for (x, z, bottom, top) in mask.runs() {
                    for y in bottom..=top {
                        bits[((z * 16 + x) * tall() + (y - low_y())) as usize] = true;
                    }
                }
                bits
            })
        } else {
            None
        };
        let stored = StoredBiomes {
            zoom_seed: self.biomes.zoom_seed,
            chunk: (chunk_x, chunk_z),
            cells: std::array::from_fn(|i| self.noise_biomes(chunk_x + (i % 3) as i32 - 1, chunk_z + (i / 3) as i32 - 1)),
            table: &self.biomes.table,
        };
        let blocks = self.surface.fill_chunk(chunk_x, chunk_z, &fills, carved.as_deref(), &mut aquifer, &mut marked, &stored);
        (blocks, marked)
    }

    /// The biome of each 4 by 4 by 4 cell of a chunk (see [`chunk_biomes`](Self::chunk_biomes)),
    /// kept: a chunk's surface needs its neighbours' cells too.
    fn noise_biomes(&self, cx: i32, cz: i32) -> Arc<Vec<[u16; 64]>> {
        if let Some(found) = self.noise_biomes.lock().unwrap_or_else(|e| e.into_inner()).map.get(&(cx, cz)) {
            return found.clone();
        }
        let made = Arc::new(self.chunk_biomes(cx, cz));
        let mut cache = self.noise_biomes.lock().unwrap_or_else(|e| e.into_inner());
        if cache.map.insert((cx, cz), made.clone()).is_none() {
            cache.order.push_back((cx, cz));
            while cache.order.len() > NOISE_BIOME_CACHE {
                if let Some(old) = cache.order.pop_front() {
                    cache.map.remove(&old);
                }
            }
        }
        made
    }

    /// A chunk's terrain, from the cache when it is there.
    fn terrain(&self, cx: i32, cz: i32) -> Arc<Terrain> {
        *self.last_used.lock().unwrap_or_else(|e| e.into_inner()) = std::time::Instant::now();
        if let Some(found) = self.terrain.lock().unwrap_or_else(|e| e.into_inner()).map.get(&(cx, cz)) {
            return found.clone();
        }
        let (blocks, fluids) = self.generate_chunk_marked(cx, cz);
        let heights = crate::feature::Region::heights_of(&blocks, &self.decorator.flags());
        let made = Arc::new(Terrain { runs: Terrain::pack(&blocks), biomes: self.noise_biomes(cx, cz), heights, fluids });
        let mut cache = self.terrain.lock().unwrap_or_else(|e| e.into_inner());
        if cache.map.insert((cx, cz), made.clone()).is_none() {
            cache.order.push_back((cx, cz));
            while cache.order.len() > TERRAIN_CACHE {
                if let Some(old) = cache.order.pop_front() {
                    cache.map.remove(&old);
                }
            }
        }
        made
    }

    /// The terrain of the nine chunks around `(cx, cz)`, ready for features.
    pub fn region_around(&self, cx: i32, cz: i32) -> crate::feature::Region {
        let mut chunks = Vec::with_capacity(9);
        for dz in -1..=1 {
            for dx in -1..=1 {
                let terrain = self.terrain(cx + dx, cz + dz);
                chunks.push(crate::feature::ChunkInput { blocks: Arc::new(terrain.blocks()), biomes: terrain.biomes.clone(), heights: terrain.heights });
            }
        }
        crate::feature::Region::new((cx, cz), chunks, self.decorator.zoom_seed(), self.decorator.flags())
    }

    /// What the features of chunk `(cx, cz)` change in it and its neighbours,
    /// placed on plain terrain. Kept, since each chunk's changes are needed by
    /// the nine chunks they reach.
    fn decoration(&self, cx: i32, cz: i32) -> Arc<Changes> {
        if let Some(found) = self.decorations.lock().unwrap_or_else(|e| e.into_inner()).map.get(&(cx, cz)) {
            return found.clone();
        }
        let mut region = self.region_around(cx, cz);
        self.decorator.decorate_with(&mut region, &self.structures.reaching(cx, cz, self));
        for &(y, block) in self.flat.iter().flat_map(|f| &f.late) {
            for (x, z) in (0..256).map(|i| (cx * 16 + (i & 15), cz * 16 + (i >> 4))) {
                if region.get(x, y, z) == crate::surface::AIR {
                    region.set(x, y, z, block);
                }
            }
        }
        // Features often write the same block several times; only the last write
        // matters, and keeping just that makes this a fraction of the size.
        let by_structure = region.take_structure_writes();
        let creatures = region.take_creatures();
        let mut last: std::collections::HashMap<(u8, u32), u16> = std::collections::HashMap::new();
        for (slot, index, block) in region.into_changes() {
            last.insert((slot, index), block);
        }
        // What a structure put in a chunk is listed once more, as a chunk after
        // the nine: it is laid over whatever the neighbours' features put there.
        let structure_blocks: Vec<(u32, u16)> = by_structure.iter().filter_map(|&(slot, index)| Some(((STRUCTURE_SLOT + u32::from(slot)) << INDEX_BITS | index, *last.get(&(slot, index))?))).collect();
        // A write that leaves the terrain as it was is not a change at all.
        let mut original: [Option<Vec<u16>>; 9] = Default::default();
        last.retain(|&(slot, index), block| {
            let blocks = original[usize::from(slot)].get_or_insert_with(|| self.terrain(cx + i32::from(slot % 3) - 1, cz + i32::from(slot / 3) - 1).blocks());
            blocks[index as usize] != *block
        });
        let mut single: Vec<(u32, u16)> = last.into_iter().map(|((slot, index), block)| (u32::from(slot) << INDEX_BITS | index, block)).collect();
        single.extend(structure_blocks);
        single.sort_unstable();
        let mut changes: Changes = Vec::new();
        for (key, block) in single {
            match changes.last_mut() {
                // The next block up the same column, the same kind: one longer.
                Some((start, b, run)) if *b == block && *start + u32::from(*run) == key && (key & INDEX) % tall() as u32 != 0 && *run < u16::MAX => *run += 1,
                _ => changes.push((key, block, 1)),
            }
        }
        changes.shrink_to_fit();
        let made = Arc::new(changes);
        let mut cache = self.decorations.lock().unwrap_or_else(|e| e.into_inner());
        if !creatures.is_empty() {
            cache.creatures.insert((cx, cz), Arc::new(creatures));
        }
        if cache.map.insert((cx, cz), made.clone()).is_none() {
            cache.order.push_back((cx, cz));
            while cache.order.len() > DECORATION_CACHE {
                if let Some(old) = cache.order.pop_front() {
                    cache.map.remove(&old);
                    cache.creatures.remove(&old);
                }
            }
        }
        made
    }

    /// A chunk as the game finishes it: its terrain plus everything the
    /// features of the chunk and its eight neighbours put into it. Each
    /// neighbour's features are placed on the plain terrain, so the result
    /// does not depend on the order chunks are made in.
    pub fn finished_chunk(&self, cx: i32, cz: i32) -> Vec<u16> {
        let mut out = self.terrain(cx, cz).blocks();
        let palette = self.surface.palette();
        let mut weights: std::collections::HashMap<u16, u8> = std::collections::HashMap::new();
        let mut taken: std::collections::HashMap<u32, u8> = std::collections::HashMap::new();
        for dz in -1..=1 {
            for dx in -1..=1 {
                // This chunk, as seen from the neighbour that placed the features.
                let slot = ((1 - dz) * 3 + (1 - dx)) as u8;
                changes_in(&self.decoration(cx + dx, cz + dz), slot, |index, block| {
                    // Each chunk's features are worked out without sight of the next chunk's, so
                    // two may want the same block. In the game the second would have found it
                    // taken: a trunk stays against anything, and leaves against all but a trunk.
                    let weight = *weights.entry(block).or_insert_with(|| {
                        let name = palette.name(block);
                        let name = name.split('[').next().unwrap_or(name);
                        if name.ends_with("_log") || name.ends_with("_wood") || name.ends_with("_stem") || name.ends_with("_hyphae") {
                            3
                        } else if name.ends_with("_leaves") {
                            2
                        } else {
                            u8::from(name != "air" && name != "water" && name != "lava")
                        }
                    });
                    if weight > 0 && taken.get(&index).is_some_and(|there| *there > weight) {
                        return;
                    }
                    if weight >= 2 {
                        taken.insert(index, weight);
                    } else if weight == 0 {
                        taken.remove(&index);
                    }
                    out[index as usize] = block;
                });
            }
        }
        // A structure's blocks win over what features of the chunks around put in
        // their place, and a plant left standing on a structure's floor or path goes.
        let plant = |id: u16| {
            let name = palette.name(id);
            let name = name.split('[').next().unwrap_or(name);
            matches!(name, "short_grass" | "tall_grass" | "fern" | "large_fern" | "dandelion" | "poppy" | "blue_orchid" | "allium" | "azure_bluet" | "oxeye_daisy" | "cornflower" | "lily_of_the_valley" | "sunflower" | "lilac" | "rose_bush" | "peony" | "bush" | "firefly_bush" | "wildflowers" | "pink_petals" | "leaf_litter" | "dead_bush" | "short_dry_grass" | "tall_dry_grass" | "sweet_berry_bush")
                || name.ends_with("_tulip")
        };
        let soil = |id: u16| matches!(palette.name(id), "grass_block" | "dirt" | "coarse_dirt" | "podzol" | "farmland" | "moss_block" | "mud" | "mycelium" | "rooted_dirt" | "pale_moss_block") || palette.name(id).starts_with("grass_block") || palette.name(id).starts_with("farmland");
        let mut placed: Vec<u32> = Vec::new();
        for dz in -1..=1 {
            for dx in -1..=1 {
                let slot = STRUCTURE_SLOT as u8 + ((1 - dz) * 3 + (1 - dx)) as u8;
                changes_in(&self.decoration(cx + dx, cz + dz), slot, |index, block| {
                    out[index as usize] = block;
                    placed.push(index);
                });
            }
        }
        for index in placed {
            let mut above = index as usize + 1;
            // Up the same column, while it is a plant that the block below cannot hold.
            if above % tall() as usize != 0 && plant(out[above]) && !soil(out[index as usize]) {
                while above % tall() as usize != 0 && plant(out[above]) {
                    out[above] = crate::surface::AIR;
                    above += 1;
                }
            }
        }
        out
    }

    /// Adds the features of the middle chunk of a region.
    pub fn decorate(&self, region: &mut crate::feature::Region) {
        self.decorator.decorate(region);
    }

    /// Adds the features of chunk `(cx, cz)`, the middle of `region`, and the
    /// parts of structures that lie in it.
    pub fn decorate_with_structures(&self, region: &mut crate::feature::Region, cx: i32, cz: i32) {
        self.decorator.decorate_with(region, &self.structures.reaching(cx, cz, self));
    }

    /// The structure whose piece holds the block at a spot, if one does (where
    /// a structure brings its own creatures, as a fortress does).
    /// Leaves every structure out of the land (`generate-structures=false`). They can still be placed by name.
    pub fn leave_out_structures(&mut self) {
        self.structures.leave_out();
    }

    /// The names of the structures whose boxes touch a chunk.
    pub fn structures_touching(&self, cx: i32, cz: i32) -> Vec<String> {
        self.structures.reaching(cx, cz, self).iter().map(|s| s.name.clone()).collect()
    }

    /// The chunk a structure of one of `names` starts in, whose bounds (all its pieces
    /// together) hold the block, if one does (the game's `StructureManager.getStructureAt`).
    pub fn structure_start_around(&self, names: &[&str], x: i32, y: i32, z: i32) -> Option<(i32, i32)> {
        let starts = self.structures.reaching(x >> 4, z >> 4, self);
        starts
            .iter()
            .filter(|s| names.contains(&s.name.as_str()) && !s.pieces.is_empty())
            .find(|s| {
                let low = |i: usize| s.pieces.iter().map(|p| p.bounds[i]).min().unwrap_or(0);
                let high = |i: usize| s.pieces.iter().map(|p| p.bounds[i]).max().unwrap_or(0);
                (low(0)..=high(3)).contains(&x) && (low(1)..=high(4)).contains(&y) && (low(2)..=high(5)).contains(&z)
            })
            .map(|s| s.chunk)
    }

    pub fn structure_at(&self, x: i32, y: i32, z: i32) -> Option<String> {
        let starts = self.structures.reaching(x >> 4, z >> 4, self);
        starts
            .iter()
            .find(|s| s.pieces.iter().any(|p| (p.bounds[0]..=p.bounds[3]).contains(&x) && (p.bounds[1]..=p.bounds[4]).contains(&y) && (p.bounds[2]..=p.bounds[5]).contains(&z)))
            .map(|s| s.name.clone())
    }

    /// The chests and other containers structures put in a chunk, each with
    /// the loot table it is to be filled from.
    pub fn chunk_loot(&self, cx: i32, cz: i32) -> Vec<((i32, i32, i32), String)> {
        let starts = self.structures.reaching(cx, cz, self);
        if starts.is_empty() {
            return Vec::new();
        }
        let mut region = self.region_around(cx, cz);
        self.decorator.decorate_with(&mut region, &starts);
        region.take_loot()
    }

    /// The creatures the structures in a chunk come with (a village's
    /// villagers, cats, golems and animals): where each stands and its kind.
    /// Dungeons' spawners are among them, as `<creature>_spawner`.
    pub fn chunk_creatures(&self, cx: i32, cz: i32) -> Vec<((i32, i32, i32), String)> {
        {
            let cache = self.decorations.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(found) = cache.creatures.get(&(cx, cz)) {
                return found.to_vec();
            }
            if cache.map.contains_key(&(cx, cz)) {
                return Vec::new();
            }
        }
        self.decoration(cx, cz);
        self.decorations.lock().unwrap_or_else(|e| e.into_inner()).creatures.get(&(cx, cz)).map(|c| c.to_vec()).unwrap_or_default()
    }

    /// The stronghold nearest a block, as the middle of the chunk it starts in.
    pub fn nearest_stronghold(&self, x: i32, z: i32) -> Option<(i32, i32)> {
        let (cx, cz) = self.structures.nearest_ring_place(x >> 4, z >> 4, self)?;
        Some((cx * 16 + 8, cz * 16 + 8))
    }

    /// The nearest structure of a kind to a block (see [`Structures::nearest`]), as the middle of the chunk it starts in.
    pub fn nearest_structure(&self, name: &str, x: i32, z: i32, most_blocks: i32) -> Option<(i32, i32)> {
        let (cx, cz) = self.structures.nearest(name, x >> 4, z >> 4, most_blocks / 16, self)?;
        Some((cx * 16 + 8, cz * 16 + 8))
    }

    /// The name of the biome at a block, as the game's `Level.getBiome` gives it, worked out
    /// on its own (for sketching a map from the biomes).
    pub fn biome_name_at(&self, x: i32, y: i32, z: i32) -> &str {
        self.biomes.biome_at(x, y, z)
    }

    /// The chunk an explorer map of one of `names` leads to (see [`crate::structure`]'s `nearest_for_map`).
    pub fn structure_for_map(&self, names: &[&str], x: i32, z: i32, rings: i32, taken: &dyn Fn((i32, i32)) -> bool) -> Option<((i32, i32), (i32, i32))> {
        self.structures.nearest_for_map(names, x, z, rings, taken, self)
    }

    /// What there is to place by name: structures, pools, templates and features.
    pub fn structures(&self) -> &crate::structure::Structures {
        &self.structures
    }

    /// The structures that start in a chunk.
    pub fn structures_starting_in(&self, cx: i32, cz: i32) -> crate::structure::Starts {
        self.structures.starting_in(cx, cz, self)
    }

    /// Lets go of the kept terrain and feature changes if no chunk was made for
    /// `idle` (they are only worth keeping while chunks are being made).
    pub fn trim_if_idle(&self, idle: std::time::Duration) -> bool {
        if self.last_used.lock().unwrap_or_else(|e| e.into_inner()).elapsed() < idle {
            return false;
        }
        *self.terrain.lock().unwrap_or_else(|e| e.into_inner()) = TerrainCache::default();
        *self.noise_biomes.lock().unwrap_or_else(|e| e.into_inner()) = NoiseBiomeCache::default();
        let mut decorations = self.decorations.lock().unwrap_or_else(|e| e.into_inner());
        let kept = decorations.map.len();
        *decorations = DecorationCache::default();
        kept > 0
    }

    /// Bytes held by the three caches (terrain, biome cells, feature changes), with how many chunks each holds.
    pub fn cache_bytes(&self) -> [(usize, usize); 3] {
        let terrain = self.terrain.lock().unwrap_or_else(|e| e.into_inner());
        let biomes = self.noise_biomes.lock().unwrap_or_else(|e| e.into_inner());
        let decorations = self.decorations.lock().unwrap_or_else(|e| e.into_inner());
        [
            (terrain.map.len(), terrain.map.values().map(|t| t.runs.capacity() * 4 + std::mem::size_of::<Terrain>() + t.fluids.capacity() * 12).sum()),
            (biomes.map.len(), biomes.map.values().map(|b| b.capacity() * 128).sum()),
            (decorations.map.len(), decorations.map.values().map(|d| d.capacity() * std::mem::size_of::<(u32, u16, u16)>()).sum()),
        ]
    }

    /// The fluid blocks of chunk `(cx, cz)` that should be ticked once it exists, as
    /// the game does for the places where aquifers meet.
    pub fn fluid_updates(&self, cx: i32, cz: i32) -> Vec<(i32, i32, i32)> {
        let mut out = self.terrain(cx, cz).fluids.clone();
        // Springs the features made (a falling source of water or lava) start to flow.
        let palette = self.palette();
        for dz in -1..=1 {
            for dx in -1..=1 {
                let slot = ((1 - dz) * 3 + (1 - dx)) as u8;
                changes_in(&self.decoration(cx + dx, cz + dz), slot, |index, block| {
                    if palette.name(block).ends_with("[level=8]") {
                        let (column, y) = (index as i32 / tall(), index as i32 % tall());
                        let (x, z) = (column % 16, column / 16);
                        out.push((cx * 16 + x, low_y() + y, cz * 16 + z));
                    }
                });
            }
        }
        out
    }

    /// How many terrain chunks and feature changes are being kept (for measuring memory).
    pub fn cache_stats(&self) -> (usize, usize, usize) {
        let terrain = self.terrain.lock().unwrap_or_else(|e| e.into_inner()).map.len();
        let cache = self.decorations.lock().unwrap_or_else(|e| e.into_inner());
        (terrain, cache.map.len(), cache.map.values().map(|c| c.len()).sum())
    }

    pub fn decorator(&self) -> &Decorator {
        &self.decorator
    }

    /// The biome of every 4 by 4 by 4 cell of a chunk, as numbers for
    /// [`biome_name`](Self::biome_name): 24 sections from the bottom up, each
    /// with its 64 cells ordered layer by layer, then row by row. The cells
    /// are looked up in the order the game does it.
    pub fn chunk_biomes(&self, chunk_x: i32, chunk_z: i32) -> Vec<[u16; 64]> {
        let mut sections = vec![[0u16; 64]; crate::reach::section_count()];
        if !matches!(self.picker, Picker::Climate) {
            for (section, cells) in sections.iter_mut().enumerate() {
                let quart_y = (low_y() >> 2) + section as i32 * 4;
                for x in 0..4 {
                    for y in 0..4 {
                        for z in 0..4 {
                            cells[(y * 16 + z * 4 + x) as usize] = self.picked(chunk_x * 4 + x, quart_y + y, chunk_z * 4 + z).unwrap_or(0);
                        }
                    }
                }
            }
            return sections;
        }
        // These lookups move the table's memory of its last answer.
        LAST_LOOKUP.set(None);
        // Each column's climate is worked out once; the table is then asked
        // cell by cell in the order the game asks, since where two biomes
        // are equally near its answer depends on the lookup before.
        let columns: Vec<crate::biome::ClimateColumn<'_>> = (0..16).map(|i| self.biomes.climate.column(chunk_x * 4 + i / 4, chunk_z * 4 + i % 4)).collect();
        for (section, cells) in sections.iter_mut().enumerate() {
            let quart_y = (low_y() >> 2) + section as i32 * 4;
            for x in 0..4 {
                for y in 0..4 {
                    for z in 0..4 {
                        let target = columns[(x * 4 + z) as usize].at(quart_y + y);
                        cells[(y * 16 + z * 4 + x) as usize] = self.biomes.table.find_index(&target) as u16;
                    }
                }
            }
        }
        LAST_LOOKUP.set(None);
        sections
    }

    /// The biome of every block of a chunk, as the game stores them since 26.4: for
    /// each of the 24 sections, 4096 numbers ordered layer by layer, then row by row.
    pub fn chunk_block_biomes(&self, chunk_x: i32, chunk_z: i32) -> Vec<Vec<u16>> {
        let cells: [Arc<Vec<[u16; 64]>>; 9] = std::array::from_fn(|slot| self.noise_biomes(chunk_x + (slot as i32 % 3) - 1, chunk_z + (slot as i32 / 3) - 1));
        block_biomes(&cells, self.biomes.zoom_seed, chunk_x, chunk_z)
    }

    pub fn biome_name(&self, index: u16) -> &str {
        self.biomes.table.name(usize::from(index))
    }

    /// Whether it is layers, the same everywhere.
    pub fn is_flat(&self) -> bool {
        self.flat.is_some()
    }

    /// The layer the sea reaches up to.
    pub fn sea_level(&self) -> i32 {
        self.global.sea_level
    }

    /// How many biomes the table knows.
    pub fn biome_count(&self) -> usize {
        self.biomes.table.name_count()
    }

    /// Roughly how high the ground is at a column, for spawning and for
    /// lighting the edges of the next chunk over.
    pub fn surface_estimate(&self, x: i32, z: i32) -> i32 {
        if let Some(flat) = &self.flat {
            return flat.top() - 1;
        }
        if !self.aquifers {
            return self.range.0 + self.range.1 - 1;
        }
        let (qx, qz) = ((x >> 2) << 2, (z >> 2) << 2);
        self.aquifer.surface_level.sample(qx, 0, qz).floor() as i32
    }

    pub fn palette(&self) -> &crate::surface::Palette {
        self.surface.palette()
    }

    /// The blocks of a chunk, in the game's order: for each row `z`, each
    /// column `x`, from the bottom up.
    pub fn fill_chunk(&self, chunk_x: i32, chunk_z: i32) -> Vec<Fill> {
        self.shape_chunk(chunk_x, chunk_z, None).0
    }

    #[allow(clippy::type_complexity)]
    fn shape_chunk(&self, chunk_x: i32, chunk_z: i32, beard: Option<&crate::structure::Beard>) -> (Vec<Fill>, Aquifer<'_>, Volume, Vec<(i32, i32, i32)>) {
        let volume = Volume::new([16, tall(), 16], [chunk_x * 16, low_y(), chunk_z * 16], [1, 1, 1]);
        if let Some(flat) = &self.flat {
            let column: Vec<Fill> = (0..tall()).map(|y| flat.fill(y)).collect();
            return (column.repeat(256), Aquifer::disabled(&self.aquifer, self.global), volume, Vec::new());
        }
        if !self.aquifers {
            let fluid = |y: i32| match self.global.at(y) {
                at if y >= at.level || self.dry => Fill::Air,
                at if at.fluid == crate::aquifer::Fluid::Lava => Fill::Lava,
                _ => Fill::Water,
            };
            let fills = crate::nether::shape(&self.final_density, chunk_x, chunk_z, beard, self.range, fluid);
            return (fills, Aquifer::disabled(&self.aquifer, self.global), volume, Vec::new());
        }
        // Only the layers this world is made in; there is nothing above or below them.
        let own = Volume::new([16, self.range.1, 16], [chunk_x * 16, self.range.0, chunk_z * 16], [1, 1, 1]);
        let density = self.final_density.sample_volume(&own);
        let mut aquifer = Aquifer::new(&self.aquifer, self.aquifer_random, self.global, &own);
        let mut blocks = vec![Fill::Air; volume.len()];
        let mut marked = Vec::new();
        for z in 0..16 {
            for x in 0..16 {
                for y in (0..self.range.1).rev() {
                    let index = own.index(x, y, z);
                    // Near a village the land is shaped to its pieces.
                    let shaped = match beard {
                        Some(beard) => density[index] + beard.at(own.block(0, x), own.block(1, y), own.block(2, z)),
                        None => density[index],
                    };
                    let fill = aquifer.compute_substance(own.block(0, x), own.block(1, y), own.block(2, z), f64::from(shaped));
                    blocks[volume.index(x, y + self.range.0 - low_y(), z)] = fill.unwrap_or(Fill::Stone);
                    if aquifer.should_schedule() && matches!(fill, Some(Fill::Water | Fill::Lava)) {
                        marked.push((own.block(0, x), own.block(1, y), own.block(2, z)));
                    }
                }
            }
        }
        (blocks, aquifer, volume, marked)
    }
}

/// The biome of every block of a chunk, from the 4 by 4 by 4 cells of it and
/// its eight neighbours (`cells`, row by row from the north-west).
pub(crate) fn block_biomes(cells: &[Arc<Vec<[u16; 64]>>; 9], zoom_seed: i64, chunk_x: i32, chunk_z: i32) -> Vec<Vec<u16>> {
    // The biome of a 4-block cell, from this chunk's or a neighbour's cells.
    let cell = |qx: i32, qy: i32, qz: i32| {
        let slot = (((qz >> 2) - chunk_z + 1).clamp(0, 2) * 3 + ((qx >> 2) - chunk_x + 1).clamp(0, 2)) as usize;
        let rel = (qy - (low_y() >> 2)).clamp(0, tall() / 4 - 1);
        cells[slot][(rel >> 2) as usize][((rel & 3) * 16 + (qz & 3) * 4 + (qx & 3)) as usize]
    };
    (0..tall() / 16)
        .map(|section| {
            // A block takes the biome of one of the eight cells around it.
            // Where all eight are the same biome there is nothing to choose,
            // which is most of the world; only the rest is worked out block by block.
            let base = ((chunk_x * 16 - 2) >> 2, (low_y() + section * 16 - 2) >> 2, (chunk_z * 16 - 2) >> 2);
            let mut same = [None; 125];
            for (i, entry) in same.iter_mut().enumerate() {
                let (px, py, pz) = (base.0 + (i / 25) as i32, base.1 + (i / 5 % 5) as i32, base.2 + (i % 5) as i32);
                let first = cell(px, py, pz);
                if (1..8).all(|c| cell(px + (c >> 2 & 1), py + (c >> 1 & 1), pz + (c & 1)) == first) {
                    *entry = Some(first);
                }
            }
            let mut out = Vec::with_capacity(4096);
            for ly in 0..16 {
                for lz in 0..16 {
                    for lx in 0..16 {
                        let (x, y, z) = (chunk_x * 16 + lx, low_y() + section * 16 + ly, chunk_z * 16 + lz);
                        let at = (((x - 2) >> 2) - base.0, ((y - 2) >> 2) - base.1, ((z - 2) >> 2) - base.2);
                        out.push(match same[(at.0 * 25 + at.1 * 5 + at.2) as usize] {
                            Some(biome) => biome,
                            None => {
                                let (qx, qy, qz) = zoom::cell_for_block(zoom_seed, x, y, z);
                                cell(qx, qy, qz)
                            }
                        });
                    }
                }
            }
            out
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The game's "overworld" kind of flat world, and one with nothing in it.
    #[test]
    fn flat_worlds_have_what_they_say() {
        let data = Data::load();
        let layers = |l: &[(&str, u32)]| l.iter().map(|(n, m)| (format!("minecraft:{n}"), *m)).collect::<Vec<_>>();
        let sets = |l: &[&str]| Some(l.iter().map(|n| format!("minecraft:{n}")).collect::<Vec<_>>());
        let flat = Flat { layers: layers(&[("bedrock", 1), ("stone", 59), ("dirt", 3), ("grass_block", 1), ("short_grass", 1)]), biome: "plains".into(), structures: sets(&["villages", "strongholds"]), features: true, lakes: true };
        let world = Overworld::flat(&data, 7, &flat, (-64, 319));
        assert_eq!(world.surface_estimate(5, 5), -1);
        let (x, z) = world.nearest_structure("village", 0, 0, 1600).expect("a village");
        assert!(world.nearest_structure("mineshaft", 0, 0, 1600).is_none(), "only the sets it names");
        assert_ne!(world.nearest_stronghold(0, 0), None);
        let names = |world: &Overworld, cx: i32, cz: i32| -> std::collections::HashMap<String, usize> {
            let mut found = std::collections::HashMap::new();
            for b in world.finished_chunk(cx, cz) {
                *found.entry(world.palette().name(b).split('[').next().unwrap_or("").to_owned()).or_default() += 1;
            }
            found
        };
        let village = names(&world, x >> 4, z >> 4);
        assert!(village.len() > 12, "{village:?}");
        assert!(village.contains_key("short_grass") && village["bedrock"] == 256);
        let lots: Vec<_> = (40..46).flat_map(|cx| (40..46).map(move |cz| (cx, cz))).map(|(cx, cz)| names(&world, cx, cz)).collect();
        assert!(lots.iter().any(|c| c.contains_key("iron_ore")) && lots.iter().any(|c| c.contains_key("dandelion") || c.contains_key("poppy") || c.contains_key("oak_log")));
        let void = Flat { layers: layers(&[("air", 1)]), biome: "the_void".into(), structures: sets(&[]), features: true, lakes: false };
        let world = Overworld::flat(&data, 7, &void, (-64, 319));
        assert_eq!(names(&world, 0, 0)["stone"], 255, "what the void starts players on");
        assert_eq!(names(&world, 5, 0).len(), 1);
    }

    /// `A` lines: seed, chunk, then a hash of the kind of every block in the
    /// game's order (0 air, 1 stone, 2 water, 3 lava) and how many of each.
    /// `B` lines: seed, chunk, a hash of the name of every block, and how many
    /// there are of each.
    fn check_finished_chunks(fixtures: &str) -> usize {
        check_chunks(fixtures, false)
    }

    fn check_chunks(fixtures: &str, caves: bool) -> usize {
        let data = Data::load();
        let mut worlds = std::collections::HashMap::new();
        let table = std::sync::Arc::new(BiomeTable::load());
        let mut checked = 0;
        let mut wrong: Vec<String> = Vec::new();
        for line in fixtures.lines() {
            let p: Vec<&str> = line.split(' ').collect();
            let (seed, cx, cz): (i64, i32, i32) = (p[1].parse().unwrap(), p[2].parse().unwrap(), p[3].parse().unwrap());
            let overworld = worlds.entry(seed).or_insert_with(|| {
                let world = Overworld::with_table(&data, seed, table.clone()).without_land_shaping();
                if caves { world } else { world.without_caves() }
            });
            let blocks = overworld.generate_chunk(cx, cz);
            let palette = overworld.palette();
            let mut counts = std::collections::BTreeMap::new();
            let mut hash = 0xcbf2_9ce4_8422_2325_u64;
            let volume = Volume::new([16, tall(), 16], [cx * 16, low_y(), cz * 16], [1, 1, 1]);
            for z in 0..16 {
                for x in 0..16 {
                    for y in 0..tall() {
                        let name = palette.name(blocks[volume.index(x, y, z)]);
                        *counts.entry(name.to_owned()).or_insert(0usize) += 1;
                        for b in name.encode_utf16() {
                            hash ^= u64::from(b);
                            hash = hash.wrapping_mul(0x100_0000_01b3);
                        }
                        hash ^= 0xff;
                        hash = hash.wrapping_mul(0x100_0000_01b3);
                    }
                }
            }
            let got = format!("{{{}}}", counts.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join(","));
            if got != p[5..].join(" ") || hash != p[4].parse::<u64>().unwrap() {
                wrong.push(format!("chunk {cx} {cz} (seed {seed}): got {got}, want {}", p[5..].join(" ")));
            }
            checked += 1;
        }
        assert!(wrong.is_empty(), "{} of {checked} chunks differ:\n{}", wrong.len(), wrong.join("\n"));
        checked
    }

    /// Prints every column of a chunk like the game oracle does, for finding
    /// where two versions differ: `DUMP=seed,cx,cz cargo test dump_chunk -- --ignored --nocapture`.
    #[test]
    #[ignore = "debugging aid"]
    fn dump_chunk() {
        let Ok(spec) = std::env::var("DUMP") else { return };
        let p: Vec<i64> = spec.split(',').map(|v| v.parse().unwrap()).collect();
        let (seed, cx, cz) = (p[0], p[1] as i32, p[2] as i32);
        let data = Data::load();
        let overworld = Overworld::new(&data, seed).without_caves().without_land_shaping();
        let blocks = overworld.generate_chunk(cx, cz);
        let volume = Volume::new([16, tall(), 16], [cx * 16, low_y(), cz * 16], [1, 1, 1]);
        for z in 0..16 {
            for x in 0..16 {
                let mut line = format!("COL {x} {z} ");
                let (mut last, mut run) = (String::new(), 0);
                for y in (0..tall()).rev() {
                    let name = overworld.palette().name(blocks[volume.index(x, y, z)]).to_owned();
                    if name == last {
                        run += 1;
                    } else {
                        if !last.is_empty() {
                            line.push_str(&format!("{last}x{run} "));
                        }
                        last = name;
                        run = 1;
                    }
                }
                line.push_str(&format!("{last}x{run}"));
                println!("{line}");
            }
        }
    }

    /// `BIOMES=seed,x,z`: the biome at heights 58 down to 52, with the climate.
    #[test]
    #[ignore = "debugging aid"]
    fn dump_biomes() {
        let Ok(spec) = std::env::var("BIOMES") else { return };
        let p: Vec<i64> = spec.split(',').map(|v| v.parse().unwrap()).collect();
        let data = Data::load();
        let mut world = World::new(&data, p[0]);
        let climate = Climate::new(&data, &mut world);
        let table = BiomeTable::load();
        for y in (52..=58).rev() {
            let cell = zoom::cell_for_block(zoom::zoom_seed(p[0]), p[1] as i32, y, p[2] as i32);
            let target = climate.sample(cell.0, cell.1, cell.2);
            println!("Y {y} CELL {} {} {} {:?} {}", cell.0, cell.1, cell.2, target, table.find(&target));
        }
    }

    #[test]
    fn finished_chunks_match_the_game() {
        assert_eq!(check_finished_chunks(include_str!("../tests/surface_fixtures.txt")), 12);
    }

    /// 72 chunks scattered over three seeds and a 6000-block square: oceans,
    /// deserts, badlands, caves with lava, ore veins.
    #[test]
    fn scattered_chunks_match_the_game() {
        assert_eq!(check_finished_chunks(include_str!("../tests/surface_wide_fixtures.txt")), 72);
    }

    #[test]
    fn chunks_with_caves_and_canyons_match_the_game() {
        assert_eq!(check_chunks(include_str!("../tests/carver_fixtures.txt"), true), 72);
    }

    #[test]
    fn chunks_hold_the_same_blocks_as_the_game() {
        let data = Data::load();
        let mut worlds = std::collections::HashMap::new();
        let mut checked = 0;
        for line in include_str!("../tests/aquifer_fixtures.txt").lines() {
            let p: Vec<&str> = line.split(' ').collect();
            let (seed, cx, cz): (i64, i32, i32) = (p[1].parse().unwrap(), p[2].parse().unwrap(), p[3].parse().unwrap());
            let want_hash: u64 = p[4].parse().unwrap();
            let want_counts: Vec<usize> = p[5..9].iter().map(|c| c.parse().unwrap()).collect();
            let overworld = worlds.entry(seed).or_insert_with(|| Overworld::new(&data, seed).without_caves().without_land_shaping());
            let blocks = overworld.fill_chunk(cx, cz);
            let mut counts = [0usize; 4];
            let mut hash = 0xcbf2_9ce4_8422_2325_u64;
            for fill in &blocks {
                let kind = match fill {
                    Fill::Air => 0,
                    Fill::Stone => 1,
                    Fill::Water => 2,
                    Fill::Lava => 3,
                };
                counts[kind] += 1;
                hash ^= kind as u64;
                hash = hash.wrapping_mul(0x100_0000_01b3);
            }
            assert_eq!(counts.to_vec(), want_counts, "block counts of chunk {cx} {cz} (seed {seed})");
            assert_eq!(hash, want_hash, "blocks of chunk {cx} {cz} (seed {seed})");
            checked += 1;
        }
        assert_eq!(checked, 12);
    }

    /// `S` lines: the game's order of the features of a decoration step.
    /// `D` lines: seed, middle chunk, which chunk of the nine, then a hash and
    /// the counts of its blocks after the ore features of the middle chunk were
    /// placed (only the ores are checked so far).
    /// Writes the names of the features that can be placed (for the game-side checking program).
    #[test]
    #[ignore = "writes a file for the checking program"]
    fn list_supported_features() {
        let data = Data::load();
        let world = Overworld::with_table(&data, 1, std::sync::Arc::new(BiomeTable::load()));
        std::fs::write(std::env::var("OUT").expect("OUT"), world.decorator().supported().join("\n")).unwrap();
    }

    /// Finds chunks in the biomes the plant features use (for making checking data).
    #[test]
    #[ignore = "searches for chunks"]
    fn find_chunks_in_biomes() {
        let data = Data::load();
        let world = Overworld::with_table(&data, std::env::var("SEED").unwrap().parse().unwrap(), std::sync::Arc::new(BiomeTable::load()));
        let wanted = ["plains", "sunflower_plains", "flower_forest", "meadow", "forest", "birch_forest", "desert", "badlands", "savanna", "taiga", "jungle", "swamp", "dark_forest", "old_growth_birch_forest", "cherry_grove", "snowy_plains", "windswept_hills", "snowy_taiga", "frozen_ocean", "ice_spikes", "grove", "snowy_slopes", "frozen_river", "old_growth_pine_taiga", "frozen_peaks", "snowy_beach"];
        let mut found = std::collections::BTreeMap::new();
        let mut rng = 12345u64;
        for _ in 0..6000 {
            rng = rng.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            let (cx, cz) = (((rng >> 33) % 400) as i32 - 200, ((rng >> 13) % 400) as i32 - 200);
            let cells = world.chunk_biomes(cx * 4, cz * 4);
            let name = world.biome_name(cells[8][2 * 4 + 2]).to_owned();
            if wanted.contains(&name.as_str()) {
                found.entry(name).or_insert((cx * 4, cz * 4));
            }
        }
        for (name, (cx, cz)) in found {
            println!("FOUND {name} {cx} {cz}");
        }
    }

    /// Prints the climate at one cell, rounded and not (for finding differences).
    #[test]
    #[ignore = "debugging aid"]
    fn dump_climate() {
        let data = Data::load();
        let world = Overworld::with_table(&data, std::env::var("SEED").unwrap().parse().unwrap(), std::sync::Arc::new(BiomeTable::load()));
        let q: Vec<i32> = std::env::var("Q").unwrap().split(',').map(|v| v.parse().unwrap()).collect();
        println!("RAW {:?}", world.biomes.climate.sample_raw(q[0], q[1], q[2]));
        println!("TARGET {:?}", world.biomes.climate.sample(q[0], q[1], q[2]));
    }

    /// Prints the dug stretches of one column (for finding differences).
    #[test]
    #[ignore = "debugging aid"]
    fn dump_mask() {
        let (seed, cx, cz): (i64, i32, i32) = (std::env::var("SEED").unwrap().parse().unwrap(), std::env::var("CX").unwrap().parse().unwrap(), std::env::var("CZ").unwrap().parse().unwrap());
        let (lx, lz): (i32, i32) = (std::env::var("LX").unwrap().parse().unwrap(), std::env::var("LZ").unwrap().parse().unwrap());
        let mask = Overworld::new(&Data::load(), seed).carvers.carve(seed, cx, cz, &|_, _| 0);
        for (x, z, bottom, top) in mask.runs() {
            if x == lx && z == lz {
                println!("RUN {bottom} {top}");
            }
        }
    }

    /// Writes the final density of a chunk as the game's oracle does (for finding differences).
    #[test]
    #[ignore = "debugging aid"]
    fn dump_density() {
        let data = Data::load();
        let world = Overworld::with_table(&data, std::env::var("SEED").unwrap().parse().unwrap(), std::sync::Arc::new(BiomeTable::load()));
        let (cx, cz): (i32, i32) = (std::env::var("CX").unwrap().parse().unwrap(), std::env::var("CZ").unwrap().parse().unwrap());
        let volume = Volume::new([16, tall(), 16], [cx * 16, low_y(), cz * 16], [1, 1, 1]);
        let density = world.final_density.sample_volume(&volume);
        let mut out = Vec::new();
        for z in 0..16 {
            for x in 0..16 {
                for y in 0..tall() {
                    out.extend_from_slice(&density[volume.index(x, y, z)].to_le_bytes());
                }
            }
        }
        std::fs::write(std::env::var("OUT").unwrap(), out).unwrap();
    }

    /// Lists chunks by the biomes in them (for choosing test chunks):
    /// `SEED=1 R=200 STEP=4 cargo test find_biomes -- --ignored --nocapture`.
    #[test]
    #[ignore = "debugging aid"]
    fn find_biomes() {
        let data = Data::load();
        let world = Overworld::with_table(&data, std::env::var("SEED").unwrap().parse().unwrap(), std::sync::Arc::new(BiomeTable::load()));
        let r: i32 = std::env::var("R").ok().and_then(|v| v.parse().ok()).unwrap_or(200);
        let step: i32 = std::env::var("STEP").ok().and_then(|v| v.parse().ok()).unwrap_or(4);
        let keep: usize = std::env::var("KEEP").ok().and_then(|v| v.parse().ok()).unwrap_or(3);
        let mut found: std::collections::BTreeMap<String, Vec<(i32, i32, i32)>> = std::collections::BTreeMap::new();
        let mut cx = -r;
        while cx <= r {
            let mut cz = -r;
            while cz <= r {
                let sections = world.chunk_biomes(cx, cz);
                let mut counts: std::collections::BTreeMap<String, i32> = std::collections::BTreeMap::new();
                for cells in &sections {
                    for &c in cells {
                        *counts.entry(world.biome_name(c).to_owned()).or_default() += 1;
                    }
                }
                for (name, n) in counts {
                    let list = found.entry(name).or_default();
                    list.push((n, cx, cz));
                    list.sort_by_key(|e| std::cmp::Reverse(e.0));
                    list.truncate(keep);
                }
                cz += step;
            }
            cx += step;
        }
        for (name, list) in found {
            println!("BIOME {name} {}", list.iter().map(|(n, x, z)| format!("{x},{z}:{n}")).collect::<Vec<_>>().join(" "));
        }
    }

    /// Prints where the logs of birch and spruce trees are in a decorated chunk (for finding differences).
    #[test]
    #[ignore = "debugging aid"]
    fn dump_log_positions() {
        let data = Data::load();
        let seed: i64 = std::env::var("SEED").unwrap().parse().unwrap();
        let world = if std::env::var("END").is_ok() { Overworld::end(&data, seed) } else if std::env::var("NETHER").is_ok() { Overworld::nether(&data, seed) } else { Overworld::with_table(&data, seed, std::sync::Arc::new(BiomeTable::load())) };
        let world = if std::env::var("STRUCTURES").is_ok() { world } else { world.without_land_shaping() };
        let (cx, cz): (i32, i32) = (std::env::var("CX").unwrap().parse().unwrap(), std::env::var("CZ").unwrap().parse().unwrap());
        let mut region = world.region_around(cx, cz);
        if std::env::var("NODECOR").is_err() {
            if std::env::var("STRUCTURES").is_ok() { world.decorate_with_structures(&mut region, cx, cz) } else { world.decorate(&mut region) }
        }
        if std::env::var("BIOMEDUMP").is_ok() {
            if std::env::var("CELLS").is_ok() {
                let cells = world.chunk_biomes(cx, cz);
                for qy in 16..20i32 {
                    let rel = qy - (low_y() >> 2);
                    for qz in 0..4 {
                        for qx in 0..4 {
                            println!("CELL {} {qy} {} {}", cx * 4 + qx, cz * 4 + qz, world.biome_name(cells[(rel >> 2) as usize][((rel & 3) * 16 + qz * 4 + qx) as usize]));
                        }
                    }
                }
            }
            if let Ok(by) = std::env::var("BIOMES") {
                let by: i32 = by.parse().unwrap();
                for zz in 0..16 {
                    for xx in 0..16 {
                        println!("BIO {} {by} {} {}", cx * 16 + xx, cz * 16 + zz, world.biome_name(region.biome_at(cx * 16 + xx, by, cz * 16 + zz)));
                    }
                }
            }
            let bx0: i32 = std::env::var("BX").ok().and_then(|v| v.parse().ok()).unwrap_or(4288);
            let bz0: i32 = std::env::var("BZ").ok().and_then(|v| v.parse().ok()).unwrap_or(6672);
            for yy in 62..=64 {
                for zz in bz0 - 1..=bz0 + 1 {
                    for xx in bx0 - 1..=bx0 + 1 {
                        println!("BIOME {xx},{yy},{zz}={}", world.biome_name(region.biome_at(xx, yy, zz)));
                    }
                }
            }
        }
        let blocks = region.into_blocks();
        let volume = Volume::new([16, tall(), 16], [0, low_y(), 0], [1, 1, 1]);
        let palette = world.palette();
        for z in 0..16 {
            for x in 0..16 {
                for y in 0..tall() {
                    let slot: usize = std::env::var("SLOT").ok().and_then(|v| v.parse().ok()).unwrap_or(4);
                    let name = palette.name(blocks[slot][volume.index(x, y, z)]);
                    if std::env::var("ALL").is_ok() {
                        let base = name.split('[').next().unwrap_or(name);
                        if low_y() + y >= std::env::var("YMIN").ok().and_then(|v| v.parse().ok()).unwrap_or(55) && low_y() + y < std::env::var("YMAX").ok().and_then(|v| v.parse().ok()).unwrap_or(120) && (std::env::var("DUMPALL").is_ok() && base != "air" || !matches!(base, "air" | "stone" | "water" | "deepslate")) {
                            let base = if std::env::var("PROPS").is_ok() && (std::env::var("PROPS").is_ok_and(|v| v == "all") || base.starts_with("sculk") || base.contains("coral") || base == "sea_pickle") { name } else { base };
                            println!("BL {} {} {} {base}", cx * 16 + x + 16 * (slot as i32 % 3 - 1), low_y() + y, cz * 16 + z + 16 * (slot as i32 / 3 - 1));
                        }
                    }
                    if name.starts_with("birch_leaves") {
                        let d = name.split("distance=").nth(1).and_then(|r| r.split(',').next()).unwrap_or("?");
                        println!("LEAF {} {} {} d{d}", cx * 16 + x, low_y() + y, cz * 16 + z);
                    }
                    if name.starts_with("birch_log") || name.starts_with("spruce_log") {
                        println!("LOG {} {} {}", cx * 16 + x, low_y() + y, cz * 16 + z);
                    }
                }
            }
        }
    }

    /// The shortcut for blocks whose surrounding cells share a biome gives
    /// what working every block out gives.
    #[test]
    fn block_biomes_match_the_slow_way() {
        let data = Data::load();
        let table = std::sync::Arc::new(BiomeTable::load());
        let (mut borders, mut checked) = (0, 0);
        for (seed, chunks) in [(42i64, [(0, 0), (7, -3), (-20, 15), (100, 100)]), (-99, [(71, -51), (3, 3), (-8, 40), (250, -90)])] {
            let world = Overworld::with_table(&data, seed, table.clone()).without_land_shaping();
            for (cx, cz) in chunks {
                let cells: [Arc<Vec<[u16; 64]>>; 9] = std::array::from_fn(|slot| world.noise_biomes(cx + (slot as i32 % 3) - 1, cz + (slot as i32 / 3) - 1));
                let quick = world.chunk_block_biomes(cx, cz);
                for section in 0..tall() / 16 {
                    let got = &quick[section as usize];
                    if got.iter().any(|b| *b != got[0]) {
                        borders += 1;
                    }
                    for ly in 0..16 {
                        for lz in 0..16 {
                            for lx in 0..16 {
                                let (x, y, z) = (cx * 16 + lx, low_y() + section * 16 + ly, cz * 16 + lz);
                                let (qx, qy, qz) = zoom::cell_for_block(world.biomes.zoom_seed, x, y, z);
                                let slot = (((qz >> 2) - cz + 1).clamp(0, 2) * 3 + ((qx >> 2) - cx + 1).clamp(0, 2)) as usize;
                                let rel = (qy - (low_y() >> 2)).clamp(0, tall() / 4 - 1);
                                let slow = cells[slot][(rel >> 2) as usize][((rel & 3) * 16 + (qz & 3) * 4 + (qx & 3)) as usize];
                                assert_eq!(got[(ly * 256 + lz * 16 + lx) as usize], slow, "seed {seed} block {x} {y} {z}");
                                checked += 1;
                            }
                        }
                    }
                }
            }
        }
        assert!(borders > 10, "the chunks checked include places where biomes meet ({borders} sections)");
        assert_eq!(checked, 8 * 24 * 4096);
    }

    /// Finds chunks near a place that hold a block (for making checking data).
    #[test]
    #[ignore = "searches for chunks"]
    fn find_chunks_with_block() {
        let data = Data::load();
        let seed: i64 = std::env::var("SEED").unwrap().parse().unwrap();
        let (cx, cz): (i32, i32) = (std::env::var("CX").unwrap().parse().unwrap(), std::env::var("CZ").unwrap().parse().unwrap());
        let wanted = std::env::var("BLOCK").unwrap();
        let world = Overworld::with_table(&data, seed, std::sync::Arc::new(BiomeTable::load()));
        let palette = world.palette();
        for dz in -5..=5 {
            for dx in -5..=5 {
                let blocks = world.finished_chunk(cx + dx, cz + dz);
                let count = blocks.iter().filter(|b| palette.name(**b).starts_with(&wanted)).count();
                if count > 0 {
                    println!("FOUND {seed} {} {} {count}", cx + dx, cz + dz);
                }
            }
        }
    }

    /// Where the time goes when chunks are made.
    /// Run with `cargo test --release -p titan-worldgen -- --ignored --nocapture chunk_timing`.
    #[test]
    #[ignore = "measurement"]
    fn finished_chunk_timing() {
        let data = Data::load();
        let world = Overworld::new(&data, 1);
        let n: i32 = std::env::var("N").ok().and_then(|v| v.parse().ok()).unwrap_or(8);
        let t = std::time::Instant::now();
        for cz in 0..n {
            for cx in 0..n {
                let _ = world.structures.reaching(cx + 5, cz - 25, &world);
            }
        }
        println!("structures reaching a chunk: {:?} each", t.elapsed() / (n * n) as u32);
        let t = std::time::Instant::now();
        for cz in 0..n {
            for cx in 0..n {
                let _ = world.structures.reaching(cx + 5, cz - 25, &world);
            }
        }
        println!("again, with the starts known: {:?} each", t.elapsed() / (n * n) as u32);
        let t = std::time::Instant::now();
        for cz in 0..n {
            for cx in 0..n {
                let _ = world.finished_chunk(cx + 5, cz - 25);
            }
        }
        println!("finished chunk: {:?} each", t.elapsed() / (n * n) as u32);
    }

    #[test]
    #[ignore = "measurement"]
    fn chunk_timing() {
        let data = Data::load();
        let world = Overworld::with_table(&data, 42, std::sync::Arc::new(BiomeTable::load()));
        if std::env::var("PROFILE").is_ok() {
            for cx in 0..6 {
                let _ = world.terrain(cx, 0);
            }
            return;
        }
        let n = 8;
        let t = std::time::Instant::now();
        for cz in 0..n {
            for cx in 0..n {
                let _ = world.shape_chunk(cx, cz, None);
            }
        }
        let shape = t.elapsed();
        let t = std::time::Instant::now();
        for cz in 0..n {
            for cx in 0..n {
                let _ = world.carvers.carve(42, cx, cz, &|_, _| 0);
            }
        }
        let carve = t.elapsed();
        let t = std::time::Instant::now();
        for cz in 0..n {
            for cx in 0..n {
                let _ = world.chunk_biomes(cx + 300, cz);
            }
        }
        println!("chunk_biomes {:?}", t.elapsed() / 64);
        let mut parts = [std::time::Duration::ZERO; 4];
        for cz in 0..n {
            for cx in 0..n {
                let t = std::time::Instant::now();
                let (blocks, _) = world.generate_chunk_marked(cx + 100, cz);
                parts[0] += t.elapsed();
                let t = std::time::Instant::now();
                let _ = crate::feature::Region::heights_of(&blocks, &world.decorator.flags());
                parts[1] += t.elapsed();
                let t = std::time::Instant::now();
                let _ = Terrain::pack(&blocks);
                parts[2] += t.elapsed();
                let t = std::time::Instant::now();
                let _ = world.noise_biomes(cx + 100, cz);
                parts[3] += t.elapsed();
            }
        }
        println!("generate {:?}, heights {:?}, pack {:?}, biomes {:?}", parts[0] / 64, parts[1] / 64, parts[2] / 64, parts[3] / 64);
        let t = std::time::Instant::now();
        for cz in 0..n {
            for cx in 0..n {
                let _ = world.terrain(cx, cz);
            }
        }
        let terrain = t.elapsed();
        let t = std::time::Instant::now();
        for cz in 1..n - 1 {
            for cx in 1..n - 1 {
                let _ = world.decoration(cx, cz);
            }
        }
        let decorate = t.elapsed();
        let (all, inner) = ((n * n) as u32, ((n - 2) * (n - 2)) as u32);
        println!("per chunk: shape {:?}, carve {:?}, whole terrain {:?}, features {:?}", shape / all, carve / all, terrain / all, decorate / inner);
    }

    /// Places a feature in a flat grass world (for checking against the game's own code).
    /// A swamp hut the game puts in this world: it starts in the right chunk,
    /// faces the right way, sits at the right height, and its blocks are in the finished chunk.
    #[test]
    fn a_swamp_hut_stands_where_the_game_puts_it() {
        let data = Data::load();
        let world = Overworld::new(&data, 777);
        let starts = world.structures_starting_in(50, 6);
        assert_eq!(starts.len(), 1);
        assert_eq!(starts[0].name, "swamp_hut");
        assert_eq!((starts[0].pieces[0].bounds, starts[0].pieces[0].orientation), ([800, 63, 96, 808, 69, 102], 1));
        assert!(world.structures_starting_in(51, 6).is_empty());
        let blocks = world.finished_chunk(50, 6);
        let palette = world.palette();
        let count = |name: &str| blocks.iter().filter(|&&b| palette.name(b).starts_with(name)).count();
        // The numbers the game's own code gives for this hut.
        assert_eq!((count("spruce_planks"), count("spruce_stairs"), count("oak_fence"), count("cauldron")), (84, 26, 4, 1));
    }

    /// A desert pyramid and a jungle temple start where the game starts them.
    #[test]
    fn pyramids_and_temples_start_where_the_game_starts_them() {
        let data = Data::load();
        let world = Overworld::new(&data, 777);
        let pyramid = world.structures_starting_in(119, -76);
        assert_eq!((pyramid[0].name.as_str(), pyramid[0].pieces[0].bounds, pyramid[0].pieces[0].orientation), ("desert_pyramid", [1904, 64, -1216, 1924, 78, -1196], 1));
        let temple = world.structures_starting_in(-89, -144);
        assert_eq!((temple[0].name.as_str(), temple[0].pieces[0].bounds, temple[0].pieces[0].orientation), ("jungle_pyramid", [-1424, 77, -2304, -1410, 86, -2293], 3));
        // The pyramid reaches into the three chunks beside its own.
        let palette = world.palette();
        for (cx, cz) in [(119, -76), (120, -76), (119, -75), (120, -75)] {
            let blocks = world.finished_chunk(cx, cz);
            assert!(blocks.iter().filter(|&&b| palette.name(b) == "sandstone").count() > 1000, "chunk {cx} {cz}");
        }
    }

    /// A village the game puts in this world: assembled from the same pieces
    /// in the same places, and its blocks are in the finished chunks.
    #[test]
    fn a_village_is_assembled_as_the_game_assembles_it() {
        let data = Data::load();
        let world = Overworld::new(&data, 777);
        let starts = world.structures_starting_in(38, 22);
        assert_eq!((starts.len(), starts[0].name.as_str(), starts[0].pieces.len()), (1, "village_plains", 173));
        let pool = |i: usize| starts[0].pieces[i].pool.clone().unwrap();
        let location = |i: usize| match &*pool(i).element {
            crate::jigsaw::Element::Template { location, .. } => location.clone(),
            other => format!("{other:?}"),
        };
        // The first few and the last piece, as the game's own assembler lists them.
        assert_eq!((location(0), pool(0).position, pool(0).rotation), ("village/plains/town_centers/plains_meeting_point_1".to_owned(), (608, 105, 352), 0));
        assert_eq!((location(1), pool(1).position, pool(1).rotation), ("village/plains/streets/crossroad_04".to_owned(), (611, 107, 347), 0));
        assert_eq!((location(5), pool(5).position, pool(5).rotation, pool(5).ground_level_delta), ("village/common/well_bottom".to_owned(), (614, 102, 352), 1, 4));
        let blocks = world.finished_chunk(38, 22);
        let palette = world.palette();
        let count = |name: &str| blocks.iter().filter(|&&b| palette.name(b).starts_with(name)).count();
        // The numbers the game's own code gives for this chunk.
        assert_eq!((count("dirt_path"), count("cobblestone")), (153, 103));
    }

    /// Structures' chests come with the loot tables they are filled from.
    #[test]
    fn structure_chests_name_their_loot() {
        let data = Data::load();
        let world = Overworld::new(&data, 777);
        // The four chests of the desert pyramid's chamber.
        let pyramid: Vec<_> = [(119, -76), (120, -76), (119, -75), (120, -75)].into_iter().flat_map(|(cx, cz)| world.chunk_loot(cx, cz)).collect();
        assert_eq!(pyramid.iter().filter(|(_, table)| table == "chests/desert_pyramid").count(), 4);
        // The temple's two chests and two dispensers.
        let temple = world.chunk_loot(-89, -144);
        assert_eq!((temple.iter().filter(|(_, t)| t == "chests/jungle_temple").count(), temple.iter().filter(|(_, t)| t == "chests/jungle_temple_dispenser").count()), (2, 2));
        // Village houses have chests too.
        let village: Vec<_> = (36..=41).flat_map(|cx| (20..=25).map(move |cz| (cx, cz))).flat_map(|(cx, cz)| world.chunk_loot(cx, cz)).collect();
        assert!(village.iter().any(|(_, t)| t.starts_with("chests/village/")), "{village:?}");
        // Where there is no structure there is no loot.
        assert!(world.chunk_loot(0, 0).is_empty());
    }

    /// A village comes with its villagers, golem and cats, each in the chunk it stands in.
    #[test]
    fn a_village_comes_with_its_people() {
        let data = Data::load();
        let world = Overworld::new(&data, 777);
        let all: Vec<_> = (34..=43).flat_map(|cx| (17..=27).map(move |cz| (cx, cz))).flat_map(|(cx, cz)| world.chunk_creatures(cx, cz).into_iter().map(move |c| (cx, cz, c))).collect();
        let count = |kind: &str| all.iter().filter(|(_, _, (_, k))| k == kind).count();
        assert!(count("villager") >= 5 && count("iron_golem") == 1 && count("cat") >= 1, "{} villagers, {} golems, {} cats", count("villager"), count("iron_golem"), count("cat"));
        assert!(all.iter().all(|(cx, cz, ((x, _, z), _))| x >> 4 == *cx && z >> 4 == *cz));
        assert!(world.chunk_creatures(0, 0).is_empty());
    }

    /// Dungeons come with their spawners, so the server knows what each makes.
    #[test]
    fn dungeons_come_with_their_spawners() {
        let data = Data::load();
        let world = Overworld::new(&data, 777);
        let spawners: Vec<_> = (-6..6).flat_map(|cx| (-6..6).map(move |cz| (cx, cz))).flat_map(|(cx, cz)| world.chunk_creatures(cx, cz)).filter(|(_, n)| n.ends_with("_spawner")).collect();
        assert!(!spawners.is_empty(), "no dungeon in 144 chunks");
        let mut dungeons = 0;
        for ((x, y, z), name) in &spawners {
            let blocks = world.finished_chunk(x >> 4, z >> 4);
            let at = blocks[(((z & 15) * 16 + (x & 15)) * tall() + (y - low_y())) as usize];
            let block = world.palette().name(at);
            // Trial chambers' spawners are noted the same way.
            assert!(block == "spawner" || block.starts_with("trial_spawner"), "{name} at {x} {y} {z}: {block}");
            dungeons += usize::from(block == "spawner" && matches!(name.as_str(), "zombie_spawner" | "skeleton_spawner" | "spider_spawner"));
        }
        assert!(dungeons > 0, "{spawners:?}");
    }

    /// Features of the chunks around a village do not spoil it: no grass or
    /// flowers stand on its paths, floors or roofs.
    #[test]
    fn plants_do_not_grow_through_a_village() {
        let data = Data::load();
        let world = Overworld::new(&data, 777);
        let palette = world.palette();
        let base = |id: u16| palette.name(id).split('[').next().unwrap_or("").to_owned();
        let (mut plants, mut paths) = (0, 0);
        for (cx, cz) in (36..=40).flat_map(|cx| (20..=24).map(move |cz| (cx, cz))) {
            let blocks = world.finished_chunk(cx, cz);
            for index in 0..blocks.len() - 1 {
                let (below, above) = (base(blocks[index]), base(blocks[index + 1]));
                if (index + 1) % tall() as usize == 0 {
                    continue;
                }
                paths += usize::from(below == "dirt_path");
                if matches!(above.as_str(), "short_grass" | "tall_grass" | "fern" | "dandelion" | "poppy") && matches!(below.as_str(), "dirt_path" | "cobblestone" | "oak_planks" | "oak_stairs" | "oak_log" | "stripped_oak_log" | "oak_slab" | "cobblestone_stairs" | "white_wool" | "yellow_wool") {
                    plants += 1;
                }
            }
        }
        assert!(paths > 300, "{paths} path blocks");
        assert_eq!(plants, 0);
    }

    /// An igloo and a shipwreck start where the game starts them, and the wreck's chests name their loot.
    #[test]
    fn igloos_and_shipwrecks_start_where_the_game_starts_them() {
        let data = Data::load();
        let world = Overworld::new(&data, 4242);
        let igloo = world.structures_starting_in(-54, -80);
        assert_eq!((igloo.len(), igloo[0].name.as_str()), (1, "igloo"));
        let world = Overworld::new(&data, 1234);
        let wreck = world.structures_starting_in(41, -88);
        assert_eq!((wreck[0].name.as_str(), wreck[0].pieces[0].bounds[0], wreck[0].pieces[0].bounds[2], wreck[0].pieces[0].bounds[3], wreck[0].pieces[0].bounds[5]), ("shipwreck", 645, -1397, 672, -1389));
        let loot: Vec<_> = (40..=42).flat_map(|cx| world.chunk_loot(cx, -88)).collect();
        assert!(loot.iter().any(|(_, table)| table.starts_with("chests/shipwreck_")), "{loot:?}");
    }

    /// Ocean ruins start where the game starts them: a small warm one, and a cold one with its cluster of small ruins.
    #[test]
    fn ocean_ruins_start_where_the_game_starts_them() {
        let data = Data::load();
        let world = Overworld::new(&data, 1234);
        let warm = world.structures_starting_in(3, -59);
        assert_eq!((warm[0].name.as_str(), warm[0].pieces.len(), warm[0].pieces[0].bounds), ("ocean_ruin_warm", 1, [48, 44, -949, 54, 50, -944]));
        let cold = world.structures_starting_in(1, -69);
        // Three layers a ruin, and a cluster makes several ruins.
        assert_eq!(cold[0].name, "ocean_ruin_cold");
        assert!(cold[0].pieces.len() > 3 && cold[0].pieces.len() % 3 == 0, "{} pieces", cold[0].pieces.len());
    }

    /// Ocean monuments stand where the game puts them, with their gold, lanterns and sponges.
    #[test]
    fn ocean_monuments_stand_where_the_game_puts_them() {
        let data = Data::load();
        let world = Overworld::new(&data, 1);
        let start = world.structures_starting_in(76, -76);
        assert_eq!((start[0].name.as_str(), start[0].pieces[0].bounds), ("monument", [1187, 39, -1245, 1244, 61, -1188]));
        let monument = start[0].pieces[0].monument.as_ref().unwrap();
        assert!(monument.children.len() > 20, "{} rooms", monument.children.len());
        let palette = world.palette();
        let mut counts = std::collections::HashMap::new();
        for cz in -78..=-75 {
            for cx in 74..=77 {
                for id in world.finished_chunk(cx, cz) {
                    *counts.entry(palette.name(id).split('[').next().unwrap_or("").to_owned()).or_insert(0) += 1;
                }
            }
        }
        assert_eq!(counts.get("gold_block"), Some(&8), "the core's eight blocks of gold");
        assert!(counts.get("prismarine_bricks").copied().unwrap_or(0) > 1000 && counts.get("sea_lantern").copied().unwrap_or(0) > 20);
    }

    /// Trial chambers are assembled from their pools, with the start height and
    /// pool aliases the game picks, into the same 223 pieces the game makes.
    #[test]
    fn trial_chambers_assemble_as_the_game_does() {
        let data = Data::load();
        let world = Overworld::new(&data, 1);
        let start = world.structures_starting_in(0, -56);
        assert_eq!((start[0].name.as_str(), start[0].pieces.len()), ("trial_chambers", 223));
        assert_eq!(start[0].pieces[0].bounds[1], -30, "set by its start height, deep under the ground");
    }

    /// Ancient cities are set by their anchor connector and assembled into the game's 79 pieces.
    #[test]
    fn ancient_cities_assemble_as_the_game_does() {
        let data = Data::load();
        let world = Overworld::new(&data, 2);
        let start = world.structures_starting_in(-63, -84);
        assert_eq!((start[0].name.as_str(), start[0].pieces.len()), ("ancient_city", 79));
    }

    /// Woodland mansions stand where the game puts them, laid out on its grid.
    #[test]
    fn woodland_mansions_stand_where_the_game_puts_them() {
        let data = Data::load();
        let world = Overworld::new(&data, 1);
        let start = world.structures_starting_in(118, 15);
        assert_eq!(start[0].name, "mansion");
        let mut all = start[0].pieces[0].bounds;
        for piece in &start[0].pieces {
            for i in 0..3 {
                all[i] = all[i].min(piece.bounds[i]);
                all[i + 3] = all[i + 3].max(piece.bounds[i + 3]);
            }
        }
        // As the game's own code bounds it.
        assert_eq!(all, [1884, 80, 206, 1962, 110, 266]);
        let palette = world.palette();
        let mut counts = std::collections::HashMap::new();
        for cz in 13..=15 {
            for cx in 118..=120 {
                for id in world.finished_chunk(cx, cz) {
                    *counts.entry(palette.name(id).split('[').next().unwrap_or("").to_owned()).or_insert(0) += 1;
                }
            }
        }
        assert!(counts.get("dark_oak_planks").copied().unwrap_or(0) > 1000 && counts.get("birch_planks").copied().unwrap_or(0) > 500, "{counts:?}");
        assert!(counts.contains_key("chest") && counts.contains_key("cobblestone_wall"));
        // Its evokers and vindicators are noted for the server to bring to life.
        let residents: Vec<String> = (12..=16).flat_map(|cz| (117..=122).map(move |cx| (cx, cz))).flat_map(|(cx, cz)| world.chunk_creatures(cx, cz)).map(|(_, name)| name).collect();
        assert!(residents.iter().any(|n| n == "vindicator" || n == "evoker"), "{residents:?}");
    }

    /// Strongholds are placed on the game's rings, laid out as it lays them out, and built.
    #[test]
    fn strongholds_stand_where_the_game_puts_them() {
        let data = Data::load();
        let world = Overworld::new(&data, 1);
        // The first ring place, moved from its guess to a preferred biome (as the game moves it).
        assert_eq!(world.structures.ring_place(0, &world), Some(((-14, -120), (-9, -113))));
        // An eye of ender thrown nearby leads there.
        assert_eq!(world.nearest_stronghold(-200, -1700), Some((-9 * 16 + 8, -113 * 16 + 8)));
        let start = world.structures_starting_in(-9, -113);
        assert_eq!((start[0].name.as_str(), start[0].pieces.len()), ("stronghold", 186));
        let rooms = |want: fn(&crate::stronghold::Room) -> bool| start[0].pieces.iter().filter(|p| p.hall.as_ref().is_some_and(|h| want(&h.room))).count();
        assert_eq!(rooms(|r| matches!(r, crate::stronghold::Room::PortalRoom)), 1);
        let palette = world.palette();
        let frames = world.finished_chunk(-7, -112).iter().chain(world.finished_chunk(-6, -112).iter()).filter(|id| palette.name(**id).starts_with("end_portal_frame")).count();
        assert_eq!(frames, 12, "the portal room's frame is whole");
        // Each frame looks in at the middle of the ring, or eyes would never open it.
        let mut placed = Vec::new();
        for cx in [-7, -6] {
            for (i, id) in world.finished_chunk(cx, -112).iter().enumerate() {
                let name = palette.name(*id);
                if name.starts_with("end_portal_frame") {
                    let (x, z) = (cx * 16 + (i as i32 / tall()) % 16, -112 * 16 + i as i32 / tall() / 16);
                    let facing = name.split("facing=").nth(1).and_then(|f| f.split([',', ']']).next()).unwrap_or("").to_owned();
                    placed.push((x, z, facing));
                }
            }
        }
        let middle = (placed.iter().map(|p| p.0).sum::<i32>() as f32 / 12.0, placed.iter().map(|p| p.1).sum::<i32>() as f32 / 12.0);
        for (x, z, facing) in &placed {
            let (dx, dz) = (middle.0 - *x as f32, middle.1 - *z as f32);
            let inward = if dx.abs() > dz.abs() { if dx > 0.0 { "east" } else { "west" } } else if dz > 0.0 { "south" } else { "north" };
            assert_eq!(facing, inward, "the frame at {x} {z} of the ring round {middle:?}: {placed:?}");
        }
    }

    /// Mineshafts are laid out as the game lays them out, and dug through the stone.
    #[test]
    fn mineshafts_run_where_the_game_digs_them() {
        let data = Data::load();
        let world = Overworld::new(&data, 1);
        let start = world.structures_starting_in(8, -23);
        assert_eq!((start[0].name.as_str(), start[0].pieces[0].bounds), ("mineshaft", [130, -46, -366, 137, -39, -356]));
        let (mut low, mut high) = ([i32::MAX; 3], [i32::MIN; 3]);
        for piece in &start[0].pieces {
            for i in 0..3 {
                low[i] = low[i].min(piece.bounds[i]);
                high[i] = high[i].max(piece.bounds[i + 3]);
            }
        }
        // The whole of it, as the game gives its box.
        assert_eq!((low, high), ([65, -56, -428], [193, -34, -278]));
        let palette = world.palette();
        let blocks = world.finished_chunk(8, -23);
        let count = |name: &str| blocks.iter().filter(|id| palette.name(**id).split('[').next() == Some(name)).count();
        assert_eq!((count("oak_planks"), count("iron_chain")), (103, 230));
    }

    /// Ruined portals start where the game starts them, stand whole though
    /// built from one chunk, and spill netherrack into the chunks beside it.
    #[test]
    fn ruined_portals_stand_where_the_game_puts_them() {
        let data = Data::load();
        let world = Overworld::new(&data, 1);
        let land = world.structures_starting_in(19, 18);
        assert_eq!((land[0].name.as_str(), land[0].pieces[0].bounds), ("ruined_portal", [305, 68, 288, 310, 77, 293]));
        let sea = world.structures_starting_in(-16, -36);
        assert_eq!((sea[0].name.as_str(), sea[0].pieces[0].bounds), ("ruined_portal_ocean", [-265, 55, -576, -256, 62, -568]));
        let palette = world.palette();
        let count = |cx: i32, cz: i32, name: &str| world.finished_chunk(cx, cz).iter().filter(|id| palette.name(**id) == name).count();
        assert!(count(19, 18, "obsidian") >= 5 && count(19, 18, "netherrack") > 100);
        // The one in the sea has its middle in the chunk west of where it starts, and reaches back over the border.
        assert!(count(-17, -36, "netherrack") > 50 && count(-16, -36, "netherrack") > 10);
    }

    /// Every feature a piece of a village, outpost or camp can be is made.
    #[test]
    fn pool_features_are_all_known() {
        let data = Data::load();
        let world = Overworld::new(&data, 1);
        let mut named: Vec<String> = data.template_pools().values().flat_map(|p| p["elements"].as_array().into_iter().flatten()).filter_map(|e| e["element"].get("feature").and_then(serde_json::Value::as_str)).map(|f| f.trim_start_matches("minecraft:").to_owned()).collect();
        named.sort();
        named.dedup();
        assert!(named.len() > 30, "{named:?}");
        assert_eq!(world.decorator().pool_feature_names(), named);
    }

    /// Lists the first places of strongholds for SEED, and what starts there.
    #[test]
    #[ignore = "debugging aid"]
    fn find_strongholds() {
        let data = Data::load();
        let seed: i64 = std::env::var("SEED").unwrap().parse().unwrap();
        let world = Overworld::new(&data, seed);
        for i in 0..std::env::var("N").ok().and_then(|n| n.parse().ok()).unwrap_or(3) {
            let (guess, place) = world.structures.ring_place(i, &world).unwrap();
            let start = world.structures_starting_in(place.0, place.1);
            for s in start.iter() {
                for p in &s.pieces {
                    if let Some(hall) = &p.hall {
                        if matches!(hall.room, crate::stronghold::Room::PortalRoom | crate::stronghold::Room::Library { .. }) {
                            println!("ROOM {:?} {:?} chunk {} {}", hall.room, p.bounds, (p.bounds[0] + 5) >> 4, (p.bounds[2] + 5) >> 4);
                        }
                    }
                }
            }
            println!("RING {i} guess {guess:?} place {place:?} {:?}", start.iter().map(|s| (s.name.clone(), s.pieces.len(), s.pieces.iter().fold([i32::MAX, i32::MAX, i32::MAX, i32::MIN, i32::MIN, i32::MIN], |mut a, p| { for k in 0..3 { a[k] = a[k].min(p.bounds[k]); a[k + 3] = a[k + 3].max(p.bounds[k + 3]); } a }))).collect::<Vec<_>>());
        }
    }

    /// Lists the structures starting within RANGE chunks of the origin for SEED.
    #[test]
    #[ignore = "debugging aid"]
    fn find_structures() {
        let data = Data::load();
        let seed: i64 = std::env::var("SEED").unwrap().parse().unwrap();
        let range: i32 = std::env::var("RANGE").ok().and_then(|v| v.parse().ok()).unwrap_or(64);
        let world = if std::env::var("END").is_ok() { Overworld::end(&data, seed) } else if std::env::var("NETHER").is_ok() { Overworld::nether(&data, seed) } else { Overworld::new(&data, seed) };
        let at = |key: &str| std::env::var(key).ok().and_then(|v| v.parse::<i32>().ok()).unwrap_or(0);
        let (x0, z0) = (at("CX0"), at("CZ0"));
        for cz in z0 - range..=z0 + range {
            for cx in x0 - range..=x0 + range {
                for start in world.structures_starting_in(cx, cz).iter() {
                    if std::env::var("PIECES").is_ok() {
                        println!("START {} {cx} {cz}", start.name);
                        for piece in start.pieces.iter().filter_map(|p| p.pool.as_ref()) {
                            let what = match &*piece.element {
                                crate::jigsaw::Element::Template { location, .. } => format!("Single[Left[minecraft:{location}]]"),
                                crate::jigsaw::Element::Feature { feature, .. } => format!("Feature[{feature}]"),
                                crate::jigsaw::Element::List { elements, .. } => format!("List[{}]", elements.len()),
                                crate::jigsaw::Element::Empty => "Empty".to_owned(),
                            };
                            println!("JPIECE {what} {} {} {} {} {}", piece.position.0, piece.position.1, piece.position.2, piece.rotation, piece.ground_level_delta);
                        }
                        continue;
                    }
                    println!("START {} {cx} {cz} {:?}", start.name, start.pieces.iter().map(|p| (p.bounds, p.orientation)).collect::<Vec<_>>());
                }
            }
        }
    }

    #[test]
    #[ignore = "debugging aid"]
    fn flat_feature() {
        let data = Data::load();
        let world = Overworld::with_table(&data, 1, std::sync::Arc::new(BiomeTable::load()));
        let palette = world.palette();
        let id = |name: &str| (0..palette.len()).find(|&i| palette.name(i as u16) == name).unwrap() as u16;
        let (stone, grass) = (id(&std::env::var("GROUND").unwrap_or_else(|_| "stone".to_owned())), id(&std::env::var("TOP").unwrap_or_else(|_| "grass_block".to_owned())));
        let wanted = std::env::var("BIOME").unwrap_or_else(|_| "birch_forest".to_owned());
        let birch = (0..world.biome_count()).find(|&i| world.biome_name(i as u16) == wanted).unwrap() as u16;
        let flags = world.decorator().flags();
        let mut chunks = Vec::new();
        for _ in 0..9 {
            let mut blocks = vec![0u16; (16 * 16 * tall()) as usize];
            let volume = Volume::new([16, tall(), 16], [0, low_y(), 0], [1, 1, 1]);
            for z in 0..16 {
                for x in 0..16 {
                    for y in low_y()..64 {
                        blocks[volume.index(x, y - low_y(), z)] = if y == 63 { grass } else { stone };
                    }
                }
            }
            let heights = crate::feature::Region::heights_of(&blocks, &flags);
            chunks.push(crate::feature::ChunkInput { blocks: Arc::new(blocks), biomes: Arc::new(vec![[birch; 64]; crate::reach::section_count()]), heights });
        }
        let mut region = crate::feature::Region::new((0, 0), chunks, 0, flags);
        let name = std::env::var("FEATURE").unwrap();
        let seed: i64 = std::env::var("SEED").unwrap().parse().unwrap();
        assert!(world.decorator().place_named(&name, &mut region, seed, (0, std::env::var("POS_Y").ok().and_then(|v| v.parse().ok()).unwrap_or(low_y()), 0)) || true);
        let blocks = region.into_blocks();
        let volume = Volume::new([16, tall(), 16], [0, low_y(), 0], [1, 1, 1]);
        let mut out = Vec::new();
        for z in -16..32i32 {
            for x in -16..32i32 {
                for y in std::env::var("YMIN").ok().and_then(|v| v.parse().ok()).unwrap_or(64)..std::env::var("YMAX").ok().and_then(|v| v.parse().ok()).unwrap_or(100) {
                    let slot = ((z.div_euclid(16) + 1) * 3 + x.div_euclid(16) + 1) as usize;
                    if !(0..9).contains(&slot) || !(-16..32).contains(&x) {
                        continue;
                    }
                    let full = palette.name(blocks[slot][volume.index(x.rem_euclid(16), y - low_y(), z.rem_euclid(16))]);
                    if full == "air" {
                        continue;
                    }
                    let base = full.split('[').next().unwrap_or(full);
                    let extra = if base.contains("mushroom_block") || base == "mushroom_stem" || base == "pale_moss_carpet" || base == "pale_hanging_moss" || base == "creaking_heart" || base == "shelf_mushroom" || base == "bone_block" || base == "sulfur_spike" || base.ends_with("_slab") || base.ends_with("_log") {
                        format!(" {}", &full[full.find('[').unwrap()..])
                    } else if base == "leaf_litter" {
                        if full.contains('[') { format!(" {}", &full[full.find('[').unwrap()..]) } else { " [facing=north,segment_amount=1]".to_owned() }
                    } else if base.ends_with("leaves") { format!(" d{}", full.split("distance=").nth(1).and_then(|r| r.split(',').next()).unwrap_or("?")) } else { String::new() };
                    out.push(format!("B {x} {y} {z} {base}{extra}"));
                }
            }
        }
        for line in out {
            println!("{line}");
        }
    }

    #[test]
    fn ore_features_match_the_game() {
        check_fixtures(include_str!("../tests/feature_fixtures.txt"), "minecraft:overworld");
    }

    /// The amplified world type: terrain, caves and features, block for block as the game makes them.
    #[test]
    fn amplified_worlds_match_the_game() {
        check_fixtures(include_str!("../tests/amplified_fixtures.txt"), "minecraft:amplified");
    }

    /// The large biomes world type, the same way.
    #[test]
    fn large_biome_worlds_match_the_game() {
        check_fixtures(include_str!("../tests/large_biomes_fixtures.txt"), "minecraft:large_biomes");
    }

    /// The nether: terrain, surface, caves and features.
    #[test]
    fn the_nether_matches_the_game() {
        check_fixtures(include_str!("../tests/nether_fixtures.txt"), "nether");
    }

    /// The end: the main island with its pillars and platform, and the islands far out.
    #[test]
    fn the_end_matches_the_game() {
        check_fixtures(include_str!("../tests/end_fixtures.txt"), "end");
    }

    /// Compares chunks made with the noise settings `settings` with fixture lines from the game
    /// (`D seed middle-x middle-z dx dz hash counts`, and `S step features...` for the order).
    fn check_fixtures(text: &str, settings: &str) {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let data = Data::load();
        let table = std::sync::Arc::new(BiomeTable::load());
        let mut worlds: std::collections::HashMap<i64, Overworld> = std::collections::HashMap::new();
        let make = |seed: i64| {
            let world = match settings {
                "nether" => Overworld::nether(&data, seed),
                "end" => Overworld::end(&data, seed),
                _ => Overworld::with_settings(&data, seed, table.clone(), settings),
            };
            world.without_land_shaping()
        };
        // The lines of each region of nine chunks, in the order they appear.
        type Group<'a> = ((i64, i32, i32), Vec<&'a str>);
        let mut groups: Vec<Group> = Vec::new();
        for line in text.lines() {
            let p: Vec<&str> = line.split(' ').collect();
            if p[0] == "S" {
                let step: usize = p[1].parse().unwrap();
                let world = worlds.entry(1).or_insert_with(|| make(1));
                let got = world.decorator().step_names(step).join(" ");
                assert_eq!(got, p[2..].join(" "), "order of step {step}");
                continue;
            }
            let key = (p[1].parse().unwrap(), p[2].parse().unwrap(), p[3].parse().unwrap());
            if let Ok(only) = std::env::var("FIXTURE_ONLY") {
                if only != format!("{} {} {}", p[1], p[2], p[3]) {
                    continue;
                }
            }
            match groups.last_mut() {
                Some((k, lines)) if *k == key => lines.push(line),
                _ => groups.push((key, vec![line])),
            }
        }
        for ((seed, _, _), _) in &groups {
            worlds.entry(*seed).or_insert_with(|| make(*seed));
        }
        let next = AtomicUsize::new(0);
        let results = std::sync::Mutex::new((0usize, Vec::<String>::new()));
        let threads = std::thread::available_parallelism().map_or(4, |n| n.get());
        std::thread::scope(|scope| {
            for _ in 0..threads {
                scope.spawn(|| {
                    loop {
                        let index = next.fetch_add(1, Ordering::Relaxed);
                        let Some(((seed, cx, cz), lines)) = groups.get(index) else { break };
                        let world = &worlds[seed];
                        let mut region = world.region_around(*cx, *cz);
                        world.decorate(&mut region);
                        let blocks = region.into_blocks();
                        let palette = world.palette();
                        let (mut checked, mut wrong) = (0, Vec::new());
                        for line in lines {
                            let p: Vec<&str> = line.split(' ').collect();
                            let (dx, dz): (i32, i32) = (p[4].parse().unwrap(), p[5].parse().unwrap());
                            let chunk = &blocks[((dz + 1) * 3 + dx + 1) as usize];
                            let (mut hash, mut counts) = (0xcbf2_9ce4_8422_2325_u64, std::collections::BTreeMap::new());
                            let volume = Volume::new([16, tall(), 16], [0, low_y(), 0], [1, 1, 1]);
                            for z in 0..16 {
                                for x in 0..16 {
                                    for y in 0..tall() {
                                        let name = palette.name(chunk[volume.index(x, y, z)]).split('[').next().unwrap_or_default();
                                        *counts.entry(name.to_owned()).or_insert(0usize) += 1;
                                        for b in name.encode_utf16() {
                                            hash ^= u64::from(b);
                                            hash = hash.wrapping_mul(0x100_0000_01b3);
                                        }
                                        hash ^= 0xff;
                                        hash = hash.wrapping_mul(0x100_0000_01b3);
                                    }
                                }
                            }
                            let got = format!("{{{}}}", counts.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join(","));
                            let want = p[7..].join(" ");
                            if got != want || hash != p[6].parse::<u64>().unwrap() {
                                wrong.push(format!("seed {seed} middle {cx} {cz} chunk {dx} {dz}: {}", diff_counts(&got, &want)));
                            }
                            checked += 1;
                        }
                        let mut guard = results.lock().unwrap();
                        guard.0 += checked;
                        guard.1.extend(wrong);
                    }
                });
            }
        });
        let (checked, mut wrong) = results.into_inner().unwrap();
        wrong.sort();
        assert!(wrong.is_empty(), "{} of {checked} chunks differ:\n{}", wrong.len(), wrong.join("\n"));
        if std::env::var("FIXTURE_ONLY").is_err() {
            assert_eq!(checked, text.lines().filter(|l| l.starts_with('D')).count());
        }
    }

    /// The blocks whose counts differ between two histograms like `{a=1,b=2}`.
    fn diff_counts(got: &str, want: &str) -> String {
        let parse = |t: &str| -> std::collections::BTreeMap<String, i64> {
            t.trim_matches(|c| c == '{' || c == '}').split(',').filter_map(|e| e.split_once('=')).map(|(k, v)| (k.to_owned(), v.parse().unwrap_or(0))).collect()
        };
        let (g, w) = (parse(got), parse(want));
        let mut parts = Vec::new();
        for key in g.keys().chain(w.keys()).collect::<std::collections::BTreeSet<_>>() {
            let (a, b) = (g.get(key).copied().unwrap_or(0), w.get(key).copied().unwrap_or(0));
            if a != b {
                parts.push(format!("{key} {a} want {b}"));
            }
        }
        if parts.is_empty() { "same counts, different places".to_owned() } else { parts.join(", ") }
    }
}

#[cfg(test)]
mod thread_safety {
    /// Chunks are generated on several threads at once.
    #[test]
    fn the_overworld_can_be_shared_between_threads() {
        fn needs_send_sync<T: Send + Sync>() {}
        needs_send_sync::<super::Overworld>();
    }
}

#[cfg(test)]
mod shaping_tests {
    /// A shipwreck's height comes from the shaped land round it; shaping that land once asked
    /// for every structure starting nearby, the shipwreck among them, which asked again,
    /// without end (seed 1234, chunk 375, -383).
    #[test]
    fn a_shipwreck_beside_a_village_does_not_ask_for_itself() {
        let data = crate::density::Data::load();
        let world = super::Overworld::new(&data, 1234);
        let starts = std::thread::Builder::new().stack_size(8 << 20).spawn(move || world.structures_starting_in(375, -383).len()).unwrap().join().unwrap();
        assert!(starts >= 1);
    }
}
