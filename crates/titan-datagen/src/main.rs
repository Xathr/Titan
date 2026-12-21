//! Converts the output of Mojang's data generator into the two compact text
//! files Titan embeds: `registry_data.txt` and `tags.txt`.
//!
//! Usage: `titan-datagen <generator-output-dir> <output-dir>`
//!
//! See `docs/DATAGEN.md` for how to produce the generator output.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use serde_json::Value;

/// Registries whose contents the server sends to the client during
/// configuration, in the exact order vanilla sends them (taken from
/// `RegistryDataLoader.SYNCHRONIZED_REGISTRIES` in the server jar). The
/// position of an entry within its registry is its numeric ID on the wire.
const SYNCHRONIZED: &[&str] = &[
    "worldgen/biome",
    "chat_type",
    "trim_pattern",
    "trim_material",
    "wolf_variant",
    "wolf_sound_variant",
    "pig_variant",
    "pig_sound_variant",
    "frog_variant",
    "cat_variant",
    "cat_sound_variant",
    "cow_sound_variant",
    "cow_variant",
    "chicken_sound_variant",
    "chicken_variant",
    "zombie_nautilus_variant",
    "painting_variant",
    "sulfur_cube_archetype",
    "dimension_type",
    "damage_type",
    "banner_pattern",
    "enchantment",
    "jukebox_song",
    "instrument",
    "test_environment",
    "test_instance",
    "dialog",
    "world_clock",
    "timeline",
    "decorated_pot_pattern",
    "block_transformer",
    "worldgen/block_state_provider",
    "block_sound_set",
    "dispense_behavior",
];

type Result<T> = std::result::Result<T, String>;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (input, output, worldgen) = match args.as_slice() {
        [input, output] => (input, output, None),
        [input, output, worldgen] => (input, output, Some(worldgen)),
        _ => {
            eprintln!("usage: titan-datagen <generator-output-dir> <output-dir> [<worldgen-data-dir>]");
            return ExitCode::from(2);
        }
    };
    let result = run(Path::new(input), Path::new(output)).and_then(|()| match worldgen {
        Some(dir) => worldgen_bundle(Path::new(input), Path::new(dir)),
        None => Ok(()),
    });
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("error: {err}");
            ExitCode::FAILURE
        }
    }
}

/// A block state from a template or a jigsaw, as Titan names states: no
/// namespace, properties in order.
fn state_spec(id: &str, properties: Option<&serde_json::Map<String, Value>>) -> String {
    let name = id.trim_start_matches("minecraft:");
    let props: BTreeMap<&String, &Value> = properties.into_iter().flatten().collect();
    if props.is_empty() {
        name.to_owned()
    } else {
        let list: Vec<String> = props.iter().map(|(k, v)| format!("{k}={}", v.as_str().unwrap_or_default())).collect();
        format!("{name}[{}]", list.join(","))
    }
}

/// A state written the way commands write it (`minecraft:oak_log[axis=y]`), as above.
fn state_from_text(text: &str) -> String {
    let (id, rest) = text.split_once('[').map_or((text, ""), |(i, r)| (i, r.trim_end_matches(']')));
    let mut props: Vec<&str> = rest.split(',').filter(|p| !p.is_empty()).collect();
    props.sort_unstable();
    let name = id.trim_start_matches("minecraft:");
    if props.is_empty() { name.to_owned() } else { format!("{name}[{}]", props.join(",")) }
}

fn deflate(data: &[u8]) -> Result<Vec<u8>> {
    let mut encoder = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::best());
    std::io::Write::write_all(&mut encoder, data).map_err(|e| e.to_string())?;
    encoder.finish().map_err(|e| e.to_string())
}

/// The structure templates world generation places (the `.nbt` files under
/// `data/minecraft/structure` in the server jar), packed into one file that
/// is read a template at a time: a count; for each template its name and
/// where its part lies; the list of every block state any template uses;
/// then the parts. A part is compressed text: `T name sizes`, `P` lines for
/// the template's block states, `B x y z state [n [loot table]]` for its
/// blocks (`n` marks one that carries extra data), `E x y z kind` for the
/// creatures it comes with, `M x y z note` for its markers and `J x y z state joint name pool
/// target placement selection final` for its jigsaw connectors.
fn templates(dir: &Path) -> Result<Vec<u8>> {
    let mut parts: Vec<(String, Vec<u8>)> = Vec::new();
    let mut states: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    for group in ["spring", "desert_well", "fossil", "village", "pillager_outpost", "abandoned_camp", "igloo", "shipwreck", "underwater_ruin", "ruined_portal", "woodland_mansion", "trail_ruins", "trial_chambers", "ancient_city", "bastion", "nether_fossils", "end_city"] {
        let folder = dir.join(group);
        let mut files = Vec::new();
        nbt_files(&folder, &mut files).map_err(|e| format!("{e} (copy it from the server jar, see docs/DATAGEN.md)"))?;
        files.sort();
        for file in &files {
            let packed = std::fs::read(file).map_err(|e| e.to_string())?;
            let mut raw = Vec::new();
            std::io::Read::read_to_end(&mut flate2::read::GzDecoder::new(packed.as_slice()), &mut raw).map_err(|e| format!("{}: {e}", file.display()))?;
            let root = read_nbt(&raw).ok_or_else(|| format!("{}: not a structure template", file.display()))?;
            let name = file.strip_prefix(dir).map_err(|e| e.to_string())?.with_extension("").to_string_lossy().replace('\\', "/");
            let ints = |v: &Value| -> Vec<i64> { v.as_array().map(|a| a.iter().filter_map(Value::as_i64).collect()).unwrap_or_default() };
            let size = ints(&root["size"]);
            let mut out = String::new();
            let _ = writeln!(out, "T {name} {} {} {}", size[0], size[1], size[2]);
            // Most templates have one list of states; some have several to choose from
            // (a shipwreck's kinds of wood), each after the first begun by an `N` line.
            let palettes: Vec<&Value> = match root["palettes"].as_array() {
                Some(list) => list.iter().collect(),
                None => vec![&root["palette"]],
            };
            for (i, palette) in palettes.iter().enumerate() {
                if i > 0 {
                    let _ = writeln!(out, "N");
                }
                for state in palette.as_array().into_iter().flatten() {
                    let spec = state_spec(state["id"].as_str().unwrap_or_default(), state["properties"].as_object());
                    let _ = writeln!(out, "P {spec}");
                    states.insert(spec);
                }
            }
            let short = |v: &Value, default: &str| v.as_str().unwrap_or(default).trim_start_matches("minecraft:").to_owned();
            for block in root["blocks"].as_array().into_iter().flatten() {
                let pos = ints(&block["pos"]);
                let state = block["state"].as_i64().unwrap_or(0);
                let data = block.get("nbt");
                match data.filter(|d| d["id"] == "minecraft:jigsaw") {
                    Some(jigsaw) => {
                        let last = state_from_text(jigsaw["final_state"].as_str().unwrap_or("minecraft:air"));
                        let number = |key: &str| jigsaw[key].as_i64().unwrap_or(0);
                        let _ = writeln!(out, "J {} {} {} {state} {} {} {} {} {} {} {last}", pos[0], pos[1], pos[2], short(&jigsaw["joint"], "-"), short(&jigsaw["name"], "empty"), short(&jigsaw["pool"], "empty"), short(&jigsaw["target"], "empty"), number("placement_priority"), number("selection_priority"));
                        states.insert(last);
                    }
                    // A marker: a note for the code that places the template, not a block.
                    None if data.is_some_and(|d| d["id"] == "minecraft:structure_block") => {
                        let _ = writeln!(out, "M {} {} {} {}", pos[0], pos[1], pos[2], data.and_then(|d| d["metadata"].as_str()).unwrap_or(""));
                    }
                    None => {
                        // A block with data, and the loot table of a chest or barrel that has one.
                        let extra = match data {
                            Some(data) => match data["LootTable"].as_str() {
                                Some(table) => format!(" n {}", table.trim_start_matches("minecraft:")),
                                None => " n".to_owned(),
                            },
                            None => String::new(),
                        };
                        let _ = writeln!(out, "B {} {} {} {state}{extra}", pos[0], pos[1], pos[2]);
                        // A trial spawner: what it makes, as a spawner the template comes with.
                        if let Some(config) = data.and_then(|d| d["normal_config"].as_str()) {
                            let mob = config.trim_start_matches("minecraft:").split('/').rev().nth(1).unwrap_or("");
                            let _ = writeln!(out, "E {} {} {} {mob}_spawner", pos[0], pos[1], pos[2]);
                        }
                    }
                }
            }
            // The creatures a template comes with (those Titan can make).
            for entity in root["entities"].as_array().into_iter().flatten() {
                let kind = short(&entity["nbt"]["id"], "");
                if matches!(kind.as_str(), "villager" | "zombie_villager" | "cat" | "horse" | "sheep" | "cow" | "pig" | "iron_golem") {
                    let pos = ints(&entity["blockPos"]);
                    let _ = writeln!(out, "E {} {} {} {kind}", pos[0], pos[1], pos[2]);
                }
            }
            parts.push((name, deflate(out.as_bytes())?));
        }
    }
    let state_list = deflate(states.into_iter().collect::<Vec<_>>().join("\n").as_bytes())?;
    let mut file = Vec::new();
    file.extend((parts.len() as u32).to_le_bytes());
    let mut offset = 0u32;
    for (name, part) in &parts {
        file.extend((name.len() as u16).to_le_bytes());
        file.extend(name.as_bytes());
        file.extend(offset.to_le_bytes());
        file.extend((part.len() as u32).to_le_bytes());
        offset += part.len() as u32;
    }
    file.extend((state_list.len() as u32).to_le_bytes());
    file.extend(state_list);
    for (_, part) in parts {
        file.extend(part);
    }
    Ok(file)
}

/// Every `.nbt` file under a folder.
fn nbt_files(dir: &Path, out: &mut Vec<PathBuf>) -> Result<()> {
    for entry in std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))? {
        let path = entry.map_err(|e| e.to_string())?.path();
        if path.is_dir() {
            nbt_files(&path, out)?;
        } else if path.extension().is_some_and(|e| e == "nbt") {
            out.push(path);
        }
    }
    Ok(())
}

/// The loot of chests and other containers, from the game's loot tables: `T`
/// names a table, `P min max` starts a pool with its number of rolls, and
/// each entry of the pool follows with its weight: `I weight item min max`
/// for an item and how many, `N weight` for nothing, `R weight table` for
/// another table's loot. (What else the game does to the items, such as
/// enchanting them, is left out.)
fn loot_tables(dir: &Path) -> Result<String> {
    fn count_of(modifier: &Value) -> Option<(i64, i64)> {
        match modifier {
            Value::Array(list) => list.iter().find_map(count_of),
            Value::Object(map) => {
                if map.get("type").and_then(Value::as_str).is_some_and(|t| t.ends_with("set_count")) {
                    return Some(range(&map["count"]));
                }
                map.values().find_map(count_of)
            }
            _ => None,
        }
    }
    fn range(v: &Value) -> (i64, i64) {
        match v {
            Value::Object(map) => (map.get("min").and_then(Value::as_f64).unwrap_or(1.0) as i64, map.get("max").and_then(Value::as_f64).unwrap_or(1.0) as i64),
            other => {
                let n = other.as_f64().unwrap_or(1.0) as i64;
                (n, n)
            }
        }
    }
    let mut out = String::new();
    for group in ["chests", "dispensers", "spawners", "gameplay", "archaeology"] {
        let mut tables = serde_json::Map::new();
        if dir.join(group).is_dir() {
            collect_json(&dir.join(group), &format!("{group}/"), &mut tables)?;
        }
        for (name, table) in &tables {
            let _ = writeln!(out, "T {}", name.trim_start_matches("minecraft:"));
            for pool in table["pools"].as_array().into_iter().flatten() {
                let (min, max) = range(&pool["rolls"]);
                let _ = writeln!(out, "P {min} {max}");
                for entry in pool["entries"].as_array().into_iter().flatten() {
                    let weight = entry["weight"].as_i64().unwrap_or(1);
                    match entry["type"].as_str().unwrap_or("").trim_start_matches("minecraft:") {
                        "item" => {
                            let functions = entry.get("modifier").or_else(|| entry.get("functions"));
                            let (min, max) = functions.and_then(count_of).unwrap_or((1, 1));
                            let list = match functions {
                                Some(Value::Array(list)) => list.clone(),
                                Some(other) => vec![other.clone()],
                                None => Vec::new(),
                            };
                            // A map drawn of a structure, or the item's enchanting.
                            let special = match map_spec(&list, dir.parent().unwrap_or(dir))? {
                                Some(map) => Some(map),
                                None => functions.and_then(enchant_of),
                            };
                            let enchant = special.map(|e| format!(" {e}")).unwrap_or_default();
                            let _ = writeln!(out, "I {weight} {} {min} {max}{enchant}", entry["name"].as_str().unwrap_or("").trim_start_matches("minecraft:"));
                        }
                        "loot_table" => {
                            let _ = writeln!(out, "R {weight} {}", entry["value"].as_str().unwrap_or("").trim_start_matches("minecraft:"));
                        }
                        _ => {
                            let _ = writeln!(out, "N {weight}");
                        }
                    }
                }
            }
        }
    }
    Ok(out)
}

/// An explorer map a loot entry or trade draws (`exploration_map`), as one word:
/// `map:<decoration>:<structures joined by +>:<zoom>:<rings>:<1 to lead past mapped ones, 0 not>`,
/// then `:<translation key>` of a name it is given. `data` is the `minecraft` data folder.
fn map_spec(list: &[Value], data: &Path) -> Result<Option<String>> {
    let bare = |s: &str| s.trim_start_matches("minecraft:").to_owned();
    let Some(map) = list.iter().find(|m| m["type"] == "minecraft:exploration_map") else { return Ok(None) };
    let tag = map["destination"].as_str().unwrap_or("").trim_start_matches('#');
    let path = data.join(format!("tags/worldgen/structure/{}.json", bare(tag)));
    let tagged: Value = serde_json::from_str(&std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?).map_err(|e| e.to_string())?;
    let structures: Vec<String> = tagged["values"].as_array().into_iter().flatten().filter_map(Value::as_str).map(bare).collect();
    let decoration = bare(map["decoration"].as_str().unwrap_or("mansion"));
    let zoom = map["zoom"].as_i64().unwrap_or(2);
    let rings = map["search_radius"].as_i64().unwrap_or(50);
    let skip = map["skip_existing_chunks"].as_bool().unwrap_or(true);
    let name = list.iter().find(|m| m["type"] == "minecraft:set_name").and_then(|m| m["name"]["translate"].as_str()).map(|k| format!(":{k}")).unwrap_or_default();
    Ok(Some(format!("map:{decoration}:{}:{zoom}:{rings}:{}{name}", structures.join("+"), u8::from(skip))))
}

/// How a loot entry's functions enchant its item, as one word: `R:<options>`
/// for `enchant_randomly`, `L:<min>:<max>:<options>` for `enchant_with_levels`,
/// `S:<name>:<level>` for `set_enchantments`. Options are `#tag` or names joined by `+`.
fn enchant_of(functions: &Value) -> Option<String> {
    let options = |f: &Value| match &f["options"] {
        Value::String(s) => s.replace("minecraft:", ""),
        Value::Array(list) => list.iter().filter_map(Value::as_str).map(|s| s.trim_start_matches("minecraft:")).collect::<Vec<_>>().join("+"),
        _ => "#on_random_loot".to_owned(),
    };
    let list = match functions {
        Value::Array(list) => list.clone(),
        other => vec![other.clone()],
    };
    for f in &list {
        match f.get("type").or_else(|| f.get("function")).and_then(Value::as_str).unwrap_or("").trim_start_matches("minecraft:") {
            "enchant_randomly" => return Some(format!("R:{}", options(f))),
            "enchant_with_levels" => {
                let (min, max) = match &f["levels"] {
                    Value::Object(m) => (m.get("min").and_then(Value::as_f64).unwrap_or(1.0), m.get("max").and_then(Value::as_f64).unwrap_or(1.0)),
                    v => {
                        let n = v.as_f64().unwrap_or(1.0);
                        (n, n)
                    }
                };
                return Some(format!("L:{}:{}:{}", min as i64, max as i64, options(f)));
            }
            "set_enchantments" => {
                let (name, level) = f["enchantments"].as_object()?.iter().next()?;
                return Some(format!("S:{}:{}", name.trim_start_matches("minecraft:"), level.as_i64().unwrap_or(1)));
            }
            _ => {}
        }
    }
    None
}

/// The biomes an entry of a biome list stands for: itself, or everything in the tag it names.
fn biome_tag_members(dir: &Path, entry: &str, out: &mut Vec<String>) -> Result<()> {
    let Some(tag) = entry.strip_prefix('#') else {
        if !out.iter().any(|b| b == entry) {
            out.push(entry.to_owned());
        }
        return Ok(());
    };
    let file = read_json(&dir.join(format!("{}.json", tag.trim_start_matches("minecraft:"))))?;
    for value in file["values"].as_array().into_iter().flatten() {
        if let Some(inner) = value.as_str().or_else(|| value["id"].as_str()) {
            biome_tag_members(dir, inner, out)?;
        }
    }
    Ok(())
}

/// Reads binary NBT (uncompressed, with a named root) into JSON values.
fn read_nbt(data: &[u8]) -> Option<Value> {
    fn take<'a>(data: &'a [u8], at: &mut usize, n: usize) -> Option<&'a [u8]> {
        let slice = data.get(*at..*at + n)?;
        *at += n;
        Some(slice)
    }
    fn int(data: &[u8], at: &mut usize, n: usize) -> Option<i64> {
        let bytes = take(data, at, n)?;
        let mut value = i64::from(bytes[0] as i8);
        for b in &bytes[1..] {
            value = (value << 8) | i64::from(*b);
        }
        Some(value)
    }
    fn text(data: &[u8], at: &mut usize) -> Option<String> {
        let len = int(data, at, 2)? as u16 as usize;
        Some(String::from_utf8_lossy(take(data, at, len)?).into_owned())
    }
    fn payload(data: &[u8], at: &mut usize, kind: u8) -> Option<Value> {
        Some(match kind {
            1 => int(data, at, 1)?.into(),
            2 => int(data, at, 2)?.into(),
            3 => int(data, at, 4)?.into(),
            4 => int(data, at, 8)?.into(),
            5 => f64::from(f32::from_bits(int(data, at, 4)? as u32)).into(),
            6 => f64::from_bits(int(data, at, 8)? as u64).into(),
            7 | 11 | 12 => {
                let width = match kind {
                    7 => 1,
                    11 => 4,
                    _ => 8,
                };
                let len = int(data, at, 4)?;
                Value::Array((0..len).map(|_| int(data, at, width).map(Value::from)).collect::<Option<_>>()?)
            }
            8 => text(data, at)?.into(),
            9 => {
                let inner = int(data, at, 1)? as u8;
                let len = int(data, at, 4)?;
                Value::Array((0..len).map(|_| payload(data, at, inner)).collect::<Option<_>>()?)
            }
            10 => {
                let mut map = serde_json::Map::new();
                loop {
                    let kind = int(data, at, 1)? as u8;
                    if kind == 0 {
                        break;
                    }
                    let name = text(data, at)?;
                    map.insert(name, payload(data, at, kind)?);
                }
                Value::Object(map)
            }
            _ => return None,
        })
    }
    let mut at = 0;
    if int(data, &mut at, 1)? != 10 {
        return None;
    }
    text(data, &mut at)?;
    payload(data, &mut at, 10)
}

/// Collects every JSON file under `dir` into `target`, named like the game's
/// resources (`minecraft:overworld/continents`).
/// The brewing stand's recipes, one a line: what goes in (item and potion),
/// what is added, and what comes out (item and potion).
fn brewing(dir: &Path) -> Result<String> {
    let mut tables = serde_json::Map::new();
    collect_json(dir, "", &mut tables)?;
    let short = |v: &Value| v.as_str().unwrap_or("").trim_start_matches("minecraft:").to_owned();
    let mut lines = Vec::new();
    for recipe in tables.values() {
        let input = &recipe["input"];
        let output = &recipe["output"];
        lines.push(format!(
            "{} {} {} {} {}",
            short(&input["item"]),
            short(&input["potion_contents"]["potions"]),
            short(&recipe["reagent"]["item"]),
            short(&output["id"]),
            short(&output["components"]["minecraft:potion_contents"]["potion"]),
        ));
    }
    lines.sort();
    let mut out = String::from("# The brewing stand's recipes: input item, its potion, what is added, output item, its potion.\n");
    for line in lines {
        out.push_str(&line);
        out.push('\n');
    }
    Ok(out)
}

/// The advancements shown in the game (those with a display; the recipe ones
/// are not): what each looks like, its parent, what it asks (each criterion's
/// trigger and, flattened, the items, creatures, biomes, structures and
/// dimensions its conditions name), and which criteria it needs.
fn advancements(dir: &Path) -> Result<String> {
    fn collect(v: &Value, key: &str, out: &mut Vec<String>) {
        match v {
            Value::Object(map) => {
                for (k, inner) in map {
                    if k == key {
                        match inner {
                            Value::String(s) => out.push(s.trim_start_matches("minecraft:").to_owned()),
                            Value::Array(list) => out.extend(list.iter().filter_map(Value::as_str).map(|s| s.trim_start_matches("minecraft:").to_owned())),
                            _ => collect(inner, key, out),
                        }
                    } else {
                        collect(inner, key, out);
                    }
                }
            }
            Value::Array(list) => list.iter().for_each(|i| collect(i, key, out)),
            _ => {}
        }
    }
    let mut all = serde_json::Map::new();
    collect_json(dir, "", &mut all)?;
    let mut names: Vec<&String> = all.keys().collect();
    names.sort();
    let mut list = Vec::new();
    for name in names {
        let a = &all[name];
        let id = name.trim_start_matches("minecraft:").trim_end_matches(".json");
        if id.starts_with("recipes/") || a.get("display").is_none() {
            continue;
        }
        let d = &a["display"];
        let mut criteria = serde_json::Map::new();
        for (cname, c) in a["criteria"].as_object().into_iter().flatten() {
            let cond = &c["conditions"];
            let mut items = Vec::new();
            for group in cond["items"].as_array().into_iter().flatten() {
                let mut one = Vec::new();
                collect(group, "items", &mut one);
                items.push(one);
            }
            if let Some(item) = cond.get("item") {
                let mut one = Vec::new();
                collect(item, "items", &mut one);
                items.push(one);
            }
            let mut entities = Vec::new();
            for key in ["entity", "child", "killed", "parent", "partner"] {
                if let Some(v) = cond.get(key) {
                    collect(v, "minecraft:entity_type", &mut entities);
                }
            }
            // The variety asked of a creature (which cat, which wolf).
            let mut variants = Vec::new();
            for key in ["minecraft:cat/variant", "minecraft:wolf/variant", "minecraft:frog/variant"] {
                collect(cond, key, &mut variants);
            }
            let (mut biomes, mut structures, mut dimensions) = (Vec::new(), Vec::new(), Vec::new());
            collect(&cond["player"], "biomes", &mut biomes);
            collect(&cond["player"], "structures", &mut structures);
            collect(&cond["player"], "dimension", &mut dimensions);
            collect(cond, "to", &mut dimensions);
            // Conditions beyond those read above (variants, heights, what was worn...) aren't
            // checked, so such a criterion is never granted rather than granted too easily.
            let exact = understood(cond, "");
            criteria.insert(
                cname.clone(),
                serde_json::json!({ "trigger": c["trigger"].as_str().unwrap_or("").trim_start_matches("minecraft:"), "items": items, "entities": entities, "biomes": biomes, "structures": structures, "dimensions": dimensions, "variants": variants, "exact": exact }),
            );
        }
        let text = |v: &Value| v["translate"].as_str().unwrap_or("").to_owned();
        list.push(serde_json::json!({
            "id": id,
            "parent": a["parent"].as_str().map(|p| p.trim_start_matches("minecraft:").to_owned()),
            "title": text(&d["title"]),
            "description": text(&d["description"]),
            "icon": d["icon"]["id"].as_str().unwrap_or("minecraft:stone").trim_start_matches("minecraft:"),
            "frame": d["frame"].as_str().unwrap_or("task"),
            "toast": d["show_toast"].as_bool().unwrap_or(true),
            "chat": d["announce_to_chat"].as_bool().unwrap_or(true),
            "hidden": d["hidden"].as_bool().unwrap_or(false),
            "background": d["background"].as_str(),
            "criteria": criteria,
            "requirements": a["requirements"],
        }));
    }
    serde_json::to_string(&Value::Array(list)).map_err(|e| e.to_string())
}

/// Whether every condition of a criterion is one the server reads.
fn understood(v: &Value, key: &str) -> bool {
    match v {
        Value::Object(m) => m.iter().all(|(k, x)| understood(x, k)),
        Value::Array(a) => a.iter().all(|x| understood(x, key)),
        Value::Null => true,
        _ => matches!(key, "type" | "entity" | "minecraft:entity_type" | "items" | "biomes" | "structures" | "to" | "minecraft:cat/variant" | "minecraft:wolf/variant" | "minecraft:frog/variant"),
    }
}

/// The trial spawners' settings, normal and ominous, by the creature they
/// make: `creature mode total at_once total_per_player at_once_per_player
/// ticks_between rewards` (rewards as `table:weight,...`), with the game's
/// defaults where a file leaves a setting out.
fn trial_spawners(dir: &Path) -> Result<String> {
    let mut configs = serde_json::Map::new();
    collect_json(dir, "", &mut configs)?;
    let mut names: Vec<&String> = configs.keys().collect();
    names.sort();
    let mut out = String::from("# Trial spawners: creature mode total at_once total_per_player at_once_per_player ticks_between rewards\n");
    let mut seen = std::collections::HashSet::new();
    for name in names {
        let c = &configs[name];
        let parts: Vec<&str> = name.trim_start_matches("minecraft:").trim_end_matches(".json").split('/').collect();
        let (Some(mode), Some(mob)) = (parts.last(), parts.iter().rev().nth(1)) else { continue };
        if !seen.insert((mob.to_string(), mode.to_string())) {
            continue;
        }
        let f = |k: &str, d: f64| c[k].as_f64().unwrap_or(d);
        let rewards = match c["loot_tables_to_eject"].as_array() {
            Some(list) => list.iter().map(|e| format!("{}:{}", e["data"].as_str().unwrap_or("").trim_start_matches("minecraft:"), e["weight"].as_u64().unwrap_or(1))).collect::<Vec<_>>().join(","),
            None => "spawners/trial_chamber/consumables:1,spawners/trial_chamber/key:1".to_owned(),
        };
        let _ = writeln!(out, "{mob} {mode} {} {} {} {} {} {rewards}", f("total_mobs", 6.0), f("simultaneous_mobs", 2.0), f("total_mobs_added_per_player", 2.0), f("simultaneous_mobs_added_per_player", 1.0), f("ticks_between_spawn", 40.0));
    }
    Ok(out)
}

/// What creatures drop, from the game's entity loot tables: `E name` starts a
/// creature, `P chance bonus player size` a pool (its chance, the chance added
/// per level of looting, whether only a player's kill counts, and the slime size
/// it needs, 0 for any), then `I weight item min max looting` for an item (how
/// many, and up to how many more per level of looting) or `R weight table` for
/// another table. Pools and entries that hang on other things (what killed it,
/// what it rides) are left out; burning ones drop their food raw.
fn mob_drops(dir: &Path) -> Result<String> {
    fn kind(v: &Value) -> &str {
        v["type"].as_str().or_else(|| v["condition"].as_str()).or_else(|| v["function"].as_str()).unwrap_or("").trim_start_matches("minecraft:")
    }
    fn number(v: &Value) -> (f64, f64) {
        match v {
            Value::Object(m) => (m.get("min").and_then(Value::as_f64).unwrap_or(0.0), m.get("max").and_then(Value::as_f64).unwrap_or(0.0)),
            other => {
                let n = other.as_f64().unwrap_or(1.0);
                (n, n)
            }
        }
    }
    /// What a list of conditions asks: (chance, looting bonus, player only, slime size), or None if it is something left out.
    fn conditions(c: &Value, out: &mut (f64, f64, bool, i64)) -> bool {
        let list: Vec<&Value> = match c {
            Value::Array(l) => l.iter().collect(),
            Value::Null => Vec::new(),
            other => vec![other],
        };
        for c in list {
            match kind(c) {
                "all_of" => {
                    if !conditions(&c["terms"], out) {
                        return false;
                    }
                }
                "killed_by_player" => out.2 = true,
                "random_chance" => out.0 *= c["chance"].as_f64().unwrap_or(1.0),
                "random_chance_with_enchanted_bonus" => {
                    out.0 *= c["unenchanted_chance"].as_f64().unwrap_or(1.0);
                    let e = &c["enchanted_chance"];
                    out.1 = e["per_level_above_first"].as_f64().or_else(|| e.as_f64()).unwrap_or(0.0);
                }
                // Not killed by a frog, not burning, not a baby and the like: as nearly always.
                "inverted" => {}
                "entity_properties" => {
                    let p = &c["predicate"];
                    if let Some(size) = p["minecraft:type_specific/cube_mob"]["size"].as_i64() {
                        out.3 = size;
                    } else {
                        return false;
                    }
                }
                _ => return false,
            }
        }
        true
    }
    fn functions(f: &Value) -> (f64, f64, f64) {
        let list: Vec<&Value> = match f {
            Value::Array(l) => l.iter().collect(),
            Value::Null => Vec::new(),
            other => vec![other],
        };
        let (mut min, mut max, mut looting) = (1.0, 1.0, 0.0);
        for f in list {
            match kind(f) {
                "set_count" => (min, max) = number(&f["count"]),
                "enchanted_count_increase" => looting = number(&f["count"]).1,
                _ => {}
            }
        }
        (min, max, looting)
    }
    let mut tables = serde_json::Map::new();
    collect_json(dir, "", &mut tables)?;
    let mut names: Vec<&String> = tables.keys().collect();
    names.sort();
    let mut out = String::from("# What creatures drop (see titan-datagen's mob_drops).\n");
    for name in names {
        let table = &tables[name];
        let _ = writeln!(out, "E {}", name.trim_start_matches("minecraft:"));
        for pool in table["pools"].as_array().into_iter().flatten() {
            let mut c = (1.0, 0.0, false, 0);
            if !conditions(&pool["condition"], &mut c) || !conditions(&pool["conditions"], &mut c) {
                continue;
            }
            let _ = writeln!(out, "P {} {} {} {}", c.0, c.1, u8::from(c.2), c.3);
            for entry in pool["entries"].as_array().into_iter().flatten() {
                let mut ec = (1.0, 0.0, false, 0);
                if !conditions(&entry["condition"], &mut ec) || !conditions(&entry["conditions"], &mut ec) {
                    continue;
                }
                let weight = entry["weight"].as_i64().unwrap_or(1);
                match kind(entry) {
                    "item" => {
                        let (min, max, looting) = functions(entry.get("modifier").or_else(|| entry.get("functions")).unwrap_or(&Value::Null));
                        let _ = writeln!(out, "I {weight} {} {} {} {}", entry["name"].as_str().unwrap_or("").trim_start_matches("minecraft:"), min as i64, max as i64, looting as i64);
                    }
                    "loot_table" => {
                        let _ = writeln!(out, "R {weight} {}", entry["value"].as_str().unwrap_or("").trim_start_matches("minecraft:").trim_start_matches("entities/"));
                    }
                    _ => {}
                }
            }
        }
    }
    Ok(out)
}

/// What each biome brings to life: `biome category creature weight fewest most`.
fn spawns(dir: &Path) -> Result<String> {
    let mut biomes = serde_json::Map::new();
    collect_json(dir, "", &mut biomes)?;
    let short = |v: &Value| v.as_str().unwrap_or("").trim_start_matches("minecraft:").to_owned();
    let mut out = String::from("# Natural spawns by biome: biome category creature weight fewest most.\n");
    let mut names: Vec<&String> = biomes.keys().collect();
    names.sort();
    for name in names {
        let biome = &biomes[name];
        let Some(categories) = biome["attributes"]["minecraft:gameplay/natural_mob_spawns"]["argument"]["spawns_by_category"].as_object() else { continue };
        let mut cats: Vec<&String> = categories.keys().collect();
        cats.sort();
        for cat in cats {
            for entry in categories[cat].as_array().into_iter().flatten() {
                let count = &entry["count"];
                let (least, most) = match count.as_u64() {
                    Some(n) => (n, n),
                    None => (count["min_inclusive"].as_u64().unwrap_or(1), count["max_inclusive"].as_u64().unwrap_or(1)),
                };
                out.push_str(&format!("{} {cat} {} {} {least} {most}\n", name.trim_start_matches("minecraft:"), short(&entry["type"]), entry["weight"].as_u64().unwrap_or(1)));
            }
        }
    }
    Ok(out)
}

fn collect_json(dir: &Path, prefix: &str, target: &mut serde_json::Map<String, Value>) -> Result<()> {
    let mut entries: Vec<_> = std::fs::read_dir(dir)
        .map_err(|e| format!("{}: {e}", dir.display()))?
        .collect::<std::io::Result<_>>()
        .map_err(|e| e.to_string())?;
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let name = entry.file_name().to_string_lossy().into_owned();
        let path = entry.path();
        if path.is_dir() {
            collect_json(&path, &format!("{prefix}{name}/"), target)?;
        } else if let Some(stem) = name.strip_suffix(".json") {
            target.insert(format!("minecraft:{prefix}{stem}"), read_json(&path)?);
        }
    }
    Ok(())
}

/// The data world generation is built from: noise definitions, density
/// functions and noise settings, plus the table of biome climates (produced
/// from the game outside this repository, like `light.txt`).
fn worldgen_bundle(input: &Path, output: &Path) -> Result<()> {
    let base = input.join("data/minecraft/worldgen");
    let (mut noise, mut density, mut settings) = (serde_json::Map::new(), serde_json::Map::new(), serde_json::Map::new());
    let (mut rules, mut conditions) = (serde_json::Map::new(), serde_json::Map::new());
    let mut biomes = serde_json::Map::new();
    collect_json(&base.join("biome"), "", &mut biomes)?;
    // Only what generation needs from each biome so far: how warm it is.
    let climates: serde_json::Map<String, Value> = biomes
        .iter()
        .map(|(name, b)| (name.clone(), serde_json::json!({ "temperature": b["temperature"], "temperature_modifier": b.get("temperature_modifier").cloned().unwrap_or(Value::Null) })))
        .collect();
    // The ordered feature lists of every biome (one list per decoration step).
    let biome_features: serde_json::Map<String, Value> = biomes.iter().map(|(name, b)| (name.clone(), b["features"].clone())).collect();
    let (mut placed, mut configured) = (serde_json::Map::new(), serde_json::Map::new());
    collect_json(&base.join("placed_feature"), "", &mut placed)?;
    collect_json(&base.join("feature"), "", &mut configured)?;
    let mut providers = serde_json::Map::new();
    collect_json(&base.join("block_state_provider"), "", &mut providers)?;
    let mut block_tags = serde_json::Map::new();
    collect_json(&input.join("data/minecraft/tags/block"), "", &mut block_tags)?;
    collect_json(&base.join("material_rule"), "", &mut rules)?;
    collect_json(&base.join("material_condition"), "", &mut conditions)?;
    collect_json(&base.join("noise"), "", &mut noise)?;
    collect_json(&base.join("density_function"), "", &mut density)?;
    collect_json(&base.join("noise_settings"), "", &mut settings)?;
    // Structures: where each set puts its structures, what each structure is, and the biomes it may be in.
    let (mut structure_sets, mut structures) = (serde_json::Map::new(), serde_json::Map::new());
    collect_json(&base.join("structure_set"), "", &mut structure_sets)?;
    collect_json(&base.join("structure"), "", &mut structures)?;
    let biome_tags_dir = input.join("data/minecraft/tags/worldgen/biome");
    let mut structure_biomes = serde_json::Map::new();
    for (name, structure) in &structures {
        let mut biomes = Vec::new();
        match &structure["biomes"] {
            Value::String(one) => biome_tag_members(&biome_tags_dir, one, &mut biomes)?,
            Value::Array(list) => {
                for entry in list.iter().filter_map(Value::as_str) {
                    biome_tag_members(&biome_tags_dir, entry, &mut biomes)?;
                }
            }
            _ => {}
        }
        structure_biomes.insert(name.clone(), Value::from(biomes));
    }
    // Biome tags structures check beyond their own biomes (an ocean monument
    // needs ocean all round it), listed under `tag/<name>`.
    let tag = "required_ocean_monument_surrounding";
    let mut biomes = Vec::new();
    biome_tag_members(&biome_tags_dir, &format!("#minecraft:{tag}"), &mut biomes)?;
    structure_biomes.insert(format!("minecraft:tag/{tag}"), Value::from(biomes));
    // Ring placements (strongholds) prefer some biomes: their tag, resolved to the biomes in it.
    for set in structure_sets.values_mut() {
        if let Some(tag) = set["placement"].get("preferred_biomes").and_then(Value::as_str).map(str::to_owned) {
            let mut biomes = Vec::new();
            biome_tag_members(&biome_tags_dir, &tag, &mut biomes)?;
            set["placement"]["preferred_biomes"] = Value::from(biomes);
        }
    }
    // What is done to the blocks of templates as they are placed.
    let mut processors = serde_json::Map::new();
    collect_json(&base.join("processor_list"), "", &mut processors)?;
    // The pools villages are assembled from.
    let mut pools = serde_json::Map::new();
    collect_json(&base.join("template_pool"), "", &mut pools)?;
    pools.retain(|name, _| ["minecraft:village/", "minecraft:pillager_outpost/", "minecraft:abandoned_camp/", "minecraft:trail_ruins/", "minecraft:trial_chambers/", "minecraft:ancient_city/", "minecraft:bastion/"].iter().any(|p| name.starts_with(p)) || name == "minecraft:empty");
    let bundle = serde_json::json!({ "noise": noise, "density_function": density, "noise_settings": settings, "material_rule": rules, "material_condition": conditions, "biome_climate": climates, "biome_features": biome_features, "placed_feature": placed, "configured_feature": configured, "block_tags": block_tags, "block_state_provider": providers, "processor_list": processors, "template_pool": pools, "structure_set": structure_sets, "structure": structures, "structure_biomes": structure_biomes });
    let text = serde_json::to_string(&bundle).map_err(|e| e.to_string())?;
    std::fs::create_dir_all(output).map_err(|e| e.to_string())?;
    std::fs::write(output.join("worldgen.json"), text).map_err(|e| e.to_string())?;
    std::fs::copy(input.join("biome_params.txt"), output.join("biome_params.txt"))
        .map_err(|e| format!("biome_params.txt is missing from the generator output: {e}"))?;
    std::fs::write(output.join("templates.bin"), templates(&input.join("structure"))?).map_err(|e| e.to_string())?;
    std::fs::copy(input.join("solid.txt"), output.join("solid.txt")).map_err(|e| format!("solid.txt is missing from the generator output: {e}"))?;
    Ok(())
}

fn run(input: &Path, output: &Path) -> Result<()> {
    let data = input.join("data/minecraft");

    // Synchronized registries: entry names in sorted (= ID) order.
    let mut synced: Vec<(&str, Vec<String>)> = Vec::new();
    for &registry in SYNCHRONIZED {
        let names = list_entries(&data.join(registry))?;
        if names.is_empty() {
            return Err(format!("registry {registry} has no entries in {}", data.display()));
        }
        synced.push((registry, names));
    }

    // Built-in registries: name -> protocol id, from the reports.
    let reports = read_json(&input.join("reports/registries.json"))?;
    let mut builtin: HashMap<String, HashMap<String, i32>> = HashMap::new();
    for (key, reg) in reports.as_object().ok_or("registries.json is not an object")? {
        let entries = reg["entries"].as_object().ok_or("registry without entries")?;
        let mut map = HashMap::with_capacity(entries.len());
        for (name, v) in entries {
            let id = v["protocol_id"].as_i64().ok_or("entry without protocol_id")?;
            map.insert(name.clone(), id as i32);
        }
        builtin.insert(key.clone(), map);
    }

    // Every registry that can carry tags, with name -> id lookups.
    let mut lookup: HashMap<String, HashMap<String, i32>> = builtin;
    for (registry, names) in &synced {
        let map = names
            .iter()
            .enumerate()
            .map(|(i, n)| (format!("minecraft:{n}"), i as i32))
            .collect();
        lookup.insert(format!("minecraft:{registry}"), map);
    }

    let tags = collect_tags(&data.join("tags"), &lookup)?;
    let world_blocks = collect_world_blocks(input)?;

    std::fs::create_dir_all(output).map_err(|e| e.to_string())?;
    write(output.join("registry_data.txt"), &render_registries(&synced))?;
    write(output.join("tags.txt"), &render_tags(&tags))?;
    std::fs::write(output.join("registries_full.bin"), full_registries(&data, &synced)?).map_err(|e| e.to_string())?;
    write(output.join("world_blocks.txt"), &world_blocks)?;
    write(output.join("drops.txt"), &block_drops(&data.join("loot_table/blocks"))?)?;
    let item_ids = lookup.get("minecraft:item").ok_or("no item registry")?;
    write(output.join("recipes.txt"), &crafting_recipes(&data.join("recipe"), item_ids, tags.get("item").ok_or("no item tags")?)?)?;
    write(output.join("stations.txt"), &stations(&data.join("recipe"), item_ids, tags.get("item").ok_or("no item tags")?)?)?;
    write(output.join("smelting.txt"), &smelting(&data.join("recipe"), item_ids, tags.get("item").ok_or("no item tags")?)?)?;
    write(output.join("loot.txt"), &loot_tables(&data.join("loot_table"))?)?;
    write(output.join("brewing.txt"), &brewing(&data.join("recipe/brewing"))?)?;
    write(output.join("spawns.txt"), &spawns(&data.join("worldgen/biome"))?)?;
    write(output.join("mob_drops.txt"), &mob_drops(&data.join("loot_table/entities"))?)?;
    write(output.join("trial_spawners.txt"), &trial_spawners(&data.join("trial_spawner"))?)?;
    write(output.join("advancements.json"), &advancements(&data.join("advancement"))?)?;
    write(output.join("trades.txt"), &villager_trades(&data)?)?;
    write(output.join("enchantments.txt"), &enchantments(&data, &input.join("reports/minecraft/components/item"), lookup.get("minecraft:enchantment").ok_or("no enchantment registry")?, item_ids, &tags)?)?;
    write(output.join("fuel.txt"), &fuels(&input.join("reports/minecraft/components/item"), &data.join("context_int_provider/cooking"))?)?;
    let block_ids = lookup.get("minecraft:block").ok_or("no block registry")?;
    write(output.join("mining.txt"), &mining(input, block_ids, tags.get("block").ok_or("no block tags")?)?)?;
    write(output.join("item_info.txt"), &item_info(&input.join("reports/minecraft/components/item"), item_ids, tags.get("item").ok_or("no item tags")?)?)?;
    // Sound names in id order, for the sound packets.
    let sounds = reports["minecraft:sound_event"]["entries"].as_object().ok_or("no sound registry")?;
    let mut by_id: Vec<(u64, &str)> = sounds.iter().filter_map(|(n, v)| Some((v["protocol_id"].as_u64()?, n.trim_start_matches("minecraft:")))).collect();
    by_id.sort_unstable();
    write(output.join("sounds.txt"), &by_id.iter().map(|(_, n)| format!("{n}\n")).collect::<String>())?;
    write(output.join("items.txt"), &item_names(&reports)?)?;
    write(output.join("block_states.txt"), &block_states(&read_json(&input.join("reports/blocks.json"))?)?)?;
    eprintln!(
        "wrote {} synchronized registries and tags for {} registries",
        synced.len(),
        tags.len()
    );
    Ok(())
}

/// Every synchronized registry with the full contents of each entry, as the
/// bodies of ready-made Registry Data packets (each one after its length as
/// four bytes). Clients that do not have this version's built-in data pack,
/// which is every client on another version, are sent these.
fn full_registries(data: &Path, synced: &[(&str, Vec<String>)]) -> Result<Vec<u8>> {
    // Parts of a biome only the world generator reads; clients never get them.
    const BIOME_SERVER_ONLY: [&str; 5] = ["features", "carvers", "spawners", "spawn_costs", "creature_spawn_probability"];
    let mut out = Vec::new();
    for (registry, names) in synced {
        let mut body = Vec::new();
        put_string(&mut body, &format!("minecraft:{registry}"));
        put_varint(&mut body, names.len() as u32);
        for name in names {
            let mut value = read_json(&data.join(registry).join(format!("{name}.json")))?;
            if *registry == "worldgen/biome"
                && let Some(map) = value.as_object_mut()
            {
                for key in BIOME_SERVER_ONLY {
                    map.remove(key);
                }
            }
            put_string(&mut body, &format!("minecraft:{name}"));
            body.push(1);
            // Network NBT: the root tag has a type but no name.
            body.push(nbt_type(&value));
            nbt_payload(&mut body, &value);
        }
        out.extend_from_slice(&(body.len() as u32).to_be_bytes());
        out.extend_from_slice(&body);
    }
    Ok(out)
}

fn put_varint(out: &mut Vec<u8>, mut v: u32) {
    while v >= 0x80 {
        out.push(v as u8 | 0x80);
        v >>= 7;
    }
    out.push(v as u8);
}

fn put_string(out: &mut Vec<u8>, s: &str) {
    put_varint(out, s.len() as u32);
    out.extend_from_slice(s.as_bytes());
}

/// The NBT tag type a JSON value is written as.
fn nbt_type(v: &Value) -> u8 {
    match v {
        Value::Null | Value::Bool(_) => 1,
        Value::Number(n) => match n.as_i64() {
            Some(i) if i32::try_from(i).is_ok() => 3,
            Some(_) => 4,
            None if n.as_f64().is_some_and(|f| f64::from(f as f32) == f) => 5,
            None => 6,
        },
        Value::String(_) => 8,
        Value::Array(_) => 9,
        Value::Object(_) => 10,
    }
}

fn nbt_name(out: &mut Vec<u8>, s: &str) {
    out.extend_from_slice(&(s.len() as u16).to_be_bytes());
    out.extend_from_slice(s.as_bytes());
}

fn nbt_payload(out: &mut Vec<u8>, v: &Value) {
    match v {
        Value::Null => out.push(0),
        Value::Bool(b) => out.push(u8::from(*b)),
        Value::Number(n) => match nbt_type(v) {
            3 => out.extend_from_slice(&(n.as_i64().unwrap_or(0) as i32).to_be_bytes()),
            4 => out.extend_from_slice(&n.as_i64().unwrap_or(0).to_be_bytes()),
            5 => out.extend_from_slice(&(n.as_f64().unwrap_or(0.0) as f32).to_be_bytes()),
            _ => out.extend_from_slice(&n.as_f64().unwrap_or(0.0).to_be_bytes()),
        },
        Value::String(s) => nbt_name(out, s),
        Value::Array(items) => {
            // A list holds one type. Mixed lists are written the way the game
            // does it: every element that is not a compound is wrapped in one
            // under an empty name.
            let first = items.first().map_or(0, nbt_type);
            let mixed = items.iter().any(|i| nbt_type(i) != first);
            out.push(if mixed { 10 } else { first });
            out.extend_from_slice(&(items.len() as i32).to_be_bytes());
            for item in items {
                if mixed && !item.is_object() {
                    out.push(nbt_type(item));
                    nbt_name(out, "");
                    nbt_payload(out, item);
                    out.push(0);
                } else {
                    nbt_payload(out, item);
                }
            }
        }
        Value::Object(map) => {
            for (key, value) in map {
                out.push(nbt_type(value));
                nbt_name(out, key);
                nbt_payload(out, value);
            }
            out.push(0);
        }
    }
}

fn render_registries(synced: &[(&str, Vec<String>)]) -> String {
    let mut out = String::new();
    for (registry, names) in synced {
        let _ = writeln!(out, "[{registry}]");
        for name in names {
            let _ = writeln!(out, "{name}");
        }
    }
    out
}

fn render_tags(tags: &BTreeMap<String, BTreeMap<String, Vec<i32>>>) -> String {
    let mut out = String::new();
    for (registry, by_name) in tags {
        let _ = writeln!(out, "[{registry}]");
        for (name, ids) in by_name {
            out.push_str(name);
            for id in ids {
                let _ = write!(out, " {id}");
            }
            out.push('\n');
        }
    }
    out
}

/// Block facts the server needs to let players build: how many block states
/// exist, which of them are air, and which block each placeable item creates.
///
/// An item places the default state of the block with the same name. That is
/// right for most blocks; the few named differently (`redstone` places
/// `redstone_wire`) are listed. Seeds and other plantings are handled by the server.
fn collect_world_blocks(input: &Path) -> Result<String> {
    let blocks = read_json(&input.join("reports/blocks.json"))?;
    let blocks = blocks.as_object().ok_or("blocks.json is not an object")?;
    let items = read_json(&input.join("reports/registries.json"))?;
    let items = items["minecraft:item"]["entries"].as_object().ok_or("no item registry")?;

    let mut state_count = 0u64;
    let mut default_state: HashMap<&str, u64> = HashMap::new();
    let mut air = Vec::new();
    for (name, block) in blocks {
        for state in block["states"].as_array().ok_or("block without states")? {
            state_count += 1;
            let id = state["id"].as_u64().ok_or("state without id")?;
            if state["default"].as_bool().unwrap_or(false) {
                default_state.insert(name, id);
            }
            if name.ends_with("air") {
                air.push(id);
            }
        }
    }
    air.sort_unstable();

    let mut placeable: Vec<(u64, u64)> = Vec::new();
    for (name, item) in items {
        // A few items place a block of another name.
        let block = match name.as_str() {
            "minecraft:redstone" => "minecraft:redstone_wire",
            "minecraft:string" => "minecraft:tripwire",
            other => other,
        };
        let Some(&state) = default_state.get(block) else { continue };
        if air.contains(&state) {
            continue;
        }
        placeable.push((item["protocol_id"].as_u64().ok_or("item without id")?, state));
    }
    placeable.sort_unstable();

    let mut out = String::new();
    let _ = writeln!(out, "states {state_count}");
    out.push_str(&light_data(input, state_count)?);
    out.push_str(&block_definitions(blocks)?);
    let mut names: Vec<(&str, u64)> = default_state
        .iter()
        .filter(|(_, state)| !air.contains(state))
        .map(|(name, state)| (name.strip_prefix("minecraft:").unwrap_or(name), *state))
        .collect();
    names.sort_unstable();
    for (name, state) in names {
        let _ = writeln!(out, "name {name} {state}");
    }
    for id in air {
        let _ = writeln!(out, "air {id}");
    }
    for (name, kind) in [("minecraft:bucket", "empty"), ("minecraft:water_bucket", "water"), ("minecraft:lava_bucket", "lava")] {
        let id = items[name]["protocol_id"].as_u64().ok_or("bucket item missing")?;
        let _ = writeln!(out, "bucket {kind} {id}");
    }
    for (item, state) in placeable {
        let _ = writeln!(out, "item {item} {state}");
    }
    Ok(out)
}

/// Properties that decide how a block is oriented when placed, plus `age`, which
/// world generation sets on plants.
const PLACEMENT_PROPERTIES: &[&str] = &["axis", "type", "facing", "face", "hanging", "half", "part", "hinge", "in_wall", "age", "distance", "snowy", "rotation"];

/// Properties that change as blocks are used (redstone, beds, barrels, trial
/// spawners): blocks with any of them are listed so the
/// server can switch them.
const REDSTONE_PROPERTIES: &[&str] = &["powered", "power", "lit", "triggered", "enabled", "note", "instrument", "extended", "locked", "delay", "mode", "inverted", "shape", "unstable", "trial_spawner_state", "occupied", "open", "has_bottle_0", "vault_state", "dusted"];

/// Blocks world generation sets properties on that no other rule lists.
const EXTRA_BLOCKS: &[&str] = &["composter", "water_cauldron", "powder_snow_cauldron", "cake", "respawn_anchor", "vine", "sulfur_spike", "ice_crystal", "icicle", "snow", "glow_lichen", "sculk_vein", "bamboo", "kelp", "tall_seagrass", "sea_pickle", "pointed_dripstone", "bamboo_sapling", "cave_vines", "cave_vines_plant", "big_dripleaf", "small_dripleaf", "spore_blossom", "moss_carpet", "pale_moss_carpet", "hanging_roots", "azalea", "cherry_leaves", "mangrove_roots", "mangrove_propagule", "pink_petals", "sculk_catalyst", "sculk_shrieker", "sculk_sensor", "amethyst_cluster", "small_amethyst_bud", "medium_amethyst_bud", "large_amethyst_bud", "budding_amethyst", "chest", "spawner", "water", "lava", "brown_mushroom_block", "red_mushroom_block", "mushroom_stem", "redstone_wire"];

/// One `block` line for each block whose placed state depends on how it is
/// placed: its name, its first and default state IDs, and its properties with
/// their values in order.
///
/// A block's states are numbered consecutively, the last property changing
/// fastest, so the state for any combination of values is
/// `first + sum(index of value * stride of property)`. This is checked for
/// every state of every block listed; the few blocks that break the rule
/// (chests and the piston's moving parts) are left out.
fn block_definitions(blocks: &serde_json::Map<String, Value>) -> Result<String> {
    let mut out = String::new();
    let mut names: Vec<&String> = blocks.keys().collect();
    names.sort();
    for name in names {
        let block = &blocks[name];
        let none = serde_json::Map::new();
        let properties = block["properties"].as_object().unwrap_or(&none);
        // Torches have no properties but turn into wall torches when placed.
        let torch = name.ends_with("torch");
        // Fences, panes, bars and walls join their neighbours.
        let joining = name == "minecraft:grass_block" || name == "minecraft:snow" || name.ends_with("_leaves") || name.ends_with("stairs") || name.ends_with("_button") || ["fence", "_pane", "bars", "_wall"].iter().any(|e| name.ends_with(e)) || name.contains("glass");
        if !torch && !joining && !EXTRA_BLOCKS.iter().any(|e| name == &format!("minecraft:{e}")) && !properties.keys().any(|k| PLACEMENT_PROPERTIES.contains(&k.as_str()) || REDSTONE_PROPERTIES.contains(&k.as_str())) {
            continue;
        }
        let states = block["states"].as_array().ok_or("block without states")?;
        let keys: Vec<&String> = properties.keys().collect();
        let values = |key: &str| -> Result<Vec<&str>> {
            properties[key]
                .as_array()
                .ok_or_else(|| format!("{name}: property {key} has no values"))?
                .iter()
                .map(|v| v.as_str().ok_or_else(|| format!("{name}: bad value")))
                .collect()
        };
        let first = states.iter().filter_map(|s| s["id"].as_u64()).min().ok_or("no states")?;
        let mut default = first;
        let mut regular = true;
        for state in states {
            let id = state["id"].as_u64().ok_or("state without id")?;
            if state["default"].as_bool().unwrap_or(false) {
                default = id;
            }
            let mut expected = first;
            let mut stride = 1u64;
            for key in keys.iter().rev() {
                let all = values(key)?;
                let chosen = state["properties"][key.as_str()].as_str().unwrap_or("");
                match all.iter().position(|v| *v == chosen) {
                    Some(index) => expected += index as u64 * stride,
                    None => regular = false,
                }
                stride *= all.len() as u64;
            }
            if expected != id {
                regular = false;
            }
        }
        if !regular {
            continue; // not described by the formula, so not placed by it
        }
        let short = name.strip_prefix("minecraft:").unwrap_or(name);
        let _ = write!(out, "block {short} {first} {default}");
        for key in &keys {
            let _ = write!(out, " {key}={}", values(key)?.join(","));
        }
        out.push('\n');
    }
    Ok(out)
}

/// What breaking a block drops with no special tool, from the game's loot
/// tables: `block|pool|pool`, each pool a list of `item least most permille`
/// separated by `;` (with `property=value` after it when the block must be in
/// that state). A pool gives the first of its items whose chance comes up.
/// Branches that need silk touch or shears are left out; fortune is ignored.
fn block_drops(dir: &Path) -> Result<String> {
    /// Whether a condition can only pass with silk touch or shears.
    fn needs_tool(v: &Value) -> bool {
        let named = |t: &str| t.contains("silk_touch") || t.contains("shear");
        match v {
            Value::Array(list) => list.iter().any(needs_tool),
            Value::String(text) => named(text),
            Value::Object(map) => match map.get("type").or_else(|| map.get("condition")).and_then(Value::as_str) {
                // "Not silk touch or shears" passes with bare hands.
                Some("minecraft:inverted") => false,
                Some("minecraft:all_of") => map.get("terms").is_some_and(needs_tool),
                Some("minecraft:any_of") => map.get("terms").and_then(Value::as_array).is_some_and(|t| !t.is_empty() && t.iter().all(needs_tool)),
                _ => named(&v.to_string()),
            },
            _ => false,
        }
    }
    fn gated(entry: &Value) -> bool {
        entry.get("condition").is_some_and(needs_tool) || entry.get("conditions").is_some_and(needs_tool)
    }
    /// The chance that a condition passes, and the block properties it asks for.
    fn weigh(v: &Value, chance: &mut f64, props: &mut Vec<String>) {
        match v {
            Value::Array(list) => list.iter().for_each(|c| weigh(c, chance, props)),
            Value::Object(map) => match map.get("type").or_else(|| map.get("condition")).and_then(Value::as_str) {
                Some("minecraft:random_chance") => *chance *= v["chance"].as_f64().unwrap_or(1.0),
                Some("minecraft:table_bonus") => *chance *= v["chances"][0].as_f64().unwrap_or(1.0),
                Some("minecraft:all_of") => weigh(&v["terms"], chance, props),
                Some("minecraft:block_state_property" | "minecraft:match_block") => {
                    for (key, value) in v["properties"].as_object().or(v["state"].as_object()).into_iter().flatten() {
                        if let Some(value) = value.as_str() {
                            props.push(format!("{key}={value}"));
                        }
                    }
                }
                _ => {}
            },
            _ => {}
        }
    }
    fn count(entry: &Value) -> (u64, u64) {
        let mut range = (1, 1);
        for key in ["modifier", "functions"] {
            let list: Vec<&Value> = match &entry[key] {
                Value::Array(list) => list.iter().collect(),
                one @ Value::Object(_) => vec![one],
                _ => Vec::new(),
            };
            for f in list {
                // A count that depends on the block's state (a double slab) is left at one.
                if f["type"].as_str().or(f["function"].as_str()) == Some("minecraft:set_count") && f.get("condition").is_none() && f.get("conditions").is_none() {
                    range = match &f["count"] {
                        Value::Number(n) => (n.as_f64().unwrap_or(1.0) as u64, n.as_f64().unwrap_or(1.0) as u64),
                        c => (c["min"].as_f64().unwrap_or(1.0) as u64, c["max"].as_f64().unwrap_or(1.0) as u64),
                    };
                }
            }
        }
        range
    }
    fn collect(entry: &Value, inherited: f64, inherited_props: &[String], out: &mut Vec<String>) {
        if gated(entry) {
            return;
        }
        let (mut chance, mut props) = (inherited, inherited_props.to_vec());
        for key in ["condition", "conditions"] {
            weigh(&entry[key], &mut chance, &mut props);
        }
        match entry["type"].as_str() {
            Some("minecraft:item") => {
                if let Some(name) = entry["name"].as_str() {
                    let (least, most) = count(entry);
                    let permille = ((chance * 1000.0).round() as u32).clamp(1, 1000);
                    let tail = if props.is_empty() { String::new() } else { format!(" {}", props.join(",")) };
                    out.push(format!("{} {least} {most} {permille}{tail}", name.trim_start_matches("minecraft:")));
                }
            }
            Some("minecraft:alternatives" | "minecraft:group" | "minecraft:sequence") => {
                for child in entry["children"].as_array().into_iter().flatten() {
                    collect(child, chance, &props, out);
                }
            }
            _ => {}
        }
    }
    let mut files = Vec::new();
    walk(dir, &mut files)?;
    files.sort();
    let mut out = String::new();
    for file in files {
        let Some(name) = file.file_stem().and_then(|n| n.to_str()) else { continue };
        let table = read_json(&file)?;
        let mut pools = Vec::new();
        for pool in table["pools"].as_array().into_iter().flatten().filter(|p| !gated(p)) {
            let mut items = Vec::new();
            for entry in pool["entries"].as_array().into_iter().flatten() {
                let (mut chance, mut props) = (1.0, Vec::new());
                for key in ["condition", "conditions"] {
                    weigh(&pool[key], &mut chance, &mut props);
                }
                collect(entry, chance, &props, &mut items);
            }
            if !items.is_empty() {
                pools.push(items.join(";"));
            }
        }
        let _ = writeln!(out, "{name}|{}", pools.join("|"));
    }
    Ok(out)
}

fn ingredient(v: &Value, items: &HashMap<String, i32>, tags: &BTreeMap<String, Vec<i32>>) -> Option<String> {
    let mut ids: Vec<i32> = Vec::new();
    let mut add = |name: &str| -> Option<()> {
        if let Some(tag) = name.strip_prefix('#') {
            ids.extend(tags.get(tag.strip_prefix("minecraft:").unwrap_or(tag))?);
        } else {
            ids.push(*items.get(name)?);
        }
        Some(())
    };
    match v {
        Value::String(name) => add(name)?,
        Value::Array(list) => {
            for entry in list {
                add(entry.as_str()?)?;
            }
        }
        _ => return None,
    }
    ids.sort_unstable();
    ids.dedup();
    Some(ids.iter().map(i32::to_string).collect::<Vec<_>>().join(","))
}
/// The crafting recipes with a plain grid: `S width height count result | cells`
/// for shaped ones (row by row, `_` for an empty cell) and `L count result | cells`
/// for shapeless ones. A cell is the item ids that fit it, separated by commas.
/// The enchantments, for enchanting items, from the game's data:
/// `E id name max_level weight min_base min_per max_base max_per anvil_cost`,
/// then `S id item,...` (what it can go on), `P id item,...` (what an
/// enchanting table offers it for), `X id other,...` (what it cannot go
/// with), `G tag id,...` for the enchantment tags, and `V item value` for how
/// well each item takes enchanting.
fn enchantments(data: &Path, components: &Path, ids: &HashMap<String, i32>, items: &HashMap<String, i32>, tags: &BTreeMap<String, BTreeMap<String, Vec<i32>>>) -> Result<String> {
    let mut out = String::from("# Enchantments, from the game's enchantment data and tags.\n");
    let item_tags = tags.get("item").ok_or("no item tags")?;
    let enchantment_tags = tags.get("enchantment").ok_or("no enchantment tags")?;
    let list_of = |value: &Value, tags: &BTreeMap<String, Vec<i32>>, ids: &HashMap<String, i32>| -> Vec<i32> {
        let one = |s: &str| -> Vec<i32> {
            match s.strip_prefix('#') {
                Some(tag) => tags.get(tag.trim_start_matches("minecraft:")).cloned().unwrap_or_default(),
                None => ids.get(&format!("minecraft:{}", s.trim_start_matches("minecraft:"))).copied().into_iter().collect(),
            }
        };
        match value {
            Value::String(s) => one(s),
            Value::Array(list) => list.iter().filter_map(Value::as_str).flat_map(one).collect(),
            _ => Vec::new(),
        }
    };
    let join = |v: &[i32]| if v.is_empty() { "-".to_owned() } else { v.iter().map(i32::to_string).collect::<Vec<_>>().join(",") };
    let mut names: Vec<(&String, &i32)> = ids.iter().collect();
    names.sort_by_key(|(_, id)| **id);
    for (name, id) in names {
        let file = data.join(format!("enchantment/{}.json", name.trim_start_matches("minecraft:")));
        let e = read_json(&file)?;
        let cost = |c: &Value| (c["base"].as_i64().unwrap_or(0), c["per_level_above_first"].as_i64().unwrap_or(0));
        let (min_base, min_per) = cost(&e["min_cost"]);
        let (max_base, max_per) = cost(&e["max_cost"]);
        let _ = writeln!(out, "E {id} {} {} {} {min_base} {min_per} {max_base} {max_per} {}", name.trim_start_matches("minecraft:"), e["max_level"].as_i64().unwrap_or(1), e["weight"].as_i64().unwrap_or(1), e["anvil_cost"].as_i64().unwrap_or(1));
        let supported = list_of(&e["supported_items"], item_tags, items);
        let _ = writeln!(out, "S {id} {}", join(&supported));
        if let Some(primary) = e.get("primary_items") {
            let _ = writeln!(out, "P {id} {}", join(&list_of(primary, item_tags, items)));
        }
        if let Some(exclusive) = e.get("exclusive_set") {
            let _ = writeln!(out, "X {id} {}", join(&list_of(exclusive, enchantment_tags, ids)));
        }
    }
    for tag in ["on_random_loot", "tradeable", "in_enchanting_table", "on_traded_equipment", "treasure", "curse", "double_trade_price"] {
        let _ = writeln!(out, "G {tag} {}", join(enchantment_tags.get(tag).map_or(&[][..], Vec::as_slice)));
    }
    let mut values: Vec<(i32, i64)> = Vec::new();
    for entry in std::fs::read_dir(components).map_err(|e| e.to_string())?.filter_map(|e| e.ok()) {
        let path = entry.path();
        let name = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let Some(&item) = items.get(&format!("minecraft:{name}")) else { continue };
        if let Some(value) = read_json(&path)?["components"]["minecraft:enchantable"]["value"].as_i64() {
            values.push((item, value));
        }
    }
    values.sort_unstable();
    for (item, value) in values {
        let _ = writeln!(out, "V {item} {value}");
    }
    Ok(out)
}

/// The villagers' trades: for each profession and level how many offers a
/// villager gets, and the trades they are drawn from. Trades that need more
/// than items (enchantments, maps, potions, a kind of villager) are left out.
///
/// `L profession level amount` and
/// `T profession level name wants count also|- count gives count max_uses xp discount enchant|-`.
fn villager_trades(data: &Path) -> Result<String> {
    let mut out = String::from("# Villager trades, from the game's trade_set and villager_trade data.\n");
    let read = |path: &Path| -> Result<Value> { serde_json::from_str(&std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?).map_err(|e| e.to_string()) };
    let bare = |s: &str| s.trim_start_matches("minecraft:").to_owned();
    let mut professions: Vec<_> = std::fs::read_dir(data.join("trade_set")).map_err(|e| e.to_string())?.filter_map(|e| e.ok()).map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    professions.sort();
    for profession in professions.iter() {
        // The wandering trader has no levels: what it buys, its common and its rarer wares stand in for three.
        let sets: Vec<String> = if profession == "wandering_trader" { ["buying", "common", "uncommon"].map(str::to_owned).to_vec() } else { (1..=5).map(|l| format!("level_{l}")).collect() };
        for (level, file) in sets.iter().enumerate().map(|(i, f)| (i + 1, f)) {
            let set = read(&data.join(format!("trade_set/{profession}/{file}.json")))?;
            let amount = set["amount"].as_i64().unwrap_or(2);
            out.push_str(&format!("L {profession} {level} {amount}\n"));
            let tag = set["trades"].as_str().unwrap_or("").trim_start_matches('#');
            let tag_path = data.join(format!("tags/villager_trade/{}.json", bare(tag)));
            let mut names: Vec<String> = Vec::new();
            for entry in read(&tag_path)?["values"].as_array().into_iter().flatten().filter_map(Value::as_str) {
                if let Some(inner) = entry.strip_prefix('#') {
                    for e in read(&data.join(format!("tags/villager_trade/{}.json", bare(inner))))?["values"].as_array().into_iter().flatten().filter_map(Value::as_str) {
                        names.push(bare(e));
                    }
                } else {
                    names.push(bare(entry));
                }
            }
            for name in names {
                let trade = read(&data.join(format!("villager_trade/{name}.json")))?;
                // Only for villagers of some kinds (by the biome they come from): the kinds, or `-` for all.
                let when = match trade.get("merchant_predicate") {
                    None => "-".to_owned(),
                    Some(predicate) => {
                        let kinds = &predicate["predicate"]["minecraft:predicates"]["minecraft:villager/variant"];
                        let kinds: Vec<String> = match kinds {
                            Value::String(one) => vec![bare(one)],
                            Value::Array(list) => list.iter().filter_map(Value::as_str).map(bare).collect(),
                            _ => return Err(format!("{name}: a condition other than the villager's kind")),
                        };
                        kinds.join(",")
                    }
                };
                // What is done to the item given: enchanted, dyed, a potion or stew effect, or made a map.
                let enchant = match trade.get("given_item_modifier") {
                    None => "-".to_owned(),
                    Some(modifier) => {
                        let list = match modifier {
                            Value::Array(list) => list.clone(),
                            other => vec![other.clone()],
                        };
                        let kinds: Vec<&str> = list.iter().filter_map(|m| m.get("type").and_then(Value::as_str)).map(|t| t.trim_start_matches("minecraft:")).collect();
                        if let Some(spec) = enchant_of(modifier) {
                            let costs = list.iter().any(|m| m["include_additional_cost_component"].as_bool() == Some(true));
                            let any = list.iter().any(|m| m["only_compatible"].as_bool() == Some(false));
                            let double = trade.get("double_trade_price_enchantments").is_some();
                            format!("{spec}{}{}{}", if costs { ":cost" } else { "" }, if any { ":any" } else { "" }, if double { ":double" } else { "" })
                        } else if kinds.contains(&"set_random_dyes") {
                            "dye".to_owned()
                        } else if let Some(stew) = list.iter().find(|m| m["type"] == "minecraft:set_stew_effect") {
                            // Durations are in seconds but for the effects that act at once (in ticks then).
                            let effects: Vec<String> = stew["effects"].as_array().into_iter().flatten().map(|e| {
                                let effect = bare(e["type"].as_str().unwrap_or(""));
                                let seconds = e["duration"].as_i64().unwrap_or(0);
                                let ticks = if matches!(effect.as_str(), "saturation" | "instant_health" | "instant_damage") { seconds } else { seconds * 20 };
                                format!("{effect}/{ticks}")
                            }).collect();
                            format!("stew:{}", effects.join(","))
                        } else if let Some(potion) = list.iter().find(|m| m["type"] == "minecraft:set_potion") {
                            format!("potion:{}", bare(potion["id"].as_str().unwrap_or("water")))
                        } else if let Some(random) = list.iter().find(|m| m["type"] == "minecraft:set_random_potion") {
                            let tag = random["options"].as_str().unwrap_or("").trim_start_matches('#');
                            let potions: Vec<String> = read(&data.join(format!("tags/potion/{}.json", bare(tag))))?["values"].as_array().into_iter().flatten().filter_map(Value::as_str).map(bare).collect();
                            format!("potions:{}", potions.join("+"))
                        } else if let Some(map) = map_spec(&list, data)? {
                            map
                        } else {
                            return Err(format!("{name}: an item modifier Titan does not make ({kinds:?})"));
                        }
                    }
                };
                let stack = |v: &Value| (bare(v["id"].as_str().unwrap_or("air")), v["count"].as_i64().unwrap_or(1));
                let (mut wants, wants_count) = stack(&trade["wants"]);
                // A potion wanted is a potion of one kind (a water bottle): `potion@water`.
                if let Some(potion) = trade["wants"]["components"]["minecraft:potion_contents"]["potion"].as_str() {
                    wants = format!("{wants}@{}", bare(potion));
                } else if trade["wants"].get("components").is_some() {
                    return Err(format!("{name}: wants an item with components Titan does not read"));
                }
                let (also, also_count) = trade.get("additional_wants").map_or(("-".to_owned(), 0), stack);
                let (gives, gives_count) = stack(&trade["gives"]);
                let max_uses = trade["max_uses"].as_i64().unwrap_or(4);
                let xp = trade["xp"].as_i64().unwrap_or(1);
                let discount = trade["reputation_discount"].as_f64().unwrap_or(0.0);
                out.push_str(&format!("T {profession} {level} {name} {wants} {wants_count} {also} {also_count} {gives} {gives_count} {max_uses} {xp} {discount} {enchant} {when}\n"));
            }
        }
    }
    Ok(out)
}

fn crafting_recipes(dir: &Path, items: &HashMap<String, i32>, tags: &BTreeMap<String, Vec<i32>>) -> Result<String> {
    let mut files = Vec::new();
    walk(dir, &mut files)?;
    files.sort();
    let mut out = String::new();
    for file in files {
        let recipe = read_json(&file)?;
        let kind = recipe["type"].as_str().unwrap_or("");
        let Some(result) = recipe["result"]["id"].as_str().and_then(|n| items.get(n)) else { continue };
        let count = recipe["result"]["count"].as_u64().unwrap_or(1);
        match kind {
            "minecraft:crafting_shaped" => {
                let Some(rows) = recipe["pattern"].as_array() else { continue };
                let rows: Vec<&str> = rows.iter().filter_map(Value::as_str).collect();
                let width = rows.iter().map(|r| r.chars().count()).max().unwrap_or(0);
                let mut cells = Vec::new();
                let mut ok = !rows.is_empty() && width > 0;
                for row in &rows {
                    for i in 0..width {
                        match row.chars().nth(i) {
                            None | Some(' ') => cells.push("_".to_owned()),
                            Some(c) => match ingredient(&recipe["key"][c.to_string()], items, tags) {
                                Some(cell) => cells.push(cell),
                                None => ok = false,
                            },
                        }
                    }
                }
                if ok {
                    let _ = writeln!(out, "S {width} {} {count} {result} | {}", rows.len(), cells.join(" "));
                }
            }
            "minecraft:crafting_shapeless" => {
                let Some(list) = recipe["ingredients"].as_array() else { continue };
                let cells: Vec<String> = list.iter().filter_map(|i| ingredient(i, items, tags)).collect();
                if cells.len() == list.len() && !cells.is_empty() {
                    let _ = writeln!(out, "L {count} {result} | {}", cells.join(" "));
                }
            }
            _ => {}
        }
    }
    Ok(out)
}

/// How blocks are mined: `b name hardness needs_tool` for every block (from
/// `hardness.txt`, written by the Java dump), `t item rule;rule` for every tool
/// (a rule is `blocks:speed:correct`, with `-` for what it leaves out and
/// `#tag` for a block tag), and `T tag name,name` for each tag a tool names.
fn mining(input: &Path, blocks: &HashMap<String, i32>, tags: &BTreeMap<String, Vec<i32>>) -> Result<String> {
    let mut out = std::fs::read_to_string(input.join("hardness.txt")).map_err(|e| format!("hardness.txt: {e}"))?.lines().map(|l| format!("b {l}\n")).collect::<String>();
    let by_id: HashMap<i32, &str> = blocks.iter().map(|(n, i)| (*i, n.trim_start_matches("minecraft:"))).collect();
    let dir = input.join("reports/minecraft/components/item");
    let mut files = Vec::new();
    walk(&dir, &mut files)?;
    files.sort();
    let mut used: std::collections::BTreeSet<String> = Default::default();
    for file in files {
        let Some(name) = file.file_stem().and_then(|n| n.to_str()) else { continue };
        let item = read_json(&file)?;
        let Some(rules) = item["components"]["minecraft:tool"]["rules"].as_array() else { continue };
        let mut parts = Vec::new();
        for rule in rules {
            let target = match &rule["blocks"] {
                Value::String(t) => match t.strip_prefix('#') {
                    Some(tag) => format!("#{}", tag.trim_start_matches("minecraft:")),
                    None => t.trim_start_matches("minecraft:").to_owned(),
                },
                Value::Array(list) => list.iter().filter_map(Value::as_str).map(|n| n.trim_start_matches("minecraft:")).collect::<Vec<_>>().join(","),
                _ => continue,
            };
            if let Some(tag) = target.strip_prefix('#') {
                used.insert(tag.to_owned());
            }
            let speed = rule["speed"].as_f64().map_or("-".to_owned(), |v| v.to_string());
            let correct = rule["correct_for_drops"].as_bool().map_or("-", |c| if c { "1" } else { "0" });
            parts.push(format!("{target}:{speed}:{correct}"));
        }
        let _ = writeln!(out, "t {name} {}", parts.join(";"));
    }
    for tag in used {
        let names: Vec<&str> = tags.get(&tag).map(|ids| ids.iter().filter_map(|i| by_id.get(i).copied()).collect()).unwrap_or_default();
        let _ = writeln!(out, "T {tag} {}", names.join(","));
    }
    Ok(out)
}

/// Stonecutter and smithing table recipes: `c ingredient ids | result count`
/// and `m template ids | base ids | addition ids | result`.
fn stations(dir: &Path, items: &HashMap<String, i32>, tags: &BTreeMap<String, Vec<i32>>) -> Result<String> {
    let mut files = Vec::new();
    walk(dir, &mut files)?;
    files.sort();
    let mut out = String::new();
    for file in files {
        let recipe = read_json(&file)?;
        let Some(result) = recipe["result"]["id"].as_str().and_then(|n| items.get(n)) else { continue };
        match recipe["type"].as_str() {
            Some("minecraft:stonecutting") => {
                let Some(cell) = ingredient(&recipe["ingredient"], items, tags) else { continue };
                let _ = writeln!(out, "c {cell} | {result} {}", recipe["result"]["count"].as_u64().unwrap_or(1));
            }
            Some("minecraft:smithing_transform") => {
                let (Some(template), Some(base), Some(addition)) = (ingredient(&recipe["template"], items, tags), ingredient(&recipe["base"], items, tags), ingredient(&recipe["addition"], items, tags)) else { continue };
                let _ = writeln!(out, "m {template} | {base} | {addition} | {result}");
            }
            _ => {}
        }
    }
    Ok(out)
}

/// Furnace recipes: `ingredient item ids | result id cooking ticks`.
fn smelting(dir: &Path, items: &HashMap<String, i32>, tags: &BTreeMap<String, Vec<i32>>) -> Result<String> {
    let mut files = Vec::new();
    walk(dir, &mut files)?;
    files.sort();
    let mut out = String::new();
    for file in files {
        let recipe = read_json(&file)?;
        let prefix = match recipe["type"].as_str() {
            Some("minecraft:smelting") => "",
            Some("minecraft:blasting") => "b ",
            Some("minecraft:smoking") => "s ",
            _ => continue,
        };
        let (Some(cell), Some(result)) = (ingredient(&recipe["ingredient"], items, tags), recipe["result"]["id"].as_str().and_then(|n| items.get(n))) else { continue };
        let _ = writeln!(out, "{prefix}{cell} | {result} {}", recipe["cookingtime"].as_u64().unwrap_or(if prefix.is_empty() { 200 } else { 100 }));
    }
    Ok(out)
}

/// What burns in a furnace: `item name ticks`, from each item's fuel component.
fn fuels(items_dir: &Path, providers: &Path) -> Result<String> {
    let mut files = Vec::new();
    walk(items_dir, &mut files)?;
    files.sort();
    let mut out = String::new();
    for file in files {
        let Some(name) = file.file_stem().and_then(|n| n.to_str()) else { continue };
        let item = read_json(&file)?;
        let Some(provider) = item["components"]["minecraft:cooking_fuel"]["burn_time"].as_str() else { continue };
        let provider = read_json(&providers.join(format!("{}.json", provider.trim_start_matches("minecraft:cooking/"))))?;
        // An ordinary furnace divides by 1; the ticks are the numerator.
        let Some(ticks) = provider["left"].as_u64() else { continue };
        let _ = writeln!(out, "{name} {ticks}");
    }
    Ok(out)
}

/// Food and stack sizes, from each item's default components: `f name
/// nutrition saturation always` for food, `s name size` for any item that does
/// not stack to 64, and `d name uses` for items that wear out.
fn item_info(dir: &Path, items: &HashMap<String, i32>, tags: &BTreeMap<String, Vec<i32>>) -> Result<String> {
    let mut files = Vec::new();
    walk(dir, &mut files)?;
    files.sort();
    let mut out = String::new();
    for file in files {
        let Some(name) = file.file_stem().and_then(|n| n.to_str()) else { continue };
        let item = read_json(&file)?;
        let components = &item["components"];
        if let Some(size) = components["minecraft:max_stack_size"].as_u64().filter(|s| *s != 64) {
            let _ = writeln!(out, "s {name} {size}");
        }
        if let Some(max) = components["minecraft:max_damage"].as_u64() {
            let _ = writeln!(out, "d {name} {max}");
        }
        // What an anvil mends it with: `r name item ids`.
        if let Some(with) = ingredient(&components["minecraft:repairable"]["items"], items, tags) {
            let _ = writeln!(out, "r {name} {with}");
        }
        let food = &components["minecraft:food"];
        if let (Some(nutrition), Some(saturation)) = (food["nutrition"].as_i64(), food["saturation"].as_f64()) {
            let always = food["can_always_eat"].as_bool().unwrap_or(false);
            let _ = writeln!(out, "f {name} {nutrition} {saturation} {}", u8::from(always));
        }
    }
    Ok(out)
}

/// Item names in protocol id order, one per line.
fn item_names(reports: &Value) -> Result<String> {
    let items = reports["minecraft:item"]["entries"].as_object().ok_or("no item registry")?;
    let mut by_id: Vec<(u64, &str)> = Vec::new();
    for (name, item) in items {
        by_id.push((item["protocol_id"].as_u64().ok_or("item without id")?, name.strip_prefix("minecraft:").unwrap_or(name)));
    }
    by_id.sort_unstable();
    if by_id.iter().enumerate().any(|(i, (id, _))| *id != i as u64) {
        return Err("item ids are not consecutive".into());
    }
    Ok(by_id.iter().map(|(_, n)| format!("{n}\n")).collect())
}

/// Every block state by name and properties, so saved worlds in the game's own
/// format can be read and written. A block whose states follow the usual
/// numbering (the last property changing fastest) is one `b name first
/// prop=v1,v2,..` line; any other block lists each state as `x id name
/// prop=value ...`. `d` lines give each block's default state.
fn block_states(blocks: &Value) -> Result<String> {
    let blocks = blocks.as_object().ok_or("blocks.json is not an object")?;
    let mut names: Vec<&String> = blocks.keys().collect();
    names.sort();
    let mut out = String::new();
    for name in names {
        let block = &blocks[name];
        let none = serde_json::Map::new();
        let properties = block["properties"].as_object().unwrap_or(&none);
        let keys: Vec<&String> = properties.keys().collect();
        let mut vals: Vec<Vec<&str>> = Vec::new();
        for k in &keys {
            vals.push(properties[k.as_str()].as_array().ok_or("property without values")?.iter().filter_map(|v| v.as_str()).collect());
        }
        let states = block["states"].as_array().ok_or("block without states")?;
        let first = states.iter().filter_map(|s| s["id"].as_u64()).min().ok_or("no states")?;
        let short = name.strip_prefix("minecraft:").unwrap_or(name);
        let mut regular = true;
        let mut default = first;
        for state in states {
            let id = state["id"].as_u64().ok_or("state without id")?;
            if state["default"].as_bool().unwrap_or(false) {
                default = id;
            }
            let (mut expected, mut stride) = (first, 1u64);
            for (i, k) in keys.iter().enumerate().rev() {
                let chosen = state["properties"][k.as_str()].as_str().unwrap_or("");
                match vals[i].iter().position(|v| *v == chosen) {
                    Some(index) => expected += index as u64 * stride,
                    None => regular = false,
                }
                stride *= vals[i].len() as u64;
            }
            regular &= expected == id;
        }
        if regular {
            let _ = write!(out, "b {short} {first} {default}");
            for (i, k) in keys.iter().enumerate() {
                let _ = write!(out, " {k}={}", vals[i].join(","));
            }
            out.push('\n');
        } else {
            for state in states {
                let id = state["id"].as_u64().ok_or("state without id")?;
                let _ = write!(out, "x {id} {short} {}", u8::from(state["default"].as_bool().unwrap_or(false)));
                for k in &keys {
                    let _ = write!(out, " {k}={}", state["properties"][k.as_str()].as_str().unwrap_or(""));
                }
                out.push('\n');
            }
        }
    }
    Ok(out)
}

/// The `dampen` and `emit` lines written by `tools/datagen/DumpLight.java`,
/// checked for sanity, since a wrong table would silently produce bad lighting.
fn light_data(input: &Path, state_count: u64) -> Result<String> {
    let path = input.join("light.txt");
    let text = std::fs::read_to_string(&path).map_err(|e| {
        format!("{}: {e} (run tools/datagen/DumpLight.java; see docs/DATAGEN.md)", path.display())
    })?;
    let mut seen = Vec::new();
    for line in text.lines() {
        let (kind, digits) = line.split_once(' ').ok_or_else(|| format!("bad line {line:?}"))?;
        if !matches!(kind, "dampen" | "emit") {
            return Err(format!("{}: unknown table {kind:?}", path.display()));
        }
        if digits.len() as u64 != state_count || !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(format!(
                "{}: the {kind} table must have exactly {state_count} hex digits",
                path.display()
            ));
        }
        seen.push(kind);
    }
    if seen != ["dampen", "emit"] {
        return Err(format!("{}: expected a dampen table and an emit table", path.display()));
    }
    Ok(text)
}

/// Walks the tags directory and resolves every tag to numeric entry IDs.
///
/// Returns `registry (without namespace) -> tag name -> ids`.
fn collect_tags(
    root: &Path,
    lookup: &HashMap<String, HashMap<String, i32>>,
) -> Result<BTreeMap<String, BTreeMap<String, Vec<i32>>>> {
    // registry -> tag name -> raw "values" array
    let mut raw: BTreeMap<String, BTreeMap<String, Value>> = BTreeMap::new();
    let mut files = Vec::new();
    walk(root, &mut files)?;
    for file in files {
        let rel = file.strip_prefix(root).unwrap().with_extension("");
        let parts: Vec<String> =
            rel.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect();
        // Longest leading path that names a known registry; the rest is the tag name.
        let split = (1..parts.len())
            .rev()
            .find(|&n| lookup.contains_key(&format!("minecraft:{}", parts[..n].join("/"))));
        let Some(split) = split else { continue }; // a registry the client does not know
        let registry = parts[..split].join("/");
        let name = parts[split..].join("/");
        raw.entry(registry).or_default().insert(name, read_json(&file)?);
    }

    let mut resolved: BTreeMap<String, BTreeMap<String, Vec<i32>>> = BTreeMap::new();
    for (registry, tags) in &raw {
        let ids = &lookup[&format!("minecraft:{registry}")];
        let mut memo: HashMap<String, Vec<i32>> = HashMap::new();
        for name in tags.keys() {
            let mut stack = HashSet::new();
            resolve(registry, name, tags, ids, &mut memo, &mut stack)?;
        }
        let by_name = tags.keys().map(|n| (n.clone(), memo.remove(n).unwrap())).collect();
        resolved.insert(registry.clone(), by_name);
    }
    Ok(resolved)
}

fn resolve(
    registry: &str,
    name: &str,
    tags: &BTreeMap<String, Value>,
    ids: &HashMap<String, i32>,
    memo: &mut HashMap<String, Vec<i32>>,
    stack: &mut HashSet<String>,
) -> Result<Vec<i32>> {
    if let Some(done) = memo.get(name) {
        return Ok(done.clone());
    }
    if !stack.insert(name.to_owned()) {
        return Err(format!("tag cycle at #{registry}/{name}"));
    }
    let values = tags[name]["values"].as_array().ok_or_else(|| format!("tag {name} has no values"))?;
    let mut out: Vec<i32> = Vec::new();
    let mut seen = HashSet::new();
    let mut push = |id: i32, out: &mut Vec<i32>| {
        if seen.insert(id) {
            out.push(id);
        }
    };
    for value in values {
        let (entry, required) = match value {
            Value::String(s) => (s.as_str(), true),
            Value::Object(o) => (
                o.get("id").and_then(Value::as_str).ok_or("tag entry object without id")?,
                o.get("required").and_then(Value::as_bool).unwrap_or(true),
            ),
            _ => return Err(format!("bad value in tag {registry}/{name}")),
        };
        if let Some(reference) = entry.strip_prefix('#') {
            let short = reference.strip_prefix("minecraft:").unwrap_or(reference);
            if tags.contains_key(short) {
                for id in resolve(registry, short, tags, ids, memo, stack)? {
                    push(id, &mut out);
                }
            } else if required {
                return Err(format!("{registry}/{name} references missing tag #{reference}"));
            }
        } else if let Some(&id) = ids.get(entry) {
            push(id, &mut out);
        } else if required {
            return Err(format!("{registry}/{name} references unknown entry {entry}"));
        }
    }
    stack.remove(name);
    memo.insert(name.to_owned(), out.clone());
    Ok(out)
}

/// Lists `*.json` files under `dir` as slash-separated names without extension.
fn list_entries(dir: &Path) -> Result<Vec<String>> {
    let mut files = Vec::new();
    walk(dir, &mut files)?;
    let mut names: Vec<String> = files
        .iter()
        .map(|f| {
            let rel = f.strip_prefix(dir).unwrap().with_extension("");
            rel.components().map(|c| c.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/")
        })
        .collect();
    names.sort();
    Ok(names)
}

fn walk(dir: &Path, out: &mut Vec<PathBuf>) -> Result<()> {
    let read = std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    for entry in read {
        let path = entry.map_err(|e| e.to_string())?.path();
        if path.is_dir() {
            walk(&path, out)?;
        } else if path.extension().is_some_and(|e| e == "json") {
            out.push(path);
        }
    }
    Ok(())
}

fn read_json(path: &Path) -> Result<Value> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))
}

fn write(path: PathBuf, text: &str) -> Result<()> {
    std::fs::write(&path, text).map_err(|e| format!("{}: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn ids() -> HashMap<String, i32> {
        [("minecraft:a", 1), ("minecraft:b", 2), ("minecraft:c", 3)]
            .into_iter()
            .map(|(k, v)| (k.to_owned(), v))
            .collect()
    }

    fn tags(v: Value) -> BTreeMap<String, Value> {
        v.as_object().unwrap().iter().map(|(k, v)| (k.clone(), v.clone())).collect()
    }

    fn resolve_all(t: &BTreeMap<String, Value>, name: &str) -> Result<Vec<i32>> {
        resolve("x", name, t, &ids(), &mut HashMap::new(), &mut HashSet::new())
    }

    #[test]
    fn includes_are_flattened_and_deduplicated() {
        let t = tags(json!({
            "inner": { "values": ["minecraft:a", "minecraft:b"] },
            "outer": { "values": ["#minecraft:inner", "minecraft:b", "minecraft:c"] },
        }));
        assert_eq!(resolve_all(&t, "outer").unwrap(), vec![1, 2, 3]);
    }

    #[test]
    fn optional_missing_entries_are_skipped_required_ones_fail() {
        let t = tags(json!({
            "optional": { "values": [{ "id": "minecraft:gone", "required": false }, "minecraft:a"] },
            "required": { "values": ["minecraft:gone"] },
        }));
        assert_eq!(resolve_all(&t, "optional").unwrap(), vec![1]);
        assert!(resolve_all(&t, "required").is_err());
    }

    #[test]
    fn cycles_are_detected() {
        let t = tags(json!({
            "a": { "values": ["#minecraft:b"] },
            "b": { "values": ["#minecraft:a"] },
        }));
        assert!(resolve_all(&t, "a").is_err());
    }
}
