//! 1.16.2 (protocol 751) ↔ 1.16.1 (736) ↔ 1.16 (735).
//!
//! 1.16.2 is where the server began to tell the client about its worlds and biomes. What it
//! changed, and what 1.16 and 1.16.1 get here:
//! - The login lists every kind of world and biome, and names the player's world by its full
//!   description. 1.16.1 knows only its own three kinds of world and its own biomes: it is
//!   given those, and each biome in a chunk becomes the number 1.16.1 has for it (or for the
//!   biome most like it).
//! - A chunk's biomes are a counted list of short numbers; 1.16.1 takes 1024 full ones.
//! - Several block changes in one section are one packet per section; 1.16.1 takes them per
//!   chunk column, each with its full height.
//! - The piglin brute is new, as are a waterlogged lantern and chain. They are shown as a
//!   piglin, and as the lantern and chain without water.
//! - The recipe book remembers the blast furnace and smoker, and the client reports a recipe
//!   it has seen and a changed setting in two packets where 1.16.1 has one.
//! - Commands can take an angle; 1.16.1 is told it is a word.
//!
//! 1.16 and 1.16.1 differ in nothing but the number.

use super::data_1_16_1 as d;
use super::v1_16_4::{lookup, pack, same_name};
use super::v1_17_1::{item_with, merchant_offers, nbt_copy, set_equipment, string_copy, unpack, update_advancements, update_recipes, varint_copy};
use super::{Packet, State, TResult, Translator};
use crate::proto::buf::{DecodeError, Reader, Result, Writer};
use crate::proto::nbt::{self, Tag};
use crate::proto::version::Version;
use std::collections::HashMap;

// Clientbound play packets of 1.16.2 this step looks at.
const ADD_ENTITY: i32 = 0;
const ADD_MOB: i32 = 2;
const AWARD_STATS: i32 = 6;
const BLOCK_BREAK_ACK: i32 = 7;
const BLOCK_UPDATE: i32 = 11;
const CHAT: i32 = 14;
const COMMANDS: i32 = 16;
const CONTAINER_SET_CONTENT: i32 = 19;
const CONTAINER_SET_SLOT: i32 = 21;
const COOLDOWN: i32 = 22;
const LEVEL_CHUNK: i32 = 32;
const LEVEL_EVENT: i32 = 33;
const LEVEL_PARTICLES: i32 = 34;
const LOGIN: i32 = 36;
const MERCHANT_OFFERS: i32 = 38;
const RECIPE: i32 = 53;
const REMOVE_ENTITIES: i32 = 54;
const RESPAWN: i32 = 57;
const SECTION_BLOCKS_UPDATE: i32 = 59;
const SET_ENTITY_DATA: i32 = 68;
const SET_EQUIPMENT: i32 = 71;
const SOUND_ENTITY: i32 = 80;
const SOUND: i32 = 81;
const UPDATE_ADVANCEMENTS: i32 = 87;
const UPDATE_RECIPES: i32 = 90;
const UPDATE_TAGS: i32 = 91;
// 1.16.1's own numbers for the two packets that are built here.
const OLD_CHUNK_BLOCKS_UPDATE: i32 = 15;
const OLD_SET_TITLES: i32 = 79;

// Serverbound play packets of 1.16.1.
const CONTAINER_CLICK: i32 = 9;
const EDIT_BOOK: i32 = 12;
const RECIPE_BOOK_UPDATE: i32 = 30;
const SET_CREATIVE_MODE_SLOT: i32 = 39;
// 1.16.2's two packets in its place.
const RECIPE_BOOK_CHANGE_SETTINGS: i32 = 30;
const RECIPE_BOOK_SEEN_RECIPE: i32 = 31;

// 1.16.2 entity types this step treats specially.
const FALLING_BLOCK: i32 = 26;
const MINECARTS: std::ops::RangeInclusive<i32> = 45..=51;
const PIGLIN: i32 = 60;
const PIGLIN_BRUTE: i32 = 61;

// Particles that carry data (the same numbers in both).
const PARTICLE_BLOCK: i32 = 3;
const PARTICLE_DUST: i32 = 14;
const PARTICLE_FALLING_DUST: i32 = 23;
const PARTICLE_ITEM: i32 = 34;

const BLOCKS_PER_SECTION: usize = 4096;
const BIOMES: usize = 1024;
const DIRECT_BITS: u32 = 15;
const PLAINS: i32 = 1;

/// The biomes 1.16.1 has, by number.
const OLD_BIOMES: [(&str, i32); 79] = [
    ("ocean", 0),
    ("plains", 1),
    ("desert", 2),
    ("mountains", 3),
    ("forest", 4),
    ("taiga", 5),
    ("swamp", 6),
    ("river", 7),
    ("nether_wastes", 8),
    ("the_end", 9),
    ("frozen_ocean", 10),
    ("frozen_river", 11),
    ("snowy_tundra", 12),
    ("snowy_mountains", 13),
    ("mushroom_fields", 14),
    ("mushroom_field_shore", 15),
    ("beach", 16),
    ("desert_hills", 17),
    ("wooded_hills", 18),
    ("taiga_hills", 19),
    ("mountain_edge", 20),
    ("jungle", 21),
    ("jungle_hills", 22),
    ("jungle_edge", 23),
    ("deep_ocean", 24),
    ("stone_shore", 25),
    ("snowy_beach", 26),
    ("birch_forest", 27),
    ("birch_forest_hills", 28),
    ("dark_forest", 29),
    ("snowy_taiga", 30),
    ("snowy_taiga_hills", 31),
    ("giant_tree_taiga", 32),
    ("giant_tree_taiga_hills", 33),
    ("wooded_mountains", 34),
    ("savanna", 35),
    ("savanna_plateau", 36),
    ("badlands", 37),
    ("wooded_badlands_plateau", 38),
    ("badlands_plateau", 39),
    ("small_end_islands", 40),
    ("end_midlands", 41),
    ("end_highlands", 42),
    ("end_barrens", 43),
    ("warm_ocean", 44),
    ("lukewarm_ocean", 45),
    ("cold_ocean", 46),
    ("deep_warm_ocean", 47),
    ("deep_lukewarm_ocean", 48),
    ("deep_cold_ocean", 49),
    ("deep_frozen_ocean", 50),
    ("the_void", 127),
    ("sunflower_plains", 129),
    ("desert_lakes", 130),
    ("gravelly_mountains", 131),
    ("flower_forest", 132),
    ("taiga_mountains", 133),
    ("swamp_hills", 134),
    ("ice_spikes", 140),
    ("modified_jungle", 149),
    ("modified_jungle_edge", 151),
    ("tall_birch_forest", 155),
    ("tall_birch_hills", 156),
    ("dark_forest_hills", 157),
    ("snowy_taiga_mountains", 158),
    ("giant_spruce_taiga", 160),
    ("giant_spruce_taiga_hills", 161),
    ("modified_gravelly_mountains", 162),
    ("shattered_savanna", 163),
    ("shattered_savanna_plateau", 164),
    ("eroded_badlands", 165),
    ("modified_wooded_badlands_plateau", 166),
    ("modified_badlands_plateau", 167),
    ("bamboo_jungle", 168),
    ("bamboo_jungle_hills", 169),
    ("soul_sand_valley", 170),
    ("crimson_forest", 171),
    ("warped_forest", 172),
    ("basalt_deltas", 173),
];

/// Biomes added or renamed since, and the 1.16.1 biome most like each.
const LATER_BIOMES: [(&str, &str); 25] = [
    ("dripstone_caves", "mountains"),
    ("lush_caves", "mountains"),
    ("deep_dark", "mountains"),
    ("sulfur_caves", "mountains"),
    ("meadow", "plains"),
    ("grove", "snowy_mountains"),
    ("snowy_slopes", "snowy_mountains"),
    ("frozen_peaks", "snowy_mountains"),
    ("jagged_peaks", "mountains"),
    ("stony_peaks", "mountains"),
    ("windswept_hills", "mountains"),
    ("snowy_plains", "snowy_tundra"),
    ("sparse_jungle", "jungle_edge"),
    ("stony_shore", "stone_shore"),
    ("old_growth_pine_taiga", "giant_tree_taiga"),
    ("old_growth_spruce_taiga", "giant_spruce_taiga"),
    ("old_growth_birch_forest", "tall_birch_forest"),
    ("windswept_forest", "wooded_mountains"),
    ("windswept_gravelly_hills", "gravelly_mountains"),
    ("windswept_savanna", "shattered_savanna"),
    ("wooded_badlands", "wooded_badlands_plateau"),
    ("mangrove_swamp", "swamp"),
    ("cherry_grove", "flower_forest"),
    ("dappled_forest", "flower_forest"),
    ("pale_garden", "dark_forest"),
];

fn err(msg: impl Into<String>) -> DecodeError {
    DecodeError::Other(msg.into())
}

/// 1.16.1 item id for a 1.16.2 one.
pub fn item_id(id: i32) -> i32 {
    lookup(&d::ITEMS, id, 1)
}

/// 1.16.2 item id for a 1.16.1 one.
pub fn item_id_to_server(id: i32) -> i32 {
    lookup(&d::ITEMS_REVERSE, id, 1)
}

fn block_state(id: i32) -> i32 {
    lookup(&d::BLOCK_STATES, id, 0)
}

fn item(r: &mut Reader, w: &mut Writer) -> Result<()> {
    item_with(r, w, item_id)
}

/// The number 1.16.1 has for a biome, by the biome's name.
fn old_biome(name: &str) -> i32 {
    let name = name.trim_start_matches("minecraft:");
    let name = LATER_BIOMES.iter().find(|(later, _)| *later == name).map_or(name, |(_, old)| old);
    OLD_BIOMES.iter().find(|(old, _)| *old == name).map_or(PLAINS, |(_, id)| *id)
}

/// 1.16.1's three kinds of world; a world of any other kind is shown as the overworld.
fn old_dimension(dimension: &Tag, world: &str) -> &'static str {
    let known = |name: &str| ["minecraft:overworld", "minecraft:the_nether", "minecraft:the_end"].into_iter().find(|k| k.trim_start_matches("minecraft:") == name.trim_start_matches("minecraft:"));
    dimension.get("effects").and_then(Tag::as_str).and_then(known).or_else(|| known(world)).unwrap_or("minecraft:overworld")
}

/// The list of worlds 1.16.1 expects in the login, which is always the same.
fn old_dimensions() -> Tag {
    let entry = |name: &str, nether: bool, end: bool, ceiling: bool| {
        let flag = |on: bool| Tag::Byte(i8::from(on));
        let mut tag = Tag::compound();
        tag.insert("name", Tag::String(name.into()));
        tag.insert("piglin_safe", flag(nether));
        tag.insert("natural", flag(!nether && !end));
        tag.insert("ambient_light", Tag::Float(if nether { 0.1 } else { 0.0 }));
        tag.insert("infiniburn", Tag::String(if nether { "minecraft:infiniburn_nether" } else if end { "minecraft:infiniburn_end" } else { "minecraft:infiniburn_overworld" }.into()));
        tag.insert("respawn_anchor_works", flag(nether));
        tag.insert("has_skylight", flag(!nether && !end));
        tag.insert("bed_works", flag(!nether && !end));
        if nether || end {
            tag.insert("fixed_time", Tag::Long(if nether { 18000 } else { 6000 }));
        }
        tag.insert("has_raids", flag(!nether));
        tag.insert("logical_height", Tag::Int(if nether { 128 } else { 256 }));
        tag.insert("shrunk", flag(nether));
        tag.insert("ultrawarm", flag(nether));
        tag.insert("has_ceiling", flag(ceiling));
        tag
    };
    let mut tag = Tag::compound();
    tag.insert(
        "dimension",
        Tag::List(vec![
            entry("minecraft:overworld", false, false, false),
            entry("minecraft:overworld_caves", false, false, true),
            entry("minecraft:the_nether", true, false, true),
            entry("minecraft:the_end", false, true, false),
        ]),
    );
    tag
}

/// LOGIN. Returns the packet and, for each biome the server lists, 1.16.1's number for it.
fn login(p: &[u8]) -> Result<(Vec<u8>, HashMap<i32, i32>)> {
    let mut r = Reader::new(p);
    let mut w = Writer::with_capacity(p.len());
    w.i32(r.i32()?);
    // "hardcore" is a bit of the game mode
    let hardcore = r.bool()?;
    w.u8(r.u8()? | if hardcore { 8 } else { 0 });
    w.i8(r.i8()?);
    let worlds = varint_copy(&mut r, &mut w)?;
    for _ in 0..worlds.max(0) {
        string_copy(&mut r, &mut w)?;
    }
    let registries = nbt::read_named_optional(&mut r)?.ok_or_else(|| err("login has no registries"))?;
    let mut biomes = HashMap::new();
    let listed = registries.get("minecraft:worldgen/biome").and_then(|registry| registry.get("value")).and_then(Tag::as_list);
    for biome in listed.into_iter().flatten() {
        if let (Some(name), Some(id)) = (biome.get("name").and_then(Tag::as_str), biome.get("id").and_then(Tag::as_i32)) {
            biomes.insert(id, old_biome(name));
        }
    }
    nbt::write_named(&mut w, &old_dimensions());
    let dimension = nbt::read_named_optional(&mut r)?.ok_or_else(|| err("login has no dimension"))?;
    let world = r.string()?;
    w.string(old_dimension(&dimension, world)).string(world);
    w.raw(r.bytes(8)?); // seed
    w.u8(r.varint()?.clamp(0, 255) as u8); // most players
    w.raw(r.remaining());
    Ok((w.into_inner(), biomes))
}

fn respawn(p: &[u8]) -> Result<Vec<u8>> {
    let mut r = Reader::new(p);
    let dimension = nbt::read_named_optional(&mut r)?.ok_or_else(|| err("respawn has no dimension"))?;
    let world = r.string()?;
    let mut w = Writer::with_capacity(p.len());
    w.string(old_dimension(&dimension, world)).string(world).raw(r.remaining());
    Ok(w.into_inner())
}

/// One section of a chunk with its blocks under 1.16.1's numbers.
fn section(r: &mut Reader, w: &mut Writer) -> Result<()> {
    w.i16(r.i16()?);
    let bits = u32::from(r.u8()?);
    if bits == 0 || bits > 32 {
        return Err(err(format!("a section {bits} bits wide")));
    }
    if bits <= 8 {
        w.u8(bits as u8);
        let n = varint_copy(r, w)?;
        for _ in 0..n.max(0) {
            w.varint(block_state(r.varint()?));
        }
        w.long_array_raw(r.long_array_raw()?);
    } else {
        let states = unpack(&r.long_array()?, bits, BLOCKS_PER_SECTION);
        w.u8(DIRECT_BITS as u8);
        w.long_array(&pack(states.into_iter().map(|s| block_state(s as i32) as u32), DIRECT_BITS));
    }
    Ok(())
}

/// LEVEL_CHUNK.
fn level_chunk(p: &[u8], biomes: &HashMap<i32, i32>) -> Result<Vec<u8>> {
    let mut r = Reader::new(p);
    let mut w = Writer::with_capacity(p.len() + 3 * BIOMES);
    w.i32(r.i32()?).i32(r.i32()?);
    let full = r.bool()?;
    // "forget the light you had for this chunk": the light packet comes first
    w.bool(full).bool(true);
    let mask = varint_copy(&mut r, &mut w)?;
    nbt_copy(&mut r, &mut w)?; // height maps
    if full {
        let listed = r.list(|r| r.varint())?;
        for i in 0..BIOMES {
            let biome = listed.get(i).or(listed.last()).copied().unwrap_or(PLAINS);
            w.i32(biomes.get(&biome).copied().unwrap_or(PLAINS));
        }
    }
    let mut sr = Reader::new(r.byte_array()?);
    let mut sections = Writer::with_capacity(sr.len());
    for _ in 0..mask.count_ones() {
        section(&mut sr, &mut sections)?;
    }
    w.byte_array(&sections.buf);
    w.raw(r.remaining()); // block entities
    Ok(w.into_inner())
}

/// SECTION_BLOCKS_UPDATE → 1.16.1's packet for several blocks of one chunk column.
fn section_blocks_update(p: &[u8]) -> Result<Vec<u8>> {
    let mut r = Reader::new(p);
    let section = r.i64()?;
    r.bool()?; // whether to keep the light
    let (x, y, z) = ((section >> 42) as i32, (section << 44 >> 44) as i32, (section << 22 >> 42) as i32);
    let mut w = Writer::with_capacity(p.len() + 8);
    w.i32(x).i32(z);
    let n = varint_copy(&mut r, &mut w)?;
    for _ in 0..n.max(0) {
        let change = r.varlong()?;
        let (state, place) = ((change >> 12) as i32, change as u32 & 0xfff);
        // across and along in one byte, then the height in the whole column
        w.u8((place >> 8 & 0xf) as u8 * 16 + (place >> 4 & 0xf) as u8);
        w.u8((y * 16 + (place & 0xf) as i32) as u8);
        w.varint(block_state(state));
    }
    Ok(w.into_inner())
}

/// BLOCK_UPDATE and BLOCK_BREAK_ACK: a position, then the block's state.
fn block_update(p: &[u8]) -> Result<Vec<u8>> {
    let mut r = Reader::new(p);
    let mut w = Writer::with_capacity(p.len());
    w.i64(r.i64()?).varint(block_state(r.varint()?)).raw(r.remaining());
    Ok(w.into_inner())
}

fn level_event(p: &[u8]) -> Result<Vec<u8>> {
    let mut r = Reader::new(p);
    let mut w = Writer::with_capacity(p.len());
    let event = r.i32()?;
    w.i32(event).raw(r.bytes(8)?);
    let data = r.i32()?;
    w.i32(match event {
        1010 => item_id(data),
        2001 => block_state(data),
        _ => data,
    });
    w.raw(r.remaining());
    Ok(w.into_inner())
}

/// A particle's data (its number is the same in both versions).
fn particle(id: i32, r: &mut Reader, w: &mut Writer) -> Result<()> {
    match id {
        PARTICLE_BLOCK | PARTICLE_FALLING_DUST => {
            w.varint(block_state(r.varint()?));
        }
        PARTICLE_DUST => {
            w.raw(r.bytes(16)?);
        }
        PARTICLE_ITEM => item(r, w)?,
        _ => {}
    }
    Ok(())
}

fn level_particles(p: &[u8]) -> Result<Vec<u8>> {
    let mut r = Reader::new(p);
    let mut w = Writer::with_capacity(p.len());
    let id = r.i32()?;
    w.i32(id).raw(r.bytes(1 + 24 + 12 + 4 + 4)?); // far, position, spread, speed, count
    particle(id, &mut r, &mut w)?;
    Ok(w.into_inner())
}

/// SET_ENTITY_DATA for an entity of type `kind` (where this step has to know it).
fn entity_data(p: &[u8], kind: Option<i32>) -> Result<Vec<u8>> {
    let mut r = Reader::new(p);
    let mut w = Writer::with_capacity(p.len());
    varint_copy(&mut r, &mut w)?;
    loop {
        let index = r.u8()?;
        // 1.16.2 swapped two of a piglin's values: whether it is a baby and whether it is
        // safe from turning into a zombie
        let piglin = matches!(kind, Some(PIGLIN | PIGLIN_BRUTE));
        w.u8(match index {
            15 if piglin => 16,
            16 if piglin => 15,
            index => index,
        });
        if index == 0xff {
            break;
        }
        let ty = varint_copy(&mut r, &mut w)?;
        match ty {
            0 | 7 => {
                w.raw(r.bytes(1)?);
            }
            1 => {
                let v = r.varint()?;
                // the block a minecart shows
                w.varint(if index == 10 && kind.is_some_and(|k| MINECARTS.contains(&k)) { block_state(v) } else { v });
            }
            11 | 17 | 18 => {
                varint_copy(&mut r, &mut w)?;
            }
            2 => {
                w.raw(r.bytes(4)?);
            }
            3 | 4 => string_copy(&mut r, &mut w)?,
            5 => {
                let present = r.bool()?;
                w.bool(present);
                if present {
                    string_copy(&mut r, &mut w)?;
                }
            }
            6 => item(&mut r, &mut w)?,
            8 => {
                w.raw(r.bytes(12)?);
            }
            9 => {
                w.raw(r.bytes(8)?);
            }
            10 => {
                let present = r.bool()?;
                w.bool(present);
                if present {
                    w.raw(r.bytes(8)?);
                }
            }
            12 => {
                let present = r.bool()?;
                w.bool(present);
                if present {
                    w.raw(r.bytes(16)?);
                }
            }
            13 => {
                // a block state, or 0 for none
                let state = r.varint()?;
                w.varint(if state == 0 { 0 } else { block_state(state) });
            }
            14 => nbt_copy(&mut r, &mut w)?,
            15 => {
                let id = varint_copy(&mut r, &mut w)?;
                particle(id, &mut r, &mut w)?;
            }
            16 => {
                for _ in 0..3 {
                    varint_copy(&mut r, &mut w)?;
                }
            }
            other => return Err(err(format!("entity value of type {other}"))),
        }
    }
    Ok(w.into_inner())
}

/// ADD_ENTITY and ADD_MOB: (id, 1.16.2 type, packet). Both start with the id, a uuid and the
/// type; a falling block (never a mob) names its block further on.
fn add_entity(p: &[u8], mob: bool) -> Result<(i32, i32, Vec<u8>)> {
    let mut r = Reader::new(p);
    let mut w = Writer::with_capacity(p.len());
    let id = varint_copy(&mut r, &mut w)?;
    w.raw(r.bytes(16)?);
    let kind = r.varint()?;
    w.varint(lookup(&d::ENTITIES, kind, 0));
    if !mob && kind == FALLING_BLOCK {
        w.raw(r.bytes(24 + 2)?); // position, two angles
        w.i32(block_state(r.i32()?));
    }
    w.raw(r.remaining());
    Ok((id, kind, w.into_inner()))
}

fn container_set_content(p: &[u8]) -> Result<Vec<u8>> {
    let mut r = Reader::new(p);
    let mut w = Writer::with_capacity(p.len());
    w.u8(r.u8()?);
    let n = r.i16()?;
    w.i16(n);
    for _ in 0..n.max(0) {
        item(&mut r, &mut w)?;
    }
    Ok(w.into_inner())
}

fn container_set_slot(p: &[u8]) -> Result<Vec<u8>> {
    let mut r = Reader::new(p);
    let mut w = Writer::with_capacity(p.len());
    w.i8(r.i8()?).i16(r.i16()?);
    item(&mut r, &mut w)?;
    Ok(w.into_inner())
}

fn cooldown(p: &[u8]) -> Result<Vec<u8>> {
    let mut r = Reader::new(p);
    let mut w = Writer::with_capacity(p.len());
    w.varint(item_id(r.varint()?)).raw(r.remaining());
    Ok(w.into_inner())
}

fn sound(p: &[u8]) -> Result<Vec<u8>> {
    let mut r = Reader::new(p);
    let mut w = Writer::with_capacity(p.len());
    w.varint(lookup(&d::SOUNDS, r.varint()?, 0)).raw(r.remaining());
    Ok(w.into_inner())
}

/// AWARD_STATS: the counts kept per item and per mob name them by number.
fn award_stats(p: &[u8]) -> Result<Vec<u8>> {
    let mut r = Reader::new(p);
    let n = r.varint()?;
    let mut body = Writer::with_capacity(p.len());
    let mut kept = 0;
    for _ in 0..n.max(0) {
        let (category, id, value) = (r.varint()?, r.varint()?, r.varint()?);
        let old = match category {
            1..=5 => same_name(&d::ITEMS, &d::ITEMS_REVERSE, id),
            6 | 7 => same_name(&d::ENTITIES, &d::ENTITIES_REVERSE, id),
            _ => Some(id),
        };
        if let Some(old) = old {
            body.varint(category).varint(old).varint(value);
            kept += 1;
        }
    }
    let mut w = Writer::with_capacity(body.buf.len() + 5);
    w.varint(kept).raw(&body.buf);
    Ok(w.into_inner())
}

/// UPDATE_TAGS: four lists (blocks, items, fluids, entities); the items and entities have
/// other numbers in 1.16.1.
fn update_tags(p: &[u8]) -> Result<Vec<u8>> {
    let mut r = Reader::new(p);
    let mut w = Writer::with_capacity(p.len());
    for list in 0..4 {
        let tags = varint_copy(&mut r, &mut w)?;
        for _ in 0..tags.max(0) {
            string_copy(&mut r, &mut w)?;
            let n = r.varint()?;
            let mut ids = Vec::new();
            for _ in 0..n.max(0) {
                let id = r.varint()?;
                ids.extend(match list {
                    1 => same_name(&d::ITEMS, &d::ITEMS_REVERSE, id),
                    3 => same_name(&d::ENTITIES, &d::ENTITIES_REVERSE, id),
                    _ => Some(id),
                });
            }
            w.varint(ids.len() as i32);
            for id in ids {
                w.varint(id);
            }
        }
    }
    Ok(w.into_inner())
}

/// RECIPE (the recipe book's state): 1.16.1 has no blast furnace and smoker settings.
fn recipe(p: &[u8]) -> Result<Vec<u8>> {
    let mut r = Reader::new(p);
    let mut w = Writer::with_capacity(p.len());
    varint_copy(&mut r, &mut w)?;
    w.raw(r.bytes(4)?);
    r.bytes(4)?;
    w.raw(r.remaining());
    Ok(w.into_inner())
}

/// A number argument's limits: a flags byte, then the least and the most, each only when its
/// flag is set.
fn number_range(r: &mut Reader, w: &mut Writer, size: usize) -> Result<()> {
    let present = r.u8()?;
    w.u8(present);
    w.raw(r.bytes(size * usize::from(present & 1) + size * usize::from((present >> 1) & 1))?);
    Ok(())
}

/// COMMANDS: an angle, which 1.16.1 does not know, is typed as one word.
fn commands(p: &[u8]) -> Result<Vec<u8>> {
    let mut r = Reader::new(p);
    let mut w = Writer::with_capacity(p.len() + 16);
    let nodes = varint_copy(&mut r, &mut w)?;
    for _ in 0..nodes.max(0) {
        let flags = r.u8()?;
        w.u8(flags);
        let children = varint_copy(&mut r, &mut w)?;
        for _ in 0..children.max(0) {
            varint_copy(&mut r, &mut w)?;
        }
        if flags & 0x08 != 0 {
            varint_copy(&mut r, &mut w)?; // redirect
        }
        let node = flags & 0x03;
        if node == 1 || node == 2 {
            string_copy(&mut r, &mut w)?; // name
        }
        if node == 2 {
            let parser = r.string()?;
            match parser.trim_start_matches("minecraft:") {
                "angle" => {
                    w.string("brigadier:string").varint(0);
                }
                name => {
                    w.string(parser);
                    match name {
                        "brigadier:float" | "brigadier:integer" => number_range(&mut r, &mut w, 4)?,
                        "brigadier:double" | "brigadier:long" => number_range(&mut r, &mut w, 8)?,
                        "brigadier:string" => {
                            varint_copy(&mut r, &mut w)?;
                        }
                        "entity" | "score_holder" => {
                            w.u8(r.u8()?);
                        }
                        "range" => {
                            w.bool(r.bool()?);
                        }
                        _ => {}
                    }
                }
            }
        }
        if flags & 0x10 != 0 {
            string_copy(&mut r, &mut w)?; // suggestions
        }
    }
    varint_copy(&mut r, &mut w)?; // root
    Ok(w.into_inner())
}

/// CHAT shown above the hotbar. 1.16.1 draws such a message wrongly; it does it right when
/// asked the way a title is. `None` for chat of any other kind.
fn action_bar(p: &[u8]) -> Result<Option<Vec<u8>>> {
    let mut r = Reader::new(p);
    let message = r.string()?;
    if r.i8()? != 2 {
        return Ok(None);
    }
    let mut w = Writer::with_capacity(p.len());
    w.varint(2).string(message);
    Ok(Some(w.into_inner()))
}

/// An item in front, with the number 1.16.2 has for it.
fn item_first(p: &[u8], skip: usize) -> Result<Vec<u8>> {
    let mut r = Reader::new(p);
    let mut w = Writer::with_capacity(p.len());
    w.raw(r.bytes(skip)?);
    item_with(&mut r, &mut w, item_id_to_server)?;
    w.raw(r.remaining());
    Ok(w.into_inner())
}

/// CONTAINER_CLICK: window, slot, button, transaction, mode, then the item clicked.
fn container_click(p: &[u8]) -> Result<Vec<u8>> {
    let mut r = Reader::new(p);
    let mut w = Writer::with_capacity(p.len());
    w.raw(r.bytes(1 + 2 + 1 + 2)?);
    varint_copy(&mut r, &mut w)?;
    item_with(&mut r, &mut w, item_id_to_server)?;
    Ok(w.into_inner())
}

/// 1.16.2 → 1.16.1.
#[derive(Default)]
pub struct V1_16_2To1_16_1 {
    /// 1.16.1's number for each biome the server listed at login.
    biomes: HashMap<i32, i32>,
    /// The 1.16.2 type of each entity whose values differ in 1.16.1.
    kinds: HashMap<i32, i32>,
}

impl V1_16_2To1_16_1 {
    pub fn new() -> Self {
        Self::default()
    }

    fn remember(&mut self, id: i32, kind: i32) {
        if matches!(kind, PIGLIN | PIGLIN_BRUTE) || MINECARTS.contains(&kind) {
            self.kinds.insert(id, kind);
        } else {
            self.kinds.remove(&id);
        }
    }

    fn play_clientbound(&mut self, pkt: &mut Packet, out: &mut Vec<Packet>) -> TResult {
        let p = &pkt.payload[..];
        let e = |e: DecodeError| format!("clientbound 0x{:02x}: {e}", pkt.id);
        // 1.16.1 has its several-blocks packet further up the list
        let id = match pkt.id {
            SECTION_BLOCKS_UPDATE => OLD_CHUNK_BLOCKS_UPDATE,
            id if (OLD_CHUNK_BLOCKS_UPDATE..SECTION_BLOCKS_UPDATE).contains(&id) => id + 1,
            id => id,
        };
        let payload = match pkt.id {
            LEVEL_CHUNK => level_chunk(p, &self.biomes).map_err(e)?,
            SECTION_BLOCKS_UPDATE => section_blocks_update(p).map_err(e)?,
            BLOCK_UPDATE | BLOCK_BREAK_ACK => block_update(p).map_err(e)?,
            LEVEL_EVENT => level_event(p).map_err(e)?,
            LEVEL_PARTICLES => level_particles(p).map_err(e)?,
            LOGIN => {
                let (payload, biomes) = login(p).map_err(e)?;
                self.biomes = biomes;
                self.kinds.clear();
                payload
            }
            RESPAWN => {
                self.kinds.clear();
                respawn(p).map_err(e)?
            }
            ADD_ENTITY | ADD_MOB => {
                let (entity, kind, payload) = add_entity(p, pkt.id == ADD_MOB).map_err(e)?;
                self.remember(entity, kind);
                payload
            }
            REMOVE_ENTITIES => {
                let mut r = Reader::new(p);
                for entity in r.list(|r| r.varint()).map_err(e)? {
                    self.kinds.remove(&entity);
                }
                std::mem::take(&mut pkt.payload)
            }
            SET_ENTITY_DATA => {
                let entity = Reader::new(p).varint().map_err(e)?;
                entity_data(p, self.kinds.get(&entity).copied()).map_err(e)?
            }
            SET_EQUIPMENT => set_equipment(p, item_id).map_err(e)?,
            CONTAINER_SET_CONTENT => container_set_content(p).map_err(e)?,
            CONTAINER_SET_SLOT => container_set_slot(p).map_err(e)?,
            COOLDOWN => cooldown(p).map_err(e)?,
            MERCHANT_OFFERS => merchant_offers(p, item_id).map_err(e)?,
            UPDATE_ADVANCEMENTS => update_advancements(p, item_id).map_err(e)?,
            UPDATE_RECIPES => super::memo::cached(11616, p, || update_recipes(p, item_id)).map_err(e)?,
            UPDATE_TAGS => update_tags(p).map_err(e)?,
            AWARD_STATS => award_stats(p).map_err(e)?,
            SOUND | SOUND_ENTITY => sound(p).map_err(e)?,
            RECIPE => recipe(p).map_err(e)?,
            COMMANDS => commands(p).map_err(e)?,
            CHAT => {
                if let Some(title) = action_bar(p).map_err(e)? {
                    out.push(Packet::new(OLD_SET_TITLES, title));
                    return Ok(());
                }
                std::mem::take(&mut pkt.payload)
            }
            _ => std::mem::take(&mut pkt.payload),
        };
        out.push(Packet::new(id, payload));
        Ok(())
    }

    fn play_serverbound(&mut self, pkt: &mut Packet, out: &mut Vec<Packet>) -> TResult {
        let p = &pkt.payload[..];
        let e = |e: DecodeError| format!("serverbound 0x{:02x}: {e}", pkt.id);
        let payload = match pkt.id {
            RECIPE_BOOK_UPDATE => {
                let mut r = Reader::new(p);
                if r.varint().map_err(e)? == 0 {
                    // a recipe the player has looked at
                    out.push(Packet::new(RECIPE_BOOK_SEEN_RECIPE, r.remaining().to_vec()));
                } else {
                    // "open" and "show only what I can make", for each kind of book in turn
                    for (book, setting) in r.remaining().chunks_exact(2).take(4).enumerate() {
                        out.push(Packet::new(RECIPE_BOOK_CHANGE_SETTINGS, vec![book as u8, setting[0], setting[1]]));
                    }
                }
                return Ok(());
            }
            CONTAINER_CLICK => container_click(p).map_err(e)?,
            EDIT_BOOK => item_first(p, 0).map_err(e)?,
            SET_CREATIVE_MODE_SLOT => item_first(p, 2).map_err(e)?,
            _ => std::mem::take(&mut pkt.payload),
        };
        // 1.16.2's second recipe book packet moved everything after it down by one
        let id = if pkt.id > RECIPE_BOOK_UPDATE { pkt.id + 1 } else { pkt.id };
        out.push(Packet::new(id, payload));
        Ok(())
    }
}

impl Translator for V1_16_2To1_16_1 {
    fn from(&self) -> Version {
        Version { protocol: 751 }
    }
    fn to(&self) -> Version {
        Version { protocol: 736 }
    }
    fn clientbound(&mut self, state: State, pkt: &mut Packet, out: &mut Vec<Packet>) -> TResult {
        match state {
            State::Play => self.play_clientbound(pkt, out),
            // neither version has a configuration phase: a newer step stands in for it
            State::Configuration => {
                out.push(Packet::new(pkt.id, std::mem::take(&mut pkt.payload)));
                Ok(())
            }
        }
    }
    fn serverbound(&mut self, state: State, pkt: &mut Packet, out: &mut Vec<Packet>) -> TResult {
        match state {
            State::Play => self.play_serverbound(pkt, out),
            State::Configuration => {
                out.push(Packet::new(pkt.id, std::mem::take(&mut pkt.payload)));
                Ok(())
            }
        }
    }
}

/// 1.16.1 → 1.16: nothing differs but the number.
#[derive(Default)]
pub struct V1_16_1To1_16;

impl V1_16_1To1_16 {
    pub fn new() -> Self {
        Self
    }
}

impl Translator for V1_16_1To1_16 {
    fn from(&self) -> Version {
        Version { protocol: 736 }
    }
    fn to(&self) -> Version {
        Version { protocol: 735 }
    }
    fn clientbound(&mut self, _: State, pkt: &mut Packet, out: &mut Vec<Packet>) -> TResult {
        out.push(Packet::new(pkt.id, std::mem::take(&mut pkt.payload)));
        Ok(())
    }
    fn serverbound(&mut self, _: State, pkt: &mut Packet, out: &mut Vec<Packet>) -> TResult {
        out.push(Packet::new(pkt.id, std::mem::take(&mut pkt.payload)));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stack(w: &mut Writer, id: i32) {
        w.bool(true).varint(id).i8(1).u8(0); // no data
    }

    fn id_of(names: &[&str], name: &str) -> i32 {
        names.iter().position(|n| *n == name).unwrap() as i32
    }

    fn clientbound(step: &mut V1_16_2To1_16_1, id: i32, payload: Vec<u8>) -> Vec<Packet> {
        let mut out = Vec::new();
        step.clientbound(State::Play, &mut Packet::new(id, payload), &mut out).unwrap();
        out
    }

    fn serverbound(step: &mut V1_16_2To1_16_1, id: i32, payload: Vec<u8>) -> Vec<Packet> {
        let mut out = Vec::new();
        step.serverbound(State::Play, &mut Packet::new(id, payload), &mut out).unwrap();
        out
    }

    /// A waterlogged lantern, which 1.16.1 shows as the lantern without water.
    fn lanterns() -> (i32, i32) {
        let new = id_of(&d::NEW_BLOCK_NAMES, "lantern");
        assert_eq!(new, id_of(&d::OLD_BLOCK_NAMES, "lantern"));
        // the first state the two versions do not share
        let state = (0..d::BLOCK_STATES.len() as i32).find(|s| block_state(*s) != *s).unwrap();
        (state, block_state(state))
    }

    #[test]
    fn packets_keep_their_meaning_under_1_16_1s_numbers() {
        let mut step = V1_16_2To1_16_1::new();
        assert_eq!(clientbound(&mut step, 13, vec![1])[0].id, 13);
        assert_eq!(clientbound(&mut step, 15, vec![1])[0].id, 16); // command suggestions
        assert_eq!(clientbound(&mut step, 31, vec![1])[0].id, 32); // keep alive
        assert_eq!(clientbound(&mut step, 58, vec![1])[0].id, 59);
        assert_eq!(clientbound(&mut step, 60, vec![1])[0].id, 60);
        assert_eq!(clientbound(&mut step, 79, vec![1])[0].id, 79); // title
        // serverbound: what follows the recipe book packet is one further on in 1.16.2
        assert_eq!(serverbound(&mut step, 16, vec![1])[0].id, 16); // keep alive
        assert_eq!(serverbound(&mut step, 31, vec![1])[0].id, 32);
        assert_eq!(serverbound(&mut step, 46, vec![1])[0].id, 47);
    }

    #[test]
    fn biomes_get_the_numbers_1_16_1_has() {
        assert_eq!((old_biome("minecraft:plains"), old_biome("desert"), old_biome("minecraft:warped_forest")), (1, 2, 172));
        // renamed and added since
        assert_eq!((old_biome("minecraft:windswept_hills"), old_biome("minecraft:cherry_grove"), old_biome("minecraft:deep_dark")), (3, 132, 3));
        assert_eq!(old_biome("somebody:custom"), PLAINS);
        for (later, old) in LATER_BIOMES {
            assert!(OLD_BIOMES.iter().any(|(name, _)| *name == old), "{later} stands in as {old}, which 1.16.1 lacks");
        }
    }

    fn login_packet() -> Vec<u8> {
        let biome = |name: &str, id: i32| {
            let mut tag = Tag::compound();
            tag.insert("name", Tag::String(name.into()));
            tag.insert("id", Tag::Int(id));
            tag
        };
        let mut registries = Tag::compound();
        let mut biomes = Tag::compound();
        biomes.insert("value", Tag::List(vec![biome("minecraft:meadow", 0), biome("minecraft:desert", 1), biome("minecraft:the_void", 7)]));
        registries.insert("minecraft:worldgen/biome", biomes);
        let mut dimension = Tag::compound();
        dimension.insert("effects", Tag::String("minecraft:the_nether".into()));
        let mut w = Writer::new();
        w.i32(9).bool(true).u8(1).i8(-1).varint(1).string("minecraft:hell");
        nbt::write_named(&mut w, &registries);
        nbt::write_named(&mut w, &dimension);
        w.string("minecraft:hell").i64(77).varint(500).raw(&[10, 0, 1, 0, 0]);
        w.into_inner()
    }

    #[test]
    fn the_login_names_one_of_1_16_1s_worlds() {
        let (out, biomes) = login(&login_packet()).unwrap();
        assert_eq!((biomes[&0], biomes[&1], biomes[&7]), (1, 2, 127));
        let mut r = Reader::new(&out);
        // hardcore is part of the game mode
        assert_eq!((r.i32().unwrap(), r.u8().unwrap(), r.i8().unwrap()), (9, 1 | 8, -1));
        assert_eq!(r.list(|r| r.string().map(str::to_owned)).unwrap(), ["minecraft:hell"]);
        let worlds = nbt::read_named_optional(&mut r).unwrap().unwrap();
        let names: Vec<_> = worlds.get("dimension").unwrap().as_list().unwrap().iter().map(|w| w.get("name").unwrap().as_str().unwrap().to_owned()).collect();
        assert_eq!(names, ["minecraft:overworld", "minecraft:overworld_caves", "minecraft:the_nether", "minecraft:the_end"]);
        // a world that looks like the nether is the nether to 1.16.1
        assert_eq!((r.string().unwrap(), r.string().unwrap()), ("minecraft:the_nether", "minecraft:hell"));
        assert_eq!((r.i64().unwrap(), r.u8().unwrap()), (77, 255));
        assert_eq!(r.remaining(), [10, 0, 1, 0, 0]);
        // without a look, the world's own name decides; anything else is the overworld
        assert_eq!(old_dimension(&Tag::compound(), "minecraft:the_end"), "minecraft:the_end");
        assert_eq!(old_dimension(&Tag::compound(), "my:mine"), "minecraft:overworld");
        // a respawn
        let mut dimension = Tag::compound();
        dimension.insert("effects", Tag::String("minecraft:the_end".into()));
        let mut w = Writer::new();
        nbt::write_named(&mut w, &dimension);
        w.string("minecraft:sky").raw(&[1, 2, 3]);
        let mut want = Writer::new();
        want.string("minecraft:the_end").string("minecraft:sky").raw(&[1, 2, 3]);
        assert_eq!(respawn(&w.buf).unwrap(), want.buf);
        for cut in 0..login_packet().len() - 5 {
            assert!(login(&login_packet()[..cut]).is_err(), "{cut}");
        }
    }

    #[test]
    fn a_chunk_gets_1024_full_biome_numbers() {
        let (lantern, old_lantern) = lanterns();
        let mut w = Writer::new();
        w.i32(3).i32(-2).bool(true).varint(0b101).u8(0);
        w.varint(1024);
        for i in 0..1024 {
            w.varint(i % 3); // 0 and 1 are listed at login, 2 is not
        }
        let mut sections = Writer::new();
        sections.i16(7).u8(4).varint(2).varint(1).varint(lantern);
        sections.long_array(&pack((0..4096u32).map(|i| i % 2), 4));
        sections.i16(8).u8(15);
        sections.long_array(&pack((0..4096u32).map(|i| if i == 5 { lantern as u32 } else { 1 }), 15));
        w.byte_array(&sections.buf).varint(0);
        let (_, biomes) = login(&login_packet()).unwrap();
        let out = level_chunk(&w.buf, &biomes).unwrap();
        let mut r = Reader::new(&out);
        assert_eq!((r.i32().unwrap(), r.i32().unwrap(), r.bool().unwrap(), r.bool().unwrap(), r.varint().unwrap(), r.u8().unwrap()), (3, -2, true, true, 0b101, 0));
        assert_eq!([r.i32().unwrap(), r.i32().unwrap(), r.i32().unwrap(), r.i32().unwrap()], [1, 2, 1, 1]);
        r.bytes(1020 * 4).unwrap();
        let mut sections = Reader::new(r.byte_array().unwrap());
        assert_eq!((sections.i16().unwrap(), sections.u8().unwrap()), (7, 4));
        assert_eq!(sections.list(|r| r.varint()).unwrap(), [1, old_lantern]);
        sections.long_array().unwrap();
        assert_eq!((sections.i16().unwrap(), sections.u8().unwrap()), (8, 15));
        let states = unpack(&sections.long_array().unwrap(), 15, 4096);
        assert_eq!((states[4], states[5]), (1, old_lantern as u32));
        assert!(sections.is_empty());
        assert_eq!(r.remaining(), [0]);
        // a chunk that is not whole has no biomes
        let mut part = Writer::new();
        part.i32(0).i32(0).bool(false).varint(0).u8(0).byte_array(&[]).varint(0);
        assert_eq!(level_chunk(&part.buf, &biomes).unwrap(), [0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0]);
    }

    #[test]
    fn several_block_changes_are_sent_per_chunk_column() {
        let mut step = V1_16_2To1_16_1::new();
        let (lantern, old_lantern) = lanterns();
        let mut w = Writer::new();
        // section x 5, z -7, y 3; the block at x 1, z 2, y 4 of it
        w.i64(5 << 42 | (-7i64 & 0x3f_ffff) << 20 | 3).bool(true).varint(2);
        w.varlong(i64::from(lantern) << 12 | 0x124).varlong(1 << 12 | 0xfff);
        let out = clientbound(&mut step, SECTION_BLOCKS_UPDATE, w.into_inner());
        let mut want = Writer::new();
        want.i32(5).i32(-7).varint(2).u8(0x12).u8(3 * 16 + 4).varint(old_lantern).u8(0xff).u8(3 * 16 + 15).varint(1);
        assert_eq!((out[0].id, &out[0].payload), (OLD_CHUNK_BLOCKS_UPDATE, &want.buf));
        // one block
        let mut w = Writer::new();
        w.i64(99).varint(lantern);
        let mut want = Writer::new();
        want.i64(99).varint(old_lantern);
        assert_eq!(clientbound(&mut step, BLOCK_UPDATE, w.into_inner())[0].payload, want.buf);
    }

    #[test]
    fn a_piglin_brute_is_a_piglin() {
        let mut step = V1_16_2To1_16_1::new();
        let mob = |id: i32, kind: i32| {
            let mut w = Writer::new();
            w.varint(id).uuid(1).varint(kind).raw(&[0; 33]);
            w.into_inner()
        };
        let out = clientbound(&mut step, ADD_MOB, mob(40, PIGLIN_BRUTE));
        assert_eq!((out[0].id, out[0].payload[17]), (2, 60));
        // every later mob is one down the list
        assert_eq!(clientbound(&mut step, ADD_MOB, mob(41, 105))[0].payload[17], 104);
        // its two swapped values
        let values = vec![40, 15, 7, 1, 16, 7, 0, 17, 7, 1, 0xff];
        assert_eq!(clientbound(&mut step, SET_ENTITY_DATA, values.clone())[0].payload, [40, 16, 7, 1, 15, 7, 0, 17, 7, 1, 0xff]);
        // not for anything else, nor once the piglin is gone
        let other = vec![41, 15, 7, 1, 0xff];
        assert_eq!(clientbound(&mut step, SET_ENTITY_DATA, other.clone())[0].payload, other);
        clientbound(&mut step, REMOVE_ENTITIES, vec![2, 40, 41]);
        assert_eq!(clientbound(&mut step, SET_ENTITY_DATA, values.clone())[0].payload, values);
        // a falling block names its block, and an item its 1.16.1 number
        let (lantern, old_lantern) = lanterns();
        let mut w = Writer::new();
        w.varint(50).uuid(1).varint(FALLING_BLOCK).raw(&[0; 26]).i32(lantern).raw(&[0; 6]);
        let out = clientbound(&mut step, ADD_ENTITY, w.into_inner());
        assert_eq!(out[0].payload[44..48], old_lantern.to_be_bytes());
        let egg = id_of(&d::NEW_ITEM_NAMES, "piglin_brute_spawn_egg");
        let (mut new, mut old) = (vec![60, 7, 6], vec![60, 7, 6]);
        let mut w = Writer::new();
        stack(&mut w, egg);
        new.extend(&w.buf);
        new.push(0xff);
        let mut w = Writer::new();
        stack(&mut w, id_of(&d::OLD_ITEM_NAMES, "piglin_spawn_egg"));
        old.extend(&w.buf);
        old.push(0xff);
        assert_eq!(clientbound(&mut step, SET_ENTITY_DATA, new)[0].payload, old);
        assert!(entity_data(&[1, 3, 99], None).is_err());
    }

    #[test]
    fn lists_leave_out_what_1_16_1_lacks() {
        let brute = PIGLIN_BRUTE;
        let egg = id_of(&d::NEW_ITEM_NAMES, "piglin_brute_spawn_egg");
        let diamond = id_of(&d::NEW_ITEM_NAMES, "diamond");
        let tag = |w: &mut Writer, ids: &[i32]| {
            w.varint(1).string("minecraft:t").varint(ids.len() as i32);
            for id in ids {
                w.varint(*id);
            }
        };
        let (mut new, mut old) = (Writer::new(), Writer::new());
        tag(&mut new, &[3, 700]);
        tag(&mut new, &[diamond, egg]);
        new.varint(0);
        tag(&mut new, &[59, brute, 105]);
        tag(&mut old, &[3, 700]);
        tag(&mut old, &[item_id(diamond)]);
        old.varint(0);
        tag(&mut old, &[59, 104]);
        assert_eq!(update_tags(&new.buf).unwrap(), old.buf);
        // statistics: killed a brute, used a diamond, jumped
        let mut w = Writer::new();
        w.varint(3).varint(6).varint(brute).varint(1).varint(2).varint(diamond).varint(4).varint(8).varint(20).varint(9);
        let mut want = Writer::new();
        want.varint(2).varint(2).varint(item_id(diamond)).varint(4).varint(8).varint(20).varint(9);
        assert_eq!(award_stats(&w.buf).unwrap(), want.buf);
        assert_eq!(item_id_to_server(item_id(diamond)), diamond);
        assert_eq!(d::OLD_ITEM_NAMES[item_id(diamond) as usize], "diamond");
    }

    #[test]
    fn small_layout_changes() {
        let mut step = V1_16_2To1_16_1::new();
        // the recipe book's eight settings are four
        assert_eq!(recipe(&[0, 1, 0, 1, 0, 1, 1, 1, 1, 0, 0]).unwrap(), [0, 1, 0, 1, 0, 0, 0]);
        // an angle argument is a word; the others keep their settings
        let mut w = Writer::new();
        w.varint(3);
        w.u8(0).varint(2).varint(1).varint(2); // root
        w.u8(2 | 0x04).varint(0).string("facing").string("minecraft:angle");
        w.u8(2 | 0x10).varint(0).string("count").string("brigadier:integer").u8(1).i32(4).string("minecraft:ask_server");
        w.varint(0);
        let mut want = Writer::new();
        want.varint(3);
        want.u8(0).varint(2).varint(1).varint(2);
        want.u8(2 | 0x04).varint(0).string("facing").string("brigadier:string").varint(0);
        want.u8(2 | 0x10).varint(0).string("count").string("brigadier:integer").u8(1).i32(4).string("minecraft:ask_server");
        want.varint(0);
        assert_eq!(commands(&w.buf).unwrap(), want.buf);
        // a message above the hotbar is asked for as a title
        let chat = |position: i8| {
            let mut w = Writer::new();
            w.string("\"hi\"").i8(position).uuid(0);
            w.into_inner()
        };
        let out = clientbound(&mut step, CHAT, chat(2));
        assert_eq!((out[0].id, &out[0].payload[..]), (OLD_SET_TITLES, &b"\x02\x04\"hi\""[..]));
        let out = clientbound(&mut step, CHAT, chat(1));
        assert_eq!((out[0].id, &out[0].payload), (14, &chat(1)));
        // sounds: a brute sounds like a piglin
        let brute = id_of(&d::NEW_SOUND_NAMES, "entity.piglin_brute.hurt");
        let mut w = Writer::new();
        w.varint(brute).u8(7);
        let mut want = Writer::new();
        want.varint(id_of(&d::OLD_SOUND_NAMES, "entity.piglin.hurt")).u8(7);
        assert_eq!(sound(&w.buf).unwrap(), want.buf);
    }

    #[test]
    fn what_the_client_sends() {
        let mut step = V1_16_2To1_16_1::new();
        // a recipe looked at
        let mut w = Writer::new();
        w.varint(0).string("minecraft:stick");
        let out = serverbound(&mut step, RECIPE_BOOK_UPDATE, w.into_inner());
        assert_eq!((out.len(), out[0].id, &out[0].payload[..]), (1, RECIPE_BOOK_SEEN_RECIPE, &b"\x0fminecraft:stick"[..]));
        // the book's settings: one packet for each kind of book
        let out = serverbound(&mut step, RECIPE_BOOK_UPDATE, vec![1, 1, 0, 0, 1, 1, 1, 0, 0]);
        let sent: Vec<_> = out.iter().map(|p| (p.id, p.payload.clone())).collect();
        assert_eq!(sent, [(30, vec![0, 1, 0]), (30, vec![1, 0, 1]), (30, vec![2, 1, 1]), (30, vec![3, 0, 0])]);
        // items go back under 1.16.2's numbers
        let diamond = id_of(&d::NEW_ITEM_NAMES, "diamond");
        let (mut old, mut new) = (Writer::new(), Writer::new());
        old.u8(2).i16(5).i8(0).i16(77).varint(0);
        stack(&mut old, item_id(diamond));
        new.u8(2).i16(5).i8(0).i16(77).varint(0);
        stack(&mut new, diamond);
        let out = serverbound(&mut step, CONTAINER_CLICK, old.into_inner());
        assert_eq!((out[0].id, &out[0].payload), (9, &new.buf));
        let (mut old, mut new) = (Writer::new(), Writer::new());
        old.i16(36);
        stack(&mut old, item_id(diamond));
        new.i16(36);
        stack(&mut new, diamond);
        let out = serverbound(&mut step, SET_CREATIVE_MODE_SLOT, old.into_inner());
        assert_eq!((out[0].id, &out[0].payload), (40, &new.buf));
        assert!(step.serverbound(State::Play, &mut Packet::new(CONTAINER_CLICK, vec![1]), &mut Vec::new()).is_err());
    }
}
