//! The nether's land: the same steps as the overworld's, with the nether's
//! settings. It is shaped from y 0 to 127 (the game's generation range for
//! the nether), caves are cut by the nether's one carver, the sea is lava at
//! y 31 and below, and its five biomes come from two noises made the old way.
//!
//! Chunks use the overworld's grid (y -64 to 319) so the server can keep one
//! shape for every world; everything outside 0 to 127 is air.

use std::sync::{Arc, Mutex};

use crate::aquifer::{Aquifer, AquiferConfig, Fill, GlobalFluid};
use crate::biome::{BiomeTable, Climate};
use crate::carver;
use crate::density::{Data, Node, World};
use crate::noise::Volume;
use crate::overworld::{HEIGHT, MIN_Y, StoredBiomes};
use crate::surface::SurfaceBuilder;
use crate::zoom;

/// The lowest and highest layers the nether is generated in.
pub const BOTTOM: i32 = 0;
pub const DEPTH: i32 = 128;
const SEA_LEVEL: i32 = 32;

/// The biome cells of chunks, by chunk.
type BiomeCells = std::collections::HashMap<(i32, i32), Arc<Vec<[u16; 64]>>>;

pub struct Nether {
    surface: SurfaceBuilder,
    climate: Climate,
    table: Arc<BiomeTable>,
    final_density: Arc<Node>,
    aquifer: AquiferConfig,
    zoom_seed: i64,
    seed: i64,
    biomes: Mutex<BiomeCells>,
}

impl Nether {
    pub fn new(data: &Data, seed: i64) -> Self {
        let settings = data.settings("minecraft:nether").expect("nether settings");
        let mut world = World::new_legacy(data, seed);
        let final_density = world.inline(&settings["noise_router"]["final_density"]);
        let surface = SurfaceBuilder::of(data, &mut world, SEA_LEVEL, "minecraft:nether", (BOTTOM, BOTTOM + DEPTH - 1));
        let climate = Climate::of(data, &mut world, "minecraft:nether");
        // No aquifers: these are never asked.
        let none = world.inline(&serde_json::json!(0.0));
        let aquifer = AquiferConfig { barrier: none.clone(), floodedness: none.clone(), spread: none.clone(), lava: none.clone(), exclusion: none.clone(), surface_level: none };
        Self { surface, climate, table: Arc::new(BiomeTable::nether()), final_density, aquifer, zoom_seed: zoom::zoom_seed(seed), seed, biomes: Mutex::new(std::collections::HashMap::new()) }
    }

    pub fn palette(&self) -> &crate::surface::Palette {
        self.surface.palette()
    }

    pub fn biome_name(&self, index: u16) -> &str {
        self.table.name(usize::from(index))
    }

    /// The biome of each 4 by 4 by 4 cell of a chunk, for the 24 sections of
    /// the grid, as numbers into the nether's biome table.
    pub fn chunk_biomes(&self, chunk_x: i32, chunk_z: i32) -> Vec<[u16; 64]> {
        let mut sections = vec![[0u16; 64]; 24];
        let columns: Vec<crate::biome::ClimateColumn<'_>> = (0..16).map(|i| self.climate.column(chunk_x * 4 + i / 4, chunk_z * 4 + i % 4)).collect();
        for (section, cells) in sections.iter_mut().enumerate() {
            let quart_y = (MIN_Y >> 2) + section as i32 * 4;
            for x in 0..4 {
                for y in 0..4 {
                    for z in 0..4 {
                        let target = columns[(x * 4 + z) as usize].at(quart_y + y);
                        cells[(y * 16 + z * 4 + x) as usize] = self.table.find_index(&target) as u16;
                    }
                }
            }
        }
        sections
    }

    fn noise_biomes(&self, cx: i32, cz: i32) -> Arc<Vec<[u16; 64]>> {
        if let Some(found) = self.biomes.lock().unwrap_or_else(|e| e.into_inner()).get(&(cx, cz)) {
            return found.clone();
        }
        let made = Arc::new(self.chunk_biomes(cx, cz));
        let mut kept = self.biomes.lock().unwrap_or_else(|e| e.into_inner());
        if kept.len() >= 400 {
            kept.clear();
        }
        kept.insert((cx, cz), made.clone());
        made
    }

    /// The biome of every block of a chunk (see [`Overworld::chunk_block_biomes`](crate::overworld::Overworld::chunk_block_biomes)).
    pub fn chunk_block_biomes(&self, chunk_x: i32, chunk_z: i32) -> Vec<Vec<u16>> {
        let cells: [Arc<Vec<[u16; 64]>>; 9] = std::array::from_fn(|slot| self.noise_biomes(chunk_x + (slot as i32 % 3) - 1, chunk_z + (slot as i32 / 3) - 1));
        crate::overworld::block_biomes(&cells, self.zoom_seed, chunk_x, chunk_z)
    }

    pub fn biome_count(&self) -> usize {
        self.table.name_count()
    }

    /// The blocks of a chunk (shape, caves, lava and surface) as numbers into
    /// [`Nether::palette`], over the overworld's grid.
    pub fn generate_chunk(&self, chunk_x: i32, chunk_z: i32) -> Vec<u16> {
        let shape = Volume::new([16, DEPTH, 16], [chunk_x * 16, BOTTOM, chunk_z * 16], [1, 1, 1]);
        let density = self.final_density.sample_volume(&shape);
        let grid = Volume::new([16, HEIGHT, 16], [chunk_x * 16, MIN_Y, chunk_z * 16], [1, 1, 1]);
        let mut fills = vec![Fill::Air; grid.len()];
        for z in 0..16 {
            for x in 0..16 {
                for y in 0..DEPTH {
                    fills[grid.index(x, y + BOTTOM - MIN_Y, z)] = if density[shape.index(x, y, z)] > 0.0 {
                        Fill::Stone
                    } else if BOTTOM + y < SEA_LEVEL {
                        Fill::Lava
                    } else {
                        Fill::Air
                    };
                }
            }
        }
        let mask = carver::carve_nether_chunk(self.seed, chunk_x, chunk_z);
        let carved = (!mask.is_empty()).then(|| {
            let mut bits = vec![false; 256 * HEIGHT as usize];
            for (x, z, bottom, top) in mask.runs() {
                for y in bottom..=top {
                    bits[((z * 16 + x) * HEIGHT + (y - MIN_Y)) as usize] = true;
                }
            }
            bits
        });
        let stored = StoredBiomes {
            zoom_seed: self.zoom_seed,
            chunk: (chunk_x, chunk_z),
            cells: std::array::from_fn(|i| self.noise_biomes(chunk_x + (i % 3) as i32 - 1, chunk_z + (i / 3) as i32 - 1)),
            table: &self.table,
        };
        let mut aquifer = Aquifer::disabled(&self.aquifer, GlobalFluid { sea_level: SEA_LEVEL, lava_sea: true });
        self.surface.fill_chunk(chunk_x, chunk_z, &fills, carved.as_deref(), &mut aquifer, &mut Vec::new(), &stored)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Prints columns as the checking tool does: `NC x z y:block ...`, a
    /// block named only where it changes going up from y 0 to 255.
    #[test]
    #[ignore]
    fn print_nether_columns() {
        let seed: i64 = std::env::var("SEED").map_or(1, |s| s.parse().unwrap());
        let cx: i32 = std::env::var("CX").map_or(0, |s| s.parse().unwrap());
        let cz: i32 = std::env::var("CZ").map_or(0, |s| s.parse().unwrap());
        let data = Data::load();
        let nether = Nether::new(&data, seed);
        let blocks = nether.generate_chunk(cx, cz);
        let grid = Volume::new([16, HEIGHT, 16], [cx * 16, MIN_Y, cz * 16], [1, 1, 1]);
        for x in 0..16 {
            for z in 0..16 {
                let mut line = format!("NC {} {}", cx * 16 + x, cz * 16 + z);
                let mut last = String::new();
                for y in 0..256 {
                    let name = nether.palette().name(blocks[grid.index(x, y - MIN_Y, z)]).to_owned();
                    if name != last {
                        line.push_str(&format!(" {y}:{name}"));
                        last = name;
                    }
                }
                println!("{line}");
            }
        }
        let biomes = nether.chunk_biomes(cx, cz);
        for qx in 0..4 {
            for qz in 0..4 {
                let names: Vec<&str> = (0..64).step_by(8).map(|qy| {
                    let rel = qy - (MIN_Y >> 2);
                    nether.biome_name(biomes[(rel >> 2) as usize][((rel & 3) * 16 + qz * 4 + qx) as usize])
                }).collect();
                println!("NB {} {} {}", cx * 4 + qx, cz * 4 + qz, names.join(" "));
            }
        }
    }
}
