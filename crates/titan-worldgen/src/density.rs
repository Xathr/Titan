//! Density functions: the data-driven maths behind terrain shape and climate.
//!
//! The game describes them in JSON (`worldgen/density_function`). Here that
//! JSON is turned into a tree of [`Node`]s for one world seed (the noise
//! generators depend on it), and a node can be sampled at a block position.
//! The arithmetic is 32-bit float in the same order as the game's.

use std::collections::HashMap;
use std::sync::Arc;

use serde_json::Value;

use crate::noise::{NoiseStack, NormalNoise};
use crate::random::{PositionalFactory, Random};

/// The game's data: noise definitions, density functions and settings.
pub struct Data {
    noise: HashMap<String, Value>,
    density: HashMap<String, Value>,
    settings: HashMap<String, Value>,
}

impl Data {
    pub fn load() -> Self {
        let bundle: Value = serde_json::from_str(include_str!("../data/worldgen.json")).expect("embedded worldgen data is valid");
        let table = |key: &str| -> HashMap<String, Value> {
            bundle[key].as_object().map(|o| o.iter().map(|(k, v)| (k.clone(), v.clone())).collect()).unwrap_or_default()
        };
        Self { noise: table("noise"), density: table("density_function"), settings: table("noise_settings") }
    }

    pub fn settings(&self, name: &str) -> Option<&Value> {
        self.settings.get(name)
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
    Gradient { axis: Axis, from: i32, to: i32, from_value: f32, factor: f32 },
    Lerp(Arc<Node>, Arc<Node>, Arc<Node>),
    Spline(Spline),
    RangeChoice { input: Arc<Node>, min: f32, max: f32, inside: Arc<Node>, outside: Arc<Node> },
    /// Marks that exist for caching or interpolation in chunk generation; a
    /// single point's value is just the input's.
    Pass(Arc<Node>),
}

#[derive(Debug, Clone, Copy)]
pub enum Binary {
    Add,
    Sub,
    Mul,
    Div,
    Min,
    Max,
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
        match self {
            Self::Constant(v) => *v,
            Self::Multipoint { coordinate, locations, values, derivatives } => {
                let input = coordinate.sample(x, y, z);
                // The first point the input is below, minus one.
                let start = locations.partition_point(|l| input >= *l) as i32 - 1;
                let last = locations.len() - 1;
                let extend = |value: f32, index: usize| {
                    let derivative = derivatives[index];
                    if derivative == 0.0 { value } else { value + derivative * (input - locations[index]) }
                };
                if start < 0 {
                    return extend(values[0].sample(x, y, z), 0);
                }
                let start = start as usize;
                if start == last {
                    return extend(values[last].sample(x, y, z), last);
                }
                let (x1, x2) = (locations[start], locations[start + 1]);
                let t = (input - x1) / (x2 - x1);
                let (d1, d2) = (derivatives[start], derivatives[start + 1]);
                let y1 = values[start].sample(x, y, z);
                let y2 = values[start + 1].sample(x, y, z);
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
                }
            }
            Self::Clamp(input, min, max) => {
                let v = input.sample(x, y, z);
                if v < *min { *min } else { v.min(*max) }
            }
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
            Self::Pass(input) => input.sample(x, y, z),
        }
    }
}

/// Builds the density functions of a world: every noise generator is made
/// from the seed the way the game makes it.
pub struct World<'a> {
    data: &'a Data,
    random: PositionalFactory,
    noises: HashMap<String, Arc<NoiseStack>>,
    nodes: HashMap<String, Arc<Node>>,
}

impl<'a> World<'a> {
    pub fn new(data: &'a Data, seed: i64) -> Self {
        let random = Random::from_world_seed(seed).fork_positional();
        Self { data, random, noises: HashMap::new(), nodes: HashMap::new() }
    }

    /// The noise generator with this name, made once per world.
    fn noise(&mut self, name: &str) -> Arc<NoiseStack> {
        if let Some(found) = self.noises.get(name) {
            return found.clone();
        }
        let json = self.data.noise.get(name).unwrap_or_else(|| panic!("no noise named {name}"));
        let normal = NormalNoise::from_json(json);
        let stack = Arc::new(normal.create(&mut self.random.from_hash_of(name)));
        self.noises.insert(name.to_owned(), stack.clone());
        stack
    }

    /// A named density function, such as `minecraft:overworld/continents`.
    pub fn function(&mut self, name: &str) -> Arc<Node> {
        if let Some(found) = self.nodes.get(name) {
            return found.clone();
        }
        let json = self.data.density.get(name).unwrap_or_else(|| panic!("no density function named {name}")).clone();
        let node = self.build(&json);
        self.nodes.insert(name.to_owned(), node.clone());
        node
    }

    fn build(&mut self, json: &Value) -> Arc<Node> {
        match json {
            Value::Number(n) => Arc::new(Node::Const(n.as_f64().expect("number") as f32)),
            Value::String(name) => self.function(name),
            Value::Object(map) => {
                let kind = map.get("type").and_then(Value::as_str).unwrap_or_else(|| panic!("density function without a type: {json}"));
                self.build_typed(kind.strip_prefix("minecraft:").unwrap_or(kind), json)
            }
            other => panic!("not a density function: {other}"),
        }
    }

    fn child(&mut self, json: &Value, key: &str) -> Arc<Node> {
        let value = json.get(key).unwrap_or_else(|| panic!("missing {key} in {json}"));
        self.build(value)
    }

    fn number(json: &Value, key: &str) -> f32 {
        json[key].as_f64().unwrap_or_else(|| panic!("missing number {key} in {json}")) as f32
    }

    fn build_typed(&mut self, kind: &str, json: &Value) -> Arc<Node> {
        let node = match kind {
            "constant" => Node::Const(Self::number(json, "value")),
            "noise" => {
                let noise = self.noise(json["noise"].as_str().expect("noise name"));
                let shift = ["shift_x", "shift_y", "shift_z"].map(|k| json.get(k).map(|v| self.build(v)));
                Node::Noise { noise, xz_scale: json["xz_scale"].as_f64().expect("xz_scale"), y_scale: json["y_scale"].as_f64().expect("y_scale"), shift }
            }
            "shift_a" => Node::ShiftA(self.noise(json["noise"].as_str().expect("noise"))),
            "shift_b" => Node::ShiftB(self.noise(json["noise"].as_str().expect("noise"))),
            "shift" => Node::Shift(self.noise(json["noise"].as_str().expect("noise"))),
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
            "abs" | "square" | "cube" | "half_negative" | "quarter_negative" | "squeeze" | "negate" => {
                let op = match kind {
                    "abs" => Unary::Abs,
                    "square" => Unary::Square,
                    "cube" => Unary::Cube,
                    "half_negative" => Unary::HalfNegative,
                    "quarter_negative" => Unary::QuarterNegative,
                    "squeeze" => Unary::Squeeze,
                    _ => Unary::Negate,
                };
                Node::Unary(op, self.child(json, "input"))
            }
            "clamp" => Node::Clamp(self.child(json, "input"), Self::number(json, "min"), Self::number(json, "max")),
            "gradient" => {
                let axis = match json["axis"].as_str() {
                    Some("x") => Axis::X,
                    Some("z") => Axis::Z,
                    _ => Axis::Y,
                };
                assert!(json.get("tiling").is_none_or(|t| t == "clamp_to_edge"), "only clamped gradients are supported yet");
                let (from, to) = (json["from_coordinate"].as_i64().expect("from") as i32, json["to_coordinate"].as_i64().expect("to") as i32);
                let (from_value, to_value) = (Self::number(json, "from_value"), Self::number(json, "to_value"));
                Node::Gradient { axis, from, to, from_value, factor: (to_value - from_value) / (to - from) as f32 }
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
            "cache" | "interpolated" | "blend_density" | "flat_cache" | "cache_2d" | "cache_once" | "cache_all_in_cell" => Node::Pass(self.child(json, "input")),
            other => panic!("density function type {other} is not supported yet"),
        };
        Arc::new(node)
    }

    fn spline(&mut self, json: &Value) -> Spline {
        match json {
            Value::Number(n) => Spline::Constant(n.as_f64().expect("number") as f32),
            Value::Object(_) => {
                let coordinate = self.child(json, "coordinate");
                let points = json["points"].as_array().expect("spline points");
                let (mut locations, mut values, mut derivatives) = (Vec::new(), Vec::new(), Vec::new());
                for p in points {
                    locations.push(Self::number(p, "location"));
                    derivatives.push(Self::number(p, "derivative"));
                    values.push(self.spline(&p["value"]));
                }
                Spline::Multipoint { coordinate, locations, values, derivatives }
            }
            other => panic!("not a spline: {other}"),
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
}
