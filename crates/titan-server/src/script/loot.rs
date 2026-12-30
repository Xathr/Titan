//! What data packs say about loot: loot tables, item modifiers (`/item modify`
//! too), predicates and the numbers in them, as the game's `LootTable`,
//! `LootItemFunctions` and `LootItemConditions` work them out.
//!
//! The words are 26.4's (`type`, `condition`, `modifier`); packs written for
//! the versions before it (`function`, `conditions`, `functions`) are taken too.
//! What blocks and creatures drop, what is in chests and what is fished all come
//! from here: the game's own tables are in `data/loot_tables.txt` (made by
//! titan-datagen), and a pack's stands in for the game's of the same name.

use std::cell::RefCell;
use std::sync::Arc;

use serde_json::Value;

use super::packs::{Packs, from_json};
use super::select::Range;
use super::snbt::{self, Path};
use super::{Being, Res, Source, Who, bare, full};
use crate::drops::{count_of, item_name, item_named, stack_of, with_count};
use crate::menu::Stack;
use crate::nbt::Tag;
use crate::state::Shared;

/// How deep tables, modifiers and conditions may lie within each other.
const DEEPEST: u8 = 16;
/// The most a stack can be counted to on the way.
const MOST: i32 = 99 * 64;

/// What is known of what happened, for a table or a condition to go by.
pub struct Case<'a> {
    pub shared: &'a Shared,
    /// Who asks, where that is known: it takes this to look for anybody else.
    pub src: Option<&'a Source>,
    /// Whom and where it is about (`this` and the origin).
    pub me: Option<Being>,
    pub pos: super::V3,
    /// What `this` was like, for one that is gone.
    pub was: Option<Tag>,
    pub killer: Option<Being>,
    /// What struck, where that is not whoever is behind it (their arrow, say).
    pub direct: Option<Being>,
    /// The level of the enchantment that asks, and whether it was at work before.
    pub level: i32,
    pub active: bool,
    /// The tool in hand.
    pub tool: Option<Vec<u8>>,
    /// The block broken, and what it kept.
    pub state: Option<u16>,
    pub kept: Option<Tag>,
    /// How strong the explosion was, if it was one.
    pub blast: Option<f32>,
    /// What harmed it, by the damage type's name.
    pub cause: Option<&'a str>,
    pub luck: f64,
    /// Where the dice stand, for what must come out the same every time.
    pub seed: Option<std::cell::Cell<u64>>,
    /// Whether the other half of a plant of two is still there.
    pub whole: bool,
    /// What the enchantments put on a trader's ware add to its price.
    pub price: std::cell::Cell<i32>,
    pub deep: RefCell<u8>,
    /// Whether a fishing hook asking about open water floats in it.
    pub open_water: bool,
}

impl<'a> Case<'a> {
    pub fn of(src: &'a Source) -> Self {
        Self { src: Some(src), me: src.being.clone(), pos: src.pos, ..Self::at(&src.shared, src.pos) }
    }

    pub fn at(shared: &'a Shared, pos: super::V3) -> Self {
        Self { shared, src: None, me: None, pos, was: None, killer: None, direct: None, level: 0, active: false, tool: None, state: None, kept: None, blast: None, cause: None, luck: 0.0, seed: None, whole: false, price: Default::default(), deep: RefCell::new(0), open_water: false }
    }

    fn shared(&self) -> &'a Shared {
        self.shared
    }

    pub fn unit(&self) -> f64 {
        let Some(seed) = &self.seed else { return self.shared.drops.roll() };
        // (SplitMix64.)
        seed.set(seed.get().wrapping_add(0x9E37_79B9_7F4A_7C15));
        let z = seed.get();
        let z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        let z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        ((z ^ (z >> 31)) >> 11) as f64 / (1u64 << 53) as f64
    }

    fn cell(&self) -> (i32, i32, i32) {
        (self.pos.0.floor() as i32, self.pos.1.floor() as i32, self.pos.2.floor() as i32)
    }

    /// All there is to know of somebody.
    fn nbt(&self, b: &Being) -> Option<Tag> {
        match (&self.was, &self.me) {
            (Some(was), Some(me)) if me.uuid == b.uuid => Some(was.clone()),
            _ => super::data::being_nbt(self.src?, b),
        }
    }

    /// What the block here keeps, or kept.
    fn block(&self) -> Option<Tag> {
        self.kept.clone().or_else(|| super::data::block_nbt(self.shared, self.cell()))
    }

    fn below(&self, n: usize) -> usize {
        ((self.unit() * n as f64) as usize).min(n.saturating_sub(1))
    }

    /// Does something a level deeper, unless that is too deep.
    fn within<R>(&self, f: impl FnOnce() -> R) -> Option<R> {
        if *self.deep.borrow() >= DEEPEST {
            return None;
        }
        *self.deep.borrow_mut() += 1;
        let done = f();
        *self.deep.borrow_mut() -= 1;
        Some(done)
    }

    fn who(&self, name: Option<&str>) -> Option<&Being> {
        match name.unwrap_or("this") {
            "this" => self.me.as_ref(),
            "attacker" | "killer" => self.killer.as_ref(),
            "direct_attacker" | "direct_killer" => self.direct.as_ref().or(self.killer.as_ref()),
            "attacking_player" | "killer_player" => self.killer.as_ref().filter(|b| b.who == Who::Player),
            _ => None,
        }
    }

    /// The level the killer has of an enchantment, in what they hold and wear.
    fn killers_level(&self, enchantment: &Value) -> i32 {
        match (&self.killer, enchantment.as_str()) {
            (Some(k), Some(name)) if k.who == Who::Player => crate::powers::level_of(self.shared, k.uuid, bare(name)),
            _ => 0,
        }
    }

    fn tool_level(&self, enchantment: &Value) -> i32 {
        let Some(tool) = &self.tool else { return 0 };
        enchantment.as_str().map_or(0, |n| crate::enchant::level(&Stack::from_raw(tool), bare(n)))
    }
}

/// The game's own table of a name, as it is written. (The names are in order.)
fn of_game(name: &str) -> Option<Arc<Value>> {
    const TABLES: &str = include_str!("../../data/loot_tables.txt");
    static READ: std::sync::Mutex<Option<std::collections::HashMap<String, Arc<Value>>>> = std::sync::Mutex::new(None);
    let mut read = READ.lock().unwrap_or_else(|e| e.into_inner());
    let read = read.get_or_insert_default();
    if let Some(t) = read.get(name) {
        return Some(t.clone());
    }
    let (mut lo, mut hi) = (0, TABLES.len());
    while lo < hi {
        let middle = lo + (hi - lo) / 2;
        let from = TABLES.as_bytes()[..middle].iter().rposition(|b| *b == b'\n').map_or(0, |i| i + 1);
        let to = TABLES.as_bytes()[from..].iter().position(|b| *b == b'\n').map_or(TABLES.len(), |i| from + i);
        let (have, table) = TABLES[from..to].split_once(' ')?;
        match have.cmp(name) {
            std::cmp::Ordering::Equal => {
                let table: Arc<Value> = Arc::new(serde_json::from_str(table).ok()?);
                // Only those in use lately are kept.
                if read.len() >= 64 {
                    read.clear();
                }
                read.insert(name.to_owned(), table.clone());
                return Some(table);
            }
            std::cmp::Ordering::Less => lo = to + 1,
            std::cmp::Ordering::Greater => hi = from,
        }
    }
    None
}

/// Every table the game has.
#[cfg(test)]
pub fn game_names() -> impl Iterator<Item = &'static str> {
    include_str!("../../data/loot_tables.txt").lines().filter_map(|l| l.split(' ').next())
}

impl crate::enchant::Dice for &Case<'_> {
    fn below(&mut self, bound: u32) -> u32 {
        Case::below(self, bound.max(1) as usize) as u32
    }
    fn unit(&mut self) -> f32 {
        Case::unit(self) as f32
    }
}

pub fn kind(v: &Value) -> Option<&str> {
    ["type", "function", "condition"].iter().find_map(|k| v[*k].as_str()).map(bare)
}

fn strings(v: &Value) -> Vec<&str> {
    match v {
        Value::String(s) => vec![s],
        Value::Array(l) => l.iter().filter_map(Value::as_str).collect(),
        _ => Vec::new(),
    }
}

/// Whether something is one of those a pack lists: names, or tags with `#`.
pub fn listed(packs: &Packs, registry: &'static str, wanted: &Value, have: &str) -> bool {
    strings(wanted).iter().any(|w| match w.strip_prefix('#') {
        Some(tag) => packs.tag(registry, tag).unwrap_or_default().iter().any(|n| bare(n) == bare(have)),
        None => bare(w) == bare(have),
    })
}

/// All that such a list comes to.
pub fn all_of(packs: &Packs, registry: &'static str, wanted: &Value) -> Vec<String> {
    strings(wanted).iter().flat_map(|w| match w.strip_prefix('#') {
        Some(tag) => packs.tag(registry, tag).unwrap_or_default(),
        None => vec![bare(w).to_owned()],
    }).collect()
}

/// A number a pack gives. `whole` ones are the game's integer providers: a range
/// takes in both ends and a division leaves off the rest.
pub fn number(v: &Value, case: &Case<'_>, whole: bool) -> f64 {
    case.within(|| number_of(v, case, whole)).unwrap_or(0.0)
}

fn number_of(v: &Value, case: &Case<'_>, whole: bool) -> f64 {
    let cut = |n: f64| if whole { n.trunc() } else { n };
    let n = |v: &Value| number(v, case, whole);
    let o = match v {
        Value::Number(n) => return cut(n.as_f64().unwrap_or(0.0)),
        Value::String(id) => return case.shared().script.packs().number(whole, id).map_or(0.0, |v| n(&v)),
        Value::Object(o) => o,
        _ => return 0.0,
    };
    let two = || (n(&v["left"]), n(&v["right"]));
    let one = || n(&v["input"]);
    let inputs = || v["inputs"].as_array().into_iter().flatten().map(n).collect::<Vec<f64>>();
    cut(match kind(v) {
        Some("constant") => n(&v["value"]),
        Some("enchantment_level") => by_level(&v["amount"], case.level),
        // What sound and particle effects ask for: a number somewhere between two.
        Some("uniform") if v["min_inclusive"].is_number() => {
            let (lo, hi) = (v["min_inclusive"].as_f64().unwrap_or(0.0), v["max_exclusive"].as_f64().or_else(|| v["max_inclusive"].as_f64()).unwrap_or(0.0));
            lo + case.unit() * (hi - lo)
        }
        Some("binomial") => {
            let (times, chance) = (number(&v["n"], case, true).clamp(0.0, 1.0e6) as u32, number(&v["p"], case, false));
            f64::from((0..times).filter(|_| case.unit() < chance).count() as u32)
        }
        Some("environment_attribute") => v["attribute"].as_str().map_or(0.0, |a| crate::environment::counted(case.shared(), a, case.cell())),
        Some("abs") => one().abs(),
        Some("negate") => -one(),
        Some("floor") => one().floor(),
        Some("ceil") => one().ceil(),
        Some("round") => (one() + 0.5).floor(),
        Some("truncate") => one().trunc(),
        Some("sqrt") => one().max(0.0).sqrt(),
        Some("sin") => one().sin(),
        Some("cos") => one().cos(),
        Some("from_float") => number(&v["input"], case, false).trunc(),
        Some("from_int") => number(&v["input"], case, true),
        Some("add") => inputs().iter().sum(),
        Some("mul") => inputs().iter().product(),
        Some("max") => inputs().into_iter().reduce(f64::max).unwrap_or(0.0),
        Some("min") => inputs().into_iter().reduce(f64::min).unwrap_or(0.0),
        Some("avg") => { let all = inputs(); all.iter().sum::<f64>() / all.len().max(1) as f64 }
        Some("length") => inputs().iter().map(|x| x * x).sum::<f64>().sqrt(),
        Some("sub") => { let (a, b) = two(); a - b }
        Some("div") => { let (a, b) = two(); if b == 0.0 && whole { 0.0 } else { a / b } }
        Some("mod") => { let (a, b) = two(); if b == 0.0 { 0.0 } else { a % b } }
        Some("floor_div") => { let (a, b) = two(); if b == 0.0 { 0.0 } else { (a / b).floor() } }
        Some("floor_mod") => { let (a, b) = two(); if b == 0.0 { 0.0 } else { a - b * (a / b).floor() } }
        Some("pow") => n(&v["base"]).powf(n(&v["exponent"])),
        Some("conditional") => if holds(&v["condition"], case) { n(&v["on_true"]) } else { n(&v["on_false"]) },
        Some("number_dispatcher") => v["cases"].as_array().into_iter().flatten().find(|c| holds(&c["condition"], case)).map_or_else(|| n(&v["default"]), |c| n(&c["value"])),
        Some("weighted_list") => {
            let all: Vec<(&Value, f64)> = v["distribution"].as_array().into_iter().flatten().map(|e| (if e["data"].is_null() { &e["value"] } else { &e["data"] }, e["weight"].as_f64().unwrap_or(1.0))).collect();
            let mut pick = case.unit() * all.iter().map(|e| e.1).sum::<f64>();
            all.iter().find(|e| { pick -= e.1; pick < 0.0 }).map_or(0.0, |e| n(e.0))
        }
        Some("score") => {
            let target = &v["target"];
            let holder = target["name"].as_str().map(str::to_owned).or_else(|| case.who(target["target"].as_str().or_else(|| target.as_str())).map(Being::holder));
            let score = holder.zip(v["score"].as_str()).and_then(|(h, s)| case.shared().scoreboard.get(&h, s)).unwrap_or(0);
            f64::from(score) * v["scale"].as_f64().unwrap_or(1.0)
        }
        Some("storage") => {
            let found = v["storage"].as_str().zip(v["path"].as_str()).and_then(|(id, path)| {
                let kept = case.shared().script.storage(&full(id));
                Path::read(&mut snbt::Reader::new(path)).ok()?.get(&kept).first().and_then(snbt::number)
            });
            found.unwrap_or_else(|| n(&v["fallback"]))
        }
        // Between two numbers, which need not say what they are.
        _ if o.contains_key("min") || o.contains_key("max") => {
            let (lo, hi) = (n(&v["min"]), n(&v["max"]));
            if hi <= lo { lo } else if whole { lo + (case.unit() * (hi - lo + 1.0)).floor() } else { lo + case.unit() * (hi - lo) }
        }
        _ => 0.0,
    })
}

/// Whether a number is what a pack asks: that number, or `{min, max}`.
fn fits(v: &Value, n: f64, case: &Case<'_>, whole: bool) -> bool {
    let end = |v: &Value| if v.is_null() { None } else { Some(number(v, case, whole)) };
    match v {
        Value::Null => true,
        Value::Object(o) if !o.contains_key("type") => Range(end(&v["min"]), end(&v["max"])).holds(n),
        v => number(v, case, whole) == n,
    }
}

/// The same with plain numbers.
fn within(v: &Value, n: f64) -> bool {
    match v {
        Value::Null => true,
        Value::Number(want) => want.as_f64() == Some(n),
        v => Range(v["min"].as_f64(), v["max"].as_f64()).holds(n),
    }
}

/// A value that goes by an enchantment's level.
pub fn by_level(v: &Value, level: i32) -> f64 {
    let f = |k: &str| v[k].as_f64().unwrap_or(0.0);
    let l = f64::from(level);
    match kind(v) {
        Some("linear") => f("base") + f("per_level_above_first") * (l - 1.0),
        Some("clamped") => by_level(&v["value"], level).clamp(f("min"), f("max").max(f("min"))),
        Some("fraction") => { let under = by_level(&v["denominator"], level); if under == 0.0 { 0.0 } else { by_level(&v["numerator"], level) / under } }
        Some("levels_squared") => l * l + f("added"),
        Some("exponent") => by_level(&v["base"], level).powf(by_level(&v["power"], level)),
        Some("lookup") => v["values"].get((level - 1).max(0) as usize).and_then(Value::as_f64).unwrap_or_else(|| by_level(&v["fallback"], level)),
        _ => v.as_f64().unwrap_or(0.0),
    }
}

/// Whether a condition holds. One Titan does not know never does.
pub fn holds(c: &Value, case: &Case<'_>) -> bool {
    case.within(|| condition(c, case)).unwrap_or(false)
}

fn condition(c: &Value, case: &Case<'_>) -> bool {
    match c {
        Value::Array(all) => return all.iter().all(|c| holds(c, case)),
        Value::String(id) => return case.shared().script.packs().predicate(id).is_some_and(|p| holds(&p, case)),
        _ => {}
    }
    let me = case.me.as_ref();
    let shared = case.shared();
    let packs = shared.script.packs();
    let terms = || c["terms"].as_array().into_iter().flatten();
    match kind(c) {
        Some("all_of") => terms().all(|t| holds(t, case)),
        Some("any_of" | "alternative") => terms().any(|t| holds(t, case)),
        Some("inverted") => !holds(&c["term"], case),
        Some("reference") => holds(&c["name"], case),
        Some("random_chance") => case.unit() < number(&c["chance"], case, false),
        Some("random_chance_with_enchanted_bonus") => {
            let level = case.killers_level(&c["enchantment"]);
            case.unit() < if level > 0 { by_level(&c["enchanted_chance"], level) } else { c["unenchanted_chance"].as_f64().unwrap_or(0.0) }
        }
        Some("enchantment_active_check") => c["active"].as_bool() == Some(case.active),
        Some("killed_by_player") => case.killer.as_ref().is_some_and(|b| b.who == Who::Player),
        Some("survives_explosion") => case.blast.is_none_or(|r| case.unit() <= 1.0 / f64::from(r)),
        Some("environment_attribute_check") => c["attribute"].as_str().is_some_and(|a| crate::environment::is(shared, a, &c["value"], case.cell())),
        Some("weather_check") => {
            let w = shared.weather();
            c["raining"].as_bool().is_none_or(|r| r == (w > 0)) && c["thundering"].as_bool().is_none_or(|t| t == (w > 1))
        }
        Some("time_check") => {
            let time = shared.day_time();
            fits(&c["value"], c["period"].as_i64().map_or(time, |p| time.rem_euclid(p.max(1))) as f64, case, true)
        }
        Some("value_check") => fits(&c["range"], number(&c["value"], case, true), case, true),
        Some("int_value_check") => within(&c["test"], number(&c["value"], case, true)),
        Some("float_value_check") => within(&c["test"], number(&c["value"], case, false)),
        Some("entity_scores") => case.who(c["entity"].as_str()).is_some_and(|b| c["scores"].as_object().into_iter().flatten().all(|(o, want)| shared.scoreboard.get(&b.holder(), o).is_some_and(|s| fits(want, f64::from(s), case, true)))),
        Some("location_check") => {
            let off = |k: &str| c[k].as_f64().unwrap_or(0.0);
            let p = case.pos;
            // The other half of tall grass or a large fern just broken still counts as there.
            let block = &c["predicate"]["block"];
            if case.whole && off("offsetY") != 0.0 && case.state.is_some_and(|s| listed(&packs, "block", &block["blocks"], shared.world.blocks().name_of(s))) {
                return true;
            }
            place(&c["predicate"], shared, (p.0 + off("offsetX"), p.1 + off("offsetY"), p.2 + off("offsetZ")), &packs)
        }
        Some("match_block" | "block_state_property") => {
            let blocks = shared.world.blocks();
            let at = case.cell();
            let Some(state) = case.state.or_else(|| shared.world.block_at(at.0, at.1, at.2)) else { return false };
            let named = if c["blocks"].is_null() { &c["block"] } else { &c["blocks"] };
            (named.is_null() || listed(&packs, "block", named, blocks.name_of(state))) && state_is(if c["state"].is_null() { &c["properties"] } else { &c["state"] }, blocks, state)
        }
        Some("match_tool") => c["predicate"].is_null() || case.tool.as_ref().is_some_and(|t| item(&c["predicate"], t, &packs)),
        Some("table_bonus") => {
            let level = case.tool_level(&c["enchantment"]).max(0) as usize;
            let chances = c["chances"].as_array().map_or(&[][..], Vec::as_slice);
            chances.get(level.min(chances.len().saturating_sub(1))).and_then(Value::as_f64).is_some_and(|chance| case.unit() < chance)
        }
        Some("entity_properties") => match case.who(c["entity"].as_str()) {
            Some(b) => entity(&c["predicate"], b, case, &packs),
            None => me.is_none() && c["entity"] != "this" && c["predicate"].is_null(),
        },
        Some("damage_source_properties") => {
            let p = &c["predicate"];
            let tags = p["tags"].as_array().into_iter().flatten().all(|t| {
                let has = case.cause.is_some_and(|cause| t["id"].as_str().and_then(|id| packs.tag("damage_type", id.trim_start_matches('#'))).is_some_and(|l| l.iter().any(|n| bare(n) == cause)));
                has == t["expected"].as_bool().unwrap_or(true)
            });
            let by = |v: &Value| v.is_null() || case.killer.as_ref().is_some_and(|b| entity(v, b, case, &packs));
            let straight = |v: &Value| v.is_null() || case.who(Some("direct_attacker")).is_some_and(|b| entity(v, b, case, &packs));
            // (A thing thrown is known by the harm it does.)
            let thrown = |v: &Value| case.direct.is_none() && case.cause.is_some_and(|c| ["entity_type", "minecraft:entity_type", "type"].iter().filter_map(|k| v[*k].as_str()).any(|k| bare(k) == c));
            case.cause.is_some() && tags && by(&p["source_entity"]) && (straight(&p["direct_entity"]) || thrown(&p["direct_entity"])) && p["is_direct"].as_bool().is_none_or(|d| d == case.direct.is_none())
        }
        _ => false,
    }
}

pub fn state_is(want: &Value, blocks: &crate::world::WorldBlocks, state: u16) -> bool {
    want.as_object().into_iter().flatten().all(|(k, want)| {
        let have = blocks.property(state, k).unwrap_or("");
        match want {
            Value::String(s) => s == have,
            Value::Object(_) => {
                let n = |v: &Value| v.as_f64().or_else(|| v.as_str()?.parse().ok());
                have.parse().is_ok_and(|have: f64| Range(n(&want["min"]), n(&want["max"])).holds(have))
            }
            other => have == other.to_string().as_str(),
        }
    })
}

/// Whether a place is as a pack asks.
fn place(p: &Value, shared: &Shared, pos: (f64, f64, f64), packs: &Packs) -> bool {
    let at = (pos.0.floor() as i32, pos.1.floor() as i32, pos.2.floor() as i32);
    let world = &shared.world;
    p.as_object().into_iter().flatten().all(|(key, v)| match key.as_str() {
        "position" => within(&v["x"], pos.0) && within(&v["y"], pos.1) && within(&v["z"], pos.2),
        "dimension" => v.as_str().is_some_and(|d| full(d) == shared.dimension_name()),
        "biomes" | "biome" => listed(packs, "worldgen/biome", v, &world.biome_at(at.0, at.1, at.2)),
        "structures" | "structure" => world.structure_at(at).is_some_and(|s| listed(packs, "worldgen/structure", v, &s)),
        "block" => {
            let Some(state) = world.block_at(at.0, at.1, at.2) else { return false };
            let blocks = world.blocks();
            (v["blocks"].is_null() || listed(packs, "block", &v["blocks"], blocks.name_of(state)))
                && state_is(&v["state"], blocks, state)
                && (v["nbt"].is_null() || nbt_of(&v["nbt"]).zip(super::data::block_nbt(shared, at)).is_some_and(|(want, have)| snbt::covers(&want, &have)))
        }
        "fluid" => {
            let Some(state) = world.block_at(at.0, at.1, at.2) else { return false };
            let blocks = world.blocks();
            let have = match blocks.fluid_of(state) {
                Some((crate::fluid::Fluid::Lava, source)) => if source == 0 { "lava" } else { "flowing_lava" },
                Some((_, source)) => if source == 0 { "water" } else { "flowing_water" },
                None if crate::fluid::holds_water(blocks, state) => "water",
                None => "empty",
            };
            v["fluids"].is_null() || listed(packs, "fluid", &v["fluids"], have)
        }
        "light" => world.light_at(at.0, at.1, at.2).is_some_and(|(sky, block)| within(&v["light"], f64::from(sky.max(block)))),
        "can_see_sky" => v.as_bool() == Some(world.light_at(at.0, at.1, at.2).is_some_and(|l| l.0 == 15)),
        "smokey" => {
            let blocks = world.blocks();
            let smoke = (1..=5).filter_map(|d| world.block_at(at.0, at.1 - d, at.2)).any(|s| blocks.name_of(s).ends_with("campfire") && blocks.property(s, "lit") == Some("true"));
            v.as_bool() == Some(smoke)
        }
        _ => false,
    })
}

/// NBT as a pack writes it: SNBT in a string, or a compound.
fn nbt_of(v: &Value) -> Option<Tag> {
    match v {
        Value::String(s) => snbt::parse(s).ok(),
        Value::Object(_) => Some(from_json(v)),
        _ => None,
    }
}

fn tag_number(tag: &Tag, key: &str) -> Option<f64> {
    tag.get(key).and_then(snbt::number)
}

/// Whether a being is as a pack asks.
fn entity(p: &Value, b: &Being, case: &Case<'_>, packs: &Packs) -> bool {
    let home = case.src.map(|s| b.home(s));
    let shared = home.as_deref().unwrap_or(case.shared);
    let seen = |id: i32| case.src.and_then(|s| super::select::by_id(s, b.dim, id));
    // (Reading all there is to know of one takes a while, so only when asked.)
    let nbt: std::cell::OnceCell<Option<Tag>> = std::cell::OnceCell::new();
    let nbt = || nbt.get_or_init(|| case.nbt(b)).as_ref();
    let has = |key: &str| nbt().and_then(|t| tag_number(t, key));
    let player = |v: &Value| {
        b.who == Who::Player && v.as_object().into_iter().flatten().all(|(key, v)| match key.as_str() {
            "type" => true,
            "level" => within(v, f64::from(crate::xp::level_of(b.xp))),
            "gamemode" => strings(v).contains(&["survival", "creative", "adventure", "spectator"][b.mode.clamp(0, 3) as usize]),
            "food" => within(&v["level"], has("foodLevel").unwrap_or(20.0)) && within(&v["saturation"], has("foodSaturationLevel").unwrap_or(0.0)),
            "advancements" => v.as_object().into_iter().flatten().all(|(id, want)| want.as_bool().is_some_and(|w| w == shared.advancements.has(shared, b.uuid, bare(id)).unwrap_or(false))),
            "recipes" => {
                let table = crate::crafting::table();
                v.as_object().into_iter().flatten().all(|(id, want)| table.named(id).is_some_and(|i| shared.players.with_book(b.uuid, |book| book.known.contains(&table.list[i].id)).unwrap_or(false) == want.as_bool().unwrap_or(true)))
            }
            "stats" => v.as_array().into_iter().flatten().all(|s| {
                let name = |k: &str| s[k].as_str().unwrap_or("").replace([':', '/'], ".");
                shared.statistics.named(b.uuid, &format!("{}:{}", name("type"), name("stat"))).is_some_and(|n| within(&s["value"], f64::from(n)))
            }),
            _ => false,
        })
    };
    p.as_object().into_iter().flatten().all(|(key, v)| match bare(key) {
        "type" | "entity_type" => listed(packs, "entity_type", v, b.kind),
        "nbt" => nbt_of(v).zip(nbt()).is_some_and(|(want, have)| snbt::covers(&want, have)),
        "location" => place(v, shared, b.pos, packs),
        "stepping_on" => place(v, shared, (b.pos.0, b.pos.1 - 0.2, b.pos.2), packs),
        "movement_affected_by" => place(v, shared, super::state::middle((b.pos.0.floor() as i32, (b.pos.1 - 0.500_001).floor() as i32, b.pos.2.floor() as i32)), packs),
        "movement" => {
            // (The game counts these in blocks a second.)
            let (x, y, z) = (b.goes.speed.0 * 20.0, b.goes.speed.1 * 20.0, b.goes.speed.2 * 20.0);
            v.as_object().into_iter().flatten().all(|(key, want)| within(want, match key.as_str() {
                "x" => x,
                "y" => y,
                "z" => z,
                "speed" => (x * x + y * y + z * z).sqrt(),
                "horizontal_speed" => x.hypot(z),
                "vertical_speed" => y.abs(),
                "fall_distance" => b.goes.fell,
                _ => return false,
            }))
        }
        "distance" => {
            let (dx, dy, dz) = (b.pos.0 - case.pos.0, b.pos.1 - case.pos.1, b.pos.2 - case.pos.2);
            within(&v["absolute"], (dx * dx + dy * dy + dz * dz).sqrt()) && within(&v["horizontal"], dx.hypot(dz)) && within(&v["x"], dx.abs()) && within(&v["y"], dy.abs()) && within(&v["z"], dz.abs())
        }
        "flags" => v.as_object().into_iter().flatten().all(|(flag, want)| {
            let is = match flag.as_str() {
                "is_flying" => b.goes.flying || b.goes.gliding,
                "is_sprinting" => b.goes.sprinting,
                "is_swimming" => b.goes.swimming,
                "is_on_ground" if b.who == Who::Player => b.goes.on_ground,
                "is_fall_flying" if b.who == Who::Player => b.goes.gliding,
                "is_sneaking" => shared.players.sneaking().contains(&b.uuid),
                "is_on_fire" => has("Fire").is_some_and(|n| n > 0.0),
                "is_baby" => has("Age").is_some_and(|n| n < 0.0) || has("IsBaby").is_some_and(|n| n > 0.0),
                "is_on_ground" => has("OnGround").is_some_and(|n| n > 0.0),
                "is_fall_flying" => has("FallFlying").is_some_and(|n| n > 0.0),
                "is_in_water" => shared.world.block_at(b.pos.0.floor() as i32, b.pos.1.floor() as i32, b.pos.2.floor() as i32).is_some_and(|s| crate::fluid::holds_water(shared.world.blocks(), s)),
                _ => false,
            };
            want.as_bool() == Some(is)
        }),
        "equipment" => {
            let Some(have) = nbt() else { return false };
            v.as_object().into_iter().flatten().all(|(slot, want)| {
                let worn = if slot == "mainhand" && b.who == Who::Player { have.get("SelectedItem") } else { have.get("equipment").and_then(|e| e.get(slot)) };
                item(want, &worn.and_then(crate::playerdata::item_from_tag).unwrap_or_else(|| vec![0]), packs)
            })
        }
        "effects" => {
            let on = nbt().and_then(|t| t.get("active_effects")).and_then(Tag::as_list).unwrap_or(&[]);
            v.as_object().into_iter().flatten().all(|(name, want)| on.iter().any(|e| {
                e.get("id").and_then(Tag::as_str).is_some_and(|id| bare(id) == bare(name))
                    && within(&want["amplifier"], tag_number(e, "amplifier").unwrap_or(0.0))
                    && within(&want["duration"], tag_number(e, "duration").unwrap_or(0.0))
                    && want["ambient"].as_bool().is_none_or(|a| a == tag_number(e, "ambient").is_some_and(|n| n > 0.0))
                    && want["visible"].as_bool().is_none_or(|a| a == tag_number(e, "show_particles").is_none_or(|n| n > 0.0))
            }))
        }
        "vehicle" if b.who == Who::Player => shared.mount_of(b.uuid).is_some_and(|(id, _)| v.as_object().is_some_and(serde_json::Map::is_empty) || seen(id).is_some_and(|m| entity(v, &m, case, packs))),
        "vehicle" => b.mount.and_then(seen).is_some_and(|m| entity(v, &m, case, packs)),
        "passenger" => b.riders.iter().filter_map(|id| seen(*id)).any(|m| entity(v, &m, case, packs)),
        "targeted_entity" => b.prey.zip(case.src).and_then(|(u, src)| super::select::again(src, u)).is_some_and(|m| entity(v, &m, case, packs)),
        "team" => shared.scoreboard.team_of(&b.holder()).is_some_and(|t| v.as_str() == Some(t.0.as_str())),
        "periodic_tick" => v.as_i64().is_some_and(|n| shared.world_ticks() % n.max(1) == 0),
        "entity_tags" => {
            let on = |t: &&str| b.tags.iter().any(|h| h == t);
            (v["any_of"].is_null() || strings(&v["any_of"]).iter().any(on)) && strings(&v["all_of"]).iter().all(on) && !strings(&v["none_of"]).iter().any(on)
        }
        "slots" => {
            let shelf = super::slots::Shelf::Being(b);
            v.as_object().into_iter().flatten().all(|(slot, want)| case.src.zip(super::slots::named(slot).ok()).is_some_and(|(src, slots)| shelf.look(src, &slots).iter().any(|(_, s)| item(want, s, packs))))
        }
        "components" | "predicates" => v.as_object().into_iter().flatten().all(|(name, want)| {
            // (What a creature is of its kind: `sheep/color`, `frog/variant`.)
            match bare(name).split_once('/') {
                Some((_, "color")) => {
                    let dye = has("Color").or_else(|| has("CollarColor"));
                    want.as_str().zip(dye).is_some_and(|(w, n)| crate::crafting::COLOURS.get(n as usize) == Some(&w))
                }
                Some((_, "variant")) => nbt().and_then(|t| t.get("variant").or_else(|| t.get("Type")).or_else(|| t.get("VillagerData")?.get("type"))).and_then(Tag::as_str).is_some_and(|h| strings(want).iter().any(|w| bare(w) == bare(h))),
                _ => nbt().and_then(|t| t.get("components")).and_then(|c| c.get(&full(name))).is_some_and(|h| *h == from_json(want)),
            }
        }),
        "type_specific/player" => player(v),
        "type_specific" if v["type"].as_str().map(bare) == Some("player") => player(v),
        "type_specific/sheep" => v["sheared"].as_bool().is_none_or(|s| s == has("Sheared").is_some_and(|n| n > 0.0)),
        "type_specific/fishing_hook" => v["in_open_water"].as_bool().is_none_or(|want| want == case.open_water),
        "type_specific/raider" => v["is_captain"].as_bool().is_none_or(|s| s == has("PatrolLeader").is_some_and(|n| n > 0.0)),
        "type_specific/cube_mob" => within(&v["size"], has("Size").unwrap_or(0.0) + 1.0),
        _ => false,
    })
}

/// Whether a stack is as a pack asks.
pub fn item(p: &Value, stack: &[u8], packs: &Packs) -> bool {
    let (name, count) = (crate::container::item_of(stack).and_then(item_name).unwrap_or("air"), count_of(stack));
    if !(p["items"].is_null() || listed(packs, "item", &p["items"], name)) || !within(&p["count"], f64::from(count)) {
        return false;
    }
    let old_way = |k: &str| p[k].as_object().is_some_and(|o| !o.is_empty());
    if !old_way("components") && !old_way("predicates") {
        return true;
    }
    let whole = Stack::from_raw(stack);
    let have = |k: &str| crate::iteminfo::component(&whole, k);
    p["components"].as_object().into_iter().flatten().all(|(k, want)| have(k).is_some_and(|h| same_component(bare(k), &from_json(want), &h))) && p["predicates"].as_object().into_iter().flatten().all(|(k, want)| match bare(k) {
        "damage" => {
            let (worn, most) = (f64::from(crate::enchant::damage(&whole)), crate::iteminfo::uses(&whole).map_or(0.0, f64::from));
            most > 0.0 && within(&want["damage"], worn) && within(&want["durability"], most - worn)
        }
        kind @ ("enchantments" | "stored_enchantments") => {
            let on: Vec<(String, f64)> = match &have(kind) {
                Some(Tag::Compound(f)) => f.iter().filter_map(|(n, l)| Some((bare(n).to_owned(), snbt::number(l)?))).collect(),
                _ => Vec::new(),
            };
            want.as_array().into_iter().flatten().all(|w| on.iter().any(|(n, l)| (w["enchantments"].is_null() || listed(packs, "enchantment", &w["enchantments"], n)) && within(&w["levels"], *l)))
        }
        "potion_contents" => have("potion_contents").is_some_and(|c| {
            // (Older packs name the potions alone.)
            let potions = if want.is_object() { &want["potions"] } else { want };
            let effect = |w: &Value, e: &crate::effects::Effect| {
                let name = crate::effects::effect_name(e.id).unwrap_or("");
                w.as_object().into_iter().flatten().find(|(n, _)| bare(n) == name).is_some_and(|(_, w)| {
                    let shown = |key: &str, flag: u8, on: bool| w[key].as_bool().is_none_or(|a| a == ((e.how & flag != 0) == on));
                    within(&w["amplifier"], f64::from(e.amplifier)) && within(&w["duration"], f64::from(e.ticks)) && shown("ambient", crate::effects::Effect::AMBIENT, true) && shown("visible", crate::effects::Effect::UNSEEN, false)
                })
            };
            (potions.is_null() || c.get("potion").unwrap_or(&c).as_str().is_some_and(|n| listed(packs, "potion", potions, n)))
                && (want["effects"].is_null() || collection(&want["effects"], &crate::effects::effects_of_stack(stack), &effect))
        }),
        "custom_data" => nbt_of(want).zip(have("custom_data")).is_some_and(|(w, h)| snbt::covers(&w, &h)),
        kind @ ("container" | "bundle_contents") => have(kind).is_some_and(|h| {
            // (Only what is there counts, not the empty places.)
            let inside: Vec<Vec<u8>> = h.as_list().into_iter().flatten().filter_map(|t| crate::playerdata::item_from_tag(t.get("item").filter(|_| kind == "container").unwrap_or(t))).collect();
            collection(&want["items"], &inside, &|w, s| item(w, s, packs))
        }),
        "firework_explosion" => have(k).is_some_and(|h| explosion(want, &h)),
        "fireworks" => have(k).is_some_and(|h| {
            let all: Vec<Tag> = h.get("explosions").and_then(Tag::as_list).unwrap_or(&[]).to_vec();
            collection(&want["explosions"], &all, &explosion) && within(&want["flight_duration"], h.get("flight_duration").and_then(Tag::as_number).unwrap_or(0.0))
        }),
        kind @ ("writable_book_content" | "written_book_content") => have(kind).is_some_and(|h| {
            // (A page, like the title, may be kept with its filtered text beside it.)
            let raw = |t: &Tag| t.get("raw").unwrap_or(t).clone();
            let pages: Vec<Tag> = h.get("pages").and_then(Tag::as_list).unwrap_or(&[]).iter().map(raw).collect();
            let word = |k: &str| want[k].is_null() || h.get(k).map(raw).is_some_and(|t| t.as_str() == want[k].as_str());
            collection(&want["pages"], &pages, &|w, page| same(&from_json(w), page))
                && (kind == "writable_book_content" || word("author") && word("title") && within(&want["generation"], h.get("generation").and_then(Tag::as_number).unwrap_or(0.0)) && flag_is(&want["resolved"], h.get("resolved")))
        }),
        "attribute_modifiers" => have(k).is_some_and(|h| {
            let all: Vec<Tag> = h.as_list().unwrap_or(&[]).to_vec();
            let word = |t: &Tag, k: &str| t.get(k).and_then(Tag::as_str).map(str::to_owned);
            collection(&want["modifiers"], &all, &|w, m| {
                (w["attribute"].is_null() || word(m, "type").is_some_and(|n| listed(packs, "attribute", &w["attribute"], bare(&n))))
                    && (w["id"].is_null() || w["id"].as_str().map(full) == word(m, "id").map(|i| full(&i)))
                    && within(&w["amount"], m.get("amount").and_then(Tag::as_number).unwrap_or(0.0))
                    && (w["operation"].is_null() || w["operation"].as_str() == word(m, "operation").as_deref())
                    && (w["slot"].is_null() || w["slot"].as_str() == Some(word(m, "slot").as_deref().unwrap_or("any")))
            })
        }),
        "jukebox_playable" => have(k).is_some_and(|h| want["song"].is_null() || h.get("song").unwrap_or(&h).as_str().is_some_and(|s| listed(packs, "jukebox_song", &want["song"], bare(s)))),
        "villager/variant" => have(k).is_some_and(|h| h.as_str().is_some_and(|n| listed(packs, "villager_type", want, bare(n)))),
        "trim" => have("trim").is_some_and(|t| ["material", "pattern"].iter().all(|k| want[*k].is_null() || t.get(k).and_then(Tag::as_str).is_some_and(|h| strings(&want[*k]).iter().any(|w| bare(w) == bare(h))))),
        // Whether it has the component at all.
        other => want.as_object().is_some_and(serde_json::Map::is_empty) && have(other).is_some(),
    })
}

/// Whether two pieces of NBT say the same, whatever kinds of numbers they are written with.
pub fn same(a: &Tag, b: &Tag) -> bool {
    match (a, b) {
        (Tag::Compound(x), Tag::Compound(y)) => x.len() == y.len() && x.iter().all(|(k, v)| b.get(k).is_some_and(|w| same(v, w))),
        (Tag::List(x), Tag::List(y)) => x.len() == y.len() && x.iter().zip(y).all(|(v, w)| same(v, w)),
        // (What was a whole number to one was a float to the other: 0.1 and 0.1f are the same.)
        _ => a == b || snbt::number(a).zip(snbt::number(b)).is_some_and(|(x, y)| x == y || x as f32 == y as f32),
    }
}

/// Whether a component is just what is asked for, as the game would write both.
pub fn same_component(name: &str, want: &Tag, have: &Tag) -> bool {
    let plain = |t: &Tag| {
        let data = crate::components::from_nbt(Some(&Tag::Compound(vec![(full(name), t.clone())])));
        crate::components::own(&data, name).flatten()
    };
    same(want, have) || plain(want).is_some_and(|w| same(&w, have) || plain(have).is_some_and(|h| same(&w, &h)))
}

/// Whether a list is as asked: what it `contains`, how many pass each test (`count`) and how
/// many there are (`size`): the game's `CollectionPredicate`.
fn collection<T>(want: &Value, all: &[T], fits: &dyn Fn(&Value, &T) -> bool) -> bool {
    want["contains"].as_array().into_iter().flatten().all(|w| all.iter().any(|t| fits(w, t)))
        && want["count"].as_array().into_iter().flatten().all(|w| within(&w["count"], all.iter().filter(|t| fits(&w["test"], t)).count() as f64))
        && within(&want["size"], all.len() as f64)
}

fn flag_is(want: &Value, have: Option<&Tag>) -> bool {
    let want = want.as_bool().or_else(|| want.as_f64().map(|n| n != 0.0));
    want.is_none_or(|w| w == have.and_then(Tag::as_number).is_some_and(|n| n != 0.0))
}

fn explosion(want: &Value, have: &Tag) -> bool {
    (want["shape"].is_null() || want["shape"].as_str() == have.get("shape").and_then(Tag::as_str)) && flag_is(&want["has_twinkle"], have.get("has_twinkle")) && flag_is(&want["has_trail"], have.get("has_trail"))
}

/// The part of a table, pool or entry that says when it is for, in either of its spellings.
fn meets(v: &Value, case: &Case<'_>) -> bool {
    let c = if v["conditions"].is_array() { &v["conditions"] } else { &v["condition"] };
    c.is_null() || holds(c, case)
}

fn modifiers(v: &Value) -> &Value {
    if v["modifier"].is_null() { &v["functions"] } else { &v["modifier"] }
}

/// One thing a pool may give, with what makes it: its entry, and the item, for one of a tag's.
type Chance<'v> = (&'v Value, Option<i32>);

/// Lists what an entry comes to, and says whether it was any good.
fn expand<'v>(e: &'v Value, case: &Case<'_>, out: &mut Vec<Chance<'v>>) -> bool {
    if !meets(e, case) {
        return false;
    }
    let children = || e["children"].as_array().into_iter().flatten();
    match kind(e) {
        Some("alternatives") => children().any(|c| expand(c, case, out)),
        Some("sequence") => children().all(|c| expand(c, case, out)),
        Some("group") => {
            for c in children() {
                expand(c, case, out);
            }
            true
        }
        Some("tag") if e["expand"] == true => {
            out.extend(tagged(e, case).into_iter().map(|i| (e, Some(i))));
            true
        }
        _ => {
            out.push((e, None));
            true
        }
    }
}

fn tagged(e: &Value, case: &Case<'_>) -> Vec<i32> {
    let packs = case.shared().script.packs();
    let names = match e["name"].as_str() {
        Some(name) => packs.tag("item", name.trim_start_matches('#')).unwrap_or_default(),
        None => all_of(&packs, "item", &e["items"]),
    };
    names.iter().filter_map(|n| item_named(n)).collect()
}

/// Rolls a table that is written out.
fn table(t: &Value, case: &Case<'_>, out: &mut Vec<Vec<u8>>) {
    if !meets(t, case) {
        return;
    }
    let from = out.len();
    for pool in t["pools"].as_array().into_iter().flatten().filter(|p| meets(p, case)) {
        let start = out.len();
        let rolls = if pool["rolls"].is_null() { 1.0 } else { number(&pool["rolls"], case, true) } + (number(&pool["bonus_rolls"], case, false) * case.luck).floor();
        for _ in 0..rolls.clamp(0.0, 1.0e4) as u32 {
            let mut chances = Vec::new();
            for e in pool["entries"].as_array().into_iter().flatten() {
                expand(e, case, &mut chances);
            }
            let weight = |e: &Value| (e["weight"].as_f64().unwrap_or(1.0) + e["quality"].as_f64().unwrap_or(0.0) * case.luck).floor().max(0.0);
            chances.retain(|c| weight(c.0) > 0.0);
            let mut pick = case.unit() * chances.iter().map(|c| weight(c.0)).sum::<f64>();
            let Some((e, one)) = chances.iter().find(|c| { pick -= weight(c.0); pick < 0.0 }) else { continue };
            let first = out.len();
            match (kind(e), one) {
                (_, Some(item)) => out.push(stack_of(*item, 1)),
                (Some("item"), _) => out.extend(e["name"].as_str().and_then(|n| item_named(bare(n))).map(|i| stack_of(i, 1))),
                (Some("tag"), _) => out.extend(tagged(e, case).into_iter().map(|i| stack_of(i, 1))),
                // What a shattered pot was made of.
                (Some("dynamic"), _) if e["name"].as_str().map(bare) == Some("sherds") => {
                    if let Some(sherds) = case.block().and_then(|t| t.get("sherds").cloned()) {
                        out.extend(["left", "back", "front", "right"].iter().filter_map(|side| crate::playerdata::item_from_tag(sherds.get(side)?)));
                    }
                }
                (Some("loot_table"), _) => {
                    let value = if e["value"].is_null() { &e["name"] } else { &e["value"] };
                    case.within(|| match value {
                        Value::String(name) => out.extend(named(name, case).unwrap_or_default()),
                        inline => table(inline, case, out),
                    });
                }
                _ => {}
            }
            change_all(out, first, modifiers(e), case);
        }
        change_all(out, start, modifiers(pool), case);
    }
    change_all(out, from, modifiers(t), case);
}

fn change_all(out: &mut [Vec<u8>], from: usize, f: &Value, case: &Case<'_>) {
    if !f.is_null() {
        for stack in out[from..].iter_mut().filter(|s| count_of(s) > 0) {
            *stack = change(stack, f, case);
        }
    }
}

/// What a table of this name gives now: a pack's, or else the game's own. `None` if there is none.
pub fn named(name: &str, case: &Case<'_>) -> Option<Vec<Vec<u8>>> {
    let t = case.shared().script.packs().loot(name).or_else(|| of_game(bare(name)))?;
    let mut out = Vec::new();
    case.within(|| table(&t, case, &mut out));
    // What is more than a stack comes as more than one.
    Some(out.into_iter().filter(|s| count_of(s) > 0).flat_map(|s| {
        let most = crate::iteminfo::most(&crate::menu::Stack::from_raw(&s)).max(1);
        let n = count_of(&s);
        (0..n.div_ceil(most)).filter_map(|i| with_count(&s, most.min(n - i * most))).collect::<Vec<_>>()
    }).collect())
}

/// What a container of `slots` slots a structure put down holds (`LootTable.fill`): the same whenever it
/// is first looked into. Bigger stacks are shared out while there is room, and all are scattered.
pub fn chest(shared: &Shared, name: &str, seed: u64, pos: (i32, i32, i32), slots: usize) -> Vec<Vec<u8>> {
    let seed = seed ^ (pos.0 as u64).wrapping_mul(0x9E37_79B9) ^ ((pos.1 as u64) << 40) ^ (pos.2 as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F);
    let case = Case { seed: Some(std::cell::Cell::new(seed)), ..Case::at(shared, super::state::middle(pos)) };
    let (mut many, mut done): (Vec<Vec<u8>>, Vec<Vec<u8>>) = named(name, &case).unwrap_or_default().into_iter().partition(|s| count_of(s) > 1);
    while slots > done.len() + many.len() && !many.is_empty() {
        let stack = many.swap_remove(case.below(many.len()));
        let n = count_of(&stack);
        let part = 1 + case.below((n / 2) as usize) as u32;
        for n in [n - part, part] {
            let Some(s) = with_count(&stack, n) else { continue };
            if n > 1 && case.unit() < 0.5 { many.push(s) } else { done.push(s) }
        }
    }
    done.append(&mut many);
    let mut out = vec![crate::blockentity::EMPTY.to_vec(); slots];
    let mut free: Vec<usize> = (0..slots).collect();
    while !free.is_empty() && !done.is_empty() {
        let slot = free.swap_remove(case.below(free.len()));
        out[slot] = done.swap_remove(case.below(done.len()));
    }
    out
}

/// What a block drops, broken with a tool, by the world (no tool) or by an explosion.
pub fn block(shared: &Shared, pos: (i32, i32, i32), state: u16, tool: Option<&Stack>, kept: Option<Tag>, blast: Option<f32>) -> Vec<Vec<u8>> {
    // (Snow and chorus flowers are for somebody: anybody will do.)
    let me = tool.map(|_| Being::nobody());
    let case = Case { me, tool: Some(tool.map_or_else(|| vec![0], Stack::to_raw)), state: Some(state), kept, blast, whole: tool.is_some(), ..Case::at(shared, super::state::middle(pos)) };
    let name = shared.world.blocks().name_of(state);
    // Wall torches and the like have no table of their own.
    let own = |n: &str| named(&format!("blocks/{n}"), &case);
    own(name).or_else(|| own(&name.replacen("wall_", "", 1))).unwrap_or_default()
}

/// What picking something off a block gives (the game's `harvest/` tables).
pub fn harvest(shared: &Shared, name: &str, pos: (i32, i32, i32), state: u16) -> Vec<Vec<u8>> {
    named(name, &Case { state: Some(state), ..Case::at(shared, super::state::middle(pos)) }).unwrap_or_default()
}

/// What a table the game rolls for something gives: fishing, bartering, trials.
pub fn gift(shared: &Shared, name: &str, pos: (f64, f64, f64)) -> Vec<Vec<u8>> {
    named(name, &Case::at(shared, pos)).unwrap_or_default()
}

/// What a table gives a player who opened something with what they hold, with their luck.
pub fn for_player(shared: &Shared, name: &str, pos: (f64, f64, f64), who: uuid::Uuid, tool: Vec<u8>) -> Vec<Vec<u8>> {
    named(name, &Case { me: super::select::player_of(shared, who), tool: Some(tool), luck: shared.players.attribute(who, "luck"), ..Case::at(shared, pos) }).unwrap_or_default()
}

/// The same with dice that always fall the same way for a seed.
pub fn gift_of(shared: &Shared, name: &str, seed: u64, pos: (f64, f64, f64)) -> Vec<Vec<u8>> {
    named(name, &Case { seed: Some(std::cell::Cell::new(seed)), ..Case::at(shared, pos) }).unwrap_or_default()
}

/// One that has just died, as it was.
pub struct Fallen {
    pub seen: crate::mobs::script::Seen,
    pub nbt: Tag,
    pub cause: &'static str,
    /// Who struck the last blow, by entity id.
    pub by: Option<i32>,
}

/// What a table gives that asks about a creature (its `this`): shearing it, or a charged
/// creeper's blast that killed it. `None` where the table is not to be had or gives nothing.
pub fn about(shared: &Shared, name: &str, f: &Fallen) -> Option<Vec<Vec<u8>>> {
    let case = Case { me: Some(super::select::creature(f.seen.clone(), shared.dim)), was: Some(f.nbt.clone()), cause: Some(f.cause), ..Case::at(shared, f.seen.pos) };
    named(name, &case).filter(|given| !given.is_empty())
}

/// What a dead creature drops. (Nothing may be held of the creatures.)
pub fn creature(shared: &Shared, f: &Fallen) -> Vec<Vec<u8>> {
    let src = shared.arc().map(|s| Source::server(&s, "Server"));
    // A player's blow counts for five seconds, whatever it was that finished it.
    let by = f.by.or_else(|| shared.script.player_behind(f.seen.id, shared.world_ticks()));
    let killer = src.as_ref().zip(by).and_then(|(src, id)| super::select::by_id(src, shared.dim, id));
    let tool = src.as_ref().zip(killer.as_ref()).and_then(|(src, k)| super::data::being_nbt(src, k)).and_then(|t| {
        let held = t.get("SelectedItem").or_else(|| t.get("equipment").and_then(|e| e.get("mainhand")));
        held.and_then(crate::playerdata::item_from_tag)
    });
    let name = format!("entities/{}", f.seen.kind);
    let case = Case { src: src.as_ref(), me: Some(super::select::creature(f.seen.clone(), shared.dim)), was: Some(f.nbt.clone()), killer, tool, cause: Some(f.cause), ..Case::at(shared, f.seen.pos) };
    named(&name, &case).unwrap_or_default()
}

fn dyes(stack: &[u8], case: &Case<'_>, n: usize) -> Vec<u8> {
    let picks: Vec<usize> = (0..n.min(64)).map(|_| case.below(16)).collect();
    crate::crafting::dyed(&Stack::from_raw(stack), &picks).map_or_else(|| stack.to_vec(), |s| s.to_raw())
}

/// The components of a stack, as the game writes them, for `f` to change.
fn edit(stack: &[u8], f: impl FnOnce(&mut Vec<(String, Tag)>)) -> Vec<u8> {
    let Some(Tag::Compound(mut tag)) = crate::playerdata::item_tag(0, stack) else { return stack.to_vec() };
    tag.retain(|(k, _)| k != "titan_stack");
    let mut parts = match tag.iter().position(|(k, _)| k == "components").map(|i| tag.remove(i).1) {
        Some(Tag::Compound(c)) => c,
        _ => Vec::new(),
    };
    f(&mut parts);
    if !parts.is_empty() {
        tag.push(("components".to_owned(), Tag::Compound(parts)));
    }
    crate::playerdata::item_from_tag(&Tag::Compound(tag)).unwrap_or_else(|| stack.to_vec())
}

fn set(parts: &mut Vec<(String, Tag)>, name: &str, value: Tag) {
    snbt::put(parts, &full(name), value);
}

fn take(parts: &[(String, Tag)], name: &str) -> Option<Tag> {
    let name = full(name);
    parts.iter().find(|(k, _)| *k == name).map(|(_, v)| v.clone())
}

fn list(tag: Option<Tag>) -> Vec<Tag> {
    match tag {
        Some(Tag::List(l)) => l,
        Some(other @ (Tag::IntArray(_) | Tag::ByteArray(_) | Tag::LongArray(_))) => snbt::entries(&other),
        _ => Vec::new(),
    }
}

/// `ListOperation`: how a list a modifier gives goes with the one there is.
fn joined(old: Vec<Tag>, new: Vec<Tag>, how: &Value, most: usize) -> Vec<Tag> {
    let from = how["offset"].as_u64().unwrap_or(0) as usize;
    let made: Vec<Tag> = match how["mode"].as_str().map_or("replace_all", bare) {
        "append" => old.iter().cloned().chain(new).collect(),
        "insert" | "replace_section" if from > old.len() => return old,
        "insert" => old[..from].iter().cloned().chain(new).chain(old[from..].iter().cloned()).collect(),
        "replace_section" => {
            let on = (from + how["size"].as_u64().map_or(new.len(), |n| n as usize)).min(old.len());
            old[..from].iter().cloned().chain(new).chain(old[on..].iter().cloned()).collect()
        }
        _ => new,
    };
    if made.len() > most { old } else { made }
}

/// The same for a list written with how it goes in (`{values, mode}`).
fn alone(old: Vec<Tag>, v: &Value, make: impl Fn(&Value) -> Tag) -> Vec<Tag> {
    if v.is_null() {
        return old;
    }
    let values = if v.is_array() { v } else { &v["values"] };
    joined(old, values.as_array().into_iter().flatten().map(make).collect(), v, usize::MAX)
}

/// Text a modifier gives, with its scores and names filled in for `entity` if it names one.
fn text(v: &Value, f: &Value, case: &Case<'_>) -> Option<Tag> {
    let tag = from_json(v);
    match f["entity"].as_str().and_then(|e| case.who(Some(e))) {
        Some(b) => super::rich::tidy(&tag, super::rich::Eyes { src: case.src.map(|s| s.at(b)).as_ref(), reader: None }).ok(),
        None => super::rich::sound(&tag),
    }
}

fn enchantments(v: &Value, case: &Case<'_>) -> Vec<i32> {
    if v.is_null() {
        return crate::enchant::all();
    }
    all_of(&case.shared().script.packs(), "enchantment", v).iter().filter_map(|n| crate::enchant::named(n)).map(|e| e.id).collect()
}

/// A stack as a component holds one.
fn held(stack: &[u8]) -> Option<Tag> {
    let Some(Tag::Compound(mut f)) = crate::playerdata::item_tag(0, stack) else { return None };
    f.retain(|(k, _)| k != "Slot" && k != "titan_stack");
    Some(Tag::Compound(f))
}

/// What a modifier makes of a stack.
pub fn change(stack: &[u8], f: &Value, case: &Case<'_>) -> Vec<u8> {
    case.within(|| changed(stack, f, case)).unwrap_or_else(|| stack.to_vec())
}

fn changed(stack: &[u8], f: &Value, case: &Case<'_>) -> Vec<u8> {
    let same = || stack.to_vec();
    match f {
        Value::Array(all) => return all.iter().fold(stack.to_vec(), |s, f| change(&s, f, case)),
        Value::String(id) => return case.shared().script.packs().modifier(id).map_or_else(same, |f| change(stack, &f, case)),
        _ => {}
    }
    if !meets(f, case) {
        return same();
    }
    let count = |n: f64| { let n = n.clamp(0.0, f64::from(MOST)) as u32; if n == 0 { vec![0] } else { with_count(stack, n).unwrap_or_else(same) } };
    let have = f64::from(count_of(stack));
    let whole = || Stack::from_raw(stack);
    let name = crate::container::item_of(stack).and_then(item_name).unwrap_or("air");
    match kind(f) {
        Some("set_count") => count(number(&f["count"], case, true) + if f["add"] == true { have } else { 0.0 }),
        Some("limit_count") => {
            let end = |k: &str| if f["limit"][k].is_null() { None } else { Some(number(&f["limit"][k], case, true)) };
            if !f["limit"].is_object() || f["limit"].get("type").is_some() {
                return count(number(&f["limit"], case, true));
            }
            count(end("max").into_iter().fold(end("min").into_iter().fold(have, f64::max), f64::min))
        }
        Some("enchanted_count_increase" | "looting_enchant") => {
            let level = if f["enchantment"].is_null() { case.killers_level(&Value::from("looting")) } else { case.killers_level(&f["enchantment"]) };
            let more = (f64::from(level) * number(&f["count"], case, false)).round();
            let limit = f["limit"].as_f64().filter(|l| *l > 0.0).unwrap_or(f64::INFINITY);
            if level > 0 { count((have + more).min(limit)) } else { same() }
        }
        Some("apply_bonus") => {
            if case.tool.is_none() {
                return same();
            }
            let level = f64::from(case.tool_level(&f["enchantment"]));
            let p = |k: &str| f["parameters"][k].as_f64().unwrap_or(0.0);
            count(match f["formula"].as_str().map(bare) {
                Some("uniform_bonus_count") => have + case.below((p("bonusMultiplier") * level) as usize + 1) as f64,
                Some("binomial_with_bonus_count") => have + (0..(level + p("extra")) as u32).filter(|_| case.unit() < p("probability")).count() as f64,
                _ if level > 0.0 => have * case.below(level as usize + 2).max(1) as f64,
                _ => have,
            })
        }
        Some("explosion_decay") => match case.blast {
            Some(r) => count(f64::from((0..have as u32).filter(|_| case.unit() <= 1.0 / f64::from(r)).count() as u32)),
            None => same(),
        },
        Some("discard") => vec![0],
        Some("sequence") => change(stack, &f["functions"], case),
        Some("filtered") => {
            let packs = case.shared().script.packs();
            let next = if item(&f["item_filter"], stack, &packs) { if f["on_pass"].is_null() { &f["modifier"] } else { &f["on_pass"] } } else { &f["on_fail"] };
            if next.is_null() { same() } else { change(stack, next, case) }
        }
        Some("set_item") => match f["item"].as_str().and_then(|n| item_named(bare(n))) {
            Some(item) => Stack { item, ..whole() }.to_raw(),
            None => same(),
        },
        Some("set_damage") => {
            let s = whole();
            let Some(most) = crate::iteminfo::uses(&s).filter(|m| *m > 0) else { return same() };
            let left = if f["add"] == true { 1.0 - f64::from(crate::enchant::damage(&s)) / f64::from(most) } else { 0.0 };
            crate::enchant::with_damage(&s, ((1.0 - (number(&f["damage"], case, false) + left).clamp(0.0, 1.0)) * f64::from(most)).floor() as u32).to_raw()
        }
        Some("set_enchantments") => {
            let mut s = whole();
            if name == "book" {
                s.item = item_named("enchanted_book").unwrap_or(s.item);
            }
            let mut on = crate::enchant::of(&s);
            for (n, level) in f["enchantments"].as_object().into_iter().flatten() {
                let Some(e) = crate::enchant::named(n) else { continue };
                let old = on.iter().find(|o| o.0 == e.id).map_or(0, |o| o.1);
                on.retain(|o| o.0 != e.id);
                let level = (number(level, case, true) as i32 + if f["add"] == true { old } else { 0 }).clamp(0, 255);
                if level > 0 {
                    on.push((e.id, level));
                }
            }
            crate::enchant::replace(&s, &on).to_raw()
        }
        Some("enchant_with_levels") => {
            let mut dice = case;
            let options = enchantments(&f["options"], case);
            let levels = number(&f["levels"], case, true) as i32;
            let chosen = crate::enchant::select(&mut dice, &whole(), levels, &options);
            if f["include_additional_cost_component"] == true && levels > 0 {
                case.price.set(levels);
            }
            crate::enchant::apply(&whole(), &chosen).to_raw()
        }
        Some("enchant_randomly") => {
            let any = name == "book" || f["only_compatible"] == false;
            let list = if f["options"].is_null() { &f["enchantments"] } else { &f["options"] };
            let options: Vec<_> = enchantments(list, case).into_iter().filter_map(crate::enchant::get).filter(|e| any || e.supports(whole().item)).collect();
            if options.is_empty() {
                return same();
            }
            let e = options[case.below(options.len())];
            let level = 1 + case.below(e.max_level.max(1) as usize) as i32;
            if f["include_additional_cost_component"] == true {
                case.price.set(2 + case.below(5 + level as usize * 10) as i32 + 3 * level);
            }
            crate::enchant::apply(&whole(), &[(e.id, level)]).to_raw()
        }
        Some("furnace_smelt") => {
            let table = crate::crafting::table();
            let Some((item, each)) = table.cook(whole().item, 0).and_then(|r| r.cooked_into()) else { return same() };
            let n = if f["use_input_count"] == false { 1.0 } else { have } * f64::from(each);
            stack_of(item, (n as u32).min(crate::iteminfo::max_stack(item)))
        }
        Some("exploration_map") => {
            let packs = case.shared().script.packs();
            let structures = all_of(&packs, "worldgen/structure", &match f["destination"].as_str() {
                Some(tag) => Value::from(format!("#{}", tag.trim_start_matches('#'))),
                None => Value::from("#minecraft:on_treasure_maps"),
            });
            let structures: Vec<&str> = structures.iter().map(String::as_str).collect();
            let spec = crate::trades::MapSpec {
                item: item_named(if name == "map" { "filled_map" } else { name }).unwrap_or_default(),
                decoration: f["decoration"].as_str().map_or("woodland_mansion", bare),
                structures: &structures,
                zoom: f["zoom"].as_u64().unwrap_or(2) as u8,
                rings: f["search_radius"].as_i64().unwrap_or(50) as i32,
                skip: f["skip_existing_chunks"] != false,
                name: None,
            };
            let made = case.shared().maps.explorer(case.shared(), case.cell(), &spec);
            made.map_or_else(same, |m| m.to_raw())
        }
        Some("set_random_dyes") => dyes(stack, case, number(&f["number_of_dyes"], case, true).max(0.0) as usize),
        other => edit(stack, |parts| components(other, parts, name, f, case)),
    }
}

/// The modifiers that change a stack's components.
fn components(kind: Option<&str>, parts: &mut Vec<(String, Tag)>, name: &str, f: &Value, case: &Case<'_>) {
    let id = |v: &Value| v.as_str().map(|s| Tag::String(full(s)));
    let packs = case.shared().script.packs();
    match kind {
        Some("set_components") => for (k, v) in f["components"].as_object().into_iter().flatten() {
            match k.strip_prefix('!') {
                Some(gone) => { let gone = full(gone); parts.retain(|(k, _)| *k != gone) }
                None => set(parts, k, from_json(v)),
            }
        },
        Some("set_custom_data") => if let Some(new) = nbt_of(&f["tag"]) {
            let mut data = take(parts, "custom_data").unwrap_or_else(|| Tag::Compound(Vec::new()));
            snbt::merge(&mut data, &new);
            set(parts, "custom_data", data);
        },
        Some("set_name") => if let Some(t) = text(&f["name"], f, case) {
            set(parts, if f["target"] == "item_name" { "item_name" } else { "custom_name" }, t);
        },
        Some("set_lore") => {
            let new = f["lore"].as_array().into_iter().flatten().filter_map(|l| text(l, f, case)).collect();
            let lore = joined(list(take(parts, "lore")), new, f, 256);
            set(parts, "lore", Tag::List(lore));
        }
        Some("copy_name") => {
            let named = match f["source"].as_str() {
                Some("block_entity") => case.block().and_then(|t| t.get("CustomName").cloned()),
                who => case.who(who).and_then(|b| match b.who {
                    Who::Player => Some(Tag::String(b.name.clone())),
                    _ => case.nbt(b).and_then(|t| t.get("CustomName").cloned()),
                }),
            };
            if let Some(t) = named {
                set(parts, "custom_name", t);
            }
        }
        Some("fill_player_head") => if let Some(b) = case.who(f["entity"].as_str()).filter(|b| b.who == Who::Player && name == "player_head") {
            let u = b.uuid.as_u128();
            set(parts, "profile", crate::nbt::compound([("name", Tag::String(b.name.clone())), ("id", Tag::IntArray(vec![(u >> 96) as i32, (u >> 64) as i32, (u >> 32) as i32, u as i32]))]));
        },
        Some("set_potion") => potion(parts, id(&f["id"])),
        Some("set_random_potion") => {
            let all: Vec<String> = if f["options"].is_null() { crate::effects::potion_names().map(str::to_owned).collect() } else { all_of(&packs, "potion", &f["options"]) };
            if !all.is_empty() {
                potion(parts, Some(Tag::String(full(&all[case.below(all.len())]))));
            }
        }
        Some("set_ominous_bottle_amplifier") => set(parts, "ominous_bottle_amplifier", Tag::Int(number(&f["amplifier"], case, true).clamp(0.0, 4.0) as i32)),
        Some("set_instrument") => {
            let all = all_of(&packs, "instrument", &f["options"]);
            if !all.is_empty() {
                set(parts, "instrument", Tag::String(full(&all[case.below(all.len())])));
            }
        }
        Some("set_stew_effect") => {
            let all = f["effects"].as_array().map_or(&[][..], Vec::as_slice);
            if name != "suspicious_stew" || all.is_empty() {
                return;
            }
            let e = &all[case.below(all.len())];
            let Some(effect) = id(&e["type"]) else { return };
            let at_once = matches!(effect.as_str().map(bare), Some("instant_health" | "instant_damage" | "saturation"));
            let time = number(&e["duration"], case, true) as i32 * if at_once { 1 } else { 20 };
            let mut on = list(take(parts, "suspicious_stew_effects"));
            on.push(crate::nbt::compound([("id", effect), ("duration", Tag::Int(time))]));
            set(parts, "suspicious_stew_effects", Tag::List(on));
        }
        Some("set_attributes") => {
            let mut on = if f["replace"] == false { list(take(parts, "attribute_modifiers")) } else { Vec::new() };
            for m in f["modifiers"].as_array().into_iter().flatten() {
                let slots = strings(&m["slot"]);
                let (Some(id), Some(attribute), false) = (id(&m["id"]), id(&m["attribute"]), slots.is_empty()) else { continue };
                // One of the same name for the same attribute gives way.
                on.retain(|o| o.get("id") != Some(&id) || o.get("type") != Some(&attribute));
                on.push(crate::nbt::compound([
                    ("type", attribute),
                    ("id", id),
                    ("amount", Tag::Double(number(&m["amount"], case, false))),
                    ("operation", Tag::String(m["operation"].as_str().unwrap_or("add_value").to_owned())),
                    ("slot", Tag::String(slots[case.below(slots.len())].to_owned())),
                ]));
            }
            set(parts, "attribute_modifiers", Tag::List(on));
        }
        Some("set_banner_pattern") => {
            let mut on = if f["append"] == true { list(take(parts, "banner_patterns")) } else { Vec::new() };
            on.extend(f["patterns"].as_array().into_iter().flatten().map(from_json));
            set(parts, "banner_patterns", Tag::List(on));
        }
        Some("set_fireworks") => {
            let old = take(parts, "fireworks");
            let on = alone(list(old.as_ref().and_then(|o| o.get("explosions")).cloned()), &f["explosions"], from_json);
            let flight = f["flight_duration"].as_i64().unwrap_or_else(|| old.as_ref().and_then(|o| tag_number(o, "flight_duration")).unwrap_or(0.0) as i64);
            set(parts, "fireworks", crate::nbt::compound([("explosions", Tag::List(on)), ("flight_duration", Tag::Byte(flight as i8))]));
        }
        Some("set_firework_explosion") => {
            let mut star = match take(parts, "firework_explosion") {
                Some(Tag::Compound(s)) => s,
                _ => vec![("shape".to_owned(), Tag::String("small_ball".to_owned()))],
            };
            for (from, to) in [("shape", "shape"), ("colors", "colors"), ("fade_colors", "fade_colors"), ("trail", "has_trail"), ("twinkle", "has_twinkle")] {
                if !f[from].is_null() {
                    snbt::put(&mut star, to, from_json(&f[from]));
                }
            }
            set(parts, "firework_explosion", Tag::Compound(star));
        }
        Some("set_book_cover") => {
            let mut book = match take(parts, "written_book_content") {
                Some(Tag::Compound(b)) => b,
                _ => vec![("title".to_owned(), Tag::String(String::new())), ("author".to_owned(), Tag::String(String::new()))],
            };
            for k in ["title", "author", "generation"] {
                if !f[k].is_null() {
                    snbt::put(&mut book, k, from_json(&f[k]));
                }
            }
            set(parts, "written_book_content", Tag::Compound(book));
        }
        Some(which @ ("set_written_book_pages" | "set_writable_book_pages")) => {
            let at = if which == "set_written_book_pages" { "written_book_content" } else { "writable_book_content" };
            let mut book = match take(parts, at) {
                Some(Tag::Compound(b)) => b,
                _ if at == "written_book_content" => vec![("title".to_owned(), Tag::String(String::new())), ("author".to_owned(), Tag::String(String::new()))],
                _ => Vec::new(),
            };
            let old = list(book.iter().find(|(k, _)| k == "pages").map(|(_, v)| v.clone()));
            let new = f["pages"].as_array().into_iter().flatten().map(from_json).collect();
            snbt::put(&mut book, "pages", Tag::List(joined(old, new, f, if at == "writable_book_content" { 100 } else { usize::MAX })));
            set(parts, at, Tag::Compound(book));
        }
        Some("toggle_tooltips") => {
            let old = take(parts, "tooltip_display");
            let mut hidden = list(old.as_ref().and_then(|o| o.get("hidden_components")).cloned());
            for (k, shown) in f["toggles"].as_object().into_iter().flatten() {
                let k = Tag::String(full(k));
                hidden.retain(|h| *h != k);
                if shown == false {
                    hidden.push(k);
                }
            }
            let mut display = vec![("hidden_components".to_owned(), Tag::List(hidden))];
            display.extend(old.and_then(|o| o.get("hide_tooltip").cloned()).map(|h| ("hide_tooltip".to_owned(), h)));
            set(parts, "tooltip_display", Tag::Compound(display));
        }
        Some("set_custom_model_data") => {
            let old = take(parts, "custom_model_data");
            let of = |k: &str| list(old.as_ref().and_then(|o| o.get(k)).cloned());
            let colour = |v: &Value| match v {
                Value::Array(rgb) => Tag::Int(rgb.iter().fold(0xFF, |all: i32, c| all << 8 | (c.as_f64().unwrap_or(0.0) * 255.0) as i32)),
                v => Tag::Int(number(v, case, true) as i32),
            };
            let made = [
                ("floats", alone(of("floats"), &f["floats"], |v| Tag::Float(number(v, case, false) as f32))),
                ("flags", alone(of("flags"), &f["flags"], from_json)),
                ("strings", alone(of("strings"), &f["strings"], from_json)),
                ("colors", alone(of("colors"), &f["colors"], colour)),
            ];
            set(parts, "custom_model_data", Tag::Compound(made.into_iter().filter(|m| !m.1.is_empty()).map(|(k, v)| (k.to_owned(), Tag::List(v))).collect()));
        }
        Some("set_contents") => {
            let mut stacks = Vec::new();
            for e in f["entries"].as_array().into_iter().flatten() {
                table(&serde_json::json!({ "pools": [{ "rolls": 1, "entries": [e] }] }), case, &mut stacks);
            }
            contents(parts, &f["component"], stacks.iter().filter(|s| count_of(s) > 0).filter_map(|s| held(s)).collect());
        }
        Some("modify_contents") => {
            let Some(at) = f["component"].as_str() else { return };
            let old = list(take(parts, at));
            let slotted = bare(at) == "container";
            let new = old.into_iter().filter_map(|e| {
                let inner = if slotted { e.get("item")? } else { &e };
                let raw = change(&crate::playerdata::item_from_tag(inner)?, modifiers(f), case);
                let stack = held(&raw).filter(|_| count_of(&raw) > 0)?;
                Some(if slotted { crate::nbt::compound([("slot", e.get("slot")?.clone()), ("item", stack)]) } else { stack })
            }).collect();
            set(parts, at, Tag::List(new));
        }
        Some("set_loot_table") => {
            let table = if f["loot_table_id"].is_null() { &f["name"] } else { &f["loot_table_id"] };
            if let Some(t) = id(table) {
                let mut what = vec![("loot_table".to_owned(), t)];
                what.extend(f["seed"].as_i64().filter(|s| *s != 0).map(|s| ("seed".to_owned(), Tag::Long(s))));
                set(parts, "container_loot", Tag::Compound(what));
            }
        }
        Some("copy_state") => if let Some(state) = case.state {
            let mut on = match take(parts, "block_state") { Some(Tag::Compound(o)) => o, _ => Vec::new() };
            for p in strings(&f["properties"]) {
                if let Some(v) = case.shared().world.blocks().property(state, p) {
                    snbt::put(&mut on, p, Tag::String(v.to_owned()));
                }
            }
            set(parts, "block_state", Tag::Compound(on));
        },
        Some("copy_custom_data") => copy_data(parts, f, case),
        Some("copy_components") => {
            let from = match f["source"].as_str() {
                Some("block_entity") => case.block().map(|t| parts_of_block(&t)),
                Some("tool") => case.tool.as_ref().and_then(|t| crate::playerdata::item_tag(0, t)).and_then(|t| t.get("components").cloned()),
                who => case.who(who).and_then(|b| case.nbt(b)).and_then(|t| t.get("components").cloned()),
            };
            let Some(Tag::Compound(from)) = from else { return };
            let in_list = |v: &Value, k: &str| strings(v).iter().any(|n| bare(n) == bare(k));
            for (k, v) in from.into_iter().filter(|(k, _)| (f["include"].is_null() || in_list(&f["include"], k)) && !in_list(&f["exclude"], k)) {
                set(parts, &k, v);
            }
        }
        _ => {}
    }
}

/// What a block's own data comes to as an item's components (`BlockEntity.collectComponents`).
pub fn parts_of_block(tag: &Tag) -> Tag {
    let mut parts = match tag.get("components") { Some(Tag::Compound(c)) => c.clone(), _ => Vec::new() };
    for (from, to) in [("CustomName", "custom_name"), ("patterns", "banner_patterns"), ("profile", "profile"), ("note_block_sound", "note_block_sound"), ("sherds", "pot_decorations"), ("bees", "bees"), ("lock", "lock")] {
        if let Some(v) = tag.get(from) {
            set(&mut parts, to, v.clone());
        }
    }
    // What it holds, but for what has loot of its own to come.
    let held: Vec<Tag> = tag.get("Items").map(snbt::entries).unwrap_or_default().into_iter().filter_map(|item| {
        let Tag::Compound(mut item) = item else { return None };
        let at = item.iter().position(|(k, _)| k == "Slot")?;
        let slot = item.remove(at).1.as_int()?;
        Some(crate::nbt::compound([("slot", Tag::Int(slot)), ("item", Tag::Compound(item))]))
    }).collect();
    if !held.is_empty() {
        set(&mut parts, "container", Tag::List(held));
    }
    Tag::Compound(parts)
}

fn potion(parts: &mut Vec<(String, Tag)>, id: Option<Tag>) {
    let Some(id) = id else { return };
    let mut on = match take(parts, "potion_contents") { Some(Tag::Compound(o)) => o, _ => Vec::new() };
    snbt::put(&mut on, "potion", id);
    set(parts, "potion_contents", Tag::Compound(on));
}

/// Puts stacks in a component that holds some: a container's by slot, a bundle's or crossbow's in a row.
fn contents(parts: &mut Vec<(String, Tag)>, at: &Value, stacks: Vec<Tag>) {
    let Some(at) = at.as_str() else { return };
    let made = if bare(at) == "container" { stacks.into_iter().enumerate().map(|(i, s)| crate::nbt::compound([("slot", Tag::Int(i as i32)), ("item", s)])).collect() } else { stacks };
    set(parts, at, Tag::List(made));
}

fn copy_data(parts: &mut Vec<(String, Tag)>, f: &Value, case: &Case<'_>) {
    let source = &f["source"];
    let from = match source["type"].as_str().map(bare) {
        Some("storage") => source["source"].as_str().map(|id| case.shared().script.storage(&full(id))),
        _ => match source["target"].as_str().or_else(|| source.as_str()) {
            Some("block_entity") => case.block(),
            who => case.who(who).and_then(|b| case.nbt(b)),
        },
    };
    let Some(from) = from else { return };
    let mut data = take(parts, "custom_data").unwrap_or_else(|| Tag::Compound(Vec::new()));
    let path = |v: &Value| v.as_str().and_then(|p| Path::read(&mut snbt::Reader::new(p)).ok());
    for op in f["ops"].as_array().into_iter().flatten() {
        let (Some(a), Some(b)) = (path(&op["source"]), path(&op["target"])) else { continue };
        let found = a.get(&from);
        match op["op"].as_str() {
            Some("append") => {
                b.edit(&mut data, Some(&Tag::List(Vec::new())), &mut |t| { let mut all = snbt::entries(t); all.extend(found.iter().cloned()); snbt::rebuild(t, all); true });
            }
            Some("merge") => {
                b.edit(&mut data, Some(&Tag::Compound(Vec::new())), &mut |t| { for n in &found { snbt::merge(t, n); } true });
            }
            _ => if let Some(last) = found.last() {
                b.set(&mut data, last);
            },
        }
    }
    set(parts, "custom_data", data);
}

/// A modifier from a command: one of a pack's by name, or written out.
pub fn modifier(src: &Source, text: &str) -> Res<Value> {
    let text = text.trim();
    if text.starts_with(['{', '[']) {
        return serde_json::from_str(text).ok().or_else(|| snbt::parse(text).ok().map(|t| super::packs::to_json(&t))).ok_or_else(|| "! That item modifier could not be read".to_owned());
    }
    match src.shared.script.packs().modifier(text) {
        Some(_) => Ok(Value::String(text.to_owned())),
        None => Err(format!("! Unknown item modifier: {text}")),
    }
}
