//! What the world is like at a spot and an hour (the game's environment attributes):
//! whether monsters burn, water boils away, beds may be slept in and piglins turn, how dark
//! the sky is, how likely a turtle egg is to hatch, what villagers are about, and the rest.
//!
//! As in the game, each is worked out in layers. First what it is anywhere, then what the
//! dimension's type says, then the biome's, then the timelines the dimension goes by, and
//! last the weather. The game's own are in `data/environment.json` (only what a server goes
//! by: the colours of the sky and the like are each player's game's to work out); data
//! packs' dimension types, biomes and timelines take their place or come beside them.

use std::collections::HashMap;
use std::sync::{Arc, OnceLock, RwLock};

use serde_json::Value;

use crate::extras;
use crate::script::packs::Packs;
use crate::script::{bare, full};
use crate::state::Shared;

/// An attribute's name, what it usually is, and the least and most a number may be.
type Known = (&'static str, &'static str, Option<(f32, f32)>);

type Pos = (i32, i32, i32);

/// What an attribute comes to.
#[derive(Debug, Clone, PartialEq)]
enum Val {
    Flag(bool),
    Number(f32),
    /// A number and how far to go towards it (`alpha_blend`).
    Blend(f32, f32),
    /// Anything else, as written: a rule for beds, a phase of the moon.
    Other(Value),
}

/// Each attribute the server goes by: its name, what it is anywhere (as JSON), and between
/// what a number is kept.
const ATTRIBUTES: [Known; 26] = [
    ("gameplay/sky_light_level", "15.0", Some((0.0, 15.0))),
    ("gameplay/can_start_raid", "true", None),
    ("gameplay/water_evaporates", "false", None),
    ("gameplay/bed_rule", r#"{"can_sleep":"when_dark","can_set_spawn":"always","error_message":{"translate":"block.minecraft.bed.no_sleep"}}"#, None),
    ("gameplay/straw_bed_rule", r#"{"can_sleep":"when_dark","can_set_spawn":"never","destroy_on_leave":true,"error_message":{"translate":"block.minecraft.bed.no_sleep"}}"#, None),
    ("gameplay/respawn_anchor_works", "false", None),
    ("gameplay/nether_portal_spawns_piglin", "false", None),
    ("gameplay/fast_lava", "false", None),
    ("gameplay/increased_fire_burnout", "false", None),
    ("gameplay/eyeblossom_open", r#""default""#, None),
    ("gameplay/turtle_egg_hatch_chance", "0.002", Some((0.0, 1.0))),
    ("gameplay/piglins_zombify", "true", None),
    ("gameplay/snow_golem_melts", "false", None),
    ("gameplay/creaking_active", "false", None),
    ("gameplay/surface_slime_spawn_chance", "0.0", Some((0.0, 1.0))),
    ("gameplay/cat_waking_up_gift_chance", "0.0", Some((0.0, 1.0))),
    ("gameplay/bees_stay_in_hive", "false", None),
    ("gameplay/monsters_burn", "false", None),
    ("gameplay/can_pillager_patrol_spawn", "true", None),
    ("gameplay/creature_world_gen_spawn_probability", "0.1", Some((0.0, 0.999_999_9))),
    ("gameplay/villager_activity", r#""idle""#, None),
    ("gameplay/baby_villager_activity", r#""idle""#, None),
    ("visual/sun_angle", "0.0", None),
    ("visual/moon_phase", r#""full_moon""#, None),
    ("visual/cloud_height", "192.33", None),
    // (Made of lists of creatures: `crate::spawns` reads those itself.)
    ("gameplay/natural_mob_spawns", "{}", None),
];

/// What the rain and the thunder do, each as far as it has come on.
const WEATHER: [(&str, &str, &str); 2] = [
    ("gameplay/sky_light_level", r#"{"modifier":"alpha_blend","argument":{"value":4.0,"alpha":0.3125}}"#, r#"{"modifier":"alpha_blend","argument":{"value":4.0,"alpha":0.52734375}}"#),
    ("gameplay/bees_stay_in_hive", "true", "true"),
];

/// How what a layer says goes with what came before it.
#[derive(Debug, Clone, Copy, PartialEq)]
enum How {
    Override,
    And,
    Nand,
    Or,
    Nor,
    Xor,
    Xnor,
    Add,
    Subtract,
    Multiply,
    Minimum,
    Maximum,
    AlphaBlend,
}

impl How {
    fn named(name: Option<&str>) -> Self {
        match name.map(bare) {
            Some("and") => Self::And,
            Some("nand") => Self::Nand,
            Some("or") => Self::Or,
            Some("nor") => Self::Nor,
            Some("xor") => Self::Xor,
            Some("xnor") => Self::Xnor,
            Some("add") => Self::Add,
            Some("subtract") => Self::Subtract,
            Some("multiply") => Self::Multiply,
            Some("minimum") => Self::Minimum,
            Some("maximum") => Self::Maximum,
            Some("alpha_blend") => Self::AlphaBlend,
            _ => Self::Override,
        }
    }

    fn apply(self, now: Val, with: &Val) -> Val {
        match (now, with) {
            (Val::Flag(a), &Val::Flag(b)) => Val::Flag(match self {
                Self::And => a && b,
                Self::Nand => !(a && b),
                Self::Or => a || b,
                Self::Nor => !(a || b),
                Self::Xor => a != b,
                Self::Xnor => a == b,
                _ => b,
            }),
            (Val::Number(a), &Val::Number(b)) => Val::Number(match self {
                Self::Add => a + b,
                Self::Subtract => a - b,
                Self::Multiply => a * b,
                Self::Minimum => a.min(b),
                Self::Maximum => a.max(b),
                _ => b,
            }),
            (Val::Number(a), &Val::Blend(to, alpha)) => Val::Number(a + alpha * (to - a)),
            (_, with) => with.clone(),
        }
    }
}

/// One layer's say in an attribute.
#[derive(Debug, Clone)]
struct Say {
    how: How,
    with: Val,
}

/// JSON as a value of the sort an attribute has.
fn val(v: &Value, how: How) -> Option<Val> {
    Some(match v {
        Value::Bool(b) => Val::Flag(*b),
        Value::Number(n) if how == How::AlphaBlend => Val::Blend(n.as_f64()? as f32, 1.0),
        Value::Number(n) => Val::Number(n.as_f64()? as f32),
        Value::Object(o) if how == How::AlphaBlend => Val::Blend(o.get("value")?.as_f64()? as f32, o.get("alpha").and_then(Value::as_f64).unwrap_or(1.0) as f32),
        other => Val::Other(other.clone()),
    })
}

/// What a dimension type or a biome says of an attribute: a value, or how to change what it was.
fn say(v: &Value) -> Option<Say> {
    let how = if v["argument"].is_null() { How::Override } else { How::named(v["modifier"].as_str()) };
    Some(Say { how, with: val(if v["argument"].is_null() { v } else { &v["argument"] }, how)? })
}

/// How a value goes over from one keyframe to the next.
#[derive(Debug, Clone, PartialEq)]
enum Ease {
    Named(String),
    /// A curve told by its two middle points.
    Bezier([f32; 4]),
}

impl Ease {
    fn read(v: &Value) -> Self {
        let points: Vec<f32> = v["cubic_bezier"].as_array().into_iter().flatten().filter_map(Value::as_f64).map(|n| n as f32).collect();
        match points[..] {
            [a, b, c, d] => Self::Bezier([a, b, c, d]),
            _ => Self::Named(bare(v.as_str().unwrap_or("linear")).to_owned()),
        }
    }

    fn at(&self, x: f32) -> f32 {
        match self {
            Self::Bezier([x1, y1, x2, y2]) => bezier(*x1, *y1, *x2, *y2, x),
            Self::Named(name) => eased(name, x),
        }
    }
}

/// The game's named curves.
fn eased(name: &str, x: f32) -> f32 {
    use std::f64::consts::{FRAC_PI_2, PI};
    if let Some(name) = name.strip_prefix("in_out_") {
        // Most of these are the two others put end to end; the ones that are not have a stretch of their own.
        let d = f64::from(x);
        let first = x < 0.5;
        return match name {
            "sine" => (-((PI * d).cos() - 1.0) / 2.0) as f32,
            "back" => {
                const C: f64 = 2.594_909_4;
                if first {
                    ((2.0 * d).powi(2) * ((C + 1.0) * 2.0 * d - C) / 2.0) as f32
                } else {
                    let t = 2.0 * d - 2.0;
                    ((t * t * ((C + 1.0) * t + C) + 2.0) / 2.0) as f32
                }
            }
            "elastic" if x > 0.0 && x < 1.0 => {
                let sin = ((20.0 * d - 11.125) * (2.0 * PI / 4.5)).sin();
                if first { (-(2f64.powf(20.0 * d - 10.0) * sin) / 2.0) as f32 } else { (2f64.powf(-20.0 * d + 10.0) * sin / 2.0 + 1.0) as f32 }
            }
            "elastic" => x,
            "expo" if x <= 0.0 || x >= 1.0 => x,
            _ if first => eased(&format!("in_{name}"), 2.0 * x) / 2.0,
            _ => (1.0 + eased(&format!("out_{name}"), 2.0 * x - 1.0)) / 2.0,
        };
    }
    if let Some(name) = name.strip_prefix("out_") {
        return match name {
            "bounce" => {
                const N: f32 = 7.5625;
                const D: f32 = 2.75;
                if x < 1.0 / D {
                    N * x * x
                } else if x < 2.0 / D {
                    N * (x - 1.5 / D).powi(2) + 0.75
                } else if x < 2.5 / D {
                    N * (x - 2.25 / D).powi(2) + 0.9375
                } else {
                    N * (x - 2.625 / D).powi(2) + 0.984_375
                }
            }
            "elastic" if x > 0.0 && x < 1.0 => (2f64.powf(-10.0 * f64::from(x)) * ((f64::from(x) * 10.0 - 0.75) * (2.0 * PI / 3.0)).sin() + 1.0) as f32,
            "elastic" => x,
            _ => 1.0 - eased(&format!("in_{name}"), 1.0 - x),
        };
    }
    let d = f64::from(x);
    match name.strip_prefix("in_").unwrap_or(name) {
        "constant" => 0.0,
        "back" => (2.70158 * d * d * d - 1.70158 * d * d) as f32,
        "bounce" => 1.0 - eased("out_bounce", 1.0 - x),
        "circ" => (1.0 - (1.0 - d * d).max(0.0).sqrt()) as f32,
        "cubic" => x * x * x,
        "elastic" if x > 0.0 && x < 1.0 => (-2f64.powf(10.0 * d - 10.0) * ((d * 10.0 - 10.75) * (2.0 * PI / 3.0)).sin()) as f32,
        "expo" => if x == 0.0 { 0.0 } else { 2f64.powf(10.0 * d - 10.0) as f32 },
        "quad" => x * x,
        "quart" => x.powi(4),
        "quint" => x.powi(5),
        "sine" => (1.0 - (d * FRAC_PI_2).cos()) as f32,
        _ => x,
    }
}

/// How high a curve is where it is `x` along (`EasingType.CubicBezier`): guessed closer by its
/// slope four times over, and by halves if that does not find it.
fn bezier(x1: f32, y1: f32, x2: f32, y2: f32, x: f32) -> f32 {
    let curve = |v1: f32, v2: f32| (3.0 * v1 - 3.0 * v2 + 1.0, -6.0 * v1 + 3.0 * v2, 3.0 * v1);
    let sample = |(a, b, c): (f32, f32, f32), t: f32| ((a * t + b) * t + c) * t;
    let (across, up) = (curve(x1, x2), curve(y1, y2));
    let mut t = x;
    for _ in 0..4 {
        let off = sample(across, t) - x;
        if off.abs() < 1.0e-5 {
            return sample(up, t);
        }
        let slope = (3.0 * across.0 * t + 2.0 * across.1) * t + across.2;
        if slope < 1.0e-5 {
            break;
        }
        t -= (off / slope).clamp(-0.25, 0.25);
    }
    let (mut low, mut high) = (0.0f32, 1.0f32);
    // (Halved no more often than there are places between two numbers.)
    for _ in 0..64 {
        let off = sample(across, t) - x;
        if off.abs() < 1.0e-5 || low >= high {
            break;
        }
        if off < 0.0 { low = t } else { high = t }
        t = (low + high) / 2.0;
    }
    sample(up, t)
}

/// One attribute's course along a timeline.
#[derive(Debug, Clone)]
struct Track {
    keys: Vec<(i64, Val)>,
    ease: Ease,
    how: How,
}

impl Track {
    fn read(v: &Value) -> Option<Self> {
        let how = How::named(v["modifier"].as_str());
        let mut keys: Vec<(i64, Val)> = v["keyframes"].as_array()?.iter().filter_map(|k| Some((k["ticks"].as_i64()?, val(&k["value"], how)?))).collect();
        keys.sort_by_key(|k| k.0);
        Some(Self { keys, ease: Ease::read(&v["ease"]), how })
    }

    /// What it comes to at a tick of its timeline (which comes round every `period`, if it does).
    fn at(&self, tick: i64, period: Option<i64>) -> Option<Val> {
        let (first, last) = (self.keys.first()?, self.keys.last()?);
        let before = self.keys.iter().rev().find(|k| k.0 <= tick);
        let after = self.keys.iter().find(|k| k.0 > tick);
        // The keyframes either side of now: round the turn of the timeline, where it has one.
        let (from, to, span, gone) = match (before, after, period) {
            (Some(a), Some(b), _) => (a, b, b.0 - a.0, tick - a.0),
            (Some(a), None, Some(period)) => (a, first, first.0 + period - a.0, tick - a.0),
            (None, Some(b), Some(period)) => (last, b, b.0 + period - last.0, tick + period - last.0),
            (Some(a), None, None) => return Some(a.1.clone()),
            (None, Some(b), None) => return Some(b.1.clone()),
            (None, None, _) => return None,
        };
        if span <= 0 {
            return Some(from.1.clone());
        }
        let alpha = self.ease.at(gone as f32 / span as f32);
        let between = |a: f32, b: f32| a + alpha * (b - a);
        Some(match (&from.1, &to.1) {
            (&Val::Number(a), &Val::Number(b)) => Val::Number(between(a, b)),
            (&Val::Blend(a, x), &Val::Blend(b, y)) => Val::Blend(between(a, b), between(x, y)),
            // What is not a number is held until the next (or until the curve is all the way there).
            (a, b) => if alpha >= 1.0 { b.clone() } else { a.clone() },
        })
    }
}

/// One attribute in one dimension, with all that has a say in it.
#[derive(Debug, Clone)]
struct Course {
    /// What it is before anything that changes with the place or the hour.
    base: Val,
    /// By biome (without `minecraft:`).
    biomes: HashMap<String, Say>,
    /// The clock each timeline goes by, how long before it comes round, and its course.
    tracks: Vec<(usize, Option<i64>, Track)>,
    /// What the rain and the thunder do.
    weather: Option<(Say, Say)>,
    range: Option<(f32, f32)>,
}

/// A dimension, as its type has it.
pub struct Place {
    courses: HashMap<&'static str, Course>,
    /// Whether it has no day and night of its own.
    pub fixed_time: bool,
    pub skylight: bool,
    /// Whether it rains and snows there.
    pub weather: bool,
    /// How bright the darkest place looks, 0 to 1.
    pub ambient: f64,
    /// The blocks fire burns on for ever, without `minecraft:`.
    endless_fire: Vec<String>,
    /// How bright a monster may come by at most (a number, or a provider of one), and how
    /// bright with the light of blocks alone.
    pub monster_light: Value,
    pub monster_block_light: u8,
}

fn game() -> &'static Value {
    static GAME: OnceLock<Value> = OnceLock::new();
    GAME.get_or_init(|| serde_json::from_str(include_str!("../data/environment.json")).unwrap_or_default())
}

/// The type of a dimension: a pack's, or the game's.
fn type_of(dim: u8) -> &'static Value {
    crate::land::type_written(dim).unwrap_or_else(|| {
        let types = &game()["dimension_types"];
        let name = crate::land::type_named(dim);
        if types[bare(&name)].is_null() { &types["overworld"] } else { &types[bare(&name)] }
    })
}

impl Place {
    /// A dimension as its type and the packs have it, the biomes being the game's with the packs' over them.
    fn read(kind: &Value, biomes: &[(&str, &Value)], packs: &Packs, weather: bool) -> Self {
        let under = |all: &Value, name: &str| -> Option<Value> { Some(all.as_object()?.iter().find(|(k, _)| bare(k) == name)?.1.clone()) };
        // The timelines it goes by, in their order: by name, by tag, or a list.
        let names = crate::script::loot::all_of(packs, "timeline", &kind["timelines"]);
        let timelines: Vec<(usize, Option<i64>, Value)> = names
            .iter()
            .filter_map(|name| {
                let theirs = packs.others.iter().rev().find(|(kind, n, _)| kind == "timeline" && full(n) == full(name)).map(|(_, _, json)| json);
                let json = theirs.or_else(|| Some(&game()["timelines"][bare(name)]).filter(|v| !v.is_null()))?;
                let clock = crate::clock::named(json["clock"].as_str().unwrap_or("overworld"))?;
                Some((clock, json["period_ticks"].as_i64().filter(|p| *p > 0), json["tracks"].clone()))
            })
            .collect();
        let courses = ATTRIBUTES
            .iter()
            .map(|(name, usual, range)| {
                let usual = serde_json::from_str(usual).ok().and_then(|v| val(&v, How::Override)).unwrap_or(Val::Flag(false));
                let base = match under(&kind["attributes"], name).and_then(|v| say(&v)) {
                    Some(say) => say.how.apply(usual, &say.with),
                    None => usual,
                };
                let course = Course {
                    base,
                    biomes: biomes.iter().filter_map(|(biome, attributes)| Some(((*biome).to_owned(), say(&under(attributes, name)?)?))).collect(),
                    tracks: timelines.iter().filter_map(|(clock, period, tracks)| Some((*clock, *period, Track::read(&under(tracks, name)?)?))).collect(),
                    weather: WEATHER.iter().find(|w| weather && w.0 == *name).and_then(|(_, rain, thunder)| {
                        let read = |s: &str| serde_json::from_str(s).ok().and_then(|v| say(&v));
                        Some((read(rain)?, read(thunder)?))
                    }),
                    range: *range,
                };
                (*name, course)
            })
            .collect();
        let endless = &kind["infiniburn"];
        Self {
            courses,
            fixed_time: kind["has_fixed_time"] == true,
            skylight: kind["has_skylight"] != false,
            weather,
            ambient: kind["ambient_light"].as_f64().unwrap_or(0.0),
            endless_fire: crate::script::loot::all_of(packs, "block", endless).iter().map(|b| bare(b).to_owned()).collect(),
            monster_light: kind["monster_spawn_light_level"].clone(),
            monster_block_light: kind["monster_spawn_block_light_limit"].as_u64().unwrap_or(0).min(15) as u8,
        }
    }

    /// Whether fire on this block never burns out.
    pub fn burns_for_ever(&self, block: &str) -> bool {
        self.endless_fire.iter().any(|b| b == block)
    }
}

/// The dimensions worked out, each by its number, for a set of packs.
type Worked = (Arc<Packs>, HashMap<u8, Arc<Place>>);

/// The dimension somebody is asking from, as its type and the packs in use have it.
pub fn place(shared: &Shared) -> Arc<Place> {
    // (Worked out once for each set of packs, which is held on to here so that it is known again.)
    static NOW: RwLock<Option<Worked>> = RwLock::new(None);
    let packs = shared.script.packs();
    if let Some(kept) = NOW.read().unwrap_or_else(|e| e.into_inner()).as_ref().filter(|(of, _)| Arc::ptr_eq(of, &packs)).and_then(|(_, places)| places.get(&shared.dim)) {
        return kept.clone();
    }
    let extras = extras::get();
    let kind = type_of(shared.dim);
    let theirs: Vec<(&str, &Value)> = extras.entries("worldgen/biome").map(|(name, json)| (name.as_str(), &json["attributes"])).collect();
    let mut biomes: Vec<(&str, &Value)> = game()["biomes"].as_object().into_iter().flatten().map(|(name, attributes)| (name.as_str(), attributes)).filter(|(name, _)| !theirs.iter().any(|(n, _)| n == name)).collect();
    biomes.extend(theirs);
    // (The game has no weather in the end, whatever its type says.)
    let weather = kind["has_skylight"] != false && kind["has_ceiling"] != true && shared.dim != 2;
    let place = Arc::new(Place::read(kind, &biomes, &packs, weather));
    let mut now = NOW.write().unwrap_or_else(|e| e.into_inner());
    match now.as_mut().filter(|(of, _)| Arc::ptr_eq(of, &packs)) {
        Some((_, places)) => _ = places.insert(shared.dim, place.clone()),
        None => *now = Some((packs, HashMap::from([(shared.dim, place.clone())]))),
    }
    place
}

/// What an attribute is now, in this dimension at large or, with a spot, there.
fn value(shared: &Shared, attribute: &str, at: Option<Pos>) -> Option<Val> {
    let place = place(shared);
    let course = place.courses.get(attribute)?;
    let mut now = course.base.clone();
    if let Some(p) = at.filter(|_| !course.biomes.is_empty())
        && let Some(say) = course.biomes.get(bare(&shared.world.biome_at(p.0, p.1, p.2)))
    {
        now = say.how.apply(now, &say.with);
    }
    for (clock, period, track) in &course.tracks {
        let total = shared.clock_total(*clock);
        if let Some(theirs) = track.at(period.map_or(total, |p| total.rem_euclid(p)), *period) {
            now = track.how.apply(now, &theirs);
        }
    }
    if let Some((rain, thunder)) = &course.weather {
        let (raining, thundering) = shared.skies.levels();
        let thundering = thundering * raining;
        for (say, level) in [(rain, raining - thundering), (thunder, thundering)] {
            if level > 0.0 {
                let then = say.how.apply(now.clone(), &say.with);
                now = match (now, then) {
                    (Val::Number(a), Val::Number(b)) => Val::Number(a + level * (b - a)),
                    (_, then) => then,
                };
            }
        }
    }
    if let (Val::Number(n), Some((low, high))) = (&mut now, course.range) {
        *n = n.clamp(low, high);
    }
    Some(now)
}

/// The most a number may be here before the hour has its say, whatever the biome.
pub fn most(shared: &Shared, attribute: &str) -> f64 {
    let place = place(shared);
    let Some(course) = place.courses.get(attribute) else { return 0.0 };
    let all = course.biomes.values().map(|say| say.how.apply(course.base.clone(), &say.with)).chain([course.base.clone()]);
    all.filter_map(|v| if let Val::Number(n) = v { Some(f64::from(n)) } else { None }).fold(0.0, f64::max)
}

/// A whole number a pack gives as such, or as one of the game's ways of drawing one.
pub fn sampled(v: &Value, roll: &mut dyn FnMut() -> f64) -> i64 {
    if let Some(n) = v.as_i64() {
        return n;
    }
    let bound = |key: &str| v[key].as_i64().or_else(|| v["value"][key].as_i64()).unwrap_or(0);
    let mut from = |low: i64, high: i64| low + (roll() * (high - low + 1).max(1) as f64) as i64;
    match v["type"].as_str().map(bare) {
        Some("constant") => v["value"].as_i64().unwrap_or(0),
        Some("biased_to_bottom") => {
            let far = from(0, bound("max_inclusive") - bound("min_inclusive"));
            bound("min_inclusive") + from(0, far)
        }
        Some("clamped") => sampled(&v["source"], roll).max(bound("min_inclusive")).min(bound("max_inclusive")),
        Some("weighted_list") => {
            let all = v["distribution"].as_array().map_or(&[][..], Vec::as_slice);
            let mut left = roll() * all.iter().filter_map(|e| e["weight"].as_f64()).sum::<f64>();
            all.iter().find(|e| { left -= e["weight"].as_f64().unwrap_or(0.0); left < 0.0 }).map_or(0, |e| sampled(&e["data"], roll))
        }
        _ => from(bound("min_inclusive"), bound("max_inclusive")),
    }
}

/// The same for a number that need not be whole (the game's float providers).
pub fn sampled_float(v: &Value, or: f64, roll: &dyn Fn() -> f64) -> f64 {
    if let Some(n) = v.as_f64() {
        return n;
    }
    let of = |key: &str| v[key].as_f64().unwrap_or(0.0);
    match v["type"].as_str().map(bare) {
        Some("constant") => of("value"),
        Some("uniform") => of("min_inclusive") + roll() * (of("max_exclusive") - of("min_inclusive")),
        Some("trapezoid") => {
            let wide = of("max") - of("min");
            let slope = (wide - of("plateau")) / 2.0;
            of("min") + roll() * (wide - slope) + roll() * slope
        }
        Some("clamped_normal") => {
            let bell = (-2.0 * (1.0 - roll()).ln()).sqrt() * (std::f64::consts::TAU * roll()).cos();
            (of("mean") + bell * of("deviation")).max(of("min")).min(of("max"))
        }
        _ => or,
    }
}

/// A yes-or-no attribute (`gameplay/monsters_burn`), in this dimension at large.
pub fn flag(shared: &Shared, attribute: &str) -> bool {
    value(shared, attribute, None) == Some(Val::Flag(true))
}

/// A yes-or-no attribute at a spot, where the biome has a say too.
pub fn flag_at(shared: &Shared, attribute: &str, at: Pos) -> bool {
    value(shared, attribute, Some(at)) == Some(Val::Flag(true))
}

/// One that may also be neither (`gameplay/eyeblossom_open`).
pub fn whether_at(shared: &Shared, attribute: &str, at: Pos) -> Option<bool> {
    match value(shared, attribute, Some(at)) {
        Some(Val::Flag(on)) => Some(on),
        _ => None,
    }
}

/// A number (`gameplay/turtle_egg_hatch_chance`), at a spot or in this dimension at large.
pub fn number(shared: &Shared, attribute: &str, at: Option<Pos>) -> f64 {
    match value(shared, attribute, at) {
        Some(Val::Number(n)) => f64::from(n),
        _ => 0.0,
    }
}

/// A name (`gameplay/villager_activity`), without its `minecraft:`.
pub fn word(shared: &Shared, attribute: &str, at: Option<Pos>) -> String {
    match value(shared, attribute, at) {
        Some(Val::Other(Value::String(s))) => bare(&s).to_owned(),
        _ => String::new(),
    }
}

/// An attribute as a number, for what counts with it (`environment_attribute`).
pub fn counted(shared: &Shared, attribute: &str, at: Pos) -> f64 {
    match value(shared, bare(attribute), Some(at)) {
        Some(Val::Number(n)) => f64::from(n),
        Some(Val::Flag(on)) => f64::from(u8::from(on)),
        _ => 0.0,
    }
}

/// Whether an attribute is just this at a spot (`environment_attribute_check`).
pub fn is(shared: &Shared, attribute: &str, wanted: &Value, at: Pos) -> bool {
    match (value(shared, bare(attribute), Some(at)), val(wanted, How::Override)) {
        (Some(Val::Other(Value::String(a))), Some(Val::Other(Value::String(b)))) => bare(&a) == bare(&b),
        (Some(have), Some(want)) => have == want,
        _ => false,
    }
}

/// How much the sky's light is dimmed just now, 0 at noon to 11 at midnight, and more in rain
/// and thunder (the game's `skyDarken`).
pub fn sky_darken(shared: &Shared) -> u8 {
    match value(shared, "gameplay/sky_light_level", None) {
        Some(Val::Number(n)) => (15.0 - n) as u8,
        _ => 0,
    }
}

/// Whether it is dark out (`isDarkOutside`): nowhere without a day of its own.
pub fn dark_outside(shared: &Shared) -> bool {
    !place(shared).fixed_time && sky_darken(shared) >= 4
}

/// Whether it is light out (`isBrightOutside`).
pub fn bright_outside(shared: &Shared) -> bool {
    !place(shared).fixed_time && sky_darken(shared) < 4
}

/// Whether there is weather here at all (`canHaveWeather`).
pub fn weathers(shared: &Shared) -> bool {
    place(shared).weather
}

/// How bright the moon is, 0 to 1, by its phase.
pub fn moon_light(shared: &Shared, at: Option<Pos>) -> f64 {
    match word(shared, "visual/moon_phase", at).as_str() {
        "full_moon" => 1.0,
        "waning_gibbous" | "waxing_gibbous" => 0.75,
        "third_quarter" | "first_quarter" => 0.5,
        "waning_crescent" | "waxing_crescent" => 0.25,
        _ => 0.0,
    }
}

/// What may be done with a bed, by where and when it is (`BedRule`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct BedRule {
    pub sleep: bool,
    pub set_spawn: bool,
    /// It goes off (or falls apart, if it is of straw) when somebody tries to lie down in it.
    pub destroy_on_use: bool,
    pub destroy_on_leave: bool,
    /// What somebody is told who may not sleep.
    pub refusal: Option<Value>,
}

/// The rule for a bed at a spot, of straw or not.
pub fn bed_rule(shared: &Shared, straw: bool, at: Pos) -> BedRule {
    let Some(Val::Other(rule)) = value(shared, if straw { "gameplay/straw_bed_rule" } else { "gameplay/bed_rule" }, Some(at)) else { return BedRule::default() };
    let test = |key: &str| match rule[key].as_str() {
        Some("always") => true,
        Some("when_dark") => dark_outside(shared),
        _ => false,
    };
    BedRule { sleep: test("can_sleep"), set_spawn: test("can_set_spawn"), destroy_on_use: rule["destroy_on_use"] == true, destroy_on_leave: rule["destroy_on_leave"] == true, refusal: Some(rule["error_message"].clone()).filter(|m| !m.is_null()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_hours_are_as_the_games_timelines_have_them() {
        let shared = crate::script::tests::flat(None);
        let at = |time: i64| shared.set_clock_total(crate::clock::OVERWORLD, time);
        // Monsters burn by day and bees keep in by night, to the tick the game turns them.
        for (time, burn, bees) in [(12_541, true, false), (12_542, false, true), (23_459, false, true), (23_460, true, false), (100, true, false)] {
            at(time);
            assert_eq!((flag(&shared, "gameplay/monsters_burn"), flag(&shared, "gameplay/bees_stay_in_hive")), (burn, bees), "at {time}");
        }
        at(12_600);
        assert!(flag(&shared, "gameplay/creaking_active") && flag(&shared, "gameplay/eyeblossom_open"));
        at(23_401);
        assert!(!flag(&shared, "gameplay/creaking_active"));
        // Held from one keyframe to the next, round the turn of the day.
        for (time, hatch, gift) in [(21_061, 0.002f32, 0.0f32), (21_062, 1.0, 0.0), (21_905, 0.002, 0.0), (23_667, 0.002, 0.7), (100, 0.002, 0.7), (362, 0.002, 0.0)] {
            at(time);
            assert_eq!((number(&shared, "gameplay/turtle_egg_hatch_chance", None), number(&shared, "gameplay/cat_waking_up_gift_chance", None)), (f64::from(hatch), f64::from(gift)), "at {time}");
        }
        // What villagers are about, grown and small.
        for (time, grown, small) in [(5, "rest", "rest"), (10, "idle", "idle"), (2000, "work", "idle"), (3000, "work", "play"), (9000, "meet", "idle"), (11_500, "idle", "play"), (12_000, "rest", "rest"), (24_000 + 2500, "work", "idle")] {
            at(time);
            assert_eq!((word(&shared, "gameplay/villager_activity", None), word(&shared, "gameplay/baby_villager_activity", None)), (grown.to_owned(), small.to_owned()), "at {time}");
        }
        // No patrols for the first five days; the moon comes round every eight.
        at(119_999);
        assert!(!flag(&shared, "gameplay/can_pillager_patrol_spawn"));
        at(120_000);
        assert!(flag(&shared, "gameplay/can_pillager_patrol_spawn"));
        for (day, chance) in [(0, 0.5), (1, 0.375), (4, 0.0), (7, 0.375), (8, 0.5), (12, 0.0)] {
            at(day * 24_000 + 500);
            assert_eq!(number(&shared, "gameplay/surface_slime_spawn_chance", None), chance, "day {day}");
        }
        // One the game does not have is nothing at all.
        assert!(!flag(&shared, "gameplay/nothing_of_the_kind"));
    }

    #[test]
    fn a_data_packs_timelines_are_gone_by() {
        let dir = std::env::temp_dir().join(format!("titan-timelines-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let write = |path: &str, text: &str| {
            let at = dir.join("datapacks/hours").join(path);
            std::fs::create_dir_all(at.parent().unwrap()).unwrap();
            std::fs::write(at, text).unwrap();
        };
        write("pack.mcmeta", "{}");
        // The game's `day` written over: monsters never burn, and bees keep in only for an hour at noon.
        write("data/minecraft/timeline/day.json", r#"{"clock":"minecraft:overworld","period_ticks":24000,"tracks":{"minecraft:gameplay/bees_stay_in_hive":{"keyframes":[{"ticks":6000,"value":true},{"ticks":7000,"value":false}],"modifier":"or"}}}"#);
        // And one of the pack's own, beside the game's: villagers work all day long.
        write("data/hours/timeline/shift.json", r#"{"clock":"minecraft:overworld","period_ticks":24000,"tracks":{"minecraft:gameplay/villager_activity":{"keyframes":[{"ticks":0,"value":"minecraft:work"}]}}}"#);
        // (It counts once the overworld's own tag of timelines names it.)
        write("data/minecraft/tags/timeline/in_overworld.json", r#"{"values":["hours:shift"]}"#);
        let shared = crate::script::tests::flat(Some(&dir));
        let at = |time: i64| shared.set_clock_total(crate::clock::OVERWORLD, time);
        at(6500);
        assert!(flag(&shared, "gameplay/bees_stay_in_hive") && !flag(&shared, "gameplay/monsters_burn"));
        at(18_000);
        assert!(!flag(&shared, "gameplay/bees_stay_in_hive") && !flag(&shared, "gameplay/monsters_burn"));
        // (The game's other timelines stand: the moon still comes round.)
        assert_eq!(number(&shared, "gameplay/surface_slime_spawn_chance", None), 0.5);
        assert_eq!(word(&shared, "gameplay/villager_activity", None), "work");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn numbers_are_drawn_out_between_keyframes_unless_held() {
        let track = |ease: &str| Track::read(&serde_json::json!({ "ease": ease, "keyframes": [{ "ticks": 100, "value": 0.0 }, { "ticks": 200, "value": 10.0 }] })).unwrap();
        let number = |v: Option<Val>| if let Some(Val::Number(n)) = v { n } else { panic!("{v:?}") };
        assert_eq!(number(track("linear").at(150, Some(1000))), 5.0);
        assert_eq!(number(track("constant").at(150, Some(1000))), 0.0);
        // Round the turn: from the last keyframe back to the first.
        assert_eq!(number(track("linear").at(650, Some(1000))), 5.0);
        assert!((number(track("linear").at(50, Some(1000))) - (10.0 - 10.0 * 850.0 / 900.0)).abs() < 1e-5);
        // With no turn, the ends hold.
        assert_eq!((number(track("linear").at(50, None)), number(track("linear").at(900, None))), (0.0, 10.0));
        // Curves all start and end where the straight line does, and bend between.
        for ease in ["in_quad", "out_cubic", "in_out_sine", "in_expo", "out_bounce", "in_out_elastic", "in_back", "in_circ"] {
            let (first, last) = (Ease::read(&Value::from(ease)).at(0.0), Ease::read(&Value::from(ease)).at(1.0));
            assert!(first.abs() < 1e-3 && (last - 1.0).abs() < 1e-3, "{ease}: {first} to {last}");
        }
        assert_eq!(number(track("in_quad").at(150, Some(1000))), 2.5);
        assert!((bezier(0.0, 0.0, 1.0, 1.0, 0.3) - 0.3).abs() < 1e-3);
    }

    #[test]
    fn the_sky_dims_with_the_hour_and_the_weather() {
        let shared = crate::script::tests::flat(None);
        shared.set_clock_total(crate::clock::OVERWORLD, 6000);
        assert_eq!((sky_darken(&shared), bright_outside(&shared), dark_outside(&shared)), (0, true, false));
        shared.set_clock_total(crate::clock::OVERWORLD, 18_000);
        assert_eq!((sky_darken(&shared), bright_outside(&shared), dark_outside(&shared)), (11, false, true));
        // Beds: only slept in when it is dark, and a place to come back to at any hour.
        let rule = bed_rule(&shared, false, (0, 0, 0));
        assert!(rule.sleep && rule.set_spawn && !rule.destroy_on_use && !rule.destroy_on_leave);
        let rule = bed_rule(&shared, true, (0, 0, 0));
        assert!(rule.sleep && !rule.set_spawn && rule.destroy_on_leave, "{rule:?}");
        shared.set_clock_total(crate::clock::OVERWORLD, 6000);
        let rule = bed_rule(&shared, false, (0, 0, 0));
        assert!(!rule.sleep && rule.set_spawn && rule.refusal.is_some());
    }

    #[test]
    fn a_dimension_is_what_its_type_and_biomes_make_it() {
        let packs = Packs::default();
        let biomes: Vec<(&str, &Value)> = game()["biomes"].as_object().unwrap().iter().map(|(n, a)| (n.as_str(), a)).collect();
        let of = |name: &str| Place::read(&game()["dimension_types"][name], &biomes, &packs, name == "overworld");
        let (over, nether, end) = (of("overworld"), of("the_nether"), of("the_end"));
        let base = |place: &Place, attribute: &str| place.courses[attribute].base.clone();
        assert_eq!((base(&over, "gameplay/water_evaporates"), base(&nether, "gameplay/water_evaporates")), (Val::Flag(false), Val::Flag(true)));
        assert_eq!((base(&over, "gameplay/fast_lava"), base(&nether, "gameplay/fast_lava")), (Val::Flag(false), Val::Flag(true)));
        assert!(over.burns_for_ever("netherrack") && !over.burns_for_ever("bedrock") && end.burns_for_ever("bedrock"));
        assert!(!over.fixed_time && nether.fixed_time && nether.ambient > 0.0 && nether.monster_block_light == 15 && over.monster_block_light == 0);
        // The biome has its say: snow golems melt in the desert.
        let melts = &over.courses["gameplay/snow_golem_melts"];
        assert!(melts.base == Val::Flag(false) && melts.biomes["desert"].with == Val::Flag(true) && !melts.biomes.contains_key("plains"));
        // The dark a monster needs: any of 0 to 7 in the overworld.
        let mut n = 0.0;
        let drawn: std::collections::BTreeSet<i64> = (0..100).map(|_| { n = (n + 0.137) % 1.0; sampled(&over.monster_light, &mut || n) }).collect();
        assert_eq!((drawn.first(), drawn.last()), (Some(&0), Some(&7)));
    }
}
