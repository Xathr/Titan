//! Data packs: folders and `.zip` files in the world's `datapacks` folder, as the
//! game reads them. Titan takes their functions, function tags, block, item,
//! entity and biome tags, predicates, loot tables, recipes and advancements.
//!
//! The packs are read in the order of their names, a later one over an earlier;
//! `/datapack disable` leaves one out, `/reload` reads them all again.

use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::sync::{Arc, OnceLock};

use serde_json::Value;

use super::snbt::Reader;
use super::{Res, Source, bare, full, word};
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
    /// Structure templates (`structure/<name>.nbt`), as they are in the file: most are never placed.
    pub templates: HashMap<String, Vec<u8>>,
    /// Item modifiers.
    modifiers: HashMap<String, Arc<Value>>,
    /// Slot sources.
    slots: HashMap<String, Arc<Value>>,
    /// Numbers with a name (`context_int_provider` and `context_float_provider`).
    numbers: HashMap<(bool, String), Arc<Value>>,
    /// Advancements as written, for [`crate::advancements`] to take in.
    pub advancements: Vec<(String, Value)>,
    /// Anything else, by the folder it is in and its name, for [`crate::extras`].
    pub others: Vec<(String, String, Value)>,
    /// The experimental features the packs in use turn on (`features.enabled` in `pack.mcmeta`).
    pub feature_flags: Vec<String>,
}

/// The game's own numbers with a name (`numbers.txt`): what burns how long, what composts.
pub fn usual_number(whole: bool, id: &str) -> Option<Arc<Value>> {
    static ALL: std::sync::OnceLock<HashMap<(bool, &'static str), Arc<Value>>> = std::sync::OnceLock::new();
    let all = ALL.get_or_init(|| {
        include_str!("../../data/numbers.txt").lines().filter_map(|l| {
            let mut p = l.splitn(3, ' ');
            Some(((p.next()? == "int", p.next()?), Arc::new(serde_json::from_str(p.next()?).ok()?)))
        }).collect()
    });
    all.get(&(whole, id)).cloned()
}

/// The kinds of tag Titan reads.
// (The last five are lists only the server goes by, or only the game's own screens: kept, so a pack's are not lost.)
const TAGS: [&str; 22] = ["point_of_interest_type", "block_sound_set", "worldgen/feature", "worldgen/world_preset", "worldgen/flat_level_generator_preset", "function", "block", "item", "entity_type", "worldgen/biome", "worldgen/structure", "enchantment", "potion", "instrument", "damage_type", "fluid", "painting_variant", "banner_pattern", "dialog", "timeline", "game_event", "villager_trade"];

/// Stands first in a tag that takes the place of the game's (`replace`).
const INSTEAD: &str = "!";

/// The game's tags that have other tags in them: the kind, the tag, and those.
fn nested() -> impl Iterator<Item = (&'static str, &'static str, std::str::Split<'static, char>)> {
    include_str!("../../data/nested_tags.txt").lines().filter_map(|l| {
        let mut words = l.split(' ');
        Some((words.next()?, words.next()?, words))
    })
}

/// The version of data packs the game reads (`data_major` in its `version.json`).
const FORMAT: i64 = 129;

/// Whether a pack's `pack.mcmeta` fits this version of the game: its
/// `supported_formats` (a number, a `[min, max]` pair, or a `{min_inclusive,
/// max_inclusive}` object, each possibly with a minor version) covers [`FORMAT`].
/// A pack that does not say (no `pack.mcmeta`, or no `supported_formats` in it) is taken
/// as fitting: a server reads every pack in its folder, and only one that names a range
/// this version is outside of is left out.
fn pack_fits(path: &Path) -> bool {
    let raw = if path.is_file() { std::fs::read(path).ok().and_then(|raw| crate::unzip::unzip(&raw, &of_use)).unwrap_or_default() } else { folder(path) };
    let Some(meta) = raw.iter().find(|(p, _)| p == "pack.mcmeta").and_then(|(_, raw)| serde_json::from_slice::<Value>(raw).ok()) else { return true };
    let major = |v: &Value| v.as_i64().or_else(|| v.get(0)?.as_i64());
    let (low, high) = match &meta["pack"]["supported_formats"] {
        Value::Object(o) => (o.get("min_inclusive").and_then(major), o.get("max_inclusive").and_then(major)),
        Value::Array(a) => (a.first().and_then(major), a.get(1).and_then(major)),
        one => (major(one), major(one)),
    };
    low.is_none_or(|l| l <= FORMAT) && high.is_none_or(|h| h >= FORMAT)
}

/// The experimental features a pack turns on, from `features.enabled` in its `pack.mcmeta`.
/// None for an ordinary pack.
fn pack_flags(path: &Path) -> Vec<String> {
    let raw = if path.is_file() { std::fs::read(path).ok().and_then(|raw| crate::unzip::unzip(&raw, &of_use)).unwrap_or_default() } else { folder(path) };
    let Some(meta) = raw.iter().find(|(p, _)| p == "pack.mcmeta").and_then(|(_, raw)| serde_json::from_slice::<Value>(raw).ok()) else { return Vec::new() };
    meta["features"]["enabled"].as_array().into_iter().flatten().filter_map(|f| f.as_str().map(super::full)).collect()
}

/// The files of a pack: `data/...` and what is in each, with the folders it keeps for this
/// version of the game (`overlays`) laid over the rest.
fn files(path: &Path) -> Vec<(String, Vec<u8>)> {
    let all = if path.is_file() { std::fs::read(path).ok().and_then(|raw| crate::unzip::unzip(&raw, &of_use)).unwrap_or_default() } else { folder(path) };
    let meta: Value = all.iter().find(|(p, _)| p == "pack.mcmeta").and_then(|(_, raw)| serde_json::from_slice(raw).ok()).unwrap_or_default();
    lay_over(all, &overlays(&meta))
}

/// The folders of a pack that are for this version of the game, in the order they are laid.
fn overlays(meta: &Value) -> Vec<String> {
    let fits = |e: &Value| {
        // A version is a number, or that and the smaller one after it.
        let major = |v: &Value| v.as_i64().or_else(|| v.get(0)?.as_i64());
        let old = &e["formats"];
        let (low, high) = match old {
            Value::Object(o) => (o.get("min_inclusive").and_then(major), o.get("max_inclusive").and_then(major)),
            Value::Array(a) => (a.first().and_then(major), a.get(1).and_then(major)),
            one => (one.as_i64(), one.as_i64()),
        };
        let (low, high) = (major(&e["min_format"]).or(low), major(&e["max_format"]).or(high));
        low.is_some_and(|l| l <= FORMAT) && high.is_some_and(|h| h >= FORMAT)
    };
    meta["overlays"]["entries"].as_array().into_iter().flatten().filter(|e| fits(e)).filter_map(|e| Some(e["directory"].as_str()?.to_owned())).collect()
}

fn lay_over(all: Vec<(String, Vec<u8>)>, folders: &[String]) -> Vec<(String, Vec<u8>)> {
    let mut out: BTreeMap<(bool, String), (usize, Vec<u8>)> = BTreeMap::new();
    for (path, raw) in all {
        let (rank, path) = if path.starts_with("data/") {
            (0, path)
        } else {
            let Some((rank, inside)) = folders.iter().enumerate().find_map(|(i, f)| Some((i + 1, path.strip_prefix(f.as_str())?.strip_prefix('/')?))) else { continue };
            if !inside.starts_with("data/") {
                continue;
            }
            (rank, inside.to_owned())
        };
        // Folders by their older names go first, so that the ones of today have the last word.
        let today = !path.split('/').nth(2).is_some_and(|kind| matches!(kind, "functions" | "structures" | "predicates" | "loot_tables" | "item_modifiers" | "recipes" | "advancements"));
        let at = out.entry((today, path)).or_default();
        if rank >= at.0 {
            *at = (rank, raw);
        }
    }
    out.into_iter().map(|((_, path), (_, raw))| (path, raw)).collect()
}

/// The game's own pack for its villager trade experiment, a file a line (`data/... json`).
const TRADES: &str = include_str!("../../data/trade_rebalance.txt");

/// Whether this world has that experiment.
static NEW_TRADES: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Has the game's pack of new villager trades read with the world's, before any are.
pub fn use_new_trades(on: bool) {
    NEW_TRADES.store(on, std::sync::atomic::Ordering::Relaxed);
}

pub fn new_trades() -> bool {
    NEW_TRADES.load(std::sync::atomic::Ordering::Relaxed)
}

/// Whether a file of a pack is one that may be read at all.
fn of_use(path: &str) -> bool {
    path == "pack.mcmeta" || path.starts_with("data/") || path.split('/').nth(1) == Some("data")
}

fn folder(path: &Path) -> Vec<(String, Vec<u8>)> {
    let mut out = Vec::new();
    let mut left = vec![path.to_owned()];
    while let Some(dir) = left.pop() {
        for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let at = entry.path();
            if at.is_dir() {
                left.push(at);
            } else if let Some(inside) = at.strip_prefix(path).ok().map(|p| p.to_string_lossy().replace('\\', "/")).filter(|p| of_use(p))
                && let Ok(raw) = std::fs::read(&at)
            {
                out.push((inside, raw));
            }
        }
    }
    out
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
        let (mut this, recipes) = Self::read(world);
        // (What is read once at the start is let go of; the timelines are gone by while the server runs.)
        this.others.retain(|(kind, ..)| kind == "timeline");
        crate::crafting::set_pack_recipes(recipes.iter().filter_map(|(id, r)| crate::crafting::parse(id, r, &mut |v| Some(Arc::new(this.takes(v))))).collect());
        this
    }

    /// As [`load`](Self::load), with their recipes as written and nothing done with them.
    pub fn read(world: &Path) -> (Self, BTreeMap<String, Value>) {
        Self::read_with(world, new_trades())
    }

    /// As [`read`](Self::read), with the game's pack of new trades under the world's own or not.
    pub fn read_with(world: &Path, new_trades: bool) -> (Self, BTreeMap<String, Value>) {
        let dir = world.join("datapacks");
        let off: Vec<String> = std::fs::read_to_string(dir.join("disabled.txt")).unwrap_or_default().lines().map(|l| l.trim().to_owned()).collect();
        let mut found: Vec<String> = std::fs::read_dir(&dir).into_iter().flatten().flatten().filter(|e| (e.path().is_dir() && e.path().join("pack.mcmeta").is_file()) || e.path().extension().is_some_and(|x| x == "zip")).map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        found.sort();
        let mut this = Self::default();
        let mut raw_tags: BTreeMap<(&'static str, String), Vec<String>> = BTreeMap::new();
        let mut recipes = BTreeMap::new();
        for (path, raw) in TRADES.lines().filter(|_| new_trades).filter_map(|l| l.split_once(' ')) {
            this.take_in("trade_rebalance", path, raw.as_bytes(), &mut raw_tags, &mut recipes);
        }
        for pack in found {
            // The game refuses a pack whose `pack.mcmeta` `supported_formats` does not
            // cover this version's format (or that has no `pack.mcmeta` at all): it is
            // listed, but its files are never read, and `/datapack enable` reports it.
            let (on, supported) = (!off.contains(&pack), pack_fits(&dir.join(&pack)));
            this.list.push((pack.clone(), on && supported));
            if on && supported {
                for (path, raw) in files(&dir.join(&pack)) {
                    this.take_in(&pack, &path, &raw, &mut raw_tags, &mut recipes);
                }
                // An experimental pack's feature flags are sent to the
                // client with the FeatureFlags packet, as the game does.
                let flags: Vec<String> = pack_flags(&dir.join(&pack));
                for flag in flags {
                    if !this.feature_flags.contains(&flag) {
                        this.feature_flags.push(flag);
                    }
                }
            }
        }
        this.settle_tags(&raw_tags);
        (this, recipes)
    }

    /// The packs' timelines: each one's name, the clock it goes by, how long before it comes
    /// round again (if it does), and the markers on it that commands may name, with their ticks.
    #[allow(clippy::type_complexity)]
    pub fn timelines(&self) -> Vec<(String, String, Option<i64>, Vec<(String, i64)>)> {
        let mut out = Vec::new();
        for (kind, id, json) in &self.others {
            if kind != "timeline" {
                continue;
            }
            let mut marked = Vec::new();
            for (name, marker) in json["time_markers"].as_object().into_iter().flatten() {
                let (ticks, shown) = match marker {
                    Value::Number(n) => (n.as_i64(), false),
                    Value::Object(_) => (marker["ticks"].as_i64(), marker["show_in_commands"].as_bool().unwrap_or(false)),
                    _ => (None, false),
                };
                if let Some(ticks) = ticks.filter(|_| shown) {
                    marked.push((if name.contains(':') { name.clone() } else { format!("minecraft:{name}") }, ticks));
                }
            }
            out.push((id.clone(), json["clock"].as_str().unwrap_or("minecraft:overworld").to_owned(), json["period_ticks"].as_i64(), marked));
        }
        out
    }

    /// Every tag the packs have, by kind and name.
    pub fn tag_names(&self) -> Vec<(&'static str, &str)> {
        self.tags.keys().map(|(kind, name)| (*kind, name.as_str())).collect()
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
        if let Some(id) = name("structure", ".nbt").or_else(|| name("structures", ".nbt")) {
            self.templates.insert(id, raw.to_vec());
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
            let plural = format!("tags/{}", match kind { "function" => "functions", "block" => "blocks", "item" => "items", "entity_type" => "entity_types", "fluid" => "fluids", k => k });
            if let Some(id) = name(&format!("tags/{kind}"), ".json").or_else(|| name(&plural, ".json")) {
                let values = json["values"].as_array().into_iter().flatten().filter_map(|v| v.as_str().or_else(|| v["id"].as_str())).map(str::to_owned);
                let list = tags.entry((kind, id)).or_default();
                if json["replace"] == true {
                    list.clear();
                    list.push(INSTEAD.to_owned());
                }
                list.extend(values);
                return;
            }
        }
        if let Some(id) = name("predicate", ".json").or_else(|| name("predicates", ".json")) {
            self.predicates.insert(id, Arc::new(json));
        } else if let Some(id) = name("loot_table", ".json").or_else(|| name("loot_tables", ".json")) {
            self.loot.insert(id, Arc::new(json));
        } else if let Some(id) = name("item_modifier", ".json").or_else(|| name("item_modifiers", ".json")) {
            self.modifiers.insert(id, Arc::new(json));
        } else if let Some(id) = name("slot_source", ".json") {
            self.slots.insert(id, Arc::new(json));
        } else if let Some(id) = name("context_int_provider", ".json") {
            self.numbers.insert((true, id), Arc::new(json));
        } else if let Some(id) = name("context_float_provider", ".json") {
            self.numbers.insert((false, id), Arc::new(json));
        } else if let Some(id) = name("recipe", ".json").or_else(|| name("recipes", ".json")) {
            recipes.insert(id, json);
        } else if let Some(id) = name("advancement", ".json").or_else(|| name("advancements", ".json")) {
            self.advancement(&id, &json);
        } else if let Some((kind, rest)) = inside.split_once('/') {
            // (The generator's are a folder further in.)
            let (kind, rest) = match rest.split_once('/') {
                Some((more, rest)) if kind == "worldgen" => (format!("worldgen/{more}"), rest),
                _ => (kind.to_owned(), rest),
            };
            if let Some(n) = rest.strip_suffix(".json") {
                self.others.push((kind, format!("{space}:{n}"), json));
            }
        }
    }

    /// Writes out the tags that name other tags. The game's own are added to.
    fn settle_tags(&mut self, raw: &BTreeMap<(&'static str, String), Vec<String>>) {
        fn open(kind: &'static str, id: &str, raw: &BTreeMap<(&'static str, String), Vec<String>>, out: &mut Vec<String>, deep: u8) {
            if deep > 32 {
                return;
            }
            let add = |out: &mut Vec<String>, name: String| if !out.contains(&name) { out.push(name) };
            if !raw.get(&(kind, id.to_owned())).is_some_and(|l| l.first().is_some_and(|f| f == INSTEAD)) {
                for own in game_tag(kind, bare(id)).unwrap_or_default() {
                    add(out, own);
                }
                // The game's tag may have others in it that the packs add to.
                if let Some(Some(space)) = id.split_once(':').map(|(space, _)| (space == "minecraft").then_some(space)) {
                    for (_, _, inner) in nested().filter(|(k, name, _)| *k == kind && *name == bare(id)) {
                        for other in inner.map(|i| format!("{space}:{i}")) {
                            open(kind, &other, raw, out, deep + 1);
                        }
                    }
                }
            }
            for v in raw.get(&(kind, id.to_owned())).into_iter().flatten().filter(|v| *v != INSTEAD) {
                match v.strip_prefix('#') {
                    Some(other) => open(kind, &full(other), raw, out, deep + 1),
                    None if kind == "function" => add(out, full(v)),
                    None => add(out, bare(v).to_owned()),
                }
            }
        }
        // With the packs' tags change the game's that have them in them, however far down.
        let mut wanted: std::collections::BTreeSet<(&'static str, String)> = raw.keys().cloned().collect();
        loop {
            let before = wanted.len();
            for (kind, name, mut inner) in nested() {
                let Some(kind) = TAGS.into_iter().find(|k| *k == kind) else { continue };
                if !wanted.contains(&(kind, full(name))) && inner.any(|i| wanted.contains(&(kind, full(i)))) {
                    wanted.insert((kind, full(name)));
                }
            }
            if wanted.len() == before {
                break;
            }
        }
        for (kind, id) in wanted {
            let mut out = Vec::new();
            open(kind, &id, raw, &mut out, 0);
            self.tags.insert((kind, id), out);
        }
    }

    /// What a tag holds, by name.
    pub fn tag(&self, kind: &'static str, name: &str) -> Option<Vec<String>> {
        self.tags.get(&(kind, full(name))).cloned().or_else(|| game_tag(kind, bare(name)))
    }

    /// The items an ingredient takes: an item, a `#tag`, or a list of them.
    pub fn loot(&self, id: &str) -> Option<Arc<Value>> {
        if self.loot.is_empty() { None } else { self.loot.get(&full(id)).cloned() }
    }

    pub fn modifier(&self, id: &str) -> Option<Arc<Value>> {
        self.modifiers.get(&full(id)).cloned()
    }

    pub fn slots(&self, id: &str) -> Option<Arc<Value>> {
        self.slots.get(&full(id)).cloned()
    }

    pub fn number(&self, whole: bool, id: &str) -> Option<Arc<Value>> {
        self.numbers.get(&(whole, full(id))).cloned().or_else(|| usual_number(whole, bare(id)))
    }

    /// A predicate by name: a pack's, or one of the game's two about tools.
    pub fn predicate(&self, id: &str) -> Option<Arc<Value>> {
        let id = full(id);
        self.predicates.get(&id).cloned().or_else(|| Some(Arc::new(match id.as_str() {
            "minecraft:tool/can_shear" => serde_json::json!({ "type": "match_tool", "predicate": { "items": "minecraft:shears" } }),
            "minecraft:tool/can_silk_touch" => serde_json::json!({ "type": "match_tool", "predicate": { "predicates": { "minecraft:enchantments": [{ "enchantments": "minecraft:silk_touch", "levels": { "min": 1 } }] } } }),
            "minecraft:block/fast_cooking" => serde_json::json!({ "type": "match_block", "blocks": ["smoker", "blast_furnace"] }),
            _ => return None,
        })))
    }

    pub fn ingredient(&self, v: &Value) -> Vec<i32> {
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

    /// An ingredient, with its tag if that is one the client knows as it is.
    fn takes(&self, v: &Value) -> crate::crafting::Takes {
        let tag = v.as_str().and_then(|s| s.strip_prefix('#')).map(full).filter(|t| !self.tags.contains_key(&("item", t.clone())));
        crate::crafting::Takes { items: self.ingredient(v), tag, ..Default::default() }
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
    if kind == "worldgen/structure" {
        let line = include_str!("../../data/structure_tags.txt").lines().find(|l| l.split(' ').next() == Some(name))?;
        return Some(line.split(' ').skip(1).map(str::to_owned).collect());
    }
    if kind == "villager_trade" {
        return crate::trades::game_tag(name);
    }
    let ids = all.get(kind)?.get(name)?;
    let named: Box<dyn Fn(usize) -> Option<String>> = match kind {
        "block" => Box::new(|i| crate::anvil::States::get().block_name(i).map(str::to_owned)),
        "item" => Box::new(|i| crate::drops::item_name(i as i32).map(str::to_owned)),
        "entity_type" => Box::new(|i| match i as i32 {
            titan_protocol::packets::play::PLAYER_ENTITY_TYPE => Some("player".to_owned()),
            // (What is shot is kept apart from the creatures.)
            6 => Some("arrow".to_owned()),
            128 => Some("spectral_arrow".to_owned()),
            141 => Some("trident".to_owned()),
            i => crate::mobs::entity_name_of(i).map(str::to_owned),
        }),
        "potion" => Box::new(|i| crate::effects::potion_names().nth(i).map(str::to_owned)),
        "worldgen/biome" | "enchantment" | "instrument" | "damage_type" | "painting_variant" | "banner_pattern" | "dialog" | "timeline" => {
            let registry = kind.to_owned();
            Box::new(move |i| crate::config_data::game_entry_name(&registry, i).map(|n| bare(n).to_owned()))
        }
        "fluid" => Box::new(|i| ["empty", "flowing_water", "water", "flowing_lava", "lava"].get(i).map(|n| (*n).to_owned())),
        _ => return None,
    };
    Some(ids.iter().filter_map(|i| named(*i)).collect())
}

/// Whether one of the game's own tags has this in it.
pub fn in_tag(kind: &str, tag: &str, name: &str) -> bool {
    let tag = tag.trim_start_matches('#').trim_start_matches("minecraft:");
    game_tag(kind, tag).is_some_and(|l| l.iter().any(|n| bare(n) == name))
}

/// The blocks in one of the game's own tags, by name.
pub fn game_block_tag(name: &str) -> std::collections::HashSet<String> {
    game_tag("block", name).unwrap_or_default().into_iter().collect()
}

/// The items in one of the game's own tags.
pub fn game_item_tag(name: &str) -> Option<Vec<i32>> {
    Some(game_tag("item", name)?.iter().filter_map(|n| crate::drops::item_named(n)).collect())
}

pub fn item_tag(shared: &Shared, name: &str) -> Option<Vec<i32>> {
    shared.script.packs().tag("item", name).map(|l| l.iter().filter_map(|n| crate::drops::item_named(n)).collect())
}

/// Turns packs off in a world that is about to be made (`initial-disabled-packs`).
pub fn start_without(world: &Path, packs: &[String]) {
    let kept = world.join("datapacks").join("disabled.txt");
    if packs.is_empty() || kept.exists() || world.join("titan.world").exists() || world.join("level.dat").exists() {
        return;
    }
    let names: Vec<&str> = packs.iter().map(|p| p.trim().trim_start_matches("file/")).collect();
    if let Err(err) = std::fs::create_dir_all(world.join("datapacks")).and_then(|()| std::fs::write(&kept, names.join("\n"))) {
        tracing::warn!(%err, "could not turn off the data packs in disabled_packs");
    }
}

/// `/datapack <list|enable|disable> [name]`.
pub fn command(src: &Source, r: &mut Reader<'_>) -> Res<(i32, String)> {
    let script = &src.shared.script;
    let packs = script.packs();
    let what = word(r, "list, enable, disable or create")?;
    if what == "list" {
        let own = src.shared.rules.experiments(&[]);
        let on: Vec<&str> = own.iter().map(|e| super::bare(e)).chain(packs.list.iter().filter(|p| p.1).map(|p| p.0.as_str())).collect();
        let off: Vec<&str> = packs.list.iter().filter(|p| !p.1).map(|p| p.0.as_str()).collect();
        return Ok((on.len() as i32, if packs.list.is_empty() && on.is_empty() { "There are no data packs (they go in the world's datapacks folder)".to_owned() } else { format!("{} data pack(s) in use: §a{}§r. Not in use: §7{}", on.len(), on.join(", "), if off.is_empty() { "none".to_owned() } else { off.join(", ") }) }));
    }
    // `/datapack create <name> <description>`: a new, empty pack in the world's folder, in use at once.
    if what == "create" {
        r.space();
        let name = r.quoted()?.map_or_else(|| word(r, "The pack's name").map(str::to_owned), Ok)?;
        let description = crate::admin::text_of(r.rest());
        if name.is_empty() || !name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '_' | '-' | '.')) {
            return Err(format!("! Invalid characters in new pack name '{name}'"));
        }
        let Some(dir) = script.world() else { return Err("! This world is not saved, so it has no data packs".to_owned()) };
        let pack = dir.join("datapacks").join(&name);
        if pack.exists() || packs.list.iter().any(|p| p.0 == name) {
            return Err(format!("! Pack with name '{name}' already exists"));
        }
        let meta = serde_json::json!({ "pack": { "description": description, "min_format": FORMAT, "max_format": FORMAT } });
        let made = std::fs::create_dir_all(pack.join("data")).and_then(|()| std::fs::write(pack.join("pack.mcmeta"), serde_json::to_string_pretty(&meta).unwrap_or_default()));
        if let Err(err) = made {
            tracing::warn!(%err, "could not create the data pack {name}");
            return Err(format!("! Can't create pack with name '{name}'. Check logs"));
        }
        super::function::reload(&src.shared);
        return Ok((1, format!("Created new empty pack with name '{name}'")));
    }
    let on = match what {
        "enable" => true,
        "disable" => false,
        other => return Err(format!("! {other}? Use list, enable, disable or create")),
    };
    r.space();
    let name = r.quoted()?.unwrap_or_else(|| r.rest().trim().to_owned());
    let name = name.strip_prefix("file/").unwrap_or(&name).to_owned();
    // The game's own experiments are part of a world from when it is made.
    let experiment = super::full(&name);
    if on && crate::gamerules::EXPERIMENTS.contains(&experiment.as_str()) && !packs.list.iter().any(|p| p.0 == name) {
        return Err(if src.shared.rules.experiments(&packs.feature_flags).contains(&experiment) {
            format!("! Pack '{name}' is already enabled!")
        } else {
            format!("! Pack '{name}' cannot be enabled, since required flags are not enabled in this world: {experiment}!")
        });
    }
    let Some(pack) = packs.list.iter().find(|p| p.0 == name) else { return Err(format!("! Unknown data pack '{name}'")) };
    if on && script.world().is_some_and(|dir| !pack_fits(&dir.join("datapacks").join(&name))) {
        return Err(format!("! Pack '{name}' does not support this version of the game (format {FORMAT})"));
    }
    if pack.1 == on {
        return Err(format!("! Pack '{name}' is {} enabled!", if on { "already" } else { "not" }));
    }
    let Some(dir) = script.world() else { return Err("! This world is not saved, so it has no data packs".to_owned()) };
    let off: Vec<&str> = packs.list.iter().filter(|p| if p.0 == name { !on } else { !p.1 }).map(|p| p.0.as_str()).collect();
    std::fs::write(dir.join("datapacks").join("disabled.txt"), off.join("\n")).map_err(|e| format!("! {e}"))?;
    super::function::reload(&src.shared);
    Ok((1, format!("{} data pack {name}", if on { "Enabled" } else { "Disabled" })))
}

/// JSON as NBT.
pub fn from_json(v: &Value) -> crate::nbt::Tag {
    use crate::nbt::Tag;
    match v {
        Value::Null => Tag::Compound(Vec::new()),
        Value::Bool(b) => Tag::Byte(i8::from(*b)),
        Value::Number(n) => n.as_i64().map_or_else(|| Tag::Double(n.as_f64().unwrap_or(0.0)), |i| i32::try_from(i).map_or(Tag::Long(i), Tag::Int)),
        Value::String(s) => Tag::String(s.clone()),
        Value::Array(l) => Tag::List(l.iter().map(from_json).collect()),
        Value::Object(o) => Tag::Compound(o.iter().map(|(k, v)| (k.clone(), from_json(v))).collect()),
    }
}

/// NBT as JSON.
pub fn to_json(tag: &crate::nbt::Tag) -> Value {
    use crate::nbt::Tag;
    match tag {
        Tag::Byte(n) => Value::from(*n),
        Tag::Short(n) => Value::from(*n),
        Tag::Int(n) => Value::from(*n),
        Tag::Long(n) => Value::from(*n),
        Tag::Float(n) => Value::from(*n),
        Tag::Double(n) => Value::from(*n),
        Tag::String(s) => Value::from(s.as_str()),
        Tag::Compound(f) => Value::Object(f.iter().map(|(k, v)| (k.clone(), if let (Tag::Byte(n @ 0..=1), true) = (v, FLAGS.contains(&k.as_str())) { Value::Bool(*n == 1) } else { to_json(v) })).collect()),
        other => Value::Array(super::snbt::entries(other).iter().map(to_json).collect()),
    }
}

/// What a modifier written as SNBT says yes or no to (there, that is 1 or 0).
const FLAGS: [&str; 12] = ["add", "append", "replace", "expand", "use_input_count", "only_compatible", "raining", "thundering", "trail", "twinkle", "expected", "skip_existing_chunks"];

pub fn predicate(shared: &Shared, id: &str) -> Option<Arc<Value>> {
    shared.script.packs().predicate(id)
}

/// Whether a predicate holds for a source.
pub fn holds(c: &Value, src: &Source) -> bool {
    super::loot::holds(c, &super::loot::Case::of(src))
}

#[cfg(test)]
mod nested_tag_tests {
    use super::*;

    #[test]
    fn the_folders_for_this_version_are_laid_over_the_rest() {
        let meta = serde_json::json!({"overlays": {"entries": [
            {"formats": [15, 48], "directory": "old"},
            {"formats": {"min_inclusive": 90, "max_inclusive": 500}, "directory": "a"},
            {"min_format": [121, 0], "max_format": [129, 5], "directory": "b"},
            {"min_format": 130, "max_format": 140, "directory": "later"}
        ]}});
        let folders = overlays(&meta);
        assert_eq!(folders, ["a", "b"]);
        let file = |p: &str, t: &str| (p.to_owned(), t.as_bytes().to_vec());
        let got = lay_over(vec![file("b/data/x/function/f.mcfunction", "b"), file("a/data/x/function/f.mcfunction", "a"), file("data/x/function/f.mcfunction", "base"), file("old/data/x/function/g.mcfunction", "old"), file("a/data/x/function/h.mcfunction", "a")], &folders);
        assert_eq!(got, [file("data/x/function/f.mcfunction", "b"), file("data/x/function/h.mcfunction", "a")]);
    }

    #[test]
    fn a_tag_grows_with_the_ones_in_it() {
        let world = std::env::temp_dir().join(format!("titan-nested-{}", std::process::id()));
        let pack = world.join("datapacks/p");
        let put = |path: &str, text: &str| {
            let file = pack.join(path);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, text).unwrap();
        };
        put("pack.mcmeta", "{}");
        put("data/minecraft/tags/worldgen/biome/is_forest.json", r#"{"values":["mine:glow"]}"#);
        put("data/minecraft/tags/worldgen/biome/is_ocean.json", r#"{"replace":true,"values":["mine:pond"]}"#);
        let (packs, _) = Packs::read(&world);
        let _ = std::fs::remove_dir_all(&world);
        let forest = packs.tag("worldgen/biome", "is_forest").unwrap();
        assert!(forest.contains(&"mine:glow".to_owned()) && forest.contains(&"birch_forest".to_owned()));
        // The game's tag for where mineshafts go has the forests in it.
        assert!(packs.tag("worldgen/biome", "minecraft:has_structure/mineshaft").unwrap().contains(&"mine:glow".to_owned()));
        assert_eq!(packs.tag("worldgen/biome", "is_ocean").unwrap(), ["mine:pond"]);
        assert!(!packs.tag("worldgen/biome", "is_river").unwrap().contains(&"mine:glow".to_owned()));
    }
}
