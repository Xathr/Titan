//! Dripstone, icicles and sulfur spikes: single pointed ones, clusters of them
//! and the large columns, all the same family in the game's code.

use std::collections::HashSet;

use serde_json::Value;

use super::{Ctx, Heightmap, IntProvider, Region, Wg, bare, tag_members, type_of};
use crate::carver;
use crate::density::Data;
use crate::surface::{AIR, Palette};

// --- the game's float providers ---------------------------------------------------------

#[derive(Debug, Clone)]
pub(super) enum FloatProvider {
    Constant(f32),
    Uniform(f32, f32),
    ClampedNormal { mean: f32, deviation: f32, min: f32, max: f32 },
}

impl FloatProvider {
    pub(super) fn parse(v: &Value) -> Option<Self> {
        if let Some(n) = v.as_f64() {
            return Some(Self::Constant(n as f32));
        }
        let f = |key: &str| v.get(key).and_then(Value::as_f64).map(|n| n as f32);
        match type_of(v) {
            "constant" => Some(Self::Constant(f("value")?)),
            "uniform" => Some(Self::Uniform(f("min_inclusive")?, f("max_exclusive")?)),
            "clamped_normal" => Some(Self::ClampedNormal { mean: f("mean")?, deviation: f("deviation")?, min: f("min")?, max: f("max")? }),
            _ => None,
        }
    }

    pub(super) fn sample(&self, random: &mut Wg) -> f32 {
        match *self {
            Self::Constant(n) => n,
            Self::Uniform(min, max) => random.next_float() * (max - min) + min,
            Self::ClampedNormal { mean, deviation, min, max } => (mean + random.next_gaussian() as f32 * deviation).clamp(min, max),
        }
    }
}

// --- helpers -------------------------------------------------------------------------------

const DIRS: [(i32, i32, i32); 6] = [(0, -1, 0), (0, 1, 0), (0, 0, -1), (0, 0, 1), (-1, 0, 0), (1, 0, 0)];
const DOWN: usize = 0;
const UP: usize = 1;
const HORIZONTAL: [usize; 4] = [2, 5, 3, 4];

fn step(pos: (i32, i32, i32), direction: usize) -> (i32, i32, i32) {
    (pos.0 + DIRS[direction].0, pos.1 + DIRS[direction].1, pos.2 + DIRS[direction].2)
}

fn replaceable_set(data: &Data, v: &Value) -> HashSet<String> {
    let mut set = HashSet::new();
    match v {
        Value::String(s) => match s.strip_prefix('#') {
            Some(tag) => tag_members(data, tag, &mut set),
            None => {
                set.insert(bare(s).to_owned());
            }
        },
        Value::Array(list) => {
            for s in list.iter().filter_map(Value::as_str) {
                match s.strip_prefix('#') {
                    Some(tag) => tag_members(data, tag, &mut set),
                    None => {
                        set.insert(bare(s).to_owned());
                    }
                }
            }
        }
        _ => {}
    }
    set
}

/// The scanned column: the first block that is not part of it, below and above.
#[derive(Clone, Copy)]
struct Column {
    floor: Option<i32>,
    ceiling: Option<i32>,
}

impl Column {
    fn height(self) -> Option<i32> {
        Some(self.ceiling? - self.floor? - 1)
    }
}

/// The game's `Column.scan`.
fn scan(region: &Region, pos: (i32, i32, i32), range: i32, inside: &dyn Fn(u16) -> bool, edge: &dyn Fn(u16) -> bool) -> Option<Column> {
    let at = |y: i32| region.get(pos.0, y, pos.2);
    if !inside(at(pos.1)) {
        return None;
    }
    let direction = |dir: i32| {
        let mut y = pos.1;
        let mut i = 1;
        while i < range && inside(at(y)) {
            y += dir;
            i += 1;
        }
        edge(at(y)).then_some(y)
    };
    Some(Column { ceiling: direction(1), floor: direction(-1) })
}

#[derive(Clone, Copy, PartialEq)]
enum Thickness {
    TipMerge,
    Tip,
    Frustum,
    Middle,
    Base,
}

impl Thickness {
    fn name(self) -> &'static str {
        match self {
            Self::TipMerge => "tip_merge",
            Self::Tip => "tip",
            Self::Frustum => "frustum",
            Self::Middle => "middle",
            Self::Base => "base",
        }
    }
}

/// The pointed block in every state it grows in.
struct Pointed {
    name: String,
    /// By thickness, tip direction (down, up) and waterlogged; and with the base marked attached.
    states: Vec<u16>,
    attached_base: Vec<u16>,
    has_attached: bool,
}

const THICKNESSES: [Thickness; 5] = [Thickness::TipMerge, Thickness::Tip, Thickness::Frustum, Thickness::Middle, Thickness::Base];

impl Pointed {
    fn new(name: &str, palette: &mut Palette) -> Self {
        let has_attached = name == "icicle";
        let mut states = Vec::new();
        let mut attached_base = Vec::new();
        for t in THICKNESSES {
            for dir in ["down", "up"] {
                for waterlogged in [false, true] {
                    let base = format!("thickness={},vertical_direction={dir},waterlogged={waterlogged}", t.name());
                    states.push(palette.id(&format!("{name}[{base}]")));
                    attached_base.push(if has_attached { palette.id(&format!("{name}[attached=true,{base}]")) } else { 0 });
                }
            }
        }
        Self { name: name.to_owned(), states, attached_base, has_attached }
    }

    fn state(&self, thickness: Thickness, tip_down: bool, waterlogged: bool, attached: bool) -> u16 {
        let t = THICKNESSES.iter().position(|x| *x == thickness).unwrap_or(0);
        let index = t * 4 + usize::from(!tip_down) * 2 + usize::from(waterlogged);
        if attached && self.has_attached { self.attached_base[index] } else { self.states[index] }
    }
}

fn is_empty_or_water(ctx: &Ctx, id: u16) -> bool {
    id == AIR || ctx.name(id) == "water"
}

fn is_empty_or_water_or_lava(ctx: &Ctx, id: u16) -> bool {
    id == AIR || matches!(ctx.name(id), "water" | "lava")
}

fn is_water_at(ctx: &Ctx, id: u16) -> bool {
    ctx.name(id) == "water" || ctx.fluid_of(id) == 1
}

/// The game's `SpeleothemUtils.getSpeleothemHeight`.
fn speleothem_height(xz_distance: f64, radius: f64, scale: f64, bluntness: f64) -> f64 {
    let distance = if xz_distance < bluntness { bluntness } else { xz_distance };
    let r = distance / radius * 0.384;
    let part1 = 0.75 * r.powf(1.333_333_333_333_333_3);
    let part2 = r.powf(0.666_666_666_666_666_6);
    let part3 = 0.333_333_333_333_333_3 * r.ln();
    let relative = (scale * (part1 - part2 - part3)).max(0.0);
    relative / 0.384 * radius
}

struct Common {
    base: u16,
    base_name: String,
    pointed: Pointed,
    replaceable: HashSet<String>,
    base_stone: HashSet<String>,
}

impl Common {
    fn parse(data: &Data, config: &Value, palette: &mut Palette) -> Option<Self> {
        let base_name = bare(config["base_block"].as_str()?).to_owned();
        let mut base_stone = HashSet::new();
        tag_members(data, "base_stone_overworld", &mut base_stone);
        Some(Self {
            base: palette.id(&base_name),
            pointed: Pointed::new(bare(config.get("pointed_block").and_then(Value::as_str).unwrap_or("pointed_dripstone")), palette),
            base_name,
            replaceable: replaceable_set(data, &config["replaceable_blocks"]),
            base_stone,
        })
    }

    fn is_base(&self, ctx: &Ctx, id: u16) -> bool {
        ctx.name(id) == self.base_name || self.replaceable.contains(ctx.name(id))
    }

    fn is_base_or_lava(&self, ctx: &Ctx, id: u16) -> bool {
        self.is_base(ctx, id) || ctx.name(id) == "lava"
    }

    fn place_base_if_possible(&self, region: &mut Region, ctx: &Ctx, pos: (i32, i32, i32)) -> bool {
        if self.replaceable.contains(ctx.name(region.get(pos.0, pos.1, pos.2))) {
            region.set(pos.0, pos.1, pos.2, self.base);
            true
        } else {
            false
        }
    }

    /// `SpeleothemUtils.growSpeleothem`.
    fn grow(&self, region: &mut Region, ctx: &Ctx, start: (i32, i32, i32), tip: usize, height: i32, merged_tip: bool, attach_base: bool) {
        let behind = step(start, tip ^ 1);
        if !self.is_base(ctx, region.get(behind.0, behind.1, behind.2)) {
            return;
        }
        let mut pos = start;
        let mut remaining = height;
        while remaining > 0 {
            let is_base = remaining == height;
            let thickness = if remaining == 2 {
                Thickness::Frustum
            } else if remaining == 1 {
                if merged_tip { Thickness::TipMerge } else { Thickness::Tip }
            } else if is_base {
                Thickness::Base
            } else {
                Thickness::Middle
            };
            let waterlogged = is_water_at(ctx, region.get(pos.0, pos.1, pos.2));
            region.set(pos.0, pos.1, pos.2, self.pointed.state(thickness, tip == DOWN, waterlogged, is_base && attach_base));
            pos = step(pos, tip);
            remaining -= 1;
        }
    }
}

// --- one pointed speleothem ---------------------------------------------------------------

pub(super) struct Single {
    common: Common,
    taller: f32,
    directional: f32,
    radius2: f32,
    radius3: f32,
}

pub(super) fn parse_single(data: &Data, config: &Value, palette: &mut Palette) -> Option<Single> {
    let f = |key: &str, default: f64| config.get(key).and_then(Value::as_f64).unwrap_or(default) as f32;
    Some(Single {
        common: Common::parse(data, config, palette)?,
        taller: f("chance_of_taller_generation", 0.2),
        directional: f("chance_of_directional_spread", 0.7),
        radius2: f("chance_of_spread_radius2", 0.5),
        radius3: f("chance_of_spread_radius3", 0.5),
    })
}

pub(super) fn place_single(s: &Single, region: &mut Region, random: &mut Wg, origin: (i32, i32, i32), ctx: &Ctx) -> bool {
    #[cfg(test)]
    if std::env::var("DBGSINGLE").is_ok() {
        println!("RS SINGLE {} {} {} above={} below={}", origin.0, origin.1, origin.2, ctx.name(region.get(origin.0, origin.1 + 1, origin.2)), ctx.name(region.get(origin.0, origin.1 - 1, origin.2)));
    }
    let c = &s.common;
    let above = c.is_base(ctx, region.get(origin.0, origin.1 + 1, origin.2));
    let below = c.is_base(ctx, region.get(origin.0, origin.1 - 1, origin.2));
    let tip = if above && below {
        if random.next_boolean() { DOWN } else { UP }
    } else if above {
        DOWN
    } else if below {
        UP
    } else {
        return false;
    };
    let root = step(origin, tip ^ 1);
    c.place_base_if_possible(region, ctx, root);
    for &direction in &HORIZONTAL {
        if random.next_float() > s.directional {
            continue;
        }
        let pos1 = step(root, direction);
        c.place_base_if_possible(region, ctx, pos1);
        if random.next_float() > s.radius2 {
            continue;
        }
        let pos2 = step(pos1, random.next_int_bounded(6) as usize);
        c.place_base_if_possible(region, ctx, pos2);
        if random.next_float() > s.radius3 {
            continue;
        }
        let pos3 = step(pos2, random.next_int_bounded(6) as usize);
        c.place_base_if_possible(region, ctx, pos3);
    }
    let ahead = step(origin, tip);
    let height = if random.next_float() < s.taller && is_empty_or_water(ctx, region.get(ahead.0, ahead.1, ahead.2)) { 2 } else { 1 };
    c.grow(region, ctx, origin, tip, height, false, false);
    true
}

// --- clusters ---------------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    FloorAndCeiling,
    FloorOnly,
    CeilingOnly,
}

pub(super) struct Cluster {
    common: Common,
    search_range: i32,
    height: IntProvider,
    radius: IntProvider,
    max_height_diff: i32,
    height_deviation: i32,
    layer_thickness: IntProvider,
    density: FloatProvider,
    wetness: FloatProvider,
    chance_at_max: f32,
    max_distance_from_edge: i32,
    max_distance_for_bias: i32,
    mode: Mode,
    attach_base: bool,
    allow_water: bool,
}

pub(super) fn parse_cluster(data: &Data, config: &Value, palette: &mut Palette) -> Option<Cluster> {
    let options = config.get("placement_options");
    let mode = match options.and_then(|o| o["placement_mode"].as_str()) {
        None | Some("floor_and_ceiling") => Mode::FloorAndCeiling,
        Some("floor_only") => Mode::FloorOnly,
        Some("ceiling_only") => Mode::CeilingOnly,
        _ => return None,
    };
    Some(Cluster {
        common: Common::parse(data, config, palette)?,
        search_range: config["floor_to_ceiling_search_range"].as_i64()? as i32,
        height: IntProvider::parse(&config["height"])?,
        radius: IntProvider::parse(&config["radius"])?,
        max_height_diff: config["max_stalagmite_stalactite_height_diff"].as_i64()? as i32,
        height_deviation: config["height_deviation"].as_i64()? as i32,
        layer_thickness: IntProvider::parse(&config["speleothem_block_layer_thickness"])?,
        density: FloatProvider::parse(&config["density"])?,
        wetness: FloatProvider::parse(&config["wetness"])?,
        chance_at_max: config["chance_of_speleothem_at_max_distance_from_center"].as_f64()? as f32,
        max_distance_from_edge: config["max_distance_from_edge_affecting_chance_of_speleothem"].as_i64()? as i32,
        max_distance_for_bias: config["max_distance_from_center_affecting_height_bias"].as_i64()? as i32,
        mode,
        attach_base: options.and_then(|o| o["base_block_transformer"].as_str()) == Some("set_attached"),
        allow_water: options.and_then(|o| o["allow_water_placement"].as_bool()).unwrap_or(true),
    })
}

impl Cluster {
    fn can_place(&self, ctx: &Ctx, id: u16) -> bool {
        if self.allow_water { is_empty_or_water(ctx, id) } else { id == AIR }
    }

    fn can_place_pool(&self, region: &Region, ctx: &Ctx, pos: (i32, i32, i32)) -> bool {
        let id = region.get(pos.0, pos.1, pos.2);
        let name = ctx.name(id);
        if name == "water" || name == self.common.base_name || name == self.common.pointed.name {
            return false;
        }
        if is_water_at(ctx, region.get(pos.0, pos.1 + 1, pos.2)) {
            return false;
        }
        let adjacent = |p: (i32, i32, i32)| {
            let id = region.get(p.0, p.1, p.2);
            self.common.base_stone.contains(ctx.name(id)) || is_water_at(ctx, id)
        };
        for &d in &HORIZONTAL {
            if !adjacent(step(pos, d)) {
                return false;
            }
        }
        adjacent(step(pos, DOWN))
    }

    fn speleothem_height(&self, random: &mut Wg, dx: i32, dz: i32, density: f32, max_height: i32) -> i32 {
        if random.next_float() > density {
            return 0;
        }
        let distance = f64::from(dx.abs() + dz.abs());
        let from_max = f64::from(self.max_distance_for_bias);
        let factor = (distance - 0.0) / (from_max - 0.0);
        let to_min = f64::from(max_height) / 2.0;
        let mean = (if factor < 0.0 { to_min } else if factor > 1.0 { 0.0 } else { to_min + factor * (0.0 - to_min) }) as f32;
        let value = (mean + random.next_gaussian() as f32 * self.height_deviation as f32).clamp(0.0, max_height as f32);
        value as i32
    }

    #[allow(clippy::too_many_arguments)]
    fn place_column(&self, region: &mut Region, ctx: &Ctx, random: &mut Wg, pos: (i32, i32, i32), dx: i32, dz: i32, wetness: f32, chance: f64, cluster_height: i32, density: f32) {
        let c = &self.common;
        let can_place = |id: u16| self.can_place(ctx, id);
        let edge = |id: u16| !is_empty_or_water(ctx, id);
        let Some(scanned) = scan(region, pos, self.search_range, &can_place, &edge) else { return };
        let floor0 = if self.mode != Mode::CeilingOnly { scanned.floor } else { None };
        let ceiling = if self.mode != Mode::FloorOnly { scanned.ceiling } else { None };
        if ceiling.is_none() && floor0.is_none() {
            return;
        }
        let want_pool = random.next_float() < wetness;
        let mut floor = floor0;
        if want_pool {
            if let Some(base_floor) = floor0 {
                if self.can_place_pool(region, ctx, (pos.0, base_floor, pos.2)) {
                    region.set(pos.0, base_floor, pos.2, ctx.water);
                    floor = Some(base_floor - 1);
                }
            }
        }
        let column = Column { floor, ceiling };
        let lava_at = |region: &Region, y: i32| ctx.name(region.get(pos.0, y, pos.2)) == "lava";
        let mut stalactite_height = 0;
        let want_stalactite = random.next_double() < chance;
        if ceiling.is_some() && want_stalactite && !lava_at(region, ceiling.unwrap_or(0)) {
            let ceiling_y = ceiling.unwrap_or(0);
            let thickness = self.layer_thickness.sample(random);
            self.replace_with_base(region, ctx, (pos.0, ceiling_y, pos.2), thickness, UP);
            let mut max_height = self.max_height_for_column(scanned, cluster_height);
            if self.mode == Mode::FloorAndCeiling {
                if let Some(f) = floor {
                    max_height = cluster_height.min(ceiling_y - f);
                }
            }
            stalactite_height = self.speleothem_height(random, dx, dz, density, max_height);
        }
        let mut stalagmite_height = 0;
        let want_stalagmite = random.next_double() < chance;
        if floor.is_some() && want_stalagmite && !lava_at(region, floor.unwrap_or(0)) {
            let floor_y = floor.unwrap_or(0);
            let thickness = self.layer_thickness.sample(random);
            self.replace_with_base(region, ctx, (pos.0, floor_y, pos.2), thickness, DOWN);
            if ceiling.is_some() {
                stalagmite_height = 0.max(stalactite_height + (random.next_int_bounded(self.max_height_diff * 2 + 1) - self.max_height_diff));
            } else {
                let max_height = self.max_height_for_column(scanned, cluster_height);
                stalagmite_height = self.speleothem_height(random, dx, dz, density, max_height);
            }
        }
        let (mut actual_stalactite, mut actual_stalagmite) = (stalactite_height, stalagmite_height);
        if let (Some(ceiling_y), Some(floor_y)) = (ceiling, floor) {
            if ceiling_y - stalactite_height <= floor_y + stalagmite_height {
                let lowest_bottom = (ceiling_y - stalactite_height).max(floor_y + 1);
                let highest_top = (floor_y + stalagmite_height).min(ceiling_y - 1);
                let bottom = random.next_int_bounded(highest_top + 1 - lowest_bottom + 1) + lowest_bottom;
                actual_stalactite = ceiling_y - bottom;
                actual_stalagmite = bottom - 1 - floor_y;
            }
        }
        if let Some(ceiling_y) = ceiling {
            actual_stalactite = self.available(region, ctx, (pos.0, ceiling_y - 1, pos.2), DOWN, actual_stalactite);
        }
        if let Some(floor_y) = floor {
            actual_stalagmite = self.available(region, ctx, (pos.0, floor_y + 1, pos.2), UP, actual_stalagmite);
        }
        let merge_tips = random.next_boolean() && actual_stalactite > 0 && actual_stalagmite > 0 && column.height().is_some_and(|h| actual_stalactite + actual_stalagmite == h);
        if let Some(ceiling_y) = ceiling {
            c.grow(region, ctx, (pos.0, ceiling_y - 1, pos.2), DOWN, actual_stalactite, merge_tips, self.attach_base);
        }
        if let Some(floor_y) = floor {
            c.grow(region, ctx, (pos.0, floor_y + 1, pos.2), UP, actual_stalagmite, merge_tips, self.attach_base);
        }
    }

    fn max_height_for_column(&self, scanned: Column, cluster_height: i32) -> i32 {
        if self.mode != Mode::FloorAndCeiling {
            if let Some(h) = scanned.height() {
                return cluster_height.min(h);
            }
        }
        cluster_height
    }

    fn replace_with_base(&self, region: &mut Region, ctx: &Ctx, first: (i32, i32, i32), max_count: i32, direction: usize) {
        let mut pos = first;
        for _ in 0..max_count {
            if !self.common.place_base_if_possible(region, ctx, pos) {
                return;
            }
            pos = step(pos, direction);
        }
    }

    fn available(&self, region: &Region, ctx: &Ctx, base: (i32, i32, i32), direction: usize, desired: i32) -> i32 {
        let mut pos = base;
        let mut available = 0;
        while available < desired && self.can_place(ctx, region.get(pos.0, pos.1, pos.2)) {
            available += 1;
            pos = step(pos, direction);
        }
        available
    }
}

pub(super) fn place_cluster(cl: &Cluster, region: &mut Region, random: &mut Wg, origin: (i32, i32, i32), ctx: &Ctx) -> bool {
    if !is_empty_or_water(ctx, region.get(origin.0, origin.1, origin.2)) {
        return false;
    }
    let height = cl.height.sample(random);
    let wetness = cl.wetness.sample(random);
    let density = cl.density.sample(random);
    let x_radius = cl.radius.sample(random);
    let z_radius = cl.radius.sample(random);
    for dx in -x_radius..=x_radius {
        for dz in -z_radius..=z_radius {
            let from_edge = (x_radius - dx.abs()).min(z_radius - dz.abs());
            let factor = from_edge as f32 / cl.max_distance_from_edge as f32;
            let chance = f64::from(if factor < 0.0 { cl.chance_at_max } else if factor > 1.0 { 1.0 } else { cl.chance_at_max + factor * (1.0 - cl.chance_at_max) });
            cl.place_column(region, ctx, random, (origin.0 + dx, origin.1, origin.2 + dz), dx, dz, wetness, chance, height, density);
        }
    }
    true
}

// --- large columns ------------------------------------------------------------------------------

pub(super) struct Large {
    common: Common,
    search_range: i32,
    column_radius: IntProvider,
    height_scale: FloatProvider,
    max_ratio: f32,
    stalactite_bluntness: FloatProvider,
    stalagmite_bluntness: FloatProvider,
    wind_speed: FloatProvider,
    min_radius_for_wind: i32,
    min_bluntness_for_wind: f32,
}

pub(super) fn parse_large(data: &Data, config: &Value, palette: &mut Palette) -> Option<Large> {
    Some(Large {
        common: Common::parse(data, config, palette)?,
        search_range: config.get("floor_to_ceiling_search_range").and_then(Value::as_i64).unwrap_or(30) as i32,
        column_radius: IntProvider::parse(&config["column_radius"])?,
        height_scale: FloatProvider::parse(&config["height_scale"])?,
        max_ratio: config["max_column_radius_to_cave_height_ratio"].as_f64()? as f32,
        stalactite_bluntness: FloatProvider::parse(&config["stalactite_bluntness"])?,
        stalagmite_bluntness: FloatProvider::parse(&config["stalagmite_bluntness"])?,
        wind_speed: FloatProvider::parse(&config["wind_speed"])?,
        min_radius_for_wind: config["min_radius_for_wind"].as_i64()? as i32,
        min_bluntness_for_wind: config["min_bluntness_for_wind"].as_f64()? as f32,
    })
}

struct Spike {
    root: (i32, i32, i32),
    pointing_up: bool,
    radius: i32,
    bluntness: f64,
    scale: f64,
}

impl Spike {
    fn height_at(&self, radius: f32) -> i32 {
        speleothem_height(f64::from(radius), f64::from(self.radius), self.scale, self.bluntness) as i32
    }

    fn suitable_for_wind(&self, min_radius: i32, min_bluntness: f32) -> bool {
        self.radius >= min_radius && self.bluntness >= f64::from(min_bluntness)
    }
}

struct Wind {
    origin_y: i32,
    speed: Option<(f64, f64)>,
    max_offset: i32,
}

impl Wind {
    fn offset(&self, pos: (i32, i32, i32)) -> (i32, i32, i32) {
        let Some((sx, sz)) = self.speed else { return pos };
        let dy = f64::from(self.origin_y - pos.1);
        let dx = ((sx * dy).floor() as i64).clamp(i64::from(-self.max_offset), i64::from(self.max_offset)) as i32;
        let dz = ((sz * dy).floor() as i64).clamp(i64::from(-self.max_offset), i64::from(self.max_offset)) as i32;
        (pos.0 + dx, pos.1, pos.2 + dz)
    }
}

fn circle_mostly_embedded(region: &Region, ctx: &Ctx, center: (i32, i32, i32), radius: i32) -> bool {
    if is_empty_or_water_or_lava(ctx, region.get(center.0, center.1, center.2)) {
        return false;
    }
    let increment = 6.0_f32 / radius as f32;
    let mut angle = 0.0_f32;
    while angle < std::f32::consts::PI * 2.0 {
        let dx = (carver::cos(f64::from(angle)) * radius as f32) as i32;
        let dz = (carver::sin(f64::from(angle)) * radius as f32) as i32;
        if is_empty_or_water_or_lava(ctx, region.get(center.0 + dx, center.1, center.2 + dz)) {
            return false;
        }
        angle += increment;
    }
    true
}

impl Large {
    fn move_back(&self, spike: &mut Spike, region: &Region, ctx: &Ctx, wind: &Wind) -> bool {
        while spike.radius > 1 {
            let mut new_root = spike.root;
            let max_tries = 10.min(spike.height_at(0.0));
            for _ in 0..max_tries {
                if ctx.name(region.get(new_root.0, new_root.1, new_root.2)) == "lava" {
                    return false;
                }
                if circle_mostly_embedded(region, ctx, wind.offset(new_root), spike.radius) {
                    spike.root = new_root;
                    return true;
                }
                new_root.1 += if spike.pointing_up { -1 } else { 1 };
            }
            spike.radius /= 2;
        }
        false
    }

    fn place_blocks(&self, spike: &Spike, region: &mut Region, ctx: &Ctx, random: &mut Wg, wind: &Wind) {
        for dx in -spike.radius..=spike.radius {
            'columns: for dz in -spike.radius..=spike.radius {
                let current_radius = ((dx * dx + dz * dz) as f32).sqrt();
                if current_radius > spike.radius as f32 {
                    continue;
                }
                let mut height = spike.height_at(current_radius);
                if height <= 0 {
                    continue;
                }
                if f64::from(random.next_float()) < 0.2 {
                    height = (height as f32 * (random.next_float() * (1.0 - 0.8) + 0.8)) as i32;
                }
                let mut pos = (spike.root.0 + dx, spike.root.1, spike.root.2 + dz);
                let mut out_of_stone = false;
                let max_y = if spike.pointing_up { region.height(Heightmap::SurfaceWg, pos.0, pos.2) } else { i32::MAX };
                let mut i = 0;
                while i < height && pos.1 < max_y {
                    let adjusted = wind.offset(pos);
                    let id = region.get(adjusted.0, adjusted.1, adjusted.2);
                    if is_empty_or_water_or_lava(ctx, id) {
                        out_of_stone = true;
                        region.set(adjusted.0, adjusted.1, adjusted.2, self.common.base);
                    } else if out_of_stone && self.common.base_stone.contains(ctx.name(id)) {
                        continue 'columns;
                    }
                    pos.1 += if spike.pointing_up { 1 } else { -1 };
                    i += 1;
                }
            }
        }
    }
}

pub(super) fn place_large(l: &Large, region: &mut Region, random: &mut Wg, origin: (i32, i32, i32), ctx: &Ctx) -> bool {
    if !is_empty_or_water(ctx, region.get(origin.0, origin.1, origin.2)) {
        return false;
    }
    let c = &l.common;
    let inside = |id: u16| is_empty_or_water(ctx, id);
    let edge = |id: u16| c.is_base_or_lava(ctx, id);
    let Some(column) = scan(region, origin, l.search_range, &inside, &edge) else { return false };
    let (Some(floor), Some(ceiling)) = (column.floor, column.ceiling) else { return false };
    let height = ceiling - floor - 1;
    if height < 4 {
        return false;
    }
    let Some((min_radius, max_radius_provider)) = l.column_radius.range() else { return false };
    let max_by_height = (height as f32 * l.max_ratio) as i32;
    let max_radius = i64::from(max_by_height).clamp(i64::from(min_radius), i64::from(max_radius_provider)) as i32;
    let radius = random.next_int_bounded(max_radius - min_radius + 1) + min_radius;
    let make = |root_y: i32, up: bool, bluntness: &FloatProvider, random: &mut Wg| Spike {
        root: (origin.0, root_y, origin.2),
        pointing_up: up,
        radius,
        bluntness: f64::from(bluntness.sample(random)),
        scale: f64::from(l.height_scale.sample(random)),
    };
    let mut stalactite = make(ceiling - 1, false, &l.stalactite_bluntness, random);
    let mut stalagmite = make(floor + 1, true, &l.stalagmite_bluntness, random);
    let wind = if stalactite.suitable_for_wind(l.min_radius_for_wind, l.min_bluntness_for_wind) && stalagmite.suitable_for_wind(l.min_radius_for_wind, l.min_bluntness_for_wind) {
        let speed = l.wind_speed.sample(random);
        let direction = random.next_float() * (std::f32::consts::PI - 0.0) + 0.0;
        Wind {
            origin_y: origin.1,
            speed: Some((f64::from(carver::cos(f64::from(direction)) * speed), f64::from(carver::sin(f64::from(direction)) * speed))),
            max_offset: 16 - radius,
        }
    } else {
        Wind { origin_y: 0, speed: None, max_offset: 0 }
    };
    let top_embedded = l.move_back(&mut stalactite, region, ctx, &wind);
    let bottom_embedded = l.move_back(&mut stalagmite, region, ctx, &wind);
    if top_embedded {
        l.place_blocks(&stalactite, region, ctx, random, &wind);
    }
    if bottom_embedded {
        l.place_blocks(&stalagmite, region, ctx, random, &wind);
    }
    true
}
