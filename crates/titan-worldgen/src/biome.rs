//! Choosing a biome from the climate at a place.
//!
//! The game describes each biome by ranges of six climate values (temperature,
//! humidity, continentalness, erosion, depth and weirdness) and picks the one
//! whose ranges are nearest to the values measured at the spot. The table of
//! ranges comes from the game (`biome_params.txt`).

use std::sync::Arc;

use crate::density::{Data, Node, World};

/// A measured climate, each value multiplied by 10,000 and truncated.
pub type Target = [i64; 6];

fn quantize(value: f32) -> i64 {
    (value * 10000.0_f32) as i64
}

#[derive(Debug, Clone)]
struct Entry {
    ranges: [(i64, i64); 6],
    offset: i64,
    biome: u16,
}

fn dimension_distance((min, max): (i64, i64), target: i64) -> i64 {
    let above = target - max;
    if above > 0 { above } else { (min - target).max(0) }
}

impl Entry {
    fn fitness(&self, target: &Target) -> i64 {
        let mut sum = self.offset * self.offset;
        for (range, t) in self.ranges.iter().zip(target) {
            let d = dimension_distance(*range, *t);
            sum += d * d;
        }
        sum
    }
}

enum Tree {
    Leaf { entries: Vec<(usize, Entry)> },
    Split { bounds: [(i64, i64); 6], min_offset: i64, children: Vec<Tree> },
}

const LEAF_SIZE: usize = 8;

fn bounds_of(entries: &[(usize, Entry)]) -> ([(i64, i64); 6], i64) {
    let mut bounds = [(i64::MAX, i64::MIN); 6];
    let mut min_offset = i64::MAX;
    for (_, e) in entries {
        for (b, r) in bounds.iter_mut().zip(&e.ranges) {
            b.0 = b.0.min(r.0);
            b.1 = b.1.max(r.1);
        }
        min_offset = min_offset.min(e.offset.abs());
    }
    (bounds, min_offset)
}

fn build(mut entries: Vec<(usize, Entry)>) -> Tree {
    if entries.len() <= LEAF_SIZE {
        return Tree::Leaf { entries };
    }
    let (bounds, min_offset) = bounds_of(&entries);
    // Split along the dimension where the entries are most spread out.
    let dimension = (0..6).max_by_key(|d| bounds[*d].1 - bounds[*d].0).unwrap_or(0);
    entries.sort_by_key(|(_, e)| e.ranges[dimension].0 + e.ranges[dimension].1);
    let half = entries.len() / 2;
    let right = entries.split_off(half);
    Tree::Split { bounds, min_offset, children: vec![build(entries), build(right)] }
}

impl Tree {
    fn search(&self, target: &Target, best: &mut (i64, usize, u16)) {
        match self {
            Self::Leaf { entries } => {
                for (index, entry) in entries {
                    let fitness = entry.fitness(target);
                    if fitness < best.0 || (fitness == best.0 && *index < best.1) {
                        *best = (fitness, *index, entry.biome);
                    }
                }
            }
            Self::Split { children, .. } => {
                let mut order: Vec<(i64, &Tree)> = children.iter().map(|c| (c.lower_bound(target), c)).collect();
                order.sort_by_key(|(bound, _)| *bound);
                for (bound, child) in order {
                    if bound <= best.0 {
                        child.search(target, best);
                    }
                }
            }
        }
    }

    fn lower_bound(&self, target: &Target) -> i64 {
        match self {
            Self::Leaf { entries } => {
                let (bounds, min_offset) = bounds_of(entries);
                Self::bound(&bounds, min_offset, target)
            }
            Self::Split { bounds, min_offset, .. } => Self::bound(bounds, *min_offset, target),
        }
    }

    fn bound(bounds: &[(i64, i64); 6], min_offset: i64, target: &Target) -> i64 {
        let mut sum = min_offset * min_offset;
        for (b, t) in bounds.iter().zip(target) {
            let d = dimension_distance(*b, *t);
            sum += d * d;
        }
        sum
    }
}

/// The table of biome climates.
pub struct BiomeTable {
    names: Vec<String>,
    tree: Tree,
}

impl BiomeTable {
    pub fn load() -> Self {
        Self::parse(include_str!("../data/biome_params.txt"))
    }

    fn parse(text: &str) -> Self {
        let mut names: Vec<String> = Vec::new();
        let mut entries = Vec::new();
        for (index, line) in text.lines().enumerate() {
            let mut parts = line.split(' ');
            let name = parts.next().expect("biome name");
            let numbers: Vec<i64> = parts.map(|p| p.parse().expect("number")).collect();
            assert_eq!(numbers.len(), 13, "line {index}");
            let biome = names.iter().position(|n| n == name).unwrap_or_else(|| {
                names.push(name.to_owned());
                names.len() - 1
            }) as u16;
            let ranges = std::array::from_fn(|i| (numbers[i * 2], numbers[i * 2 + 1]));
            entries.push((index, Entry { ranges, offset: numbers[12], biome }));
        }
        Self { names, tree: build(entries) }
    }

    /// The biome whose climate is nearest to `target`. Ties go to the entry
    /// that comes first in the table.
    pub fn find(&self, target: &Target) -> &str {
        &self.names[self.find_index(target)]
    }

    /// Like [`find`](Self::find), as a number to use with [`name`](Self::name).
    pub fn find_index(&self, target: &Target) -> usize {
        let mut best = (i64::MAX, usize::MAX, 0u16);
        self.tree.search(target, &mut best);
        usize::from(best.2)
    }

    pub fn name(&self, index: usize) -> &str {
        &self.names[index]
    }
}

/// The climate of a world, measured at quart positions (4 by 4 by 4 blocks).
pub struct Climate {
    temperature: Arc<Node>,
    humidity: Arc<Node>,
    continentalness: Arc<Node>,
    erosion: Arc<Node>,
    depth: Arc<Node>,
    weirdness: Arc<Node>,
}

impl Climate {
    pub fn new(data: &Data, world: &mut World<'_>) -> Self {
        let router = &data.settings("minecraft:overworld").expect("overworld settings")["noise_router"];
        let mut get = |key: &str| world.function(router[key].as_str().expect("router entry"));
        Self {
            temperature: get("temperature"),
            humidity: get("vegetation"),
            continentalness: get("continents"),
            erosion: get("erosion"),
            depth: get("depth"),
            weirdness: get("ridges"),
        }
    }

    pub fn sample(&self, quart_x: i32, quart_y: i32, quart_z: i32) -> Target {
        let (x, y, z) = (quart_x << 2, quart_y << 2, quart_z << 2);
        [
            quantize(self.temperature.sample(x, y, z)),
            quantize(self.humidity.sample(x, y, z)),
            quantize(self.continentalness.sample(x, y, z)),
            quantize(self.erosion.sample(x, y, z)),
            quantize(self.depth.sample(x, y, z)),
            quantize(self.weirdness.sample(x, y, z)),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Lines starting with `C` hold what the game measured and chose at a
    /// quart position: seed qx qy qz, the six quantised values, the biome.
    #[test]
    fn climate_and_biomes_match_the_game() {
        let data = Data::load();
        let table = BiomeTable::load();
        let mut worlds = std::collections::HashMap::new();
        let mut checked = 0;
        for line in include_str!("../tests/climate_fixtures.txt").lines().filter(|l| l.starts_with("C ")) {
            let p: Vec<&str> = line.split(' ').collect();
            let seed: i64 = p[1].parse().unwrap();
            let (qx, qy, qz): (i32, i32, i32) = (p[2].parse().unwrap(), p[3].parse().unwrap(), p[4].parse().unwrap());
            let climate = worlds.entry(seed).or_insert_with(|| {
                let mut world = World::new(&data, seed);
                Climate::new(&data, &mut world)
            });
            let want: Target = std::array::from_fn(|i| p[5 + i].parse().unwrap());
            let got = climate.sample(qx, qy, qz);
            assert_eq!(got, want, "climate at seed {seed} ({qx} {qy} {qz})");
            assert_eq!(table.find(&got), p[11], "biome at seed {seed} ({qx} {qy} {qz})");
            checked += 1;
        }
        assert_eq!(checked, 24);
    }

    #[test]
    fn the_tree_finds_what_a_full_search_finds() {
        let text = include_str!("../data/biome_params.txt");
        let table = BiomeTable::parse(text);
        let entries: Vec<(Entry, &str)> = text
            .lines()
            .map(|line| {
                let mut parts = line.split(' ');
                let name = parts.next().unwrap();
                let n: Vec<i64> = parts.map(|p| p.parse().unwrap()).collect();
                (Entry { ranges: std::array::from_fn(|i| (n[i * 2], n[i * 2 + 1])), offset: n[12], biome: 0 }, name)
            })
            .collect();
        let mut seed = 12345u64;
        let mut next = move || {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            ((seed >> 33) as i64 % 24000) - 12000
        };
        for _ in 0..3000 {
            let target: Target = std::array::from_fn(|_| next());
            let mut best = (i64::MAX, "");
            for (entry, name) in &entries {
                let f = entry.fitness(&target);
                if f < best.0 {
                    best = (f, name);
                }
            }
            assert_eq!(table.find(&target), best.1, "target {target:?}");
        }
    }
}
