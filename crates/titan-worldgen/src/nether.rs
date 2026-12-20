//! The nether's land: the same steps as the overworld's, with the nether's
//! settings. It is shaped from y 0 to 127 (the game's generation range for
//! the nether), caves are cut by the nether's one carver, the sea is lava at
//! y 31 and below, and its five biomes come from two noises made the old way.
//!
//! Chunks use the overworld's grid (y -64 to 319) so the server can keep one
//! shape for every world; everything outside 0 to 127 is air.

use std::sync::Arc;

use crate::aquifer::Fill;
use crate::density::Node;
use crate::noise::Volume;
use crate::overworld::{HEIGHT, MIN_Y};

/// The lowest layer the nether is generated in, and how many.
pub const BOTTOM: i32 = 0;
pub const DEPTH: i32 = 128;
/// Lava fills what is open below this.
pub const SEA_LEVEL: i32 = 32;

/// The nether's land before its surface and caves: rock where the density is
/// above nothing, else lava below the sea level and air above, over the
/// overworld's grid (air outside the nether's layers).
pub fn shape(final_density: &Arc<Node>, chunk_x: i32, chunk_z: i32, beard: Option<&crate::structure::Beard>) -> Vec<Fill> {
    shape_with_sea(final_density, chunk_x, chunk_z, beard, SEA_LEVEL)
}

/// Like [`shape`], with the given level the lava sea fills to (0 for the end, which has none).
pub fn shape_with_sea(final_density: &Arc<Node>, chunk_x: i32, chunk_z: i32, beard: Option<&crate::structure::Beard>, sea_level: i32) -> Vec<Fill> {
    let shape = Volume::new([16, DEPTH, 16], [chunk_x * 16, BOTTOM, chunk_z * 16], [1, 1, 1]);
    let density = final_density.sample_volume(&shape);
    let grid = Volume::new([16, HEIGHT, 16], [chunk_x * 16, MIN_Y, chunk_z * 16], [1, 1, 1]);
    let mut fills = vec![Fill::Air; grid.len()];
    for z in 0..16 {
        for x in 0..16 {
            for y in 0..DEPTH {
                let at = shape.index(x, y, z);
                let d = match beard {
                    Some(beard) => density[at] + beard.at(shape.block(0, x), shape.block(1, y), shape.block(2, z)),
                    None => density[at],
                };
                fills[grid.index(x, y + BOTTOM - MIN_Y, z)] = if d > 0.0 {
                    Fill::Stone
                } else if BOTTOM + y < sea_level {
                    Fill::Lava
                } else {
                    Fill::Air
                };
            }
        }
    }
    fills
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
        let data = crate::density::Data::load();
        let nether = crate::overworld::Overworld::nether(&data, seed).without_land_shaping();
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

#[cfg(test)]
mod feature_tests {
    /// Every feature of the nether's biomes can be made.
    #[test]
    fn nether_features_are_all_known() {
        let data = crate::density::Data::load();
        let nether = crate::overworld::Overworld::nether(&data, 1);
        let decorator = nether.decorator();
        let supported = decorator.supported();
        let missing: Vec<String> = (0..decorator.step_count()).flat_map(|s| decorator.step_names(s).into_iter().map(move |n| (s, n))).filter(|(_, n)| !supported.contains(n)).map(|(s, n)| format!("{s}:{n}")).collect();
        assert!(missing.is_empty(), "not made: {missing:?}");
    }
}

#[cfg(test)]
mod order_tests {
    #[test]
    #[ignore]
    fn print_nether_steps() {
        let data = crate::density::Data::load();
        let nether = crate::overworld::Overworld::nether(&data, 1);
        let d = nether.decorator();
        for s in 0..d.step_count() {
            println!("S {s} {}", d.step_names(s).join(" "));
        }
    }
}

#[cfg(test)]
mod end_feature_tests {
    /// Every feature of the end's biomes can be made.
    #[test]
    fn end_features_are_all_known() {
        let data = crate::density::Data::load();
        let end = crate::overworld::Overworld::end(&data, 1);
        let decorator = end.decorator();
        let supported = decorator.supported();
        let missing: Vec<String> = (0..decorator.step_count()).flat_map(|s| decorator.step_names(s).into_iter().map(move |n| (s, n))).filter(|(_, n)| !supported.contains(n)).map(|(s, n)| format!("{s}:{n}")).collect();
        assert!(missing.is_empty(), "not made: {missing:?}");
    }
}

#[cfg(test)]
mod overworld_feature_tests {
    /// Every feature of the overworld's biomes can be made.
    #[test]
    fn overworld_features_are_all_known() {
        let data = crate::density::Data::load();
        let world = crate::overworld::Overworld::new(&data, 1);
        let decorator = world.decorator();
        let supported = decorator.supported();
        let missing: Vec<String> = (0..decorator.step_count()).flat_map(|s| decorator.step_names(s).into_iter().map(move |n| (s, n))).filter(|(_, n)| !supported.contains(n)).map(|(s, n)| format!("{s}:{n}")).collect();
        assert!(missing.is_empty(), "not made: {missing:?}");
    }
}

