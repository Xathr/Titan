//! What data packs add to the lists the game keeps for good (its registries): enchantments,
//! biomes, dimension types, painting variants, kinds of harm and the rest.
//!
//! As in the game, these are read once, when the server starts: every item, chunk and
//! player that is told of one goes by its number, so `/reload` leaves them as they are.
//! A pack's own entries come after the game's; one with the name of one of the game's
//! takes its place.

use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::sync::OnceLock;

use serde_json::Value;

use crate::nbt::Tag;
use crate::script::bare;
use crate::script::packs::Packs;

/// What packs have, by list and name (without `minecraft:`).
#[derive(Default)]
pub struct Extras {
    entries: BTreeMap<String, BTreeMap<String, Value>>,
    /// The packs as they were at the start, for the tags the entries go by.
    packs: Packs,
    /// What they have in lists only the server knows: trades and trial spawners.
    rules: BTreeMap<String, BTreeMap<String, Value>>,
    /// What they have for the world's generator (`worldgen/...` and `dimension`), by kind and full name.
    pub land: BTreeMap<String, BTreeMap<String, Value>>,
}

static EXTRAS: OnceLock<Extras> = OnceLock::new();

/// Reads what the packs of a world add, before anything asks. Nothing changes afterwards.
pub fn load(world: &Path) {
    if !world.join("datapacks").is_dir() && !crate::script::packs::new_trades() {
        return;
    }
    let extras = Extras::read(world);
    let (count, tags) = (extras.entries.values().map(BTreeMap::len).sum::<usize>(), extras.packs.tag_names().len());
    if count > 0 {
        tracing::info!("Data packs add or change {count} thing(s) in the game's lists");
    }
    if count > 0 || tags > 0 || !extras.land.is_empty() || !extras.rules.is_empty() || !extras.templates().is_empty() {
        let _ = EXTRAS.set(extras);
        crate::land::load(world, get());
    }
}

pub fn get() -> &'static Extras {
    static NONE: OnceLock<Extras> = OnceLock::new();
    EXTRAS.get().unwrap_or_else(|| NONE.get_or_init(Extras::default))
}

/// What packs have in one of the lists, by name.
pub fn of(registry: &str) -> impl Iterator<Item = (&'static str, &'static Value)> {
    get().entries.get(registry).into_iter().flatten().map(|(n, v)| (n.as_str(), v))
}

impl Extras {
    pub fn read(world: &Path) -> Self {
        Self::of_packs(Packs::read(world).0)
    }

    pub fn of_packs(packs: Packs) -> Self {
        let mut this = Self::default();
        for (kind, name, json) in &packs.others {
            if crate::config_data::is_synced(kind) && fits(kind, json) {
                this.entries.entry(kind.clone()).or_default().insert(bare(name).to_owned(), json.clone());
            }
            if matches!(kind.as_str(), "villager_trade" | "trade_set" | "trial_spawner" | "enchantment_provider") {
                this.rules.entry(kind.clone()).or_default().insert(name.clone(), json.clone());
            }
            if kind.starts_with("worldgen/") || kind == "dimension" || kind == "dimension_type" || kind == "world_preset" || kind == "flat_level_preset" {
                this.land.entry(kind.trim_start_matches("worldgen/").to_owned()).or_default().insert(name.clone(), json.clone());
            }
        }
        this.packs = packs;
        this
    }

    /// What packs have in one of the lists only the server knows, by its full name.
    pub fn rule(&self, kind: &str, name: &str) -> Option<&Value> {
        self.rules.get(kind)?.get(name)
    }

    /// Whether packs have a say in one of those lists.
    pub fn has_rules(&self, kind: &str) -> bool {
        self.rules.contains_key(kind)
    }

    pub fn entries(&self, registry: &str) -> impl Iterator<Item = (&String, &Value)> {
        self.entries.get(registry).into_iter().flatten()
    }

    /// Whether packs have tags of this kind.
    pub fn has_tags(&self, registry: &str) -> bool {
        self.packs.tag_names().iter().any(|(kind, _)| *kind == registry)
    }

    /// Whether something is in a tag, with what the packs put in it.
    pub fn tagged(&self, kind: &'static str, tag: &str, name: &str) -> bool {
        self.packs.tag(kind, tag).is_some_and(|l| l.iter().any(|n| bare(n) == name))
    }

    /// The tags packs have, each with the numbers of what is in it, for the client.
    pub fn tags(&self, registry: &str, id: &dyn Fn(&str) -> Option<i32>) -> Vec<(String, Vec<i32>)> {
        self.packs.tag_names().into_iter().filter(|(kind, _)| *kind == registry).map(|(kind, name)| (bare(name).to_owned(), self.packs.tag(kind, name).unwrap_or_default().iter().filter_map(|n| id(bare(n))).collect())).collect()
    }

    /// The full names of the tags of a kind the packs have a say in.
    pub fn changed_tags(&self, registry: &str) -> Vec<String> {
        self.packs.tag_names().into_iter().filter(|(kind, _)| *kind == registry).map(|(_, name)| name.to_owned()).collect()
    }

    /// The full names of what is in a tag.
    pub fn members(&self, kind: &'static str, tag: &str) -> Vec<String> {
        self.packs.tag(kind, tag).unwrap_or_default().iter().map(|n| crate::script::full(n)).collect()
    }

    /// The full names something means: a name, a `#tag`, or a list of them.
    pub fn names_in(&self, kind: &'static str, v: &Value) -> Vec<String> {
        match v {
            Value::String(s) => match s.strip_prefix('#') {
                Some(tag) => self.members(kind, tag),
                None => vec![crate::script::full(s)],
            },
            Value::Array(l) => l.iter().flat_map(|v| self.names_in(kind, v)).collect(),
            _ => Vec::new(),
        }
    }

    /// The packs' structure templates, as in their files.
    pub fn templates(&self) -> &HashMap<String, Vec<u8>> {
        &self.packs.templates
    }

    /// The numbers of the items something is for: a name, a `#tag`, or a list.
    fn items(&self, v: &Value) -> Vec<i32> {
        self.packs.ingredient(v)
    }

    /// The names of the enchantments something means.
    fn enchantments(&self, v: &Value) -> Vec<String> {
        match v {
            Value::String(s) => match s.strip_prefix('#') {
                Some(tag) => self.packs.tag("enchantment", tag).unwrap_or_default().iter().map(|n| bare(n).to_owned()).collect(),
                None => vec![bare(s).to_owned()],
            },
            Value::Array(l) => l.iter().flat_map(|v| self.enchantments(v)).collect(),
            _ => Vec::new(),
        }
    }

    /// The packs' enchantments, and the game's they change.
    pub fn enchantment_list(&self) -> Vec<Enchanting> {
        self.entries("enchantment")
            .map(|(name, e)| {
                let cost = |key: &str| (whole(&e[key]["base"], 1), whole(&e[key]["per_level_above_first"], 0));
                Enchanting {
                    name: name.clone(),
                    max_level: whole(&e["max_level"], 1).clamp(1, 255),
                    weight: whole(&e["weight"], 1).clamp(1, 1024) as u32,
                    min_cost: cost("min_cost"),
                    max_cost: cost("max_cost"),
                    anvil_cost: whole(&e["anvil_cost"], 0),
                    supported: self.items(&e["supported_items"]),
                    primary: (!e["primary_items"].is_null()).then(|| self.items(&e["primary_items"])),
                    exclusive: self.enchantments(&e["exclusive_set"]),
                }
            })
            .collect()
    }

    /// The enchantments in each tag the packs have, by name.
    pub fn enchantment_tags(&self) -> HashMap<String, Vec<String>> {
        self.packs.tag_names().into_iter().filter(|(kind, _)| *kind == "enchantment").map(|(kind, name)| (bare(name).to_owned(), self.packs.tag(kind, name).unwrap_or_default().iter().map(|n| bare(n).to_owned()).collect())).collect()
    }
}

/// An enchantment as a pack writes it, with its tags opened.
pub struct Enchanting {
    pub name: String,
    pub max_level: i32,
    pub weight: u32,
    pub min_cost: (i32, i32),
    pub max_cost: (i32, i32),
    pub anvil_cost: i32,
    pub supported: Vec<i32>,
    pub primary: Option<Vec<i32>>,
    /// The names of those it cannot go with.
    pub exclusive: Vec<String>,
}

fn whole(v: &Value, or: i32) -> i32 {
    v.as_i64().map_or(or, |n| n.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32)
}

/// Whether an entry has what no client can do without: one that has not would keep everybody out.
fn fits(kind: &str, json: &Value) -> bool {
    let needs: &[&str] = match kind {
        "enchantment" => &["description", "supported_items", "weight", "max_level", "min_cost", "max_cost", "anvil_cost", "slots"],
        "painting_variant" => &["asset_id", "width", "height"],
        "jukebox_song" => &["sound_event", "description", "length_in_seconds", "comparator_output"],
        "damage_type" => &["message_id", "scaling", "exhaustion"],
        "worldgen/biome" => &["has_precipitation", "temperature", "downfall", "effects"],
        "dimension_type" => &["min_y", "height", "logical_height", "coordinate_scale", "ambient_light", "has_skylight", "has_ceiling"],
        "trim_material" => &["description", "palette_id"],
        "trim_pattern" => &["description", "asset_id"],
        "banner_pattern" => &["asset_id", "translation_key"],
        _ => &[],
    };
    let missing: Vec<&&str> = needs.iter().filter(|k| json[**k].is_null()).collect();
    if !missing.is_empty() {
        tracing::warn!("A data pack's {kind} is left out: it does not say its {}", missing.iter().map(|k| **k).collect::<Vec<_>>().join(", "));
    }
    (json.is_object() || matches!(kind, "dispense_behavior" | "block_transformer") && json.is_array()) && missing.is_empty()
}

/// JSON with no `minecraft:` in front of any name in it, as this server keeps the game's.
pub fn plain(json: &Value) -> Value {
    match json {
        Value::String(s) => Value::String(s.replace("minecraft:", "")),
        Value::Array(l) => Value::Array(l.iter().map(plain).collect()),
        Value::Object(o) => Value::Object(o.iter().map(|(k, v)| (bare(k).to_owned(), plain(v))).collect()),
        other => other.clone(),
    }
}

/// An entry as the client is sent it: network NBT, without what only a generator reads.
pub fn for_client(registry: &str, json: &Value) -> Vec<u8> {
    let mut json = json.clone();
    if let (true, Some(o)) = (registry == "worldgen/biome", json.as_object_mut()) {
        for key in ["features", "carvers", "spawners", "spawn_costs", "creature_spawn_probability"] {
            o.remove(key);
        }
    }
    crate::nbt::write_network(&tag(&json))
}

/// JSON as NBT, a list's numbers all of one kind.
fn tag(v: &Value) -> Tag {
    match v {
        Value::Array(l) if l.iter().all(Value::is_number) && l.iter().any(|n| n.as_i64().is_none()) => Tag::List(l.iter().map(|n| Tag::Double(n.as_f64().unwrap_or(0.0))).collect()),
        Value::Array(l) => Tag::List(l.iter().map(tag).collect()),
        Value::Object(o) => Tag::Compound(o.iter().filter(|(_, v)| !v.is_null()).map(|(k, v)| (k.clone(), tag(v))).collect()),
        other => crate::script::packs::from_json(other),
    }
}
