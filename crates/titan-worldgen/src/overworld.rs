//! The overworld's terrain: which blocks are stone, air, water or lava.

use std::sync::Arc;

use crate::aquifer::{Aquifer, AquiferConfig, Fill, GlobalFluid};
use crate::density::{Data, Node, World};
use crate::noise::Volume;

pub const MIN_Y: i32 = -64;
pub const HEIGHT: i32 = 384;

pub struct Overworld {
    final_density: Arc<Node>,
    aquifer: AquiferConfig,
    aquifer_random: crate::random::PositionalFactory,
    global: GlobalFluid,
}

impl Overworld {
    pub fn new(data: &Data, seed: i64) -> Self {
        let settings = data.settings("minecraft:overworld").expect("overworld settings");
        let mut world = World::new(data, seed);
        let router = &settings["noise_router"];
        let final_density = world.function(router["final_density"].as_str().expect("final_density"));
        let config = &settings["aquifers"];
        let mut part = |key: &str| match &config[key] {
            serde_json::Value::String(name) => world.function(name),
            other => world.inline(other),
        };
        let aquifer = AquiferConfig {
            barrier: part("barrier"),
            floodedness: part("fluid_level_floodedness"),
            spread: part("fluid_level_spread"),
            lava: part("lava"),
            exclusion: part("exclusion"),
            surface_level: part("surface_level"),
        };
        let sea_level = settings["sea_level"].as_i64().expect("sea_level") as i32;
        Self { final_density, aquifer, aquifer_random: world.random_factory("minecraft:aquifer"), global: GlobalFluid { sea_level } }
    }

    /// The blocks of a chunk, in the game's order: for each row `z`, each
    /// column `x`, from the bottom up.
    pub fn fill_chunk(&self, chunk_x: i32, chunk_z: i32) -> Vec<Fill> {
        let volume = Volume::new([16, HEIGHT, 16], [chunk_x * 16, MIN_Y, chunk_z * 16], [1, 1, 1]);
        let density = self.final_density.sample_volume(&volume);
        let mut aquifer = Aquifer::new(&self.aquifer, self.aquifer_random, self.global, &volume);
        let mut blocks = vec![Fill::Air; volume.len()];
        for z in 0..16 {
            for x in 0..16 {
                for y in (0..HEIGHT).rev() {
                    let index = volume.index(x, y, z);
                    let fill = aquifer.compute_substance(volume.block(0, x), volume.block(1, y), volume.block(2, z), f64::from(density[index]));
                    blocks[index] = fill.unwrap_or(Fill::Stone);
                }
            }
        }
        blocks
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `A` lines: seed, chunk, then a hash of the kind of every block in the
    /// game's order (0 air, 1 stone, 2 water, 3 lava) and how many of each.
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
            let overworld = worlds.entry(seed).or_insert_with(|| Overworld::new(&data, seed));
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
}
