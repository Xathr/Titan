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
    // 26.4 counts the top of a range as one step outside it.
    let above = target - max + 1;
    if above > 0 { above } else { (min - target).max(0) }
}

impl Entry {
    #[cfg(test)]
    fn fitness(&self, target: &Target) -> i64 {
        let mut sum = self.offset * self.offset;
        for (range, t) in self.ranges.iter().zip(target) {
            let d = dimension_distance(*range, *t);
            sum += d * d;
        }
        sum
    }
}

/// The tree the game uses to find the nearest entry quickly. It is built the
/// same way, and searched the same way (including starting from the entry the
/// previous search found), so that equally good entries are resolved the way
/// the game resolves them.
enum TreeNode {
    Leaf { space: [(i64, i64); 7], entry: usize },
    Sub { space: [(i64, i64); 7], children: Vec<usize> },
}

struct RTree {
    nodes: Vec<TreeNode>,
    leaf_of_entry: Vec<usize>,
    root: usize,
}

const CHILDREN_PER_NODE: usize = 19;
const NONE: usize = usize::MAX;

fn space_of(entry: &Entry) -> [(i64, i64); 7] {
    let mut space = [(0, 0); 7];
    space[..6].copy_from_slice(&entry.ranges);
    space[6] = (entry.offset, entry.offset);
    space
}

fn node_space(nodes: &[TreeNode], id: usize) -> [(i64, i64); 7] {
    match &nodes[id] {
        TreeNode::Leaf { space, .. } | TreeNode::Sub { space, .. } => *space,
    }
}

fn node_distance(space: &[(i64, i64); 7], target: &[i64; 7]) -> i64 {
    let mut sum = 0;
    for (range, t) in space.iter().zip(target) {
        let d = dimension_distance(*range, *t);
        sum += d * d;
    }
    sum
}

fn center(range: (i64, i64)) -> i64 {
    (range.0 + range.1) / 2
}

impl RTree {
    fn new(entries: &[Entry]) -> Self {
        let mut tree = Self { nodes: Vec::new(), leaf_of_entry: Vec::new(), root: 0 };
        let mut leaves: Vec<usize> = Vec::new();
        for (i, entry) in entries.iter().enumerate() {
            tree.nodes.push(TreeNode::Leaf { space: space_of(entry), entry: i });
            leaves.push(tree.nodes.len() - 1);
            tree.leaf_of_entry.push(tree.nodes.len() - 1);
        }
        tree.root = tree.build(leaves);
        tree
    }

    fn sub(&mut self, children: Vec<usize>) -> usize {
        let mut space = [(i64::MAX, i64::MIN); 7];
        for child in &children {
            let child_space = node_space(&self.nodes, *child);
            for (s, c) in space.iter_mut().zip(child_space) {
                s.0 = s.0.min(c.0);
                s.1 = s.1.max(c.1);
            }
        }
        self.nodes.push(TreeNode::Sub { space, children });
        self.nodes.len() - 1
    }

    fn sort(&self, children: &mut [usize], dimension: usize, absolute: bool) {
        let key = |id: usize, d: usize| {
            let c = center(node_space(&self.nodes, id)[d]);
            if absolute { c.abs() } else { c }
        };
        children.sort_by(|a, b| {
            for offset in 0..7 {
                let d = (dimension + offset) % 7;
                let order = key(*a, d).cmp(&key(*b, d));
                if order.is_ne() {
                    return order;
                }
            }
            std::cmp::Ordering::Equal
        });
    }

    fn cost(space: &[(i64, i64); 7]) -> i64 {
        space.iter().map(|(lo, hi)| (hi - lo).abs()).sum()
    }

    fn bucketize(&mut self, nodes: &[usize]) -> Vec<usize> {
        let expected = (CHILDREN_PER_NODE as f64).powf(((nodes.len() as f64 - 0.01).ln() / (CHILDREN_PER_NODE as f64).ln()).floor()) as usize;
        let mut buckets = Vec::new();
        let mut current = Vec::new();
        for node in nodes {
            current.push(*node);
            if current.len() >= expected {
                buckets.push(self.sub(std::mem::take(&mut current)));
            }
        }
        if !current.is_empty() {
            buckets.push(self.sub(current));
        }
        buckets
    }

    fn build(&mut self, mut children: Vec<usize>) -> usize {
        if children.len() == 1 {
            return children[0];
        }
        if children.len() <= CHILDREN_PER_NODE {
            let magnitude = |nodes: &[TreeNode], id: usize| -> i64 { node_space(nodes, id).iter().map(|r| ((r.0 + r.1) / 2).abs()).sum() };
            let nodes = &self.nodes;
            children.sort_by_key(|id| magnitude(nodes, *id));
            return self.sub(children);
        }
        let (mut min_cost, mut min_dimension, mut min_buckets) = (i64::MAX, 0, Vec::new());
        for d in 0..7 {
            let mut sorted = children.clone();
            self.sort(&mut sorted, d, false);
            // The game sorts the same list again for each dimension.
            children = sorted;
            let buckets = self.bucketize(&children);
            let total: i64 = buckets.iter().map(|b| Self::cost(&node_space(&self.nodes, *b))).sum();
            if min_cost > total {
                min_cost = total;
                min_dimension = d;
                min_buckets = buckets;
            }
        }
        self.sort(&mut min_buckets, min_dimension, true);
        let grandchildren: Vec<Vec<usize>> = min_buckets
            .iter()
            .map(|b| match &self.nodes[*b] {
                TreeNode::Sub { children, .. } => children.clone(),
                TreeNode::Leaf { .. } => unreachable!("buckets are subtrees"),
            })
            .collect();
        let built: Vec<usize> = grandchildren.into_iter().map(|g| self.build(g)).collect();
        self.sub(built)
    }

    /// The nearest leaf, starting from the previous result if there is one.
    fn search(&self, target: &[i64; 7], candidate: Option<usize>, entries: &[Entry]) -> usize {
        let leaf_distance = |entry: usize| node_distance(&space_of(&entries[entry]), target);
        self.search_node(self.root, target, candidate, &leaf_distance).expect("the tree is not empty")
    }

    fn search_node(&self, id: usize, target: &[i64; 7], candidate: Option<usize>, leaf_distance: &dyn Fn(usize) -> i64) -> Option<usize> {
        match &self.nodes[id] {
            TreeNode::Leaf { entry, .. } => Some(*entry),
            TreeNode::Sub { children, .. } => {
                let mut min_distance = candidate.map_or(i64::MAX, leaf_distance);
                let mut closest = candidate;
                for child in children {
                    let child_distance = node_distance(&node_space(&self.nodes, *child), target);
                    if min_distance <= child_distance {
                        continue;
                    }
                    let Some(leaf) = self.search_node(*child, target, closest, leaf_distance) else { continue };
                    let distance = if matches!(&self.nodes[*child], TreeNode::Leaf { entry, .. } if *entry == leaf) { child_distance } else { leaf_distance(leaf) };
                    if min_distance <= distance {
                        continue;
                    }
                    min_distance = distance;
                    closest = Some(leaf);
                }
                closest
            }
        }
    }
}

/// The table of biome climates.
pub struct BiomeTable {
    names: Vec<String>,
    entries: Vec<Entry>,
    tree: RTree,
    /// Tells this table's memory apart from other tables' in the thread's list.
    id: usize,
}

thread_local! {
    /// Per table, the entry the thread's last search found: the game starts the
    /// next one there (it keeps this per thread).
    static LAST_FOUND: std::cell::RefCell<Vec<(usize, usize)>> = const { std::cell::RefCell::new(Vec::new()) };
}

static NEXT_TABLE_ID: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

impl BiomeTable {
    pub fn load() -> Self {
        Self::parse(include_str!("../data/biome_params.txt"))
    }

    /// The nether's five biomes (`MultiNoiseBiomeSourceParameterList.Preset.NETHER`).
    pub fn nether() -> Self {
        Self::parse(
            "nether_wastes 0 0 0 0 0 0 0 0 0 0 0 0 0
soul_sand_valley 0 0 -5000 -5000 0 0 0 0 0 0 0 0 0
crimson_forest 4000 4000 0 0 0 0 0 0 0 0 0 0 0
warped_forest 0 0 5000 5000 0 0 0 0 0 0 0 0 3750
basalt_deltas -5000 -5000 0 0 0 0 0 0 0 0 0 0 1750",
        )
    }

    /// The end's biomes, by name only: `TheEndBiomeSource` picks them by the
    /// islands' height, not by climate (see `Overworld::end`).
    pub fn end() -> Self {
        Self::parse(
            "the_end 0 0 0 0 0 0 0 0 0 0 0 0 0
end_highlands 0 0 0 0 0 0 0 0 0 0 0 0 0
end_midlands 0 0 0 0 0 0 0 0 0 0 0 0 0
small_end_islands 0 0 0 0 0 0 0 0 0 0 0 0 0
end_barrens 0 0 0 0 0 0 0 0 0 0 0 0 0",
        )
    }

    /// A table of biomes chosen some other way than by climate: all it gives is their names.
    pub fn of_names(names: &[String]) -> Self {
        Self::made(names.iter().map(|n| (n.as_str(), [0; 13])))
    }

    /// The biomes of a `multi_noise` source written out: each with its `parameters`, a number
    /// or a range of them for each part of the climate.
    pub fn of_json(biomes: &[serde_json::Value]) -> Self {
        // `Climate.quantizeCoord`.
        let whole = |v: &serde_json::Value| (v.as_f64().unwrap_or(0.0) as f32 * 10_000.0) as i64;
        Self::made(biomes.iter().map(|b| {
            let p = &b["parameters"];
            let mut numbers = [0; 13];
            for (i, key) in ["temperature", "humidity", "continentalness", "erosion", "depth", "weirdness"].into_iter().enumerate() {
                let (low, high) = match &p[key] {
                    serde_json::Value::Array(l) if l.len() == 2 => (whole(&l[0]), whole(&l[1])),
                    serde_json::Value::Object(o) => (whole(o.get("min").unwrap_or(&serde_json::Value::Null)), whole(o.get("max").unwrap_or(&serde_json::Value::Null))),
                    one => (whole(one), whole(one)),
                };
                (numbers[i * 2], numbers[i * 2 + 1]) = (low, high);
            }
            numbers[12] = whole(&p["offset"]);
            (crate::packs::text(b, "biome"), numbers)
        }))
    }

    fn parse(text: &str) -> Self {
        Self::made(text.lines().map(|line| {
            let mut parts = line.split(' ');
            let name = parts.next().expect("biome name");
            let mut numbers = [0; 13];
            for (n, p) in numbers.iter_mut().zip(parts) {
                *n = p.parse().expect("number");
            }
            (name, numbers)
        }))
    }

    fn made<'a>(list: impl Iterator<Item = (&'a str, [i64; 13])>) -> Self {
        let mut names: Vec<String> = Vec::new();
        let mut entries = Vec::new();
        for (name, numbers) in list {
            let name = name.strip_prefix("minecraft:").unwrap_or(name);
            let biome = names.iter().position(|n| n == name).unwrap_or_else(|| {
                names.push(name.to_owned());
                names.len() - 1
            }) as u16;
            let ranges = std::array::from_fn(|i| (numbers[i * 2], numbers[i * 2 + 1]));
            entries.push(Entry { ranges, offset: numbers[12], biome });
        }
        if entries.is_empty() {
            crate::packs::fault("a list of biomes is empty".to_owned());
            names.push("plains".to_owned());
            entries.push(Entry { ranges: [(0, 0); 6], offset: 0, biome: 0 });
        }
        let tree = RTree::new(&entries);
        Self { names, entries, tree, id: NEXT_TABLE_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed) }
    }

    /// The biome whose climate is nearest to `target`. Where several are
    /// equally near, the game's answer depends on what it looked up just
    /// before, and so does this one.
    pub fn find(&self, target: &Target) -> &str {
        &self.names[self.find_index(target)]
    }

    /// Like [`find`](Self::find), as a number to use with [`name`](Self::name).
    pub fn find_index(&self, target: &Target) -> usize {
        usize::from(self.entries[self.find_entry(target)].biome)
    }

    /// The table entry nearest to `target`.
    pub fn find_entry(&self, target: &Target) -> usize {
        let full = [target[0], target[1], target[2], target[3], target[4], target[5], 0];
        let last = LAST_FOUND.with_borrow(|list| list.iter().find(|(id, _)| *id == self.id).map(|(_, last)| *last));
        let found = self.tree.search(&full, last.filter(|&l| l != NONE), &self.entries);
        LAST_FOUND.with_borrow_mut(|list| match list.iter_mut().find(|(id, _)| *id == self.id) {
            Some(entry) => entry.1 = found,
            None => list.push((self.id, found)),
        });
        found
    }

    /// Forgets the previous search, as a new thread would have.
    pub fn reset(&self) {
        LAST_FOUND.with_borrow_mut(|list| list.retain(|(id, _)| *id != self.id));
    }

    pub fn name(&self, index: usize) -> &str {
        &self.names[index]
    }

    pub fn name_count(&self) -> usize {
        self.names.len()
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

/// One column's climate; see [`Climate::column`].
pub struct ClimateColumn<'a> {
    climate: &'a Climate,
    x: i32,
    z: i32,
    flat: [i64; 5],
    split: Option<(&'a Node, f32, bool)>,
}

impl ClimateColumn<'_> {
    pub fn at(&self, quart_y: i32) -> Target {
        let y = quart_y << 2;
        let depth = match self.split {
            Some((slope, flat, true)) => slope.sample(self.x, y, self.z) + flat,
            Some((slope, flat, false)) => flat + slope.sample(self.x, y, self.z),
            None => self.climate.depth.sample(self.x, y, self.z),
        };
        [self.flat[0], self.flat[1], self.flat[2], self.flat[3], quantize(depth), self.flat[4]]
    }
}

impl Climate {
    pub fn new(data: &Data, world: &mut World<'_>) -> Self {
        Self::of(data, world, "minecraft:overworld")
    }

    /// The climate of the world made by the settings of this name.
    pub fn of(data: &Data, world: &mut World<'_>, settings: &str) -> Self {
        let router = &data.settings_or_usual(settings)["noise_router"];
        let mut get = |key: &str| match &router[key] {
            serde_json::Value::String(name) => world.function(name),
            inline => world.inline(inline),
        };
        Self {
            temperature: get("temperature"),
            humidity: get("vegetation"),
            continentalness: get("continents"),
            erosion: get("erosion"),
            depth: get("depth"),
            weirdness: get("ridges"),
        }
    }

    /// The six climate values before they are rounded (for finding differences).
    pub fn sample_raw(&self, quart_x: i32, quart_y: i32, quart_z: i32) -> [f32; 6] {
        let (x, y, z) = (quart_x << 2, quart_y << 2, quart_z << 2);
        [self.temperature.sample(x, y, z), self.humidity.sample(x, y, z), self.continentalness.sample(x, y, z), self.erosion.sample(x, y, z), self.depth.sample(x, y, z), self.weirdness.sample(x, y, z)]
    }

    /// The climate of a whole column of cells, worked out once: five of the
    /// six values do not change with height, and the sixth (depth) is a slope
    /// in height added to a value that does not. Gives exactly what
    /// [`sample`](Self::sample) gives at every height.
    pub fn column(&self, quart_x: i32, quart_z: i32) -> ClimateColumn<'_> {
        let (x, z) = (quart_x << 2, quart_z << 2);
        let mut depth = &self.depth;
        while let Node::Pass(inner) = &**depth {
            depth = inner;
        }
        // Depth as (the slope, the part that is the same at every height, whether the slope comes first).
        let split = match &**depth {
            Node::Binary(crate::density::Binary::Add, l, r) if matches!(**l, Node::Gradient { .. }) => Some((&**l, r.sample(x, 0, z), true)),
            Node::Binary(crate::density::Binary::Add, l, r) if matches!(**r, Node::Gradient { .. }) => Some((&**r, l.sample(x, 0, z), false)),
            _ => None,
        };
        ClimateColumn {
            climate: self,
            x,
            z,
            flat: [
                quantize(self.temperature.sample(x, 0, z)),
                quantize(self.humidity.sample(x, 0, z)),
                quantize(self.continentalness.sample(x, 0, z)),
                quantize(self.erosion.sample(x, 0, z)),
                quantize(self.weirdness.sample(x, 0, z)),
            ],
            split,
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

    /// The quick way of working out a column gives what the slow way does.
    #[test]
    fn a_column_at_once_matches_cell_by_cell() {
        let data = Data::load();
        for seed in [1i64, 42, -99, 123_456_789] {
            let mut world = World::new(&data, seed);
            let climate = Climate::new(&data, &mut world);
            let mut n = seed as u64 | 1;
            for _ in 0..300 {
                n ^= n << 13;
                n ^= n >> 7;
                n ^= n << 17;
                let (qx, qz) = ((n % 20_000) as i32 - 10_000, ((n >> 20) % 20_000) as i32 - 10_000);
                let column = climate.column(qx, qz);
                for qy in [-16, -7, 0, 15, 16, 40, 79] {
                    assert_eq!(column.at(qy), climate.sample(qx, qy, qz), "seed {seed} at {qx} {qy} {qz}");
                }
            }
        }
    }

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
    fn the_tree_finds_an_entry_as_near_as_the_nearest() {
        let table = BiomeTable::parse(include_str!("../data/biome_params.txt"));
        let mut seed = 12345u64;
        let mut next = move || {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            ((seed >> 33) as i64 % 24000) - 12000
        };
        for _ in 0..3000 {
            let target: Target = std::array::from_fn(|_| next());
            let nearest = table.entries.iter().map(|e| e.fitness(&target)).min().unwrap();
            let found = table.entries[table.find_entry(&target)].fitness(&target);
            assert_eq!(found, nearest, "target {target:?}");
        }
    }
}
