//! Density functions: the data-driven maths behind terrain shape and climate.
//!
//! The game describes them in JSON (`worldgen/density_function`). Here that
//! JSON is turned into a tree of [`Node`]s for one world seed (the noise
//! generators depend on it), and a node can be sampled at a block position.
//! The arithmetic is 32-bit float in the same order as the game's.

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use serde_json::Value;

use crate::noise::{NoiseStack, NormalNoise, Perlin, Volume};
use crate::packs::{fault, list, short, size, text, whole};
use crate::random::{AnyFactory, LegacyRandom, Random};

/// The game's data: noise definitions, density functions and settings.
pub struct Data {
    noise: HashMap<String, Value>,
    density: HashMap<String, Value>,
    settings: HashMap<String, Value>,
    rules: HashMap<String, Value>,
    conditions: HashMap<String, Value>,
    climates: HashMap<String, Value>,
    placed: HashMap<String, Value>,
    configured: HashMap<String, Value>,
    biome_features: HashMap<String, Value>,
    block_tags: HashMap<String, Value>,
    providers: HashMap<String, Value>,
    processors: HashMap<String, Value>,
    structure_sets: HashMap<String, Value>,
    pools: HashMap<String, Value>,
    structures: HashMap<String, Value>,
    structure_biomes: HashMap<String, Value>,
    /// The carvers of the biomes packs have (the game's are known by name).
    carvers: HashMap<String, Value>,
    dug_by: HashMap<String, Value>,
}

fn qualified(name: &str) -> String {
    if name.contains(':') { name.to_owned() } else { format!("minecraft:{name}") }
}

impl Data {
    pub fn load() -> Self {
        let bundle: Value = serde_json::from_str(include_str!("../data/worldgen.json")).expect("embedded worldgen data is valid");
        // Each table is moved out of the bundle, not copied: the data is large.
        let mut bundle = match bundle {
            Value::Object(map) => map,
            _ => serde_json::Map::new(),
        };
        let mut table = |key: &str| -> HashMap<String, Value> {
            let mut own: HashMap<String, Value> = match bundle.remove(key) {
                Some(Value::Object(o)) => o.into_iter().collect(),
                _ => HashMap::new(),
            };
            // What data packs have goes over the game's.
            if let Some(more) = crate::packs::get().and_then(|o| o.tables.get(key)) {
                own.extend(more.iter().map(|(name, v)| (name.clone(), v.clone())));
            }
            own
        };
        Self { noise: table("noise"), density: table("density_function"), settings: table("noise_settings"), rules: table("material_rule"), conditions: table("material_condition"), climates: table("biome_climate"), placed: table("placed_feature"), configured: table("configured_feature"), biome_features: table("biome_features"), block_tags: table("block_tags"), providers: table("block_state_provider"), processors: table("processor_list"), structure_sets: table("structure_set"), pools: table("template_pool"), structures: table("structure"), structure_biomes: table("structure_biomes"), carvers: table("biome_carvers"), dug_by: table("carver") }
    }

    /// The blocks the game calls solid (`BlockState.isSolid`: a big enough collision box).
    pub fn solid_blocks(&self) -> std::collections::HashSet<String> {
        include_str!("../data/solid.txt").lines().map(str::to_owned).collect()
    }

    pub fn settings(&self, name: &str) -> Option<&Value> {
        self.settings.get(&qualified(name))
    }

    /// The noise settings of this name, or the overworld's if there are none.
    pub fn settings_or_usual(&self, name: &str) -> &Value {
        self.settings(name).filter(|s| s.is_object()).unwrap_or_else(|| {
            fault(format!("there are no noise settings {name}"));
            &self.settings["minecraft:overworld"]
        })
    }

    /// A biome's base temperature and whether it is the frozen kind.
    pub fn biome_temperature(&self, name: &str) -> Option<(f32, bool)> {
        let climate = self.climates.get(&qualified(name))?;
        Some((climate["temperature"].as_f64()? as f32, climate["temperature_modifier"] == "frozen"))
    }

    /// A placed feature's definition, by name (with or without `minecraft:`).
    pub fn placed_feature(&self, name: &str) -> Option<&Value> {
        self.placed.get(&qualified(name))
    }

    pub fn configured_feature(&self, name: &str) -> Option<&Value> {
        self.configured.get(&qualified(name))
    }

    /// The ordered feature lists of a biome, one per decoration step.
    pub fn biome_features(&self, biome: &str) -> Option<&Value> {
        self.biome_features.get(&qualified(biome))
    }

    /// A named block state provider.
    pub fn state_provider(&self, name: &str) -> Option<&Value> {
        self.providers.get(&qualified(name))
    }

    /// Every template pool, by name.
    pub fn template_pools(&self) -> &HashMap<String, Value> {
        &self.pools
    }

    /// Every structure set, by name.
    pub fn structure_sets(&self) -> &HashMap<String, Value> {
        &self.structure_sets
    }

    /// Every structure, by name.
    pub fn structures(&self) -> &HashMap<String, Value> {
        &self.structures
    }

    /// The biomes a structure may start in.
    pub fn structure_biomes(&self, name: &str) -> Option<&Value> {
        self.structure_biomes.get(&qualified(name))
    }

    /// Every processor list, by name.
    pub fn processor_lists(&self) -> &HashMap<String, Value> {
        &self.processors
    }

    pub fn processor_list(&self, name: &str) -> Option<&Value> {
        self.processors.get(&qualified(name))
    }

    pub fn block_tag(&self, name: &str) -> Option<&Value> {
        self.block_tags.get(&qualified(name))
    }

    /// The carvers of a biome: names, or written out.
    pub(crate) fn biome_carvers(&self, biome: &str) -> Vec<Value> {
        if let Some(list) = self.carvers.get(&qualified(biome)) {
            // (A list, or one on its own.)
            return match list {
                Value::Array(list) => list.clone(),
                Value::Null => Vec::new(),
                one => vec![one.clone()],
            };
        }
        let usual: &[&str] = match biome.strip_prefix("minecraft:").unwrap_or(biome) {
            "nether_wastes" | "soul_sand_valley" | "crimson_forest" | "warped_forest" | "basalt_deltas" => &["nether_cave"],
            "the_end" | "end_highlands" | "end_midlands" | "small_end_islands" | "end_barrens" | "the_void" => &[],
            _ => &["cave", "cave_extra_underground", "canyon"],
        };
        usual.iter().map(|n| Value::from(*n)).collect()
    }

    pub(crate) fn carver(&self, name: &str) -> Option<&Value> {
        self.dug_by.get(&qualified(name))
    }

    pub fn rule(&self, name: &str) -> Option<&Value> {
        self.rules.get(&qualified(name))
    }

    pub fn condition(&self, name: &str) -> Option<&Value> {
        self.conditions.get(&qualified(name))
    }
}

#[derive(Debug)]
pub enum Node {
    Const(f32),
    Noise { noise: Arc<NoiseStack>, xz_scale: f64, y_scale: f64, shift: [Option<Arc<Node>>; 3] },
    ShiftA(Arc<NoiseStack>),
    ShiftB(Arc<NoiseStack>),
    Shift(Arc<NoiseStack>),
    Binary(Binary, Arc<Node>, Arc<Node>),
    Unary(Unary, Arc<Node>),
    Clamp(Arc<Node>, f32, f32),
    /// Read some blocks away, as far as the three say (`DomainWarpFunction`).
    Warp(Arc<Node>, [Arc<Node>; 3]),
    Gradient { axis: Axis, from: i32, to: i32, from_value: f32, factor: f32 },
    Lerp(Arc<Node>, Arc<Node>, Arc<Node>),
    Spline(Spline),
    RangeChoice { input: Arc<Node>, min: f32, max: f32, inside: Arc<Node>, outside: Arc<Node> },
    IntervalSelect { input: Arc<Node>, thresholds: Vec<f32>, functions: Vec<Arc<Node>> },
    /// Computed only at the corners of cells and blended in between.
    Interpolated { input: Arc<Node>, cell_xz: i32, cell_y: i32 },
    /// The old terrain noise: two limit noises chosen between by a main noise.
    /// Looks down a column in steps for the first place that is solid.
    FindTopSurface { density: Arc<Node>, upper_bound: Arc<Node>, lower_bound: i32, cell_height: i32 },
    Blended { min: Arc<NoiseStack>, max: Arc<NoiseStack>, main: Arc<NoiseStack>, xz: f64, y: f64, main_xz: f64, main_y: f64 },
    /// Marks that exist for caching or interpolation in chunk generation; a
    /// single point's value is just the input's.
    Pass(Arc<Node>),
    /// The end's outer islands (`end_outer_islands`): from a simplex noise over chunks.
    EndIslands(Arc<crate::legacy_noise::Simplex>),
    /// The distance to a point (`distance_to_point`), by a metric: 0 euclidean,
    /// 1 its square, 2 manhattan, 3 chebyshev.
    DistanceToPoint { point: [i32; 3], metric: u8 },
    /// The input with one coordinate fixed (`slice`).
    Slice { axis: Axis, coordinate: i32, input: Arc<Node> },
}

/// The game's `EndIslandFunction.getHeightValue`: the islands' height near a
/// section (two by two chunks' worth of eighth-blocks), from the islands round it.
fn end_island_height(noise: &crate::legacy_noise::Simplex, section_x: i32, section_z: i32) -> f32 {
    let (chunk_x, chunk_z) = (section_x / 2, section_z / 2);
    let (sub_x, sub_z) = (section_x % 2, section_z % 2);
    let mut height = -100.0f32;
    for xo in -12..=12i32 {
        for zo in -12..=12i32 {
            let (cx, cz) = (i64::from(chunk_x + xo), i64::from(chunk_z + zo));
            if cx * cx + cz * cz <= 4096 || noise.get_2d(cx as f64, cz as f64) >= -0.9 {
                continue;
            }
            let size = ((cx.abs() as f32) * 3439.0 + (cz.abs() as f32) * 147.0) % 13.0 + 9.0;
            let xd = (sub_x - xo * 2) as f32;
            let zd = (sub_z - zo * 2) as f32;
            let here = (100.0 - (xd * xd + zd * zd).sqrt() * size).clamp(-100.0, 80.0);
            height = height.max(here);
        }
    }
    height
}

fn end_islands(noise: &crate::legacy_noise::Simplex, x: i32, z: i32) -> f32 {
    (end_island_height(noise, x / 8, z / 8) - 8.0) / 128.0
}

fn distance(metric: u8, dx: f32, dy: f32, dz: f32) -> f32 {
    match metric {
        0 => (dx * dx + dy * dy + dz * dz).sqrt(),
        1 => dx * dx + dy * dy + dz * dz,
        2 => dx.abs() + dy.abs() + dz.abs(),
        _ => dx.abs().max(dy.abs()).max(dz.abs()),
    }
}

#[derive(Debug, Clone, Copy)]
pub enum Binary {
    Add,
    Sub,
    Mul,
    Div,
    Min,
    Max,
    Pow,
    /// The left to a multiple of the right.
    Round(Round),
}

#[derive(Debug, Clone, Copy)]
pub enum Unary {
    Abs,
    Square,
    Cube,
    HalfNegative,
    QuarterNegative,
    Squeeze,
    Negate,
    Sqrt,
    Reciprocal,
    Log,
    Sign,
}

/// Which way `RoundFunction` rounds.
#[derive(Debug, Clone, Copy)]
pub enum Round {
    Floor,
    Nearest,
    Ceil,
    Truncate,
}

impl Round {
    /// `input` to a multiple of `multiple`.
    fn apply(self, input: f32, multiple: f32) -> f32 {
        if multiple == 0.0 {
            return input;
        }
        let v = input / multiple;
        let whole = match self {
            Self::Floor => v.floor(),
            Self::Nearest => (v + 0.5).floor(),
            Self::Ceil => v.ceil(),
            Self::Truncate => v.trunc(),
        };
        whole * multiple
    }
}

/// `Math.pow`, as the game takes it.
fn pow(base: f32, exponent: f32) -> f32 {
    f64::from(base).powf(f64::from(exponent)) as f32
}

fn sign(x: f32) -> f32 {
    if x > 0.0 { 1.0 } else if x < 0.0 { -1.0 } else { x }
}

#[derive(Debug, Clone, Copy)]
pub enum Axis {
    X,
    Y,
    Z,
}

#[derive(Debug)]
pub enum Spline {
    Constant(f32),
    Multipoint { coordinate: Arc<Node>, locations: Vec<f32>, values: Vec<Spline>, derivatives: Vec<f32> },
}

fn lerp(alpha: f32, a: f32, b: f32) -> f32 {
    a + alpha * (b - a)
}

impl Spline {
    fn sample(&self, x: i32, y: i32, z: i32) -> f32 {
        self.eval(&mut |node| node.sample(x, y, z))
    }

    /// The spline's value, given a way to read each coordinate function.
    fn eval(&self, coordinate_value: &mut dyn FnMut(&Arc<Node>) -> f32) -> f32 {
        match self {
            Self::Constant(v) => *v,
            Self::Multipoint { coordinate, locations, values, derivatives } => {
                let input = coordinate_value(coordinate);
                // The first point the input is below, minus one.
                let start = locations.partition_point(|l| input >= *l) as i32 - 1;
                let last = locations.len() - 1;
                let extend = |value: f32, index: usize| {
                    let derivative = derivatives[index];
                    if derivative == 0.0 { value } else { value + derivative * (input - locations[index]) }
                };
                if start < 0 {
                    return extend(values[0].eval(coordinate_value), 0);
                }
                let start = start as usize;
                if start == last {
                    return extend(values[last].eval(coordinate_value), last);
                }
                let (x1, x2) = (locations[start], locations[start + 1]);
                let t = (input - x1) / (x2 - x1);
                let (d1, d2) = (derivatives[start], derivatives[start + 1]);
                let y1 = values[start].eval(coordinate_value);
                let y2 = values[start + 1].eval(coordinate_value);
                let a = d1 * (x2 - x1) - (y2 - y1);
                let b = -d2 * (x2 - x1) + (y2 - y1);
                lerp(t, y1, y2) + t * (1.0 - t) * lerp(t, a, b)
            }
        }
    }
}

impl Node {
    /// The value at a block position.
    pub fn sample(&self, x: i32, y: i32, z: i32) -> f32 {
        let (fx, fy, fz) = (f64::from(x), f64::from(y), f64::from(z));
        match self {
            Self::Const(v) => *v,
            Self::Noise { noise, xz_scale, y_scale, shift } => {
                let add = |base: f64, s: &Option<Arc<Node>>| match s {
                    Some(node) => base + f64::from(node.sample(x, y, z)),
                    None => base,
                };
                noise.get(add(fx * xz_scale, &shift[0]), add(fy * y_scale, &shift[1]), add(fz * xz_scale, &shift[2]))
            }
            Self::ShiftA(noise) => noise.get(fx * 0.25, fy * 0.0, fz * 0.25) * 4.0,
            Self::ShiftB(noise) => noise.get(fz * 0.25, fx * 0.25, 0.0) * 4.0,
            Self::Shift(noise) => noise.get(fx * 0.25, fy * 0.25, fz * 0.25) * 4.0,
            Self::Binary(op, l, r) => match op {
                Binary::Add => l.sample(x, y, z) + r.sample(x, y, z),
                Binary::Sub => l.sample(x, y, z) - r.sample(x, y, z),
                Binary::Mul => {
                    let left = l.sample(x, y, z);
                    if left == 0.0 { 0.0 } else { left * r.sample(x, y, z) }
                }
                Binary::Div => {
                    let left = l.sample(x, y, z);
                    if left == 0.0 { 0.0 } else { left / r.sample(x, y, z) }
                }
                Binary::Min => l.sample(x, y, z).min(r.sample(x, y, z)),
                Binary::Max => l.sample(x, y, z).max(r.sample(x, y, z)),
                Binary::Pow => pow(l.sample(x, y, z), r.sample(x, y, z)),
                Binary::Round(how) => how.apply(l.sample(x, y, z), r.sample(x, y, z)),
            },
            Self::Unary(op, input) => {
                let v = input.sample(x, y, z);
                match op {
                    Unary::Abs => v.abs(),
                    Unary::Square => v * v,
                    Unary::Cube => v * v * v,
                    Unary::HalfNegative => if v > 0.0 { v } else { v * 0.5 },
                    Unary::QuarterNegative => if v > 0.0 { v } else { v * 0.25 },
                    Unary::Squeeze => {
                        let c = v.clamp(-1.0, 1.0);
                        c / 2.0 - c * c * c / 24.0
                    }
                    Unary::Negate => -v,
                    Unary::Sqrt => v.sqrt(),
                    Unary::Reciprocal => 1.0 / v,
                    Unary::Log => f64::from(v).ln() as f32,
                    Unary::Sign => sign(v),
                }
            }
            Self::Clamp(input, min, max) => {
                let v = input.sample(x, y, z);
                if v < *min { *min } else { v.min(*max) }
            }
            Self::Warp(input, away) => {
                let [dx, dy, dz] = [0, 1, 2].map(|i| away[i].sample(x, y, z) as i32);
                input.sample(x.wrapping_add(dx), y.wrapping_add(dy), z.wrapping_add(dz))
            }
            Self::EndIslands(noise) => end_islands(noise, x, z),
            Self::DistanceToPoint { point, metric } => distance(*metric, (point[0] - x) as f32, (point[1] - y) as f32, (point[2] - z) as f32),
            Self::Slice { axis, coordinate, input } => match axis {
                Axis::X => input.sample(*coordinate, y, z),
                Axis::Y => input.sample(x, *coordinate, z),
                Axis::Z => input.sample(x, y, *coordinate),
            },
            Self::Gradient { axis, from, to, from_value, factor } => {
                let coordinate = match axis {
                    Axis::X => x,
                    Axis::Y => y,
                    Axis::Z => z,
                };
                let relative = coordinate.clamp(*from.min(to), *from.max(to)) - from;
                from_value + relative as f32 * factor
            }
            Self::Lerp(alpha, first, second) => {
                let a = alpha.sample(x, y, z);
                if a == 0.0 {
                    first.sample(x, y, z)
                } else if a == 1.0 {
                    second.sample(x, y, z)
                } else {
                    lerp(a, first.sample(x, y, z), second.sample(x, y, z))
                }
            }
            Self::Spline(spline) => spline.sample(x, y, z),
            Self::RangeChoice { input, min, max, inside, outside } => {
                let v = input.sample(x, y, z);
                if v >= *min && v < *max { inside.sample(x, y, z) } else { outside.sample(x, y, z) }
            }
            Self::IntervalSelect { input, thresholds, functions } => {
                let v = input.sample(x, y, z);
                let pick = thresholds.iter().position(|t| v < *t).unwrap_or(functions.len() - 1);
                functions[pick].sample(x, y, z)
            }
            Self::Interpolated { input, cell_xz, cell_y } => {
                let (ix, iy, iz) = (x.rem_euclid(*cell_xz), y.rem_euclid(*cell_y), z.rem_euclid(*cell_xz));
                if ix == 0 && iy == 0 && iz == 0 {
                    return input.sample(x, y, z);
                }
                let volume = Volume::new([2, 2, 2], [x - ix, y - iy, z - iz], [*cell_xz, *cell_y, *cell_xz]);
                let corners = input.sample_volume(&volume);
                let at = |a, b, c| corners[volume.index(a, b, c)];
                blend_corners(
                    ix as f32 / *cell_xz as f32,
                    iy as f32 / *cell_y as f32,
                    iz as f32 / *cell_xz as f32,
                    [at(0, 0, 0), at(1, 0, 0), at(0, 1, 0), at(1, 1, 0), at(0, 0, 1), at(1, 0, 1), at(0, 1, 1), at(1, 1, 1)],
                )
            }
            Self::Blended { .. } => self.sample_volume(&Volume::new([1, 1, 1], [x, y, z], [1, 1, 1]))[0],
            Self::FindTopSurface { upper_bound, .. } => {
                let upper = upper_bound.sample(x, 0, z);
                self.find_surface_from(x, z, upper) as f32
            }
            Self::Pass(input) => input.sample(x, y, z),
        }
    }

    /// For a `FindTopSurface` node: the first solid probe going down from the
    /// cell at `upper`, or the lower bound.
    pub fn find_surface_from(&self, x: i32, z: i32, upper: f32) -> i32 {
        let Self::FindTopSurface { density, lower_bound, cell_height, .. } = self else { panic!("not a find_top_surface node") };
        let top = (upper / *cell_height as f32).floor() as i32 * cell_height;
        if top <= *lower_bound {
            return *lower_bound;
        }
        let mut probe = top;
        while probe >= *lower_bound {
            if density.sample(x, probe, z) > 0.0 {
                return probe;
            }
            probe -= cell_height;
        }
        *lower_bound
    }
}

/// Between two corners of a cell, as the game's upscaler weighs them.
fn blend(alpha: f32, a: f32, b: f32) -> f32 {
    (1.0 - alpha) * a + alpha * b
}

/// A spot in a cell from its eight corners (x changing fastest, then y): along x, then z, then y.
fn blend_corners(ax: f32, ay: f32, az: f32, c: [f32; 8]) -> f32 {
    let low = blend(az, blend(ax, c[0], c[1]), blend(ax, c[4], c[5]));
    let high = blend(az, blend(ax, c[2], c[3]), blend(ax, c[6], c[7]));
    blend(ay, low, high)
}

/// Results already worked out for one volume, so shared parts of the tree are
/// computed once.
#[derive(Default)]
pub struct Memo(HashMap<(usize, Volume), Rc<Vec<f32>>>);

fn clamp(v: f32, min: f32, max: f32) -> f32 {
    if v < min { min } else { v.min(max) }
}

impl Node {
    /// The values of the whole volume, as the game computes a volume (which
    /// differs from sampling its points one by one in the last bits).
    pub fn sample_volume(&self, volume: &Volume) -> Vec<f32> {
        // (The memo holds the other share of it until it is dropped, which is now.)
        let mut memo = Memo::default();
        let values = self.volume(volume, &mut memo);
        drop(memo);
        Rc::try_unwrap(values).unwrap_or_else(|shared| (*shared).clone())
    }

    fn volume(&self, vol: &Volume, memo: &mut Memo) -> Rc<Vec<f32>> {
        let key = (self as *const Node as usize, *vol);
        if let Some(found) = memo.0.get(&key) {
            return found.clone();
        }
        let result = Rc::new(self.compute_volume(vol, memo));
        memo.0.insert(key, result.clone());
        result
    }

    fn compute_volume(&self, vol: &Volume, memo: &mut Memo) -> Vec<f32> {
        let len = vol.len();
        match self {
            Self::Const(v) => vec![*v; len],
            Self::Noise { noise, xz_scale, y_scale, shift } => {
                if shift.iter().all(Option::is_none) {
                    let mut out = vec![0.0; len];
                    noise.add_to_volume(&mut out, vol, *xz_scale, *y_scale, 1.0);
                    return out;
                }
                let shifts: Vec<Option<Rc<Vec<f32>>>> = shift.iter().map(|s| s.as_ref().map(|n| n.volume(vol, memo))).collect();
                let mut out = vec![0.0; len];
                let mut index = 0;
                for iz in 0..vol.size[2] {
                    let base_z = f64::from(vol.block(2, iz)) * xz_scale;
                    for ix in 0..vol.size[0] {
                        let base_x = f64::from(vol.block(0, ix)) * xz_scale;
                        for iy in 0..vol.size[1] {
                            let shifted = |axis: usize, base: f64| match &shifts[axis] {
                                Some(buffer) => base + f64::from(buffer[index]),
                                None => base,
                            };
                            let base_y = f64::from(vol.block(1, iy)) * y_scale;
                            out[index] = noise.get(shifted(0, base_x), shifted(1, base_y), shifted(2, base_z));
                            index += 1;
                        }
                    }
                }
                out
            }
            Self::ShiftA(noise) | Self::Shift(noise) => {
                let y_scale = if matches!(self, Self::ShiftA(_)) { 0.0 } else { 0.25 };
                let mut out = vec![0.0; len];
                noise.add_to_volume(&mut out, vol, 0.25, y_scale, 1.0);
                out.iter_mut().for_each(|v| *v *= 4.0);
                out
            }
            Self::ShiftB(noise) => {
                let transposed = Volume::new([vol.size[2], vol.size[0], 1], [vol.min[2], vol.min[0], 0], [vol.step[2], vol.step[0], 1]);
                let mut buffer = vec![0.0; transposed.len()];
                noise.add_to_volume(&mut buffer, &transposed, 0.25, 0.25, 4.0);
                let mut out = vec![0.0; len];
                for z in 0..vol.size[2] {
                    for x in 0..vol.size[0] {
                        let value = buffer[transposed.index(z, x, 0)];
                        let start = vol.index(x, 0, z);
                        out[start..start + vol.size[1] as usize].fill(value);
                    }
                }
                out
            }
            Self::Binary(op, l, r) => {
                // Read both inputs once and write the result once (no copy of the left one first).
                let (left, right) = (l.volume(vol, memo), r.volume(vol, memo));
                let pairs = left.iter().zip(right.iter());
                match op {
                    Binary::Add => pairs.map(|(a, b)| a + b).collect(),
                    Binary::Sub => pairs.map(|(a, b)| a - b).collect(),
                    Binary::Mul => pairs.map(|(a, b)| a * b).collect(),
                    Binary::Div => pairs.map(|(a, b)| a / b).collect(),
                    Binary::Min => pairs.map(|(a, b)| if *b < *a { *b } else { *a }).collect(),
                    Binary::Max => pairs.map(|(a, b)| if *b > *a { *b } else { *a }).collect(),
                    Binary::Pow => pairs.map(|(a, b)| pow(*a, *b)).collect(),
                    Binary::Round(how) => pairs.map(|(a, b)| how.apply(*a, *b)).collect(),
                }
            }
            Self::Unary(op, input) => {
                let input = input.volume(vol, memo);
                let values = input.iter().copied();
                match op {
                    Unary::Abs => values.map(f32::abs).collect(),
                    Unary::Square => values.map(|x| x * x).collect(),
                    Unary::Cube => values.map(|x| x * x * x).collect(),
                    Unary::HalfNegative => values.map(|x| if x > 0.0 { x } else { x * 0.5 }).collect(),
                    Unary::QuarterNegative => values.map(|x| if x > 0.0 { x } else { x * 0.25 }).collect(),
                    Unary::Squeeze => values
                        .map(|x| {
                            let c = clamp(x, -1.0, 1.0);
                            c / 2.0 - c * c * c / 24.0
                        })
                        .collect(),
                    Unary::Negate => values.map(|x| -x).collect(),
                    Unary::Sqrt => values.map(f32::sqrt).collect(),
                    Unary::Reciprocal => values.map(|x| 1.0 / x).collect(),
                    Unary::Log => values.map(|x| f64::from(x).ln() as f32).collect(),
                    Unary::Sign => values.map(sign).collect(),
                }
            }
            Self::Clamp(input, min, max) => input.volume(vol, memo).iter().map(|v| clamp(*v, *min, *max)).collect(),
            Self::EndIslands(noise) => {
                // The same all down a column: worked out once for each.
                let mut out = vec![0.0; len];
                let mut index = 0;
                for iz in 0..vol.size[2] {
                    for ix in 0..vol.size[0] {
                        let value = end_islands(noise, vol.block(0, ix), vol.block(2, iz));
                        for _ in 0..vol.size[1] {
                            out[index] = value;
                            index += 1;
                        }
                    }
                }
                out
            }
            Self::DistanceToPoint { .. } | Self::Slice { .. } | Self::Warp(..) => {
                let mut out = vec![0.0; len];
                let mut index = 0;
                for iz in 0..vol.size[2] {
                    for ix in 0..vol.size[0] {
                        for iy in 0..vol.size[1] {
                            out[index] = self.sample(vol.block(0, ix), vol.block(1, iy), vol.block(2, iz));
                            index += 1;
                        }
                    }
                }
                out
            }
            Self::Gradient { axis, from, to, from_value, factor } => {
                let axis_index = match axis {
                    Axis::X => 0,
                    Axis::Y => 1,
                    Axis::Z => 2,
                };
                let mut out = vec![0.0; len];
                let mut index = 0;
                for iz in 0..vol.size[2] {
                    for ix in 0..vol.size[0] {
                        for iy in 0..vol.size[1] {
                            let coordinate = vol.block(axis_index, [ix, iy, iz][axis_index]);
                            let relative = coordinate.clamp(*from.min(to), *from.max(to)) - from;
                            out[index] = from_value + relative as f32 * factor;
                            index += 1;
                        }
                    }
                }
                out
            }
            Self::Lerp(alpha, first, second) => {
                let mut out = (*alpha.volume(vol, memo)).clone();
                let (first, second) = (first.volume(vol, memo), second.volume(vol, memo));
                for (i, a) in out.iter_mut().enumerate() {
                    *a = if *a == 0.0 {
                        first[i]
                    } else if *a == 1.0 {
                        second[i]
                    } else {
                        lerp(*a, first[i], second[i])
                    };
                }
                out
            }
            Self::Spline(spline) => {
                let mut buffers: HashMap<usize, Rc<Vec<f32>>> = HashMap::new();
                spline.collect_coordinates(vol, memo, &mut buffers);
                let mut index = 0;
                (0..len)
                    .map(|i| {
                        index = i;
                        spline.eval(&mut |node| buffers[&(Arc::as_ptr(node) as usize)][index])
                    })
                    .collect()
            }
            Self::RangeChoice { input, min, max, inside, outside } => {
                let mut out = (*inside.volume(vol, memo)).clone();
                let (input, outside) = (input.volume(vol, memo), outside.volume(vol, memo));
                for i in 0..len {
                    if !(input[i] >= *min && input[i] < *max) {
                        out[i] = outside[i];
                    }
                }
                out
            }
            Self::IntervalSelect { input, thresholds, functions } => {
                let selector = input.volume(vol, memo);
                let buffers: Vec<Rc<Vec<f32>>> = functions.iter().map(|f| f.volume(vol, memo)).collect();
                (0..len)
                    .map(|i| {
                        let pick = thresholds.iter().position(|t| selector[i] < *t).unwrap_or(functions.len() - 1);
                        buffers[pick][i]
                    })
                    .collect()
            }
            Self::Interpolated { input, cell_xz, cell_y } => interpolate(input, *cell_xz, *cell_y, vol, memo),
            Self::Blended { min, max, main, xz, y, main_xz, main_y } => {
                let (mut lo, mut hi, mut choice) = (vec![0.0; len], vec![0.0; len], vec![0.0; len]);
                min.add_to_volume(&mut lo, vol, *xz, *y, 1.0);
                max.add_to_volume(&mut hi, vol, *xz, *y, 1.0);
                main.add_to_volume(&mut choice, vol, *main_xz, *main_y, 1.0);
                (0..len)
                    .map(|i| {
                        let alpha = clamp(choice[i] + 0.5, 0.0, 1.0);
                        if alpha == 0.0 {
                            lo[i]
                        } else if alpha == 1.0 {
                            hi[i]
                        } else {
                            lerp(alpha, lo[i], hi[i])
                        }
                    })
                    .collect()
            }
            Self::FindTopSurface { upper_bound, .. } => {
                let mut out = (*upper_bound.volume(vol, memo)).clone();
                let mut index = 0;
                for iz in 0..vol.size[2] {
                    for ix in 0..vol.size[0] {
                        let (x, z) = (vol.block(0, ix), vol.block(2, iz));
                        let value = self.find_surface_from(x, z, out[index]) as f32;
                        out[index] = value;
                        index += 1;
                    }
                }
                out
            }
            Self::Pass(input) => (*input.volume(vol, memo)).clone(),
        }
    }
}

impl Spline {
    fn collect_coordinates(&self, vol: &Volume, memo: &mut Memo, buffers: &mut HashMap<usize, Rc<Vec<f32>>>) {
        if let Self::Multipoint { coordinate, values, .. } = self {
            buffers.entry(Arc::as_ptr(coordinate) as usize).or_insert_with(|| coordinate.volume(vol, memo));
            for v in values {
                v.collect_coordinates(vol, memo, buffers);
            }
        }
    }
}

/// An `interpolated` node over a volume: the input is worked out only at the
/// corners of cells, and the blocks between are blended from them.
fn interpolate(input: &Arc<Node>, cell_xz: i32, cell_y: i32, vol: &Volume, memo: &mut Memo) -> Vec<f32> {
    let cells = [cell_xz, cell_y, cell_xz];
    let step_ok = (0..3).all(|a| !(vol.step[a] != cells[a] && vol.size[a] != 1));
    let aligned = (0..3).all(|a| vol.min[a].rem_euclid(cells[a]) == 0);
    if step_ok && aligned {
        return (*input.volume(vol, memo)).clone();
    }
    if vol.step != [1, 1, 1] {
        let blocks = Volume::new([vol.size[0] * vol.step[0], vol.size[1] * vol.step[1], vol.size[2] * vol.step[2]], vol.min, [1, 1, 1]);
        let full = interpolate_blocks(input, cell_xz, cell_y, &blocks, memo);
        let mut out = vec![0.0; vol.len()];
        for z in 0..vol.size[2] {
            for x in 0..vol.size[0] {
                for y in 0..vol.size[1] {
                    out[vol.index(x, y, z)] = full[blocks.index(x * vol.step[0], y * vol.step[1], z * vol.step[2])];
                }
            }
        }
        return out;
    }
    interpolate_blocks(input, cell_xz, cell_y, vol, memo)
}

fn interpolate_blocks(input: &Arc<Node>, cell_xz: i32, cell_y: i32, vol: &Volume, memo: &mut Memo) -> Vec<f32> {
    let cells = [cell_xz, cell_y, cell_xz];
    let min_cell: Vec<i32> = (0..3).map(|a| vol.min[a].div_euclid(cells[a])).collect();
    let max_cell: Vec<i32> = (0..3).map(|a| vol.max_block(a).div_euclid(cells[a])).collect();
    let count: Vec<i32> = (0..3).map(|a| max_cell[a] - min_cell[a] + 1).collect();
    let corner_size: Vec<i32> = (0..3).map(|a| if vol.max_block(a).rem_euclid(cells[a]) == 0 { count[a] } else { count[a] + 1 }).collect();
    let corners = Volume::new([corner_size[0], corner_size[1], corner_size[2]], [min_cell[0] * cell_xz, min_cell[1] * cell_y, min_cell[2] * cell_xz], [cell_xz, cell_y, cell_xz]);
    let buffer = input.volume(&corners, memo);
    let inv_y = 1.0_f32 / cell_y as f32;
    let mut out = vec![0.0; vol.len()];
    for cz in 0..count[2] {
        let nz = (cz + 1).min(corners.size[2] - 1);
        for cx in 0..count[0] {
            let nx = (cx + 1).min(corners.size[0] - 1);
            let at = |x: i32, y: i32, z: i32| buffer[corners.index(x, y, z)];
            let (mut v000, mut v100, mut v001, mut v101) = (at(cx, 0, cz), at(nx, 0, cz), at(cx, 0, nz), at(nx, 0, nz));
            for cy in 0..count[1] {
                let ny = (cy + 1).min(corners.size[1] - 1);
                let (v010, v110, v011, v111) = (at(cx, ny, cz), at(nx, ny, cz), at(cx, ny, nz), at(nx, ny, nz));
                let (ox, oy, oz) = (corners.block(0, cx) - vol.min[0], corners.block(1, cy) - vol.min[1], corners.block(2, cz) - vol.min[2]);
                let (x0, y0, z0) = ((-ox).max(0), (-oy).max(0), (-oz).max(0));
                let (x1, y1, z1) = (cell_xz.min(vol.size[0] - ox) - 1, cell_y.min(vol.size[1] - oy) - 1, cell_xz.min(vol.size[2] - oz) - 1);
                // Along x, then z, then y, as the game does: another order rounds differently,
                // and moves a block here and there.
                for x in x0..=x1 {
                    let alpha_x = x as f32 / cell_xz as f32;
                    let v00 = blend(alpha_x, v000, v100);
                    let v01 = blend(alpha_x, v010, v110);
                    let v10 = blend(alpha_x, v001, v101);
                    let v11 = blend(alpha_x, v011, v111);
                    for z in z0..=z1 {
                        let alpha_z = z as f32 / cell_xz as f32;
                        let v_0 = blend(alpha_z, v00, v10);
                        let v_1 = blend(alpha_z, v01, v11);
                        let value_step = (v_1 - v_0) * inv_y;
                        let start = vol.index(ox + x, oy + y0, oz + z);
                        for (slot, y) in out[start..start + (y1 - y0 + 1).max(0) as usize].iter_mut().zip(y0..) {
                            *slot = v_0 + value_step * y as f32;
                        }
                    }
                }
                v000 = v010;
                v100 = v110;
                v001 = v011;
                v101 = v111;
            }
        }
    }
    out
}

/// The layers of one of the old terrain noises, drawn from `random` in order.
fn blended_fbm(random: &mut impl crate::random::Rng, first_octave: i32, smear_scale_y: f64, value_factor: f64) -> NoiseStack {
    let octaves = -first_octave + 1;
    let mut factor = 1.0_f64;
    let mut value_factor = value_factor / (2.0_f64.powi(octaves) - 1.0);
    let mut layers = Vec::new();
    for _ in 0..octaves {
        layers.push((Perlin::new_smeared(random, smear_scale_y * factor), factor, value_factor as f32));
        factor /= 2.0;
        value_factor *= 2.0;
    }
    NoiseStack::from_layers(layers)
}

/// Builds the density functions of a world: every noise generator is made
/// from the seed the way the game makes it.
pub struct World<'a> {
    data: &'a Data,
    random: AnyFactory,
    /// The world's seed, for a world of the older kind (whose terrain noise and
    /// two biome noises are seeded straight from it).
    legacy_seed: Option<i64>,
    seed: i64,
    noises: HashMap<String, Arc<NoiseStack>>,
    nodes: HashMap<String, Arc<Node>>,
    /// The named functions being made, each from within the one before.
    open: Vec<String>,
}

impl<'a> World<'a> {
    pub fn new(data: &'a Data, seed: i64) -> Self {
        let random = AnyFactory::Modern(Random::from_world_seed(seed).fork_positional());
        Self { data, random, legacy_seed: None, seed, noises: HashMap::new(), nodes: HashMap::new(), open: Vec::new() }
    }

    /// A world whose settings ask for the older random (`legacy_random_source`: the nether).
    pub fn new_legacy(data: &'a Data, seed: i64) -> Self {
        let random = AnyFactory::Legacy(LegacyRandom::new(seed).fork_positional());
        Self { data, random, legacy_seed: Some(seed), seed, noises: HashMap::new(), nodes: HashMap::new(), open: Vec::new() }
    }

    /// The noise generator with this name, made once per world.
    pub fn noise(&mut self, name: &str) -> Arc<NoiseStack> {
        if let Some(found) = self.noises.get(name) {
            return found.clone();
        }
        let name = &qualified(name);
        let json = self.data.noise.get(name).filter(|n| n["base_octave"].is_i64()).unwrap_or_else(|| {
            fault(format!("there is no noise {name}, or it has no base_octave"));
            &self.data.noise["minecraft:surface"]
        });
        let normal = NormalNoise::from_json(json);
        let stack = Arc::new(match (&self.random, self.legacy_seed) {
            // The nether's biome noises are made as they were before 1.18.
            (_, Some(seed)) if name.as_str() == "minecraft:nether/temperature" => normal.create_legacy_nether_biome(json, &mut LegacyRandom::new(seed)),
            (_, Some(seed)) if name.as_str() == "minecraft:nether/vegetation" => normal.create_legacy_nether_biome(json, &mut LegacyRandom::new(seed.wrapping_add(1))),
            (AnyFactory::Modern(f), _) => normal.create(&mut f.from_hash_of(name)),
            (AnyFactory::Legacy(f), _) => normal.create_legacy(&mut f.from_hash_of(name)),
        });
        self.noises.insert(name.to_owned(), stack.clone());
        stack
    }

    /// A density function written out in place (as the aquifer settings do).
    pub fn inline(&mut self, json: &Value) -> Arc<Node> {
        self.build(json)
    }

    /// The root factory every named one is made from.
    pub fn random_factory_root(&self) -> AnyFactory {
        self.random
    }

    /// A positional random factory for a named purpose, as the game gives out.
    pub fn random_factory(&self, name: &str) -> AnyFactory {
        self.random.from_hash_of(name).fork_positional()
    }

    /// A named density function, such as `minecraft:overworld/continents`.
    pub fn function(&mut self, name: &str) -> Arc<Node> {
        if let Some(found) = self.nodes.get(name) {
            return found.clone();
        }
        let qualified = qualified(name);
        let Some(json) = self.data.density.get(&qualified) else {
            fault(format!("there is no density function {name}"));
            return Arc::new(Node::Const(0.0));
        };
        if self.open.contains(&qualified) {
            fault(format!("the density function {name} goes by itself"));
            return Arc::new(Node::Const(0.0));
        }
        self.open.push(qualified);
        let node = self.build(json);
        self.open.pop();
        self.nodes.insert(name.to_owned(), node.clone());
        node
    }

    fn build(&mut self, json: &Value) -> Arc<Node> {
        match json {
            Value::Number(n) => Arc::new(Node::Const(n.as_f64().unwrap_or(0.0) as f32)),
            Value::String(name) => self.function(name),
            Value::Object(map) => {
                let kind = map.get("type").and_then(Value::as_str).unwrap_or("");
                self.build_typed(kind.strip_prefix("minecraft:").unwrap_or(kind), json)
            }
            other => {
                fault(format!("this is not a density function: {}", short(other)));
                Arc::new(Node::Const(0.0))
            }
        }
    }

    fn child(&mut self, json: &Value, key: &str) -> Arc<Node> {
        match json.get(key) {
            Some(value) => self.build(value),
            None => {
                fault(format!("no {key} in {}", short(json)));
                Arc::new(Node::Const(0.0))
            }
        }
    }

    fn number(json: &Value, key: &str) -> f32 {
        crate::packs::number(json, key) as f32
    }

    fn build_typed(&mut self, kind: &str, json: &Value) -> Arc<Node> {
        let node = match kind {
            "constant" => Node::Const(Self::number(json, "value")),
            "noise" => {
                let noise = self.noise(text(json, "noise"));
                let shift = ["shift_x", "shift_y", "shift_z"].map(|k| json.get(k).map(|v| self.build(v)));
                Node::Noise { noise, xz_scale: crate::packs::number(json, "xz_scale"), y_scale: crate::packs::number(json, "y_scale"), shift }
            }
            "shift_a" => Node::ShiftA(self.noise(text(json, "noise"))),
            "shift_b" => Node::ShiftB(self.noise(text(json, "noise"))),
            "shift" => Node::Shift(self.noise(text(json, "noise"))),
            "add" | "sub" | "mul" | "div" | "min" | "max" => {
                let op = match kind {
                    "add" => Binary::Add,
                    "sub" => Binary::Sub,
                    "mul" => Binary::Mul,
                    "div" => Binary::Div,
                    "min" => Binary::Min,
                    _ => Binary::Max,
                };
                Node::Binary(op, self.child(json, "left"), self.child(json, "right"))
            }
            "abs" | "square" | "cube" | "half_negative" | "quarter_negative" | "squeeze" | "negate" | "sqrt" | "reciprocal" | "log" | "sign" => {
                let op = match kind {
                    "abs" => Unary::Abs,
                    "square" => Unary::Square,
                    "cube" => Unary::Cube,
                    "half_negative" => Unary::HalfNegative,
                    "quarter_negative" => Unary::QuarterNegative,
                    "squeeze" => Unary::Squeeze,
                    "sqrt" => Unary::Sqrt,
                    "reciprocal" => Unary::Reciprocal,
                    "log" => Unary::Log,
                    "sign" => Unary::Sign,
                    _ => Unary::Negate,
                };
                Node::Unary(op, self.child(json, "input"))
            }
            "pow" => Node::Binary(Binary::Pow, self.child(json, "base"), self.child(json, "exponent")),
            "floor" | "round" | "ceil" | "truncate" => {
                let how = match kind {
                    "floor" => Round::Floor,
                    "round" => Round::Nearest,
                    "ceil" => Round::Ceil,
                    _ => Round::Truncate,
                };
                let multiple = json.get("multiple").map_or_else(|| Arc::new(Node::Const(1.0)), |v| self.build(v));
                Node::Binary(Binary::Round(how), self.child(json, "input"), multiple)
            }
            "domain_warp" => {
                let away = ["offset_x", "offset_y", "offset_z"].map(|k| json.get(k).map_or_else(|| Arc::new(Node::Const(0.0)), |v| self.build(v)));
                Node::Warp(self.child(json, "input"), away)
            }
            "clamp" => Node::Clamp(self.child(json, "input"), Self::number(json, "min"), Self::number(json, "max")),
            "end_outer_islands" => {
                // A legacy random of the world's seed, 17292 draws in.
                let mut random = crate::random::LegacyRandom::new(self.legacy_seed.unwrap_or(self.seed));
                random.consume(17292);
                Node::EndIslands(Arc::new(crate::legacy_noise::Simplex::new(&mut random)))
            }
            "distance_to_point" => {
                let p = list(json, "point");
                let at = |i: usize| p.get(i).and_then(Value::as_i64).unwrap_or(0) as i32;
                let metric = match json["metric"].as_str().unwrap_or("euclidean").trim_start_matches("minecraft:") {
                    "euclidean_squared" => 1,
                    "manhattan" => 2,
                    "chebyshev" => 3,
                    _ => 0,
                };
                Node::DistanceToPoint { point: [at(0), at(1), at(2)], metric }
            }
            "slice" => Node::Slice {
                axis: match json["axis"].as_str() {
                    Some("x") => Axis::X,
                    Some("z") => Axis::Z,
                    _ => Axis::Y,
                },
                coordinate: json["coordinate"].as_i64().unwrap_or(0) as i32,
                input: self.child(json, "input"),
            },
            "gradient" => {
                let axis = match json["axis"].as_str() {
                    Some("x") => Axis::X,
                    Some("z") => Axis::Z,
                    _ => Axis::Y,
                };
                if json.get("tiling").is_some_and(|t| t != "clamp_to_edge") {
                    fault(format!("only clamp_to_edge is known as the tiling of a gradient, in {}", short(json)));
                }
                let (from, to) = (whole(json, "from_coordinate"), whole(json, "to_coordinate"));
                let (from_value, to_value) = (Self::number(json, "from_value"), Self::number(json, "to_value"));
                Node::Gradient { axis, from, to, from_value, factor: if to == from { 0.0 } else { (to_value - from_value) / (to - from) as f32 } }
            }
            "lerp" => Node::Lerp(self.child(json, "alpha"), self.child(json, "first"), self.child(json, "second")),
            "spline" => Node::Spline(self.spline(&json["spline"])),
            "range_choice" => Node::RangeChoice {
                input: self.child(json, "input"),
                min: Self::number(json, "min_inclusive"),
                max: Self::number(json, "max_exclusive"),
                inside: self.child(json, "when_in_range"),
                outside: self.child(json, "when_out_of_range"),
            },
            // Without blending or structures nearby these are constants.
            "blend_alpha" => Node::Const(1.0),
            "blend_offset" | "beardifier" => Node::Const(0.0),
            "interpolated" => Node::Interpolated {
                input: self.child(json, "input"),
                cell_xz: size(json, "cell_size_xz"),
                cell_y: size(json, "cell_size_y"),
            },
            // 26.4 writes the same thing as `upscale` with a size and mode per axis.
            "upscale" => {
                let axis = |name: &str| {
                    if json[name]["mode"] != "interpolate_linear" {
                        fault(format!("only interpolate_linear is known as the mode of an upscale, in {}", short(&json[name])));
                    }
                    size(&json[name], "cell_size")
                };
                let (x, y, z) = (axis("x"), axis("y"), axis("z"));
                if x != z {
                    fault("the cells of an upscale must be as long in x as in z".to_owned());
                }
                Node::Interpolated { input: self.child(json, "input"), cell_xz: x, cell_y: y }
            }
            "interval_select" if list(json, "functions").len() != list(json, "thresholds").len() + 1 => {
                fault(format!("an interval_select needs one function more than it has thresholds: {}", short(json)));
                Node::Const(0.0)
            }
            "interval_select" => Node::IntervalSelect {
                input: self.child(json, "input"),
                thresholds: list(json, "thresholds").iter().map(|t| t.as_f64().unwrap_or(0.0) as f32).collect(),
                functions: list(json, "functions").iter().map(|f| self.build(f)).collect(),
            },
            "old_blended_noise" => {
                let scale = |key: &str| crate::packs::number(json, key);
                let (xz_scale, y_scale, xz_factor, y_factor, smear) = (scale("xz_scale"), scale("y_scale"), scale("xz_factor"), scale("y_factor"), scale("smear_scale_multiplier"));
                // The older kind of world seeds it straight from the world's seed.
                let mut random = match self.legacy_seed {
                    Some(seed) => crate::random::AnyRandom::Legacy(LegacyRandom::new(seed)),
                    None => self.random.from_hash_of("minecraft:terrain"),
                };
                let xz = 684.412 * xz_scale;
                let y = 684.412 * y_scale;
                let limit_smear_y = y * smear;
                let main_smear_y = limit_smear_y / y_factor;
                let min = Arc::new(blended_fbm(&mut random, -15, limit_smear_y, 0.999_984_741_210_937_5));
                let max = Arc::new(blended_fbm(&mut random, -15, limit_smear_y, 0.999_984_741_210_937_5));
                let main = Arc::new(blended_fbm(&mut random, -7, main_smear_y, 12.75));
                Node::Blended { min, max, main, xz, y, main_xz: xz / xz_factor, main_y: y / y_factor }
            }
            "find_top_surface" => Node::FindTopSurface {
                density: self.child(json, "density"),
                upper_bound: self.child(json, "upper_bound"),
                lower_bound: whole(json, "lower_bound"),
                cell_height: size(json, "cell_height"),
            },
            "cache" | "blend_density" | "flat_cache" | "cache_2d" | "cache_once" | "cache_all_in_cell" => Node::Pass(self.child(json, "input")),
            other => {
                fault(format!("the density function type '{other}' is not known"));
                Node::Const(0.0)
            }
        };
        Arc::new(node)
    }

    fn spline(&mut self, json: &Value) -> Spline {
        match json {
            Value::Number(n) => Spline::Constant(n.as_f64().unwrap_or(0.0) as f32),
            Value::Object(_) => {
                let coordinate = self.child(json, "coordinate");
                let points = list(json, "points");
                if points.is_empty() {
                    return Spline::Constant(0.0);
                }
                let (mut locations, mut values, mut derivatives) = (Vec::new(), Vec::new(), Vec::new());
                for p in points {
                    locations.push(Self::number(p, "location"));
                    derivatives.push(Self::number(p, "derivative"));
                    values.push(self.spline(&p["value"]));
                }
                Spline::Multipoint { coordinate, locations, values, derivatives }
            }
            other => {
                fault(format!("this is not a spline: {}", short(other)));
                Spline::Constant(0.0)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Lines starting with `F` hold what the game computed for the six climate
    /// functions of the overworld router at a block position:
    /// seed x y z continents erosion ridges temperature vegetation depth.
    #[test]
    fn climate_functions_match_the_game_to_the_last_bit() {
        let data = Data::load();
        let router = data.settings("minecraft:overworld").expect("overworld settings")["noise_router"].clone();
        let names = ["continents", "erosion", "ridges", "temperature", "vegetation", "depth"];
        let mut checked = 0;
        let mut worlds: HashMap<i64, Vec<Arc<Node>>> = HashMap::new();
        for line in include_str!("../tests/climate_fixtures.txt").lines().filter(|l| l.starts_with("F ")) {
            let parts: Vec<&str> = line.split(' ').collect();
            let seed: i64 = parts[1].parse().unwrap();
            let (x, y, z): (i32, i32, i32) = (parts[2].parse().unwrap(), parts[3].parse().unwrap(), parts[4].parse().unwrap());
            let nodes = worlds.entry(seed).or_insert_with(|| {
                let mut world = World::new(&data, seed);
                names.iter().map(|n| world.function(router[n].as_str().unwrap())).collect()
            });
            for (i, name) in names.iter().enumerate() {
                let want: f32 = parts[5 + i].parse().unwrap();
                assert_eq!(nodes[i].sample(x, y, z), want, "{name} at seed {seed} ({x} {y} {z})");
                checked += 1;
            }
        }
        assert_eq!(checked, 6 * 24);
    }

    /// `H` lines hold a hash of every float the game computed for the final
    /// density of a whole chunk (16 by 384 by 16, in the game's order), `V`
    /// lines a few of the values themselves.
    #[test]
    fn final_density_of_whole_chunks_matches_the_game() {
        let data = Data::load();
        let router = data.settings("minecraft:overworld").expect("overworld settings")["noise_router"].clone();
        let mut worlds: HashMap<i64, World> = HashMap::new();
        let mut hashes = HashMap::new();
        let mut samples: HashMap<(i64, i32, i32), Vec<(usize, f32)>> = HashMap::new();
        for line in include_str!("../tests/final_density_fixtures.txt").lines() {
            let p: Vec<&str> = line.split(' ').collect();
            let key = (p[1].parse::<i64>().unwrap(), p[2].parse::<i32>().unwrap(), p[3].parse::<i32>().unwrap());
            if p[0] == "H" {
                hashes.insert(key, (p[4].parse::<usize>().unwrap(), p[5].parse::<u64>().unwrap()));
            } else {
                let values = p[4..].iter().map(|v| {
                    let (i, f) = v.split_once(':').unwrap();
                    (i.parse().unwrap(), f.parse().unwrap())
                });
                samples.insert(key, values.collect());
            }
        }
        for (key, (count, want_hash)) in &hashes {
            let (seed, cx, cz) = *key;
            let world = worlds.entry(seed).or_insert_with(|| World::new(&data, seed));
            let node = world.function(router["final_density"].as_str().unwrap());
            let volume = Volume::new([16, 384, 16], [cx * 16, -64, cz * 16], [1, 1, 1]);
            let values = node.sample_volume(&volume);
            assert_eq!(values.len(), *count);
            for (index, want) in &samples[key] {
                assert_eq!(values[*index], *want, "value {index} of chunk {cx} {cz} (seed {seed})");
            }
            let mut hash = 0xcbf2_9ce4_8422_2325_u64;
            for v in &values {
                hash ^= u64::from(v.to_bits());
                hash = hash.wrapping_mul(0x100_0000_01b3);
            }
            assert_eq!(hash, *want_hash, "hash of chunk {cx} {cz} (seed {seed})");
        }
        assert_eq!(hashes.len(), 8);
    }
}
