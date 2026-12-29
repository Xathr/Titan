//! Land from data packs: what their `worldgen` and `dimension` folders change in the
//! generator, and the worlds they add beside the game's three.
//!
//! The generator (`titan-worldgen`) reads its data from tables; the packs' are laid over
//! the game's before the first world is made. A world a pack adds has a number from 3 up,
//! written down in the world's folder (`titan.dimensions`) so it keeps it whatever packs come
//! and go, and its own folder, `dimensions/<namespace>/<name>`, as the game has it.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::OnceLock;

use serde_json::{Value, json};
use titan_worldgen::biome::BiomeTable;
use titan_worldgen::density::Data;
use titan_worldgen::overworld::{Biomes, Flat, Overworld};

use crate::extras::{self, Extras};
use crate::nbt::Tag;
use crate::script::{bare, full};
use crate::section::{SECTION_VOLUME, Section};
use crate::terrain::Kind;
use crate::world::{tall, low_y, section_count};

/// The number of the first world a pack adds.
pub const FIRST: u8 = 3;

/// A world packs have (or had, when its number was given out).
pub struct Dimension {
    /// Its name, with the namespace.
    pub name: String,
    /// What the pack says of it; nothing if no pack has it any more.
    json: Option<Value>,
}

#[derive(Default)]
struct Lands {
    dimensions: Vec<Dimension>,
    /// Tells one set of packs from another.
    mark: u64,
}

static LANDS: OnceLock<Lands> = OnceLock::new();

fn lands() -> &'static Lands {
    static NONE: OnceLock<Lands> = OnceLock::new();
    LANDS.get().unwrap_or_else(|| NONE.get_or_init(Lands::default))
}

/// Lays what packs have over the generator's data, and numbers their worlds.
pub fn load(world: &Path, extras: &Extras) {
    let (tables, templates) = overlay(extras);
    let known = std::fs::read_to_string(world.join("titan.dimensions")).unwrap_or_default();
    let dimensions = number(&known, extras);
    let names: Vec<&str> = dimensions.iter().map(|d| d.name.as_str()).collect();
    if names.join("\n") != known.trim() {
        if let Err(err) = std::fs::create_dir_all(world).and_then(|()| std::fs::write(world.join("titan.dimensions"), names.join("\n") + "\n")) {
            tracing::warn!(%err, "could not write down which number each data pack's world has");
        }
    }
    let count = dimensions.iter().filter(|d| d.json.is_some()).count();
    if count > 0 {
        tracing::info!("Data packs add {count} world(s): {}", dimensions.iter().filter(|d| d.json.is_some()).map(|d| d.name.as_str()).collect::<Vec<_>>().join(", "));
    }
    let _ = LANDS.set(Lands { dimensions, mark: mark(&tables, &templates, extras) });
    titan_worldgen::packs::set(titan_worldgen::packs::Overlay { tables, templates });
    stretch();
}

/// The packs' worlds in the order of their numbers: those written down before, then new ones.
fn number(known: &str, extras: &Extras) -> Vec<Dimension> {
    let none = std::collections::BTreeMap::new();
    let worlds = extras.land.get("dimension").unwrap_or(&none);
    let mut names: Vec<String> = known.lines().map(|l| l.trim().to_owned()).filter(|l| !l.is_empty()).collect();
    for name in worlds.keys().filter(|n| !matches!(bare(n), "overworld" | "the_nether" | "the_end")) {
        if !names.contains(name) {
            names.push(name.clone());
        }
    }
    names.truncate(usize::from(u8::MAX - FIRST));
    names
        .into_iter()
        .map(|name| Dimension {
            json: worlds.get(&name).filter(|d| {
                let kind = d["generator"]["type"].as_str().map(bare);
                let fits = matches!(kind, Some("noise" | "flat"));
                if !fits {
                    tracing::warn!("A data pack's world {name} is left out: its generator is not of a kind Titan knows (noise or flat)");
                }
                fits
            }).cloned(),
            name,
        })
        .collect()
}

/// A number that changes with anything the packs have for the generator, or 0 without packs.
fn mark(tables: &HashMap<String, HashMap<String, Value>>, templates: &HashMap<String, String>, extras: &Extras) -> u64 {
    let mut lines: Vec<String> = tables.iter().flat_map(|(kind, t)| t.iter().map(move |(name, v)| format!("{kind} {name} {v}"))).collect();
    lines.extend(templates.iter().map(|(name, t)| format!("{name} {t}")));
    lines.extend(["dimension", "dimension_type"].iter().filter_map(|k| extras.land.get(*k)).flatten().map(|(name, v)| format!("{name} {v}")));
    if lines.is_empty() {
        return 0;
    }
    lines.sort_unstable();
    // FNV-1a: the same in every build, unlike the standard library's.
    lines.iter().flat_map(|l| l.bytes().chain([0])).fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3))
}

/// What the store of made chunks is marked with, so that it is begun again when packs change the land.
pub fn store_name(kind: Kind) -> String {
    match lands().mark {
        0 => kind.name().to_owned(),
        mark => format!("{} {mark:x}", kind.name()),
    }
}

// --- the generator's tables ---------------------------------------------------

/// The kinds of thing whose files the generator reads as they are.
const AS_WRITTEN: [&str; 12] = ["carver", "noise", "density_function", "noise_settings", "material_rule", "material_condition", "placed_feature", "block_state_provider", "processor_list", "template_pool", "structure", "structure_set"];

type Tables = HashMap<String, HashMap<String, Value>>;

fn overlay(extras: &Extras) -> (Tables, HashMap<String, String>) {
    let mut tables: Tables = HashMap::new();
    let mut put = |table: &str, name: &str, v: Value| {
        tables.entry(table.to_owned()).or_default().insert(name.to_owned(), v);
    };
    for (kind, entries) in &extras.land {
        for (name, json) in entries {
            match kind.as_str() {
                k if AS_WRITTEN.contains(&k) => put(k, name, json.clone()),
                "feature" | "configured_feature" => put("configured_feature", name, json.clone()),
                "biome" => {
                    put("biome_climate", name, json!({ "temperature": json["temperature"], "temperature_modifier": json["temperature_modifier"] }));
                    put("biome_features", name, json["features"].clone());
                    put("biome_carvers", name, json["carvers"].clone());
                }
                "dimension" if json["generator"]["settings"]["noise_router"].is_object() => put("noise_settings", &written_out(name), json["generator"]["settings"].clone()),
                _ => {}
            }
        }
    }
    for name in extras.changed_tags("block") {
        put("block_tags", &name, json!({ "values": extras.members("block", &name) }));
    }
    let empty = std::collections::BTreeMap::new();
    let (structures, sets) = (extras.land.get("structure").unwrap_or(&empty), extras.land.get("structure_set").unwrap_or(&empty));
    let changed: HashSet<String> = extras.changed_tags("worldgen/biome").into_iter().collect();
    // Tags are opened here, as the generator has the game's opened already.
    let biomes = |v: &Value| Value::from(extras.names_in("worldgen/biome", v));
    for (name, json) in structures {
        put("structure_biomes", name, biomes(&json["biomes"]));
    }
    if !changed.is_empty() {
        let is_changed = |v: &Value| v.as_str().and_then(|s| s.strip_prefix('#')).is_some_and(|t| changed.contains(&full(t)));
        let game = Data::load();
        for (name, json) in game.structures() {
            if !structures.contains_key(name) && is_changed(&json["biomes"]) {
                put("structure_biomes", name, biomes(&json["biomes"]));
            }
        }
        let around = json!("#minecraft:required_ocean_monument_surrounding");
        if is_changed(&around) {
            put("structure_biomes", "minecraft:tag/required_ocean_monument_surrounding", biomes(&around));
        }
        let biased = json!("#minecraft:stronghold_biased_to");
        if let Some(rings) = game.structure_sets().get("minecraft:strongholds").filter(|_| is_changed(&biased)) {
            let mut rings = rings.clone();
            rings["placement"]["preferred_biomes"] = biomes(&biased);
            put("structure_set", "minecraft:strongholds", rings);
        }
    }
    for (name, json) in sets {
        let mut json = json.clone();
        let preferred = &json["placement"]["preferred_biomes"];
        if !preferred.is_null() {
            json["placement"]["preferred_biomes"] = biomes(preferred);
        }
        put("structure_set", name, json);
    }
    // Of the packs' templates, those that something the generator makes is built from.
    let named: String = ["template_pool", "structure", "configured_feature"].iter().filter_map(|t| tables.get(*t)).flat_map(HashMap::values).map(Value::to_string).collect();
    let templates = extras
        .templates()
        .iter()
        .filter(|(name, _)| titan_worldgen::templates::has(bare(name)) || named.contains(&format!("\"{name}\"")) || named.contains(&format!("\"{}\"", bare(name))))
        .filter_map(|(name, raw)| {
            let text = template(bare(name), raw);
            if text.is_none() {
                tracing::warn!("A data pack's structure {name} could not be read");
            }
            Some((bare(name).to_owned(), text?))
        })
        .collect();
    (tables, templates)
}

/// The name noise settings written out within a world are kept by.
fn written_out(dimension: &str) -> String {
    format!("titan:{}", dimension.replace(':', "/"))
}

/// A block state as the generator names it: every property, in order.
fn written(state: u16) -> String {
    let states = crate::anvil::States::get();
    let name = states.name(state);
    let mut props: Vec<String> = match states.entry(state).get("properties") {
        Some(Tag::Compound(c)) => c.iter().map(|(k, v)| format!("{k}={}", v.as_str().unwrap_or_default())).collect(),
        _ => Vec::new(),
    };
    props.sort_unstable();
    if props.is_empty() { name.to_owned() } else { format!("{name}[{}]", props.join(",")) }
}

/// NBT as text on one line.
fn line_of(tag: &Tag) -> String {
    crate::script::snbt::print(tag).replace('\n', "\\n").replace('\r', "")
}

/// A structure template, from the game's file to the lines the generator reads (see `titan-datagen`).
fn template(name: &str, raw: &[u8]) -> Option<String> {
    use std::fmt::Write;
    let plain = crate::nbt::ungzip(raw).unwrap_or_else(|_| raw.to_vec());
    let root = crate::nbt::read_root(&plain).ok()?;
    let list = |t: Option<&Tag>| -> Vec<Tag> { if let Some(Tag::List(l)) = t { l.clone() } else { Vec::new() } };
    let ints = |t: Option<&Tag>| -> [i32; 3] {
        let l = list(t);
        std::array::from_fn(|i| l.get(i).and_then(Tag::as_int).unwrap_or(0))
    };
    let text = |t: &Tag, key: &str| t.get(key).and_then(Tag::as_str).map(|s| bare(s).to_owned());
    // (No word may be empty or have a space in it: the lines are taken apart by them.)
    let word = |t: &Tag, key: &str, or: &str| text(t, key).filter(|s| !s.is_empty() && !s.contains(char::is_whitespace)).unwrap_or_else(|| or.to_owned());
    let size = ints(root.get("size"));
    if size.iter().any(|n| !(0..=1024).contains(n)) {
        return None;
    }
    let version = root.get("DataVersion").and_then(Tag::as_int).unwrap_or(crate::upgrade::UNKNOWN);
    let mut out = format!("T {name} {} {} {}\n", size[0], size[1], size[2]);
    let palettes = match root.get("palettes") {
        Some(Tag::List(l)) if !l.is_empty() => l.clone(),
        _ => vec![root.get("palette")?.clone()],
    };
    let mut states = 0;
    for (i, palette) in palettes.iter().enumerate() {
        let palette = list(Some(palette));
        if i > 0 {
            out.push_str("N\n");
        } else {
            states = palette.len();
        }
        // Every other list must be as long as the first: the blocks go by its numbers.
        if palette.len() != states {
            return None;
        }
        for state in &palette {
            let _ = writeln!(out, "P {}", written(crate::upgrade::state(state, version)));
        }
    }
    for block in list(root.get("blocks")) {
        let [x, y, z] = ints(block.get("pos"));
        let state = block.get("state").and_then(Tag::as_int).unwrap_or(0);
        if state < 0 || state as usize >= states {
            return None;
        }
        let data = block.get("nbt").cloned().map(|mut d| {
            crate::upgrade::held(&mut d, version);
            d
        });
        match data.as_ref().map(|d| (d, word(d, "id", ""))) {
            Some((d, id)) if id == "jigsaw" => {
                let last = word(d, "final_state", "air");
                // (Structure void means no block at all, which the generator looks for by name.)
                let last = if last.starts_with("structure_void") { last } else { written(crate::upgrade::written(&last, version)) };
                let number = |key: &str| d.get(key).and_then(Tag::as_int).unwrap_or(0);
                let _ = writeln!(out, "J {x} {y} {z} {state} {} {} {} {} {} {} {last}", word(d, "joint", "-"), word(d, "name", "empty"), word(d, "pool", "empty"), word(d, "target", "empty"), number("placement_priority"), number("selection_priority"));
            }
            Some((d, id)) if id == "structure_block" => {
                let _ = writeln!(out, "M {x} {y} {z} {}", word(d, "metadata", ""));
            }
            Some((d, id)) => {
                let table = word(d, "LootTable", "");
                let _ = if table.is_empty() { writeln!(out, "B {x} {y} {z} {state} n") } else { writeln!(out, "B {x} {y} {z} {state} n {table}") };
                // What else is kept in a block.
                let filled = d.get("Items").and_then(Tag::as_list).is_some_and(|l| !l.is_empty());
                if filled || matches!(id.as_str(), "sign" | "hanging_sign" | "command_block" | "mob_spawner" | "trial_spawner" | "vault") {
                    let _ = writeln!(out, "D {x} {y} {z} {}", line_of(d));
                }
            }
            None => {
                let _ = writeln!(out, "B {x} {y} {z} {state}");
            }
        }
    }
    for entity in list(root.get("entities")) {
        let Some(nbt) = entity.get("nbt") else { continue };
        let kind = text(nbt, "id").unwrap_or_default();
        let [x, y, z] = ints(entity.get("blockPos"));
        // A villager or an animal with nothing of its own is made as the game's own are.
        if matches!(kind.as_str(), "villager" | "zombie_villager" | "cat" | "horse" | "sheep" | "cow" | "pig" | "iron_golem") && nbt.get("CustomName").is_none() {
            let _ = writeln!(out, "E {x} {y} {z} {kind}");
        } else if !kind.is_empty() {
            let mut at = list(entity.get("pos")).into_iter().map(|n| match n {
                Tag::Double(n) => n,
                Tag::Float(n) => f64::from(n),
                other => f64::from(other.as_int().unwrap_or(0)),
            });
            let mut next = |block: i32| at.next().filter(|n| n.is_finite()).unwrap_or(f64::from(block) + 0.5) - f64::from(block);
            let _ = writeln!(out, "C {x} {y} {z} {} {} {} {}", next(x), next(y), next(z), line_of(nbt));
        }
    }
    Some(out)
}

// --- worlds ---------------------------------------------------------------------

/// The numbers and names of the packs' worlds that are there.
pub fn worlds() -> impl Iterator<Item = (u8, &'static str)> {
    lands().dimensions.iter().zip(FIRST..).filter(|(d, _)| d.json.is_some()).map(|(d, n)| (n, d.name.as_str()))
}

/// The full name of a world by its number.
pub fn name_of(dim: u8) -> &'static str {
    match dim {
        0 => "minecraft:overworld",
        1 => "minecraft:the_nether",
        2 => "minecraft:the_end",
        n => lands().dimensions.get(usize::from(n - FIRST)).map_or("minecraft:overworld", |d| d.name.as_str()),
    }
}

/// A world's number by its name, with or without `minecraft:`.
pub fn number_of(name: &str) -> Option<u8> {
    match bare(name) {
        "overworld" => Some(0),
        "the_nether" => Some(1),
        "the_end" => Some(2),
        _ => worlds().find(|(_, n)| *n == full(name)).map(|(d, _)| d),
    }
}

/// What a pack says of a world, one of its own or one of the game's.
fn json_of(dim: u8) -> Option<&'static Value> {
    match dim {
        0..FIRST => extras::get().land.get("dimension")?.get(name_of(dim)),
        n => lands().dimensions.get(usize::from(n - FIRST))?.json.as_ref(),
    }
}

/// What a flat world's generator says it is made of; nothing for any other generator.
fn flat_of(generator: &Value) -> Option<Flat> {
    if generator["type"].as_str().map(bare) != Some("flat") {
        return None;
    }
    let settings = &generator["settings"];
    Some(Flat {
        layers: settings["layers"].as_array().into_iter().flatten().map(|l| (l["block"].as_str().unwrap_or("air").to_owned(), l["height"].as_u64().unwrap_or(1).min(4096) as u32)).collect(),
        biome: bare(settings["biome"].as_str().unwrap_or("plains")).to_owned(),
        structures: settings.get("structure_overrides").map(|s| extras::get().names_in("worldgen/structure_set", s)),
        features: settings["features"] == true,
        lakes: settings["lakes"] == true,
    })
}

/// Whether a world is layers, the same everywhere (which clients draw the sky of otherwise).
pub fn is_flat(kind: Kind) -> bool {
    kind.is_flat() || matches!(kind, Kind::Superflat | Kind::Written(_)) || dim_of(kind).and_then(json_of).is_some_and(|d| d["generator"]["type"].as_str().map(bare) == Some("flat"))
}

/// The kind of a world a pack adds.
pub fn kind_of(dim: u8) -> Kind {
    // A flat world of nothing but layers is one and the same chunk: no generator is needed for that.
    if json_of(dim).is_some_and(|d| flat_of(&d["generator"]).is_some_and(|f| !f.features && !f.lakes && f.structures.is_some_and(|s| s.is_empty()))) { Kind::Layers(dim) } else { Kind::Pack(dim) }
}

/// A world preset a pack names, as a world kind: the dimension its overworld
/// names, resolved like a pack world. `None` where the preset, or the overworld
/// it names, is not there.
pub fn preset_of(name: &str) -> Option<Kind> {
    let preset = extras::get().land.get("world_preset")?.get(name)?;
    let dim = preset["dimensions"]["overworld"].as_str()?;
    let dim = full(dim);
    Some(match bare(&dim) {
        "overworld" => Kind::Vanilla,
        "the_nether" => Kind::Nether,
        "the_end" => Kind::End,
        _ => Kind::Pack(number_of(&dim)?),
    })
}

/// The name of a world's type, if a pack gives the world one.
fn type_name(dim: u8) -> Option<String> {
    let kind = &json_of(dim)?["type"];
    match kind.as_str() {
        Some(name) => Some(full(name)),
        None => {
            if dim >= FIRST {
                tracing::warn!("The type of {} must be named, not written out: it is taken for the overworld's", name_of(dim));
            }
            (dim >= FIRST).then(|| "minecraft:overworld".to_owned())
        }
    }
}

/// The number of a world's type in its registry, if a pack gives the world one.
pub fn type_id(dim: u8) -> Option<i32> {
    let name = type_name(dim)?;
    crate::config_data::registry_entry_id("dimension_type", bare(&name)).or_else(|| {
        tracing::warn!("{} is of the type {name}, which there is not: it is taken for the overworld's", name_of(dim));
        crate::config_data::registry_entry_id("dimension_type", "overworld")
    })
}

/// The full name of a world's type.
pub fn type_named(dim: u8) -> String {
    type_name(dim).unwrap_or_else(|| format!("minecraft:{}", match dim { 1 => "the_nether", 2 => "the_end", _ => "overworld" }))
}

/// A world's type as a pack writes it, if one does.
pub fn type_written(dim: u8) -> Option<&'static Value> {
    extras::get().land.get("dimension_type")?.get(&type_named(dim))
}

/// Which of the game's worlds a world is like, by its type: the nether (1) under a roof, the
/// end (2) with no sky, or else the overworld (0).
pub fn like(dim: u8) -> u8 {
    let Some(name) = type_name(dim) else { return if dim < FIRST { dim } else { 0 } };
    match extras::get().land.get("dimension_type").and_then(|t| t.get(&name)) {
        Some(t) if t["has_ceiling"] == true => 1,
        Some(t) if t["has_skylight"] == false => 2,
        Some(_) => 0,
        None => match bare(&name) {
            "the_nether" => 1,
            "the_end" => 2,
            _ => 0,
        },
    }
}

/// How far down and up a pack's kind of dimension says it goes, if a pack has a say in this one.
fn said(dim: u8) -> Option<(i32, i32)> {
    let t = extras::get().land.get("dimension_type")?.get(&type_name(dim)?)?;
    let whole = |key: &str, usual: i64| t[key].as_i64().unwrap_or(usual).clamp(-4096, 4096) as i32;
    let bottom = whole("min_y", 0);
    Some((bottom, bottom + whole("height", 256).max(16) - 1))
}

/// Has every world reach as far as the one that reaches furthest.
fn stretch() {
    for dim in 0..FIRST + lands().dimensions.len() as u8 {
        let Some((bottom, top)) = said(dim) else { continue };
        titan_worldgen::reach::stretch(bottom, top);
        if bottom < low_y() || top >= low_y() + tall() {
            tracing::warn!("{} reaches from {bottom} to {top}, further than Titan's worlds can: they go from {} to {}", name_of(dim), low_y(), low_y() + tall() - 1);
        }
    }
}

/// The lowest and the highest layer of a world, as its type has it (as far as Titan's worlds reach).
pub fn limits(dim: u8) -> (i32, i32) {
    static KNOWN: [OnceLock<(i32, i32)>; 256] = [const { OnceLock::new() }; 256];
    *KNOWN[usize::from(dim)].get_or_init(|| match said(dim) {
        Some((bottom, top)) => (bottom.clamp(low_y(), low_y() + tall() - 16), top.clamp(low_y() + 15, low_y() + tall() - 1)),
        None if like(dim) == 0 => (-64, 319),
        None => (0, 255),
    })
}

/// The world of the game's a kind of generator is for, or a pack's.
fn dim_of(kind: Kind) -> Option<u8> {
    match kind {
        Kind::Vanilla | Kind::Amplified | Kind::LargeBiomes => Some(0),
        Kind::Nether => Some(1),
        Kind::End => Some(2),
        Kind::Pack(n) | Kind::Layers(n) => Some(n),
        Kind::Flat | Kind::Terrain | Kind::Superflat | Kind::Debug | Kind::SingleBiome(_) | Kind::FlatPreset(_) | Kind::Written(_) => None,
    }
}

/// The level of a world's sea where a pack has a say in it.
pub fn sea_level(dim: u8) -> Option<i32> {
    let settings = &json_of(dim)?["generator"]["settings"];
    let name = match settings.as_str() {
        Some(name) => full(name),
        None => return Some(settings["sea_level"].as_i64().unwrap_or(-63) as i32),
    };
    if let Some(own) = extras::get().land.get("noise_settings").and_then(|t| t.get(&name)) {
        return own["sea_level"].as_i64().map(|n| n as i32);
    }
    Some(match bare(&name) {
        "nether" | "caves" => 32,
        "end" => 0,
        "floating_islands" => -64,
        _ => 63,
    })
}

/// The generator of a world a pack has written, or written over; nothing if it is as the game has it.
pub fn generator(kind: Kind, data: &Data, seed: i64) -> Option<Overworld> {
    if let Some(settings) = kind.settings_written() {
        return Some(Overworld::flat(data, seed, &flat_of(&serde_json::json!({ "type": "flat", "settings": settings }))?, (-64, 319)));
    }
    let dim = dim_of(kind)?;
    let json = &json_of(dim)?["generator"];
    let name = name_of(dim);
    if let Some(flat) = flat_of(json) {
        return Some(Overworld::flat(data, seed, &flat, limits(dim)));
    }
    if json["type"].as_str().map(bare) != Some("noise") {
        tracing::warn!("A data pack makes {name} with a generator other than noise: Titan leaves it as it is");
        return None;
    }
    let source = &json["biome_source"];
    let biomes = match source["type"].as_str().map(bare) {
        Some("multi_noise") => Biomes::Climate(std::sync::Arc::new(match (source["biomes"].as_array(), source["preset"].as_str().map(bare)) {
            (Some(list), _) => BiomeTable::of_json(list),
            (None, Some("nether")) => BiomeTable::nether(),
            (None, Some("overworld")) => BiomeTable::load(),
            _ => {
                tracing::warn!("{name} has biomes by a preset Titan does not know: it gets the overworld's");
                BiomeTable::load()
            }
        })),
        Some("the_end") => Biomes::End,
        Some("fixed") => Biomes::Checkered(std::sync::Arc::new(BiomeTable::of_names(&[source["biome"].as_str().unwrap_or("plains").to_owned()])), 0),
        Some("checkerboard") => {
            let names = extras::get().names_in("worldgen/biome", &source["biomes"]);
            Biomes::Checkered(std::sync::Arc::new(BiomeTable::of_names(&names)), source["scale"].as_u64().unwrap_or(2) as u32)
        }
        other => {
            tracing::warn!("{name} chooses its biomes in a way Titan does not know ({}): it gets the overworld's", other.unwrap_or("none"));
            Biomes::Climate(std::sync::Arc::new(BiomeTable::load()))
        }
    };
    let settings = json["settings"].as_str().map_or_else(|| written_out(name), full);
    Some(Overworld::of(data, seed, &settings, biomes, limits(dim)))
}

/// A world of layers, the same everywhere.
pub struct Layers {
    pub sections: Vec<Section>,
    pub biome: i32,
    /// The first layer with nothing in it, from the bottom of the world.
    pub top: u16,
}

/// The layers of a pack's flat world, or of a flat level preset.
pub fn layers(kind: Kind) -> Option<Layers> {
    let (layers, biome_name, base, who) = match kind {
        Kind::Layers(dim) => {
            let settings = &json_of(dim)?["generator"]["settings"];
            (settings["layers"].as_array().map(Vec::as_slice), settings["biome"].as_str().map(str::to_owned), limits(dim).0, name_of(dim).to_owned())
        }
        Kind::FlatPreset(name) => {
            // (The game keeps these in `worldgen/flat_level_generator_preset`, what they lay
            // down under `settings`, bottom layer first.)
            let presets = extras::get();
            let presets = presets.land.get("flat_level_generator_preset")?;
            let preset = &presets.get(name).or_else(|| presets.get(&full(name)))?["settings"];
            (preset["layers"].as_array().map(Vec::as_slice), preset["biome"].as_str().map(str::to_owned), low_y(), full(name))
        }
        _ => return None,
    };
    let states = crate::anvil::States::get();
    let mut column = vec![0u16; tall() as usize];
    let mut at = (base - low_y()) as usize;
    for layer in layers.into_iter().flatten() {
        let name = layer["block"].as_str().unwrap_or("air");
        let state = states.default_of(bare(name)).unwrap_or_else(|| {
            tracing::warn!("{who} has layers of {name}, which there is not");
            0
        });
        let height = layer["height"].as_u64().unwrap_or(1).min(tall() as u64) as usize;
        for cell in column.iter_mut().skip(at).take(height) {
            *cell = state;
        }
        at += height;
    }
    let sections = (0..section_count())
        .map(|s| {
            let dense: [u16; SECTION_VOLUME] = std::array::from_fn(|i| column[s * 16 + (i >> 8)]);
            Section::from_states(&dense)
        })
        .collect();
    let biome = biome_name.as_deref().and_then(|b| crate::config_data::registry_entry_id("worldgen/biome", bare(b))).unwrap_or(0);
    Some(Layers { sections, biome, top: column.iter().rposition(|s| *s != 0).map_or(0, |y| y as u16 + 1) })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn worlds_keep_their_numbers() {
        let mut extras = Extras::default();
        let noise = json!({ "type": "minecraft:overworld", "generator": { "type": "minecraft:noise" } });
        extras.land.insert("dimension".into(), [("a:b".to_owned(), noise.clone()), ("minecraft:overworld".to_owned(), noise.clone()), ("z:z".to_owned(), json!({ "generator": { "type": "minecraft:debug" } }))].into());
        let found = number("gone:one\nz:y\n", &extras);
        let names: Vec<(&str, bool)> = found.iter().map(|d| (d.name.as_str(), d.json.is_some())).collect();
        assert_eq!(names, [("gone:one", false), ("z:y", false), ("a:b", true), ("z:z", false)]);
    }

    #[test]
    fn a_template_is_read_as_the_generator_wants_it() {
        let compound = |l: Vec<(&str, Tag)>| Tag::Compound(l.into_iter().map(|(k, v)| (k.to_owned(), v)).collect());
        let s = |t: &str| Tag::String(t.into());
        let ints = |l: [i32; 3]| Tag::List(l.into_iter().map(Tag::Int).collect());
        let root = compound(vec![
            ("DataVersion", Tag::Int(4600)),
            ("size", ints([2, 1, 1])),
            ("palette", Tag::List(vec![compound(vec![("Name", s("minecraft:oak_log")), ("Properties", compound(vec![("axis", s("y"))]))]), compound(vec![("Name", s("minecraft:jigsaw")), ("Properties", compound(vec![("orientation", s("up_north"))]))])])),
            ("blocks", Tag::List(vec![
                compound(vec![("pos", ints([0, 0, 0])), ("state", Tag::Int(0))]),
                compound(vec![("pos", ints([1, 0, 0])), ("state", Tag::Int(1)), ("nbt", compound(vec![("id", s("minecraft:jigsaw")), ("name", s("mine:door")), ("pool", s("mine:rooms")), ("target", s("minecraft:in")), ("final_state", s("minecraft:oak_log[axis=x]"))]))]),
                compound(vec![("pos", ints([0, 0, 1])), ("state", Tag::Int(0)), ("nbt", compound(vec![("id", s("minecraft:mob_spawner")), ("SpawnData", compound(vec![("entity", compound(vec![("id", s("minecraft:husk"))]))]))]))]),
                compound(vec![("pos", ints([0, 1, 1])), ("state", Tag::Int(0)), ("nbt", compound(vec![("id", s("minecraft:sign")), ("is_waxed", Tag::Byte(1))]))]),
            ])),
            ("entities", Tag::List(vec![compound(vec![("blockPos", ints([1, 0, 0])), ("pos", Tag::List(vec![Tag::Double(1.25), Tag::Double(0.0), Tag::Double(0.5)])), ("nbt", compound(vec![("id", s("minecraft:armor_stand"))]))])])),
        ]);
        let text = template("mine:hut", &crate::nbt::gzip(&crate::nbt::write_root(&root))).unwrap();
        assert_eq!(text, "T mine:hut 2 1 1\nP oak_log[axis=y]\nP jigsaw[orientation=up_north]\nB 0 0 0 0\nJ 1 0 0 1 - mine:door mine:rooms in 0 0 oak_log[axis=x]\nB 0 0 1 0 n\nD 0 0 1 {id: \"minecraft:mob_spawner\", SpawnData: {entity: {id: \"minecraft:husk\"}}}\nB 0 1 1 0 n\nD 0 1 1 {id: \"minecraft:sign\", is_waxed: 1b}\nC 1 0 0 0.25 0 0.5 {id: \"minecraft:armor_stand\"}\n");
        assert!(template("mine:hut", b"nonsense").is_none());
    }
}
