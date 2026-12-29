//! The registry and tag data every client needs before it can enter the world.
//!
//! The source files in `data/` are produced by `titan-datagen` (see
//! `docs/DATAGEN.md`). They are parsed once at startup into ready-to-send
//! frames, so serving a player costs one `write` and no allocation.

use titan_protocol::packets::configuration::{REGISTRY_DATA_ID, UPDATE_TAGS_ID};
use titan_protocol::{Reader, WriteExt, encode_frame};

use std::collections::HashMap;
use std::sync::OnceLock;

use crate::extras::Extras;
use crate::script::full;

const REGISTRY_DATA: &str = include_str!("../data/registry_data.txt");
const REGISTRIES_FULL: &[u8] = include_bytes!("../data/registries_full.bin");
const TAGS: &str = include_str!("../data/tags.txt");

#[derive(Debug, thiserror::Error)]
pub enum DataError {
    #[error("{file}:{line}: {message}")]
    Parse { file: &'static str, line: usize, message: String },
    #[error(transparent)]
    Protocol(#[from] titan_protocol::ProtocolError),
}

/// The names in each synchronized registry, in the order of their ids: the game's own, and
/// then what data packs add.
fn names() -> &'static HashMap<&'static str, Vec<String>> {
    static NAMES: OnceLock<HashMap<&'static str, Vec<String>>> = OnceLock::new();
    NAMES.get_or_init(|| sections("registry_data.txt", REGISTRY_DATA).unwrap_or_default().into_iter().map(|(registry, lines)| (registry, with_extras(registry, &lines, crate::extras::get()))).collect())
}

fn with_extras(registry: &str, lines: &[(usize, &str)], extras: &Extras) -> Vec<String> {
    let mut all: Vec<String> = lines.iter().map(|(_, l)| (*l).to_owned()).collect();
    for (name, _) in extras.entries(registry) {
        if !all.contains(name) {
            all.push(name.clone());
        }
    }
    all
}

/// Whether clients are sent a registry of this name.
pub fn is_synced(registry: &str) -> bool {
    REGISTRY_DATA.lines().any(|l| l.strip_prefix('[').and_then(|l| l.strip_suffix(']')) == Some(registry))
}

/// Looks up the numeric ID of `entry` in a synchronized registry.
pub fn registry_entry_id(registry: &str, entry: &str) -> Option<i32> {
    names().get(registry)?.iter().position(|n| n == entry).map(|i| i as i32)
}

/// The name of an entry of a synchronized registry, from its id.
pub fn registry_entry_name(registry: &str, id: i32) -> Option<String> {
    registry_names(registry).get(usize::try_from(id).ok()?).cloned()
}

/// The name of an entry the game itself has, from its id. (The packs' own tags are read by
/// this before it is known what they add.)
pub fn game_entry_name(registry: &str, id: usize) -> Option<&'static str> {
    static GAME: OnceLock<HashMap<&'static str, Vec<&'static str>>> = OnceLock::new();
    let all = GAME.get_or_init(|| sections("registry_data.txt", REGISTRY_DATA).unwrap_or_default().into_iter().map(|(registry, lines)| (registry, lines.into_iter().map(|(_, l)| l).collect())).collect());
    all.get(registry)?.get(id).copied()
}

/// Every name in a synchronized registry, in the order of their ids.
pub fn registry_names(registry: &str) -> &'static [String] {
    names().get(registry).map_or(&[], |n| n.as_slice())
}

/// Pre-encoded configuration packets.
pub struct ConfigData {
    /// All Registry Data packets followed by Update Tags, back to back.
    pub frames: Vec<u8>,
    pub registry_count: usize,
    /// Where the Update Tags packet starts in `frames`.
    tags_start: usize,
    /// The same registries with every entry written out, built on first use.
    full: std::sync::OnceLock<Vec<u8>>,
}

impl ConfigData {
    pub fn load() -> Result<Self, DataError> {
        Self::build(REGISTRY_DATA, TAGS, crate::extras::get())
    }

    fn build(registry_data: &str, tags: &str, extras: &Extras) -> Result<Self, DataError> {
        let registries = sections("registry_data.txt", registry_data)?;
        let mut frames = Vec::new();

        for (name, entries) in &registries {
            // The nether is sent in full, as tall as the overworld (see `nether_as_tall`).
            if *name == "dimension_type" {
                if let Some(full) = full_registry_body("dimension_type") {
                    encode_frame(&mut frames, REGISTRY_DATA_ID, &joined(name, &full, extras))?;
                    continue;
                }
            }
            let mut body = Vec::new();
            body.write_string(&format!("minecraft:{name}"));
            let all = with_extras(name, entries, extras);
            body.write_varint(all.len() as i32);
            for entry in &all {
                body.write_string(&full(entry));
                // No inline data for the game's own: the client uses minecraft:core.
                let extra = extras.entries(name).find(|(n, _)| *n == entry);
                body.write_bool(extra.is_some());
                if let Some((_, json)) = extra {
                    body.extend(crate::extras::for_client(name, json));
                }
            }
            encode_frame(&mut frames, REGISTRY_DATA_ID, &body)?;
        }

        let tags_start = frames.len();
        encode_frame(&mut frames, UPDATE_TAGS_ID, &tags_body(tags, extras)?)?;

        Ok(Self { frames, registry_count: registries.len(), tags_start, full: std::sync::OnceLock::new() })
    }

    /// The Update Tags packet on its own: as it was when the server started.
    pub fn tags(&self) -> &[u8] {
        &self.frames[self.tags_start..]
    }

    /// The Registry Data packets, without the tags after them.
    pub fn registries(&self) -> &[u8] {
        &self.frames[..self.tags_start]
    }

    /// Registry Data packets that carry every entry in full, for clients that
    /// do not have this version's built-in data: clients on other versions.
    pub fn full_registries(&self) -> &[u8] {
        self.full.get_or_init(|| {
            let mut frames = Vec::with_capacity(REGISTRIES_FULL.len() + 256);
            let mut rest = REGISTRIES_FULL;
            while let Some((len, tail)) = rest.split_first_chunk::<4>() {
                let len = u32::from_be_bytes(*len) as usize;
                let Some((body, tail)) = tail.split_at_checked(len) else { break };
                let mut body = body.to_vec();
                nether_as_tall(&mut body);
                if let Ok(name) = Reader::new(&body).read_string(64) {
                    body = joined(name.trim_start_matches("minecraft:"), &body, crate::extras::get());
                }
                if encode_frame(&mut frames, REGISTRY_DATA_ID, &body).is_err() {
                    break;
                }
                rest = tail;
            }
            frames
        })
    }
}

/// The tags the packs have now, once they have been read again: the Update Tags packet for
/// those who join, where it is not what the server started with.
static RELOADED: std::sync::RwLock<Option<Vec<u8>>> = std::sync::RwLock::new(None);

/// The tags for a player who joins.
pub fn tags_now(data: &ConfigData) -> Vec<u8> {
    RELOADED.read().unwrap_or_else(|e| e.into_inner()).clone().unwrap_or_else(|| data.tags().to_vec())
}

/// The packs were read again: if their tags are not what they were, the packet that tells those
/// already here (`PlayerList.reloadResources`).
pub fn tags_again(data: &ConfigData, world: &std::path::Path) -> Option<Vec<u8>> {
    let body = tags_body(TAGS, &Extras::read(world)).ok()?;
    let mut joining = Vec::new();
    encode_frame(&mut joining, UPDATE_TAGS_ID, &body).ok()?;
    if joining == tags_now(data) {
        return None;
    }
    *RELOADED.write().unwrap_or_else(|e| e.into_inner()) = Some(joining);
    let mut here = Vec::new();
    encode_frame(&mut here, titan_protocol::packets::play::UPDATE_TAGS_ID, &body).ok()?;
    Some(here)
}

/// The body of Update Tags: the game's tags, with what packs put in them, and the packs' own.
fn tags_body(tags: &str, extras: &Extras) -> Result<Vec<u8>, DataError> {
    let tag_sections = sections("tags.txt", tags)?;
    let mut body = Vec::new();
    body.write_varint(tag_sections.len() as i32);
    for (name, lines) in &tag_sections {
        body.write_string(&format!("minecraft:{name}"));
        let numbers: HashMap<String, i32> = if extras.has_tags(name) { numbers_of(name) } else { HashMap::new() };
        let mut own: Vec<(String, Vec<i32>)> = extras.tags(name, &|n| numbers.get(n).copied());
        body.write_varint((lines.len() + own.iter().filter(|(t, _)| !lines.iter().any(|(_, l)| l.split(' ').next() == Some(t.as_str()))).count()) as i32);
        for (line_no, line) in lines {
            let mut parts = line.split(' ');
            let tag = parts.next().unwrap_or_default();
            let mut ids = parts
                .map(|p| {
                    p.parse::<i32>().map_err(|_| DataError::Parse {
                        file: "tags.txt",
                        line: *line_no,
                        message: format!("bad entry id {p:?}"),
                    })
                })
                .collect::<Result<Vec<_>, _>>()?;
            if let Some(at) = own.iter().position(|(t, _)| t == tag) {
                let more = own.swap_remove(at).1;
                ids.extend(more.into_iter().filter(|i| !ids.contains(i)).collect::<Vec<_>>());
            }
            body.write_string(&format!("minecraft:{tag}"));
            body.write_varint(ids.len() as i32);
            for id in ids {
                body.write_varint(id);
            }
        }
        for (tag, ids) in own {
            body.write_string(&full(&tag));
            body.write_varint(ids.len() as i32);
            for id in ids {
                body.write_varint(id);
            }
        }
    }
    Ok(body)
}

/// A registry written out in full, with what packs add to it and change in it.
fn joined(registry: &str, body: &[u8], extras: &Extras) -> Vec<u8> {
    if extras.entries(registry).next().is_none() {
        return body.to_vec();
    }
    let read = || -> Option<Vec<(String, Vec<u8>)>> {
        let mut r = Reader::new(body);
        r.read_string(64).ok()?;
        let count = r.read_varint().ok()?;
        let mut rest = &body[body.len() - r.remaining()..];
        let mut out = Vec::new();
        for _ in 0..count {
            let mut r = Reader::new(rest);
            let name = r.read_string(256).ok()?.to_owned();
            r.read_bool().ok()?;
            rest = &rest[rest.len() - r.remaining()..];
            let (_, long) = crate::nbt::read_network(rest)?;
            out.push((name, rest.get(..long)?.to_vec()));
            rest = &rest[long..];
        }
        Some(out)
    };
    let Some(mut all) = read() else { return body.to_vec() };
    for (name, json) in extras.entries(registry) {
        let (name, mut data) = (full(name), crate::extras::for_client(registry, json));
        if registry == "dimension_type" {
            data = crate::extras::for_client(registry, &as_tall(json));
        }
        match all.iter_mut().find(|(n, _)| *n == name) {
            Some(own) => own.1 = data,
            None => all.push((name, data)),
        }
    }
    let mut out = Vec::new();
    out.write_string(&format!("minecraft:{registry}"));
    out.write_varint(all.len() as i32);
    for (name, data) in all {
        out.write_string(&name);
        out.write_bool(true);
        out.extend(data);
    }
    out
}

/// A pack's kind of dimension, in the shape every dimension has here (see `nether_as_tall`).
fn as_tall(json: &serde_json::Value) -> serde_json::Value {
    let mut json = json.clone();
    if let Some(o) = json.as_object_mut() {
        o.insert("min_y".to_owned(), crate::world::low_y().into());
        o.insert("height".to_owned(), crate::world::tall().into());
    }
    json
}

/// The number of everything in a registry clients keep tags of, by name.
fn numbers_of(registry: &str) -> HashMap<String, i32> {
    match registry {
        "block" => (0..).map_while(|i| crate::anvil::States::get().block_name(i).map(|n| (n.to_owned(), i as i32))).collect(),
        "item" => (0..).map_while(|i| crate::drops::item_name(i).map(|n| (n.to_owned(), i))).collect(),
        "entity_type" => (0..256).filter_map(|i| crate::mobs::entity_name_of(i).map(|n| (n.to_owned(), i))).chain([("player".to_owned(), titan_protocol::packets::play::PLAYER_ENTITY_TYPE)]).collect(),
        "fluid" => ["empty", "flowing_water", "water", "flowing_lava", "lava"].iter().zip(0..).map(|(n, i)| ((*n).to_owned(), i)).collect(),
        "potion" => crate::effects::potion_names().zip(0..).map(|(n, i)| (n.to_owned(), i)).collect(),
        other => registry_names(other).iter().zip(0..).map(|(n, i)| (n.clone(), i)).collect(),
    }
}

/// The body of one registry from the full registry data, with the nether made tall.
fn full_registry_body(registry: &str) -> Option<Vec<u8>> {
    let mut rest = REGISTRIES_FULL;
    let wanted = format!("minecraft:{registry}");
    while let Some((len, tail)) = rest.split_first_chunk::<4>() {
        let len = u32::from_be_bytes(*len) as usize;
        let (body, tail) = tail.split_at_checked(len)?;
        if body.get(1..).is_some_and(|b| b.starts_with(wanted.as_bytes())) && usize::from(body[0]) == wanted.len() {
            let mut body = body.to_vec();
            nether_as_tall(&mut body);
            return Some(body);
        }
        rest = tail;
    }
    None
}

/// The nether is made 128 blocks tall from y 0, but this server keeps every
/// dimension in one shape (y -64 to 319 unless a pack goes further, air outside the nether's
/// layers) so chunks are handled alike. The client is told so: in the
/// `dimension_type` registry the nether's `min_y` and `height` are changed.
fn nether_as_tall(body: &mut [u8]) {
    for name in [&b"\x13minecraft:overworld\x01"[..], &b"\x19minecraft:overworld_caves\x01"[..], &b"\x14minecraft:the_nether\x01"[..], &b"\x11minecraft:the_end\x01"[..]] {
        let Some(start) = find(body, name) else { continue };
        for (key, value) in [(&b"min_y"[..], crate::world::low_y()), (&b"height"[..], crate::world::tall())] {
            let mut tag = vec![3u8, 0, key.len() as u8];
            tag.extend_from_slice(key);
            if let Some(at) = find(&body[start..], &tag) {
                let at = start + at + tag.len();
                body[at..at + 4].copy_from_slice(&value.to_be_bytes());
            }
        }
    }
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}

type Section<'a> = (&'a str, Vec<(usize, &'a str)>);

/// Splits `[header]`-delimited text into sections of `(line number, line)`.
fn sections<'a>(file: &'static str, text: &'a str) -> Result<Vec<Section<'a>>, DataError> {
    let mut out: Vec<Section<'a>> = Vec::new();
    for (i, line) in text.lines().enumerate() {
        let line_no = i + 1;
        if line.is_empty() {
            continue;
        }
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            out.push((name, Vec::new()));
        } else if let Some((_, lines)) = out.last_mut() {
            lines.push((line_no, line));
        } else {
            return Err(DataError::Parse {
                file,
                line: line_no,
                message: "content before first [section]".into(),
            });
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_data_loads() {
        let data = ConfigData::load().unwrap();
        assert_eq!(data.registry_count, 34);
        assert!(data.frames.len() > 50_000, "tags should make this large");
    }

    #[test]
    fn the_nether_is_sent_as_tall_as_the_overworld_in_the_same_order() {
        let body = full_registry_body("dimension_type").expect("dimension types");
        let (_, lines) = sections("registry_data.txt", REGISTRY_DATA).unwrap().into_iter().find(|(n, _)| *n == "dimension_type").unwrap();
        let mut at = 0;
        for (_, entry) in lines {
            let name = format!("minecraft:{entry}");
            let mut marker = vec![name.len() as u8];
            marker.extend_from_slice(name.as_bytes());
            marker.push(1);
            at += find(&body[at..], &marker).unwrap_or_else(|| panic!("{entry} out of order")) + marker.len();
        }
        for (name, logical) in [(&b"\x14minecraft:the_nether\x01"[..], 128), (&b"\x11minecraft:the_end\x01"[..], 256)] {
            let start = find(&body, name).unwrap();
            for (key, value) in [(&b"min_y"[..], -64i32), (&b"height"[..], 384), (&b"logical_height"[..], logical)] {
                let mut tag = vec![3u8, 0, key.len() as u8];
                tag.extend_from_slice(key);
                let p = start + find(&body[start..], &tag).unwrap() + tag.len();
                assert_eq!(i32::from_be_bytes(body[p..p + 4].try_into().unwrap()), value, "{key:?}");
            }
        }
    }

    #[test]
    fn finds_entry_ids() {
        assert!(registry_entry_id("dimension_type", "overworld").is_some());
        assert!(registry_entry_id("worldgen/biome", "plains").is_some());
        assert_eq!(registry_entry_id("worldgen/biome", "no_such_biome"), None);
        assert_eq!(registry_entry_id("no_such_registry", "x"), None);
    }

    #[test]
    fn small_input_encodes_exactly() {
        let data = ConfigData::build("[r]\na\nb\n", "[r]\nt 0 1\n", &Extras::default()).unwrap();
        // Registry Data frame: id 7, "minecraft:r", 2 entries without data.
        let mut expect = Vec::new();
        let mut body = Vec::new();
        body.write_string("minecraft:r");
        body.write_varint(2);
        body.write_string("minecraft:a");
        body.write_bool(false);
        body.write_string("minecraft:b");
        body.write_bool(false);
        encode_frame(&mut expect, REGISTRY_DATA_ID, &body).unwrap();
        // Update Tags frame.
        let mut body = Vec::new();
        body.write_varint(1);
        body.write_string("minecraft:r");
        body.write_varint(1);
        body.write_string("minecraft:t");
        body.write_varint(2);
        body.write_varint(0);
        body.write_varint(1);
        encode_frame(&mut expect, UPDATE_TAGS_ID, &body).unwrap();
        assert_eq!(data.frames, expect);
    }

    #[test]
    fn malformed_tag_ids_are_reported_with_a_line() {
        let err = ConfigData::build("", "[r]\nt x\n", &Extras::default()).err().unwrap();
        assert!(err.to_string().contains("tags.txt:2"), "{err}");
    }

    #[test]
    fn what_packs_add_comes_after_the_games_own_and_changes_take_its_place() {
        let world = std::env::temp_dir().join(format!("titan-extras-{}", std::process::id()));
        let data = world.join("datapacks/mine/data");
        let put = |path: &str, text: &str| {
            let at = data.join(path);
            std::fs::create_dir_all(at.parent().unwrap()).unwrap();
            std::fs::write(at, text).unwrap();
        };
        std::fs::create_dir_all(&data).unwrap();
        std::fs::write(world.join("datapacks/mine/pack.mcmeta"), "{}").unwrap();
        let enchantment = |most: i32| format!(r##"{{"description":"Zap","supported_items":"#mine:staves","exclusive_set":"#minecraft:exclusive_set/damage","weight":3,"max_level":{most},"min_cost":{{"base":5,"per_level_above_first":2}},"max_cost":{{"base":50,"per_level_above_first":0}},"anvil_cost":2,"slots":["mainhand"],"effects":{{"minecraft:damage":[{{"effect":{{"type":"minecraft:add","value":2.5}}}}]}}}}"##);
        put("mine/enchantment/zap.json", &enchantment(4));
        put("minecraft/enchantment/sharpness.json", &enchantment(9));
        put("mine/enchantment/broken.json", r#"{"weight":3}"#);
        put("mine/tags/item/staves.json", r#"{"values":["stick","minecraft:blaze_rod"]}"#);
        put("minecraft/tags/enchantment/treasure.json", r#"{"values":["mine:zap"]}"#);
        put("mine/dimension_type/low.json", r#"{"min_y":0,"height":64,"logical_height":64,"coordinate_scale":1,"ambient_light":0.5,"has_skylight":true,"has_ceiling":false}"#);
        put("mine/worldgen/biome/fog.json", r#"{"has_precipitation":false,"temperature":1.0,"downfall":0,"effects":{"water_color":"red"},"features":[["x"]]}"#);
        let extras = Extras::read(&world);
        std::fs::remove_dir_all(&world).unwrap();

        let list = extras.enchantment_list();
        let zap = list.iter().find(|e| e.name == "mine:zap").unwrap();
        let item = |n| crate::drops::item_named(n).unwrap();
        assert_eq!((list.len(), zap.max_level, zap.min_cost, &zap.supported), (2, 4, (5, 2), &vec![item("stick"), item("blaze_rod")]));
        assert!(zap.exclusive.iter().any(|n| n == "smite"));
        assert!(extras.enchantment_tags()["treasure"].iter().any(|n| n == "mine:zap") && extras.enchantment_tags()["treasure"].iter().any(|n| n == "mending"));

        // The lists as clients are sent them, bare and in full.
        let game = sections("registry_data.txt", REGISTRY_DATA).unwrap();
        let count = |registry: &str| game.iter().find(|(n, _)| *n == registry).unwrap().1.len() as i32;
        let whole = joined("enchantment", &full_registry_body("enchantment").unwrap(), &extras);
        let mut r = Reader::new(&whole);
        assert_eq!((r.read_string(64).unwrap().as_str(), r.read_varint().unwrap()), ("minecraft:enchantment", count("enchantment") + 1));
        let mut rest = &whole[whole.len() - r.remaining()..];
        let mut seen = Vec::new();
        while !rest.is_empty() {
            let mut r = Reader::new(rest);
            let name = r.read_string(64).unwrap();
            assert!(r.read_bool().unwrap());
            rest = &rest[rest.len() - r.remaining()..];
            let (tag, long) = crate::nbt::read_network(rest).unwrap();
            rest = &rest[long..];
            seen.push((name, tag.get("max_level").and_then(crate::nbt::Tag::as_int)));
        }
        assert_eq!(seen.last().unwrap(), &("mine:zap".to_owned(), Some(4)));
        assert!(seen.contains(&("minecraft:sharpness".to_owned(), Some(9))));
        let low = joined("dimension_type", &full_registry_body("dimension_type").unwrap(), &extras);
        let at = find(&low, b"mine:low").unwrap();
        let (tag, _) = crate::nbt::read_network(&low[at + 9..]).unwrap();
        assert_eq!((tag.get("min_y").and_then(crate::nbt::Tag::as_int), tag.get("height").and_then(crate::nbt::Tag::as_int)), (Some(-64), Some(384)));
        let built = ConfigData::build(REGISTRY_DATA, TAGS, &extras).unwrap();
        assert!(find(&built.frames, b"mine:zap").is_some() && find(&built.frames, b"mine:fog").is_some() && find(built.tags(), b"mine:staves").is_some());
        assert!(find(&built.frames, b"creature_spawn").is_none());
        // A biome's features are the server's business.
        assert!(find(&crate::extras::for_client("worldgen/biome", &serde_json::json!({ "features": [["x"]] })), b"features").is_none());
    }
}
