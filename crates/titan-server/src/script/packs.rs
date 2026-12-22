//! Data packs: folders and `.zip` files in the world's `datapacks` folder, as the
//! game reads them. Titan takes their functions, function tags, block, item,
//! entity and biome tags, predicates, loot tables, recipes and advancements.
//!
//! The packs are read in the order of their names, a later one over an earlier;
//! `/datapack disable` leaves one out, `/reload` reads them all again.

use std::collections::{BTreeMap, HashMap};
use std::io::Read;
use std::path::Path;
use std::sync::{Arc, OnceLock};

use serde_json::Value;

use super::select::Range;
use super::snbt::Reader;
use super::{Res, Source, Who, bare, full, word};
use crate::state::Shared;

/// Everything the packs in use have, by name.
#[derive(Default)]
pub struct Packs {
    /// Every pack there is, and whether it is in use.
    pub list: Vec<(String, bool)>,
    pub functions: HashMap<String, Arc<Vec<String>>>,
    /// Tags, by what they are of (`function`, `block`, `item`, `entity_type`, `worldgen/biome`) and name.
    tags: HashMap<(&'static str, String), Vec<String>>,
    predicates: HashMap<String, Arc<Value>>,
    loot: HashMap<String, Arc<Value>>,
    /// Advancements as written, for [`crate::advancements`] to take in.
    pub advancements: Vec<(String, Value)>,
}

/// The kinds of tag Titan reads.
const TAGS: [&str; 5] = ["function", "block", "item", "entity_type", "worldgen/biome"];

/// The files of a pack: `data/...` and what is in each.
fn files(path: &Path) -> Vec<(String, Vec<u8>)> {
    if path.is_file() {
        return std::fs::read(path).ok().and_then(|raw| unzip(&raw)).unwrap_or_default();
    }
    let mut out = Vec::new();
    let mut left = vec![path.join("data")];
    while let Some(dir) = left.pop() {
        for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let at = entry.path();
            if at.is_dir() {
                left.push(at);
            } else if let (Ok(inside), Ok(raw)) = (at.strip_prefix(path), std::fs::read(&at)) {
                out.push((inside.to_string_lossy().replace('\\', "/"), raw));
            }
        }
    }
    out
}

/// The most one file in a zip may unpack to.
const LARGEST: u64 = 16 << 20;

/// The files of a zip, stored or deflated, from its list at the end.
fn unzip(raw: &[u8]) -> Option<Vec<(String, Vec<u8>)>> {
    let u16_at = |at: usize| Some(usize::from(u16::from_le_bytes(raw.get(at..at + 2)?.try_into().ok()?)));
    let u32_at = |at: usize| Some(u32::from_le_bytes(raw.get(at..at + 4)?.try_into().ok()?) as usize);
    let end = (0..=raw.len().checked_sub(22)?).rev().take(70_000).find(|&i| raw[i..].starts_with(b"PK\x05\x06"))?;
    let (count, mut at) = (u16_at(end + 10)?, u32_at(end + 16)?);
    let mut out = Vec::new();
    for _ in 0..count {
        if !raw.get(at..)?.starts_with(b"PK\x01\x02") {
            return None;
        }
        let (how, packed) = (u16_at(at + 10)?, u32_at(at + 20)?);
        let (name, extra, note, local) = (u16_at(at + 28)?, u16_at(at + 30)?, u16_at(at + 32)?, u32_at(at + 42)?);
        let path = String::from_utf8_lossy(raw.get(at + 46..at + 46 + name)?).into_owned();
        at += 46 + name + extra + note;
        if path.ends_with('/') || !path.starts_with("data/") {
            continue;
        }
        let from = local + 30 + u16_at(local + 26)? + u16_at(local + 28)?;
        let body = raw.get(from..from + packed)?;
        let body = match how {
            0 => body.to_vec(),
            8 => {
                let mut plain = Vec::new();
                flate2::read::DeflateDecoder::new(body).take(LARGEST).read_to_end(&mut plain).ok()?;
                plain
            }
            _ => continue,
        };
        out.push((path, body));
    }
    Some(out)
}

/// A function's commands: comments and blank lines gone, lines ending in `\` joined.
fn lines(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut whole = String::new();
    for line in text.lines() {
        let line = line.trim();
        if let Some(more) = line.strip_suffix('\\') {
            whole.push_str(more);
            continue;
        }
        whole.push_str(line);
        let done = std::mem::take(&mut whole);
        if !done.is_empty() && !done.starts_with('#') {
            out.push(done.trim_start_matches('/').to_owned());
        }
    }
    out
}

impl Packs {
    /// Reads the packs in a world's folder.
    pub fn load(world: &Path) -> Self {
        let dir = world.join("datapacks");
        let off: Vec<String> = std::fs::read_to_string(dir.join("disabled.txt")).unwrap_or_default().lines().map(|l| l.trim().to_owned()).collect();
        let mut found: Vec<String> = std::fs::read_dir(&dir).into_iter().flatten().flatten().filter(|e| (e.path().is_dir() && e.path().join("pack.mcmeta").is_file()) || e.path().extension().is_some_and(|x| x == "zip")).map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        found.sort();
        let mut this = Self::default();
        let mut raw_tags: BTreeMap<(&'static str, String), Vec<String>> = BTreeMap::new();
        let mut recipes = BTreeMap::new();
        for pack in found {
            let on = !off.contains(&pack);
            this.list.push((pack.clone(), on));
            if on {
                for (path, raw) in files(&dir.join(&pack)) {
                    this.take_in(&pack, &path, &raw, &mut raw_tags, &mut recipes);
                }
            }
        }
        this.settle_tags(&raw_tags);
        crate::crafting::set_pack_recipes(recipes.values().filter_map(|r| this.recipe(r)).collect());
        crate::smelting::set_pack_recipes(recipes.values().flat_map(|r| this.cooking(r)).collect());
        this
    }

    fn take_in(&mut self, pack: &str, path: &str, raw: &[u8], tags: &mut BTreeMap<(&'static str, String), Vec<String>>, recipes: &mut BTreeMap<String, Value>) {
        // data/<namespace>/<kind>/<name>.<ext>
        let Some((space, inside)) = path.strip_prefix("data/").and_then(|p| p.split_once('/')) else { return };
        let name = |kind: &str, end: &str| inside.strip_prefix(kind).and_then(|p| p.strip_prefix('/')).and_then(|p| p.strip_suffix(end)).map(|n| format!("{space}:{n}"));
        // (Before 1.21 the folders were named in the plural.)
        if let Some(id) = name("function", ".mcfunction").or_else(|| name("functions", ".mcfunction")) {
            self.functions.insert(id, Arc::new(lines(&String::from_utf8_lossy(raw))));
            return;
        }
        if !path.ends_with(".json") {
            return;
        }
        let json: Value = match serde_json::from_slice(raw) {
            Ok(json) => json,
            Err(err) => {
                tracing::warn!("Data pack {pack}: {path} could not be read: {err}");
                return;
            }
        };
        for kind in TAGS {
            let plural = format!("tags/{}", match kind { "function" => "functions", "block" => "blocks", "item" => "items", "entity_type" => "entity_types", k => k });
            if let Some(id) = name(&format!("tags/{kind}"), ".json").or_else(|| name(&plural, ".json")) {
                let values = json["values"].as_array().into_iter().flatten().filter_map(|v| v.as_str().or_else(|| v["id"].as_str())).map(str::to_owned);
                let list = tags.entry((kind, id)).or_default();
                if json["replace"] == true {
                    list.clear();
                }
                list.extend(values);
                return;
            }
        }
        if let Some(id) = name("predicate", ".json").or_else(|| name("predicates", ".json")) {
            self.predicates.insert(id, Arc::new(json));
        } else if let Some(id) = name("loot_table", ".json").or_else(|| name("loot_tables", ".json")) {
            self.loot.insert(id, Arc::new(json));
        } else if let Some(id) = name("recipe", ".json").or_else(|| name("recipes", ".json")) {
            recipes.insert(id, json);
        } else if let Some(id) = name("advancement", ".json").or_else(|| name("advancements", ".json")) {
            self.advancement(&id, &json);
        }
    }

    /// Writes out the tags that name other tags. The game's own are added to.
    fn settle_tags(&mut self, raw: &BTreeMap<(&'static str, String), Vec<String>>) {
        fn open(kind: &'static str, id: &str, raw: &BTreeMap<(&'static str, String), Vec<String>>, out: &mut Vec<String>, deep: u8) {
            if deep > 32 {
                return;
            }
            let add = |out: &mut Vec<String>, name: String| if !out.contains(&name) { out.push(name) };
            for own in game_tag(kind, bare(id)).unwrap_or_default() {
                add(out, own);
            }
            for v in raw.get(&(kind, id.to_owned())).into_iter().flatten() {
                match v.strip_prefix('#') {
                    Some(other) => open(kind, &full(other), raw, out, deep + 1),
                    None if kind == "function" => add(out, full(v)),
                    None => add(out, bare(v).to_owned()),
                }
            }
        }
        for (kind, id) in raw.keys() {
            let mut out = Vec::new();
            open(kind, id, raw, &mut out, 0);
            self.tags.insert((kind, id.clone()), out);
        }
    }

    /// What a tag holds, by name.
    pub fn tag(&self, kind: &'static str, name: &str) -> Option<Vec<String>> {
        self.tags.get(&(kind, full(name))).cloned().or_else(|| game_tag(kind, bare(name)))
    }

    /// The items an ingredient takes: an item, a `#tag`, or a list of them.
    fn ingredient(&self, v: &Value) -> Vec<i32> {
        match v {
            Value::String(s) => match s.strip_prefix('#') {
                Some(tag) => self.tag("item", tag).unwrap_or_default().iter().filter_map(|n| crate::drops::item_named(n)).collect(),
                None => crate::drops::item_named(bare(s)).into_iter().collect(),
            },
            Value::Array(list) => list.iter().flat_map(|v| self.ingredient(v)).collect(),
            // As it was written before 1.21.2.
            Value::Object(o) => o.get("item").map(|i| self.ingredient(i)).or_else(|| o.get("tag").and_then(Value::as_str).map(|t| self.ingredient(&Value::String(format!("#{t}"))))).unwrap_or_default(),
            _ => Vec::new(),
        }
    }

    fn result(r: &Value) -> Option<(i32, u32)> {
        let r = &r["result"];
        let name = r.as_str().or_else(|| r["id"].as_str()).or_else(|| r["item"].as_str())?;
        Some((crate::drops::item_named(bare(name))?, r["count"].as_u64().unwrap_or(1) as u32))
    }

    fn recipe(&self, r: &Value) -> Option<crate::crafting::Recipe> {
        let (result, count) = Self::result(r)?;
        match bare(r["type"].as_str()?) {
            "crafting_shaped" => {
                let rows: Vec<Vec<char>> = r["pattern"].as_array()?.iter().filter_map(|l| Some(l.as_str()?.chars().collect())).collect();
                let wide = rows.iter().map(Vec::len).max()?;
                let cells = rows.iter().flat_map(|row| (0..wide).map(|x| match row.get(x) { None | Some(' ') => Vec::new(), Some(c) => self.ingredient(&r["key"][c.to_string()]) })).collect();
                Some(crate::crafting::Recipe { shape: Some((wide, rows.len())), count, result, cells })
            }
            "crafting_shapeless" => Some(crate::crafting::Recipe { shape: None, count, result, cells: r["ingredients"].as_array()?.iter().map(|i| self.ingredient(i)).collect() }),
            _ => None,
        }
    }

    /// Furnace recipes: which kind of furnace, the item, what it makes and in how many ticks.
    fn cooking(&self, r: &Value) -> Vec<(usize, i32, i32, u32)> {
        let kind = match r["type"].as_str().map(bare) {
            Some("smelting") => 0,
            Some("blasting") => 1,
            Some("smoking") => 2,
            _ => return Vec::new(),
        };
        let Some((result, _)) = Self::result(r) else { return Vec::new() };
        let ticks = r["cookingtime"].as_u64().unwrap_or(if kind == 0 { 200 } else { 100 }) as u32;
        self.ingredient(&r["ingredient"]).into_iter().map(|i| (kind, i, result, ticks)).collect()
    }

    fn advancement(&mut self, id: &str, json: &Value) {
        self.advancements.push((id.to_owned(), json.clone()));
    }
}

/// One of the game's own tags, by name: what it holds, by name.
fn game_tag(kind: &str, name: &str) -> Option<Vec<String>> {
    type All = HashMap<&'static str, HashMap<&'static str, Vec<usize>>>;
    static TAGS: OnceLock<All> = OnceLock::new();
    let all = TAGS.get_or_init(|| {
        let mut all: All = HashMap::new();
        let mut section = "";
        for line in include_str!("../../data/tags.txt").lines() {
            if let Some(s) = line.strip_prefix('[') {
                section = s.trim_end_matches(']');
                continue;
            }
            let mut words = line.split(' ');
            if let Some(name) = words.next() {
                all.entry(section).or_default().insert(name, words.filter_map(|w| w.parse().ok()).collect());
            }
        }
        all
    });
    let ids = all.get(kind)?.get(name)?;
    let named: Box<dyn Fn(usize) -> Option<String>> = match kind {
        "block" => Box::new(|i| crate::anvil::States::get().block_name(i).map(str::to_owned)),
        "item" => Box::new(|i| crate::drops::item_name(i as i32).map(str::to_owned)),
        "entity_type" => Box::new(|i| match i as i32 {
            titan_protocol::packets::play::PLAYER_ENTITY_TYPE => Some("player".to_owned()),
            i => crate::mobs::entity_name_of(i).map(str::to_owned),
        }),
        "worldgen/biome" => Box::new(|i| crate::config_data::registry_entry_name("worldgen/biome", i as i32).map(|n| bare(&n).to_owned())),
        _ => return None,
    };
    Some(ids.iter().filter_map(|i| named(*i)).collect())
}

pub fn item_tag(shared: &Shared, name: &str) -> Option<Vec<i32>> {
    shared.script.packs().tag("item", name).map(|l| l.iter().filter_map(|n| crate::drops::item_named(n)).collect())
}

/// `/datapack <list|enable|disable> [name]`.
pub fn command(src: &Source, r: &mut Reader<'_>) -> Res<(i32, String)> {
    let script = &src.shared.script;
    let packs = script.packs();
    let what = word(r, "list, enable or disable")?;
    if what == "list" {
        let on: Vec<&str> = packs.list.iter().filter(|p| p.1).map(|p| p.0.as_str()).collect();
        let off: Vec<&str> = packs.list.iter().filter(|p| !p.1).map(|p| p.0.as_str()).collect();
        return Ok((on.len() as i32, if packs.list.is_empty() { "There are no data packs (they go in the world's datapacks folder)".to_owned() } else { format!("{} data pack(s) in use: §a{}§r. Not in use: §7{}", on.len(), on.join(", "), if off.is_empty() { "none".to_owned() } else { off.join(", ") }) }));
    }
    let on = match what {
        "enable" => true,
        "disable" => false,
        other => return Err(format!("! {other}? Use list, enable or disable")),
    };
    r.space();
    let name = r.quoted()?.unwrap_or_else(|| r.rest().trim().to_owned());
    let name = name.strip_prefix("file/").unwrap_or(&name).to_owned();
    let Some(pack) = packs.list.iter().find(|p| p.0 == name) else { return Err(format!("! Unknown data pack '{name}'")) };
    if pack.1 == on {
        return Err(format!("! Pack '{name}' is {} enabled!", if on { "already" } else { "not" }));
    }
    let Some(dir) = script.world() else { return Err("! This world is not saved, so it has no data packs".to_owned()) };
    let off: Vec<&str> = packs.list.iter().filter(|p| if p.0 == name { !on } else { !p.1 }).map(|p| p.0.as_str()).collect();
    std::fs::write(dir.join("datapacks").join("disabled.txt"), off.join("\n")).map_err(|e| format!("! {e}"))?;
    super::function::reload(&src.shared);
    Ok((1, format!("{} data pack {name}", if on { "Enabled" } else { "Disabled" })))
}

/// A number a pack gives: itself, or from a range.
fn count(v: &Value, dice: &mut dyn FnMut() -> f64) -> f64 {
    match v {
        Value::Number(n) => n.as_f64().unwrap_or(0.0),
        Value::Object(o) => match o.get("type").and_then(Value::as_str).map(bare) {
            Some("constant") => count(&o["value"], dice),
            Some("binomial") => {
                let (n, p) = (count(&o["n"], dice) as u32, count(&o["p"], dice));
                (0..n).filter(|_| dice() < p).count() as f64
            }
            _ => {
                let (lo, hi) = (o.get("min").map_or(0.0, |v| count(v, dice)), o.get("max").map_or(0.0, |v| count(v, dice)));
                if lo.fract() == 0.0 && hi.fract() == 0.0 { lo + (dice() * (hi - lo + 1.0)).floor() } else { lo + dice() * (hi - lo) }
            }
        },
        _ => 1.0,
    }
}

/// What a loot table gives, a pack's before the game's own.
pub fn loot(src: &Source, name: &str, seed: u64) -> Res<Vec<Vec<u8>>> {
    let packs = src.shared.script.packs();
    let mut out = Vec::new();
    if let Some(table) = packs.loot.get(&full(name)) {
        roll(src, &packs, table, &mut out, 0);
        return Ok(out);
    }
    if crate::loot::known(bare(name)) {
        return Ok(crate::loot::roll(bare(name), seed));
    }
    if let Some(kind) = bare(name).strip_prefix("entities/").filter(|k| crate::mob_drops::known(k)) {
        return Ok(crate::mob_drops::roll(kind, 0, false, 1, &mut || src.shared.drops.roll()).into_iter().filter_map(|(item, n)| Some(crate::drops::stack_of(crate::drops::item_named(item)?, n))).collect());
    }
    if let Some(block) = bare(name).strip_prefix("blocks/").filter(|b| src.shared.world.blocks().state_of(b).is_some()) {
        return Ok(crate::drops::drops_for_block(block, |_| None, || src.shared.drops.roll()).into_iter().map(|(item, n)| crate::drops::stack_of(item, n)).collect());
    }
    Err(format!("! There is no loot table {name}"))
}

fn roll(src: &Source, packs: &Packs, table: &Value, out: &mut Vec<Vec<u8>>, deep: u8) {
    let mut dice = || src.shared.drops.roll();
    let all = |v: &Value| v["conditions"].as_array().into_iter().flatten().all(|c| holds(c, src));
    for pool in table["pools"].as_array().into_iter().flatten().filter(|p| all(p)) {
        for _ in 0..count(&pool["rolls"], &mut dice) as u32 {
            let entries: Vec<&Value> = pool["entries"].as_array().into_iter().flatten().filter(|e| all(e)).collect();
            let weight = |e: &Value| e["weight"].as_u64().unwrap_or(1) as f64;
            let mut pick = dice() * entries.iter().map(|e| weight(e)).sum::<f64>();
            let Some(entry) = entries.iter().find(|e| { pick -= weight(e); pick < 0.0 }) else { continue };
            let from = out.len();
            match entry["type"].as_str().map(bare) {
                Some("item") => {
                    if let Some(item) = entry["name"].as_str().and_then(|n| crate::drops::item_named(bare(n))) {
                        out.push(crate::drops::stack_of(item, 1));
                    }
                }
                Some("tag") => {
                    let items: Vec<i32> = entry["name"].as_str().and_then(|n| packs.tag("item", n)).unwrap_or_default().iter().filter_map(|n| crate::drops::item_named(n)).collect();
                    if !items.is_empty() {
                        out.push(crate::drops::stack_of(items[(dice() * items.len() as f64) as usize % items.len()], 1));
                    }
                }
                Some("loot_table") if deep < 8 => match &entry["value"] {
                    Value::String(name) => match packs.loot.get(&full(name)) {
                        Some(other) => roll(src, packs, other, out, deep + 1),
                        None => out.extend(crate::loot::roll(bare(name), (dice() * 1.0e15) as u64)),
                    },
                    inline => roll(src, packs, inline, out, deep + 1),
                },
                _ => {}
            }
            for stack in &mut out[from..] {
                for f in [&entry["functions"], &pool["functions"], &table["functions"]].into_iter().flat_map(|l| l.as_array().into_iter().flatten()).filter(|f| all(f)) {
                    change(stack, f, &mut dice);
                }
            }
        }
    }
    out.retain(|s| crate::drops::count_of(s) > 0);
}

/// What a loot function does to a stack: how many, its damage, enchantments, name and components.
fn change(stack: &mut Vec<u8>, f: &Value, dice: &mut dyn FnMut() -> f64) {
    use crate::menu::Stack;
    match f["function"].as_str().map(bare) {
        Some("set_count") => {
            let n = count(&f["count"], dice) as i64 + if f["add"] == true { i64::from(crate::drops::count_of(stack)) } else { 0 };
            *stack = if n > 0 { crate::drops::with_count(stack, n.min(99) as u32).unwrap_or_default() } else { vec![0] };
        }
        Some("set_damage") => {
            let s = Stack::from_raw(stack);
            let most = crate::iteminfo::durability(s.item).unwrap_or(0);
            *stack = crate::enchant::with_damage(&s, ((1.0 - count(&f["damage"], dice)).clamp(0.0, 1.0) * f64::from(most)) as u32).to_raw();
        }
        Some("set_enchantments") => {
            let list: Vec<(i32, i32)> = f["enchantments"].as_object().into_iter().flatten().filter_map(|(n, l)| Some((crate::enchant::named(n)?.id, count(l, dice) as i32))).collect();
            *stack = crate::enchant::apply(&Stack::from_raw(stack), &list).to_raw();
        }
        Some("set_name") => {
            let name = crate::admin::text_of(&match &f["name"] { Value::String(s) => s.clone(), v => v.to_string() });
            *stack = crate::enchant::with_name(&Stack::from_raw(stack), Some(&titan_protocol::text::strip_codes(&name))).to_raw();
        }
        Some("set_components") => {
            let Some(crate::nbt::Tag::Compound(mut tag)) = crate::playerdata::item_tag(0, stack) else { return };
            tag.retain(|(k, _)| k != "titan_stack");
            let new = crate::nbt::Tag::Compound(f["components"].as_object().into_iter().flatten().map(|(k, v)| (full(k), from_json(v))).collect());
            match tag.iter_mut().find(|(k, _)| k == "components") {
                Some((_, have)) => super::snbt::merge(have, &new),
                None => tag.push(("components".to_owned(), new)),
            }
            if let Some(made) = crate::playerdata::item_from_tag(&crate::nbt::Tag::Compound(tag)) {
                *stack = made;
            }
        }
        _ => {}
    }
}

/// JSON as NBT.
pub fn from_json(v: &Value) -> crate::nbt::Tag {
    use crate::nbt::Tag;
    match v {
        Value::Null => Tag::Compound(Vec::new()),
        Value::Bool(b) => Tag::Byte(i8::from(*b)),
        Value::Number(n) => n.as_i64().map_or_else(|| Tag::Double(n.as_f64().unwrap_or(0.0)), |i| Tag::Int(i as i32)),
        Value::String(s) => Tag::String(s.clone()),
        Value::Array(l) => Tag::List(l.iter().map(from_json).collect()),
        Value::Object(o) => Tag::Compound(o.iter().map(|(k, v)| (k.clone(), from_json(v))).collect()),
    }
}

pub fn predicate(shared: &Shared, id: &str) -> Option<Arc<Value>> {
    shared.script.packs().predicates.get(id).cloned()
}

/// Whether a number is in what a pack asks: a number, or `{min, max}`.
fn within(v: &Value, n: f64) -> bool {
    match v {
        Value::Null => true,
        Value::Number(want) => want.as_f64() == Some(n),
        v => Range(v["min"].as_f64(), v["max"].as_f64()).holds(n),
    }
}

/// Whether a condition holds for a source. One Titan does not know never does.
pub fn holds(c: &Value, src: &Source) -> bool {
    if let Value::Array(all) = c {
        return all.iter().all(|c| holds(c, src));
    }
    let me = src.being.as_ref();
    let shared = &src.shared;
    let terms = || c["terms"].as_array().into_iter().flatten();
    match c["condition"].as_str().map(bare) {
        Some("all_of") => terms().all(|t| holds(t, src)),
        Some("any_of") => terms().any(|t| holds(t, src)),
        Some("inverted") => !holds(&c["term"], src),
        Some("reference") => c["name"].as_str().and_then(|n| predicate(shared, &full(n))).is_some_and(|p| holds(&p, src)),
        Some("random_chance") => shared.drops.roll() < count(&c["chance"], &mut || shared.drops.roll()),
        Some("killed_by_player") => me.is_some_and(|b| b.who == Who::Player),
        Some("survives_explosion") => true,
        Some("weather_check") => {
            let w = shared.weather();
            c["raining"].as_bool().is_none_or(|r| r == (w > 0)) && c["thundering"].as_bool().is_none_or(|t| t == (w > 1))
        }
        Some("time_check") => {
            let time = shared.day_time();
            within(&c["value"], c["period"].as_i64().map_or(time, |p| time.rem_euclid(p.max(1))) as f64)
        }
        Some("value_check") => within(&c["range"], count(&c["value"], &mut || shared.drops.roll())),
        Some("entity_scores") => me.is_some_and(|b| c["scores"].as_object().into_iter().flatten().all(|(o, want)| shared.scoreboard.get(&b.holder(), o).is_some_and(|s| within(want, f64::from(s))))),
        Some("location_check") => {
            let off = |k: &str| c[k].as_f64().unwrap_or(0.0);
            place(&c["predicate"], &Source { pos: (src.pos.0 + off("offsetX"), src.pos.1 + off("offsetY"), src.pos.2 + off("offsetZ")), ..src.clone() })
        }
        Some("entity_properties") => c["entity"] != "this" && c["predicate"].is_null() || me.is_some_and(|_| entity(&c["predicate"], src)),
        _ => false,
    }
}

/// Whether a place is as a pack asks.
fn place(p: &Value, src: &Source) -> bool {
    let at = (src.pos.0.floor() as i32, src.pos.1.floor() as i32, src.pos.2.floor() as i32);
    let shared = &src.shared;
    let list = |v: &Value| -> Vec<String> { match v { Value::String(s) => vec![s.clone()], Value::Array(l) => l.iter().filter_map(Value::as_str).map(str::to_owned).collect(), _ => Vec::new() } };
    let named = |kind: &'static str, wanted: &Value, have: &str| list(wanted).iter().any(|w| match w.strip_prefix('#') { Some(t) => shared.script.packs().tag(kind, t).unwrap_or_default().iter().any(|n| n == have), None => bare(w) == have });
    p.as_object().into_iter().flatten().all(|(key, v)| match key.as_str() {
        "position" => within(&v["x"], src.pos.0) && within(&v["y"], src.pos.1) && within(&v["z"], src.pos.2),
        "dimension" => v.as_str().is_some_and(|d| full(d) == shared.dimension_name()),
        "biomes" | "biome" => named("worldgen/biome", v, &shared.world.biome_at(at.0, at.1, at.2)),
        "block" => {
            let Some(state) = shared.world.block_at(at.0, at.1, at.2) else { return false };
            let blocks = shared.world.blocks();
            (v["blocks"].is_null() || named("block", &v["blocks"], blocks.name_of(state))) && v["state"].as_object().into_iter().flatten().all(|(k, want)| want.as_str().map(str::to_owned).unwrap_or_else(|| want.to_string()) == blocks.property(state, k).unwrap_or(""))
        }
        "light" => shared.world.light_at(at.0, at.1, at.2).is_some_and(|(sky, block)| within(&v["light"], f64::from(sky.max(block)))),
        _ => false,
    })
}

/// Whether the source's own being is as a pack asks.
fn entity(p: &Value, src: &Source) -> bool {
    let Some(b) = &src.being else { return false };
    let shared = b.home(src);
    p.as_object().into_iter().flatten().all(|(key, v)| match key.as_str() {
        "type" | "minecraft:entity_type" => match v {
            Value::String(s) => match s.strip_prefix('#') { Some(t) => shared.script.packs().tag("entity_type", t).unwrap_or_default().iter().any(|n| n == b.kind), None => bare(s) == b.kind },
            Value::Array(l) => l.iter().filter_map(Value::as_str).any(|s| bare(s) == b.kind),
            _ => false,
        },
        "nbt" => v.as_str().and_then(|s| super::snbt::parse(s).ok()).is_some_and(|want| super::data::being_nbt(src, b).is_some_and(|have| super::snbt::covers(&want, &have))),
        "location" => place(v, &Source { shared: shared.clone(), pos: b.pos, ..src.clone() }),
        "distance" => {
            let (dx, dy, dz) = (b.pos.0 - src.pos.0, b.pos.1 - src.pos.1, b.pos.2 - src.pos.2);
            within(&v["absolute"], (dx * dx + dy * dy + dz * dz).sqrt()) && within(&v["horizontal"], dx.hypot(dz)) && within(&v["x"], dx.abs()) && within(&v["y"], dy.abs()) && within(&v["z"], dz.abs())
        }
        "flags" => v["is_sneaking"].as_bool().is_none_or(|s| s == shared.players.sneaking().contains(&b.uuid)) && v["is_baby"].is_null() && v["is_on_fire"].is_null() && v["is_sprinting"].is_null() && v["is_swimming"].is_null(),
        "equipment" => {
            let Some(have) = super::data::being_nbt(src, b) else { return false };
            v.as_object().into_iter().flatten().all(|(slot, want)| {
                let item = if slot == "mainhand" && b.who == Who::Player { have.get("SelectedItem") } else { have.get("equipment").and_then(|e| e.get(slot)) };
                let name = item.and_then(|i| i.get("id")).and_then(crate::nbt::Tag::as_str).map(bare).unwrap_or("");
                match &want["items"] {
                    Value::Null => true,
                    Value::String(s) => match s.strip_prefix('#') { Some(t) => shared.script.packs().tag("item", t).unwrap_or_default().iter().any(|n| n == name), None => bare(s) == name },
                    Value::Array(l) => l.iter().filter_map(Value::as_str).any(|s| bare(s) == name),
                    _ => false,
                }
            })
        }
        "type_specific" => match v["type"].as_str().map(bare) {
            Some("player") => b.who == Who::Player && within(&v["level"], f64::from(crate::xp::level_of(b.xp))) && match &v["gamemode"] {
                Value::Null => true,
                want => { let mine = ["survival", "creative", "adventure", "spectator"][b.mode.clamp(0, 3) as usize]; want.as_str() == Some(mine) || want.as_array().is_some_and(|l| l.iter().any(|m| m == mine)) }
            },
            _ => false,
        },
        _ => false,
    })
}
