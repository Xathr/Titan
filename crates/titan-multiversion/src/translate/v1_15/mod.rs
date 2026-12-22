//! 1.16 (protocol 735) ↔ 1.15, 1.15.1 and 1.15.2 (573, 575, 578).
//!
//! 1.16 is the Nether update. What it changed, and what 1.15 gets here:
//! - The login and respawn name worlds and their kinds; 1.15 knows a world by number
//!   (-1 the Nether, 0 the overworld, 1 the End) and is told the level type ("flat" or not).
//! - Block states, items, entities, particles and sounds are numbered afresh; the Nether's new
//!   blocks show as the nearest older ones (crimson wood as acacia, basalt as terracotta and so
//!   on), its new biomes as the Nether, and its new creatures as cows, zombie pigmen and magma cubes.
//! - Blocks are packed in chunks without a value ever crossing two longs; 1.15 packs them end to
//!   end (and so do the height maps). The chunk has no "forget the old light" flag, the light
//!   packet no "trust the edges" one.
//! - Chat carries its sender, colours may be any colour, and a hover shows its "contents";
//!   1.15 is sent the nearest of its sixteen colours and the hover's "value".
//! - Equipment comes several pieces to a packet; 1.15 takes one piece each.
//! - Attributes are named like "minecraft:generic.max_health"; 1.15 says "generic.maxHealth".
//! - Lightning is an ordinary entity; 1.15 is told of it as a "global" one.
//! - The smithing table's screen and recipes are new: the screen is shown as an anvil's (the
//!   same three slots) and its recipes are left out. Commands may take a UUID, typed as a word.
//! - Arrows lost their owner's UUID and the fishing bobber gained "biting", which moves or drops
//!   their entity data; a wolf's anger became a time instead of a flag.
//! - The client tells the server whether it was sneaking when it used an entity, and its
//!   abilities packet carries only whether it flies.
//!
//! 1.15, 1.15.1 and 1.15.2 differ only in their numbers.

use super::data_1_15 as d;
use super::v1_16_4::{lookup, same_name};
use super::v1_17_1::{item_with, merchant_offers, nbt_copy, string_copy, unpack, update_advancements, varint_copy};
use super::{Packet, State, TResult, Translator};
use crate::proto::buf::{DecodeError, Reader, Result, Writer};
use crate::proto::nbt::{self, Tag};
use crate::proto::version::Version;
use std::collections::HashMap;

// Clientbound play packets of 1.16 this step looks at.
const ADD_ENTITY: i32 = 0;
const ADD_MOB: i32 = 2;
const AWARD_STATS: i32 = 6;
const BLOCK_BREAK_ACK: i32 = 7;
const BLOCK_EVENT: i32 = 10;
const BLOCK_UPDATE: i32 = 11;
const BOSS_EVENT: i32 = 12;
const CHAT: i32 = 14;
const CHUNK_BLOCKS_UPDATE: i32 = 15;
const COMMANDS: i32 = 17;
const CONTAINER_SET_CONTENT: i32 = 20;
const CONTAINER_SET_SLOT: i32 = 22;
const COOLDOWN: i32 = 23;
const DISCONNECT: i32 = 26;
const LEVEL_CHUNK: i32 = 33;
const LEVEL_EVENT: i32 = 34;
const LEVEL_PARTICLES: i32 = 35;
const LIGHT_UPDATE: i32 = 36;
const LOGIN: i32 = 37;
const MERCHANT_OFFERS: i32 = 39;
const OPEN_SCREEN: i32 = 46;
const PLAYER_COMBAT: i32 = 50;
const PLAYER_INFO: i32 = 51;
const REMOVE_ENTITIES: i32 = 55;
const RESPAWN: i32 = 58;
const SET_ENTITY_DATA: i32 = 68;
const SET_EQUIPMENT: i32 = 71;
const SET_OBJECTIVE: i32 = 74;
const SET_PLAYER_TEAM: i32 = 76;
const SET_TITLES: i32 = 79;
const SOUND_ENTITY: i32 = 80;
const SOUND: i32 = 81;
const TAB_LIST: i32 = 83;
const UPDATE_ADVANCEMENTS: i32 = 87;
const UPDATE_ATTRIBUTES: i32 = 88;
const UPDATE_RECIPES: i32 = 90;
const UPDATE_TAGS: i32 = 91;

/// 1.15's number for each clientbound packet of 1.16. 1.15 has one more, the global entity
/// (lightning) at 2, and its spawn position packet sits further down.
const CLIENTBOUND: [i32; 92] = [
    0, 1, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31, 32, 33, 34, 35, 36, 37, 38, 39, 40, 41, 42, 43, 44, 45, 46, 47, 48, 49, 50, 51, 52, 53, 54, 55, 56, 57, 58, 59, 60, 61, 62, 63,
    64, 65, 66, 78, 67, 68, 69, 70, 71, 72, 73, 74, 75, 76, 77, 79, 80, 81, 82, 83, 84, 85, 86, 87, 88, 89, 90, 91, 92,
];
const OLD_ADD_GLOBAL_ENTITY: i32 = 2;

// Serverbound play packets of 1.15. 1.16 put "generate from a jigsaw" at 15, so everything from
// there on has a number one higher.
const OLD_CONTAINER_CLICK: i32 = 9;
const OLD_EDIT_BOOK: i32 = 12;
const OLD_INTERACT: i32 = 14;
const OLD_PLAYER_ABILITIES: i32 = 25;
const OLD_PLAYER_COMMAND: i32 = 27;
const OLD_SET_CREATIVE_MODE_SLOT: i32 = 38;
const OLD_SET_JIGSAW_BLOCK: i32 = 39;

// 1.16 entity types this step treats specially.
const ARROW: i32 = 2;
const FALLING_BLOCK: i32 = 26;
const HOGLIN: i32 = 32;
const LIGHTNING_BOLT: i32 = 41;
const MINECARTS: std::ops::RangeInclusive<i32> = 45..=51;
const PIGLIN: i32 = 60;
const SPECTRAL_ARROW: i32 = 78;
const STRIDER: i32 = 82;
const TRIDENT: i32 = 87;
const WOLF: i32 = 99;
const ZOGLIN: i32 = 100;
const FISHING_BOBBER: i32 = 106;

// Particles that carry data, by 1.16's numbers.
const PARTICLE_BLOCK: i32 = 3;
const PARTICLE_DUST: i32 = 14;
const PARTICLE_FALLING_DUST: i32 = 23;
const PARTICLE_ITEM: i32 = 34;

// Menus: 1.16 put the smithing table's at 20.
const MENU_ANVIL: i32 = 7;
const MENU_SMITHING: i32 = 20;

const BLOCKS_PER_SECTION: usize = 4096;
/// 1.15 has 11337 block states: fourteen bits name any of them.
const OLD_DIRECT_BITS: u32 = 14;
const NETHER_WASTES: i32 = 8;

/// What 1.15 knows of an entity whose data this step changes.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// An arrow, spectral arrow or trident: 1.15 has its owner's UUID at 8.
    Arrow,
    FishingBobber,
    /// A wolf, with its flags as last sent.
    Wolf(u8),
    Minecart,
    /// One of the Nether's creatures, shown as an older one: its data from this index on is
    /// not the stand-in's, and is left out.
    StandIn(u8),
}

fn kind_of(ty: i32) -> Option<Kind> {
    Some(match ty {
        ARROW | SPECTRAL_ARROW | TRIDENT => Kind::Arrow,
        FISHING_BOBBER => Kind::FishingBobber,
        WOLF => Kind::Wolf(0),
        t if MINECARTS.contains(&t) => Kind::Minecart,
        HOGLIN | ZOGLIN | PIGLIN => Kind::StandIn(16),
        STRIDER => Kind::StandIn(15),
        _ => return None,
    })
}

fn err(msg: impl Into<String>) -> DecodeError {
    DecodeError::Other(msg.into())
}

/// 1.15 item id for a 1.16 one.
pub fn item_id(id: i32) -> i32 {
    lookup(&d::ITEMS, id, 1)
}

/// 1.16 item id for a 1.15 one.
pub fn item_id_to_server(id: i32) -> i32 {
    lookup(&d::ITEMS_REVERSE, id, 1)
}

fn block_state(id: i32) -> i32 {
    lookup(&d::BLOCK_STATES, id, 0)
}

fn item(r: &mut Reader, w: &mut Writer) -> Result<()> {
    item_with(r, w, item_id)
}

/// 1.15's number for a sound, or `None` for one of the Nether's new sounds it has nothing like.
fn sound_id(id: i32) -> Option<i32> {
    let old = lookup(&d::SOUNDS, id, -1);
    fn named(names: &'static [&'static str], i: i32) -> Option<&'static str> {
        usize::try_from(i).ok().and_then(|i| names.get(i)).copied()
    }
    // Nothing found falls back to the first sound; anything else really is a match.
    (old > 0 || named(&d::NEW_SOUND_NAMES, id).is_some_and(|n| Some(n) == named(&d::OLD_SOUND_NAMES, 0))).then_some(old)
}

// ---------------------------------------------------------------------------------------------
// Text

/// 1.15's sixteen colours.
const COLOURS: [(&str, u32); 16] = [
    ("black", 0x000000),
    ("dark_blue", 0x0000AA),
    ("dark_green", 0x00AA00),
    ("dark_aqua", 0x00AAAA),
    ("dark_red", 0xAA0000),
    ("dark_purple", 0xAA00AA),
    ("gold", 0xFFAA00),
    ("gray", 0xAAAAAA),
    ("dark_gray", 0x555555),
    ("blue", 0x5555FF),
    ("green", 0x55FF55),
    ("aqua", 0x55FFFF),
    ("red", 0xFF5555),
    ("light_purple", 0xFF55FF),
    ("yellow", 0xFFFF55),
    ("white", 0xFFFFFF),
];

/// The one of 1.15's colours nearest a "#rrggbb" colour.
fn nearest_colour(hex: &str) -> &'static str {
    let Ok(rgb) = u32::from_str_radix(hex.trim_start_matches('#'), 16) else { return "white" };
    let channels = |c: u32| [(c >> 16 & 0xff) as i32, (c >> 8 & 0xff) as i32, (c & 0xff) as i32];
    let want = channels(rgb);
    COLOURS.iter().min_by_key(|(_, c)| channels(*c).iter().zip(want).map(|(a, b)| (a - b) * (a - b)).sum::<i32>()).map_or("white", |(name, _)| name)
}

fn downgrade(value: &mut serde_json::Value) {
    match value {
        serde_json::Value::Object(map) => {
            if let Some(serde_json::Value::String(colour)) = map.get("color") {
                if colour.starts_with('#') {
                    let near = nearest_colour(colour);
                    map.insert("color".into(), serde_json::Value::String(near.into()));
                }
            }
            map.remove("font");
            // A hover's text was its "value" before 1.16; other kinds of hover 1.15 reads from
            // text it cannot be given here, so they are left out.
            if let Some(serde_json::Value::Object(hover)) = map.get_mut("hoverEvent") {
                let text = hover.get("action").and_then(serde_json::Value::as_str) == Some("show_text");
                match hover.remove("contents") {
                    Some(mut contents) if text => {
                        downgrade(&mut contents);
                        hover.insert("value".into(), contents);
                    }
                    Some(_) => {
                        map.remove("hoverEvent");
                    }
                    None => {}
                }
            }
            for (key, child) in map.iter_mut() {
                if key != "hoverEvent" {
                    downgrade(child);
                }
            }
        }
        serde_json::Value::Array(items) => items.iter_mut().for_each(downgrade),
        _ => {}
    }
}

/// A text component as 1.15 can read it.
fn component(json: &str) -> String {
    // Plain text needs no change, and is most of what is sent.
    if !json.contains("\"#") && !json.contains("contents") && !json.contains("font") {
        return json.to_owned();
    }
    match serde_json::from_str::<serde_json::Value>(json) {
        Ok(mut value) => {
            downgrade(&mut value);
            value.to_string()
        }
        Err(_) => json.to_owned(),
    }
}

fn component_copy(r: &mut Reader, w: &mut Writer) -> Result<()> {
    w.string(&component(r.string()?));
    Ok(())
}

fn optional_component(r: &mut Reader, w: &mut Writer) -> Result<()> {
    let present = r.bool()?;
    w.bool(present);
    if present {
        component_copy(r, w)?;
    }
    Ok(())
}

/// A packet that is a component and then whatever follows it, unchanged.
fn leading_component(p: &[u8], skip: usize) -> Result<Vec<u8>> {
    let mut r = Reader::new(p);
    let mut w = Writer::with_capacity(p.len());
    w.raw(r.bytes(skip)?);
    component_copy(&mut r, &mut w)?;
    w.raw(r.remaining());
    Ok(w.into_inner())
}

/// CHAT: 1.15 is not told who sent it.
fn chat(p: &[u8]) -> Result<Vec<u8>> {
    let mut r = Reader::new(p);
    let mut w = Writer::with_capacity(p.len());
    component_copy(&mut r, &mut w)?;
    w.i8(r.i8()?);
    Ok(w.into_inner())
}

fn set_titles(p: &[u8]) -> Result<Vec<u8>> {
    let mut r = Reader::new(p);
    let mut w = Writer::with_capacity(p.len());
    let action = varint_copy(&mut r, &mut w)?;
    if (0..=2).contains(&action) {
        component_copy(&mut r, &mut w)?;
    }
    w.raw(r.remaining());
    Ok(w.into_inner())
}

fn boss_event(p: &[u8]) -> Result<Vec<u8>> {
    let mut r = Reader::new(p);
    let mut w = Writer::with_capacity(p.len());
    w.raw(r.bytes(16)?);
    let action = varint_copy(&mut r, &mut w)?;
    if action == 0 || action == 3 {
        component_copy(&mut r, &mut w)?;
    }
    w.raw(r.remaining());
    Ok(w.into_inner())
}

fn tab_list(p: &[u8]) -> Result<Vec<u8>> {
    let mut r = Reader::new(p);
    let mut w = Writer::with_capacity(p.len());
    component_copy(&mut r, &mut w)?;
    component_copy(&mut r, &mut w)?;
    Ok(w.into_inner())
}

fn player_info(p: &[u8]) -> Result<Vec<u8>> {
    let mut r = Reader::new(p);
    let mut w = Writer::with_capacity(p.len());
    let action = varint_copy(&mut r, &mut w)?;
    let n = varint_copy(&mut r, &mut w)?;
    for _ in 0..n.max(0) {
        w.raw(r.bytes(16)?);
        match action {
            0 => {
                string_copy(&mut r, &mut w)?;
                let props = varint_copy(&mut r, &mut w)?;
                for _ in 0..props.max(0) {
                    string_copy(&mut r, &mut w)?;
                    string_copy(&mut r, &mut w)?;
                    let signed = r.bool()?;
                    w.bool(signed);
                    if signed {
                        string_copy(&mut r, &mut w)?;
                    }
                }
                varint_copy(&mut r, &mut w)?; // game mode
                varint_copy(&mut r, &mut w)?; // latency
                optional_component(&mut r, &mut w)?;
            }
            1 | 2 => {
                varint_copy(&mut r, &mut w)?;
            }
            3 => optional_component(&mut r, &mut w)?,
            _ => {}
        }
    }
    Ok(w.into_inner())
}

fn set_objective(p: &[u8]) -> Result<Vec<u8>> {
    let mut r = Reader::new(p);
    let mut w = Writer::with_capacity(p.len());
    string_copy(&mut r, &mut w)?;
    let mode = r.i8()?;
    w.i8(mode);
    if mode == 0 || mode == 2 {
        component_copy(&mut r, &mut w)?;
    }
    w.raw(r.remaining());
    Ok(w.into_inner())
}

fn set_player_team(p: &[u8]) -> Result<Vec<u8>> {
    let mut r = Reader::new(p);
    let mut w = Writer::with_capacity(p.len());
    string_copy(&mut r, &mut w)?;
    let mode = r.i8()?;
    w.i8(mode);
    if mode == 0 || mode == 2 {
        component_copy(&mut r, &mut w)?; // display name
        w.raw(r.bytes(1)?); // friendly fire, see invisible
        string_copy(&mut r, &mut w)?; // name tags
        string_copy(&mut r, &mut w)?; // collision
        varint_copy(&mut r, &mut w)?; // colour
        component_copy(&mut r, &mut w)?; // prefix
        component_copy(&mut r, &mut w)?; // suffix
    }
    w.raw(r.remaining());
    Ok(w.into_inner())
}

fn player_combat(p: &[u8]) -> Result<Vec<u8>> {
    let mut r = Reader::new(p);
    let mut w = Writer::with_capacity(p.len());
    if varint_copy(&mut r, &mut w)? != 2 {
        w.raw(r.remaining());
        return Ok(w.into_inner());
    }
    varint_copy(&mut r, &mut w)?;
    w.raw(r.bytes(4)?);
    component_copy(&mut r, &mut w)?;
    Ok(w.into_inner())
}

/// OPEN_SCREEN: the smithing table's screen is shown as an anvil's, and the menus after it
/// have a number one lower.
fn open_screen(p: &[u8]) -> Result<Vec<u8>> {
    let mut r = Reader::new(p);
    let mut w = Writer::with_capacity(p.len());
    varint_copy(&mut r, &mut w)?;
    let menu = r.varint()?;
    w.varint(match menu {
        MENU_SMITHING => MENU_ANVIL,
        m if m > MENU_SMITHING => m - 1,
        m => m,
    });
    component_copy(&mut r, &mut w)?;
    Ok(w.into_inner())
}

// ---------------------------------------------------------------------------------------------
// Worlds and chunks

/// 1.15's number for the kind of world a 1.16 login or respawn names.
fn old_dimension(kind: &str) -> i32 {
    match kind.trim_start_matches("minecraft:") {
        "the_nether" => -1,
        "the_end" => 1,
        _ => 0,
    }
}

/// LOGIN → 1.15's: the world by number and the level type instead of the worlds and their kinds.
/// Returns the packet, and the world's number and name.
fn login(p: &[u8]) -> Result<(Vec<u8>, (i32, String))> {
    let mut r = Reader::new(p);
    let mut w = Writer::with_capacity(64);
    w.i32(r.i32()?); // entity
    w.u8(r.u8()?); // game mode, with "hardcore"
    r.u8()?; // the game mode before
    for _ in 0..r.varint()?.max(0) {
        r.string()?; // worlds
    }
    nbt::skip_named_optional(&mut r)?; // their kinds
    let kind = r.string()?;
    let name = r.string()?.to_owned();
    let dimension = old_dimension(kind);
    w.i32(dimension);
    w.i64(r.i64()?); // hashed seed
    w.u8(r.u8()?); // most players
    let view = r.varint()?;
    let (reduced_debug, respawn_screen) = (r.bool()?, r.bool()?);
    let (_debug, flat) = (r.bool()?, r.bool()?);
    w.string(if flat { "flat" } else { "default" });
    w.varint(view).bool(reduced_debug).bool(respawn_screen);
    Ok((w.into_inner(), (dimension, name)))
}

/// RESPAWN → 1.15's. Returns the packet, and the world's number and name.
fn respawn(p: &[u8]) -> Result<(Vec<u8>, (i32, String))> {
    let mut r = Reader::new(p);
    let kind = r.string()?;
    let name = r.string()?.to_owned();
    let dimension = old_dimension(kind);
    let mut w = Writer::with_capacity(32);
    w.i32(dimension);
    w.i64(r.i64()?);
    w.u8(r.u8()?);
    r.u8()?; // the game mode before
    let (_debug, flat) = (r.bool()?, r.bool()?);
    w.string(if flat { "flat" } else { "default" });
    Ok((w.into_inner(), (dimension, name)))
}

/// `values`, each `bits` wide, packed end to end the way 1.15 packs them (one may run on into
/// the next long).
pub(super) fn pack_spanning(values: impl ExactSizeIterator<Item = u32>, bits: u32) -> Vec<i64> {
    let mut out = vec![0u64; (values.len() * bits as usize).div_ceil(64)];
    let mask = (1u64 << bits) - 1;
    for (i, v) in values.enumerate() {
        let at = i * bits as usize;
        let (word, offset) = (at / 64, (at % 64) as u32);
        let v = u64::from(v) & mask;
        out[word] |= v << offset;
        if offset + bits > 64 {
            out[word + 1] |= v >> (64 - offset);
        }
    }
    out.into_iter().map(|l| l as i64).collect()
}

/// One section of a chunk: 1.15's block numbers, packed its way.
fn section(r: &mut Reader, w: &mut Writer) -> Result<()> {
    w.i16(r.i16()?); // blocks that are not air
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
        let values = unpack(&r.long_array()?, bits, BLOCKS_PER_SECTION);
        w.long_array(&pack_spanning(values.into_iter(), bits));
    } else {
        let states = unpack(&r.long_array()?, bits, BLOCKS_PER_SECTION);
        w.u8(OLD_DIRECT_BITS as u8);
        w.long_array(&pack_spanning(states.into_iter().map(|s| block_state(s as i32) as u32), OLD_DIRECT_BITS));
    }
    Ok(())
}

/// The height maps, repacked the way 1.15 packs them (256 heights of nine bits).
fn height_maps(r: &mut Reader, w: &mut Writer) -> Result<()> {
    let Some(mut maps) = nbt::read_named_optional(r)? else {
        nbt::write_named(w, &Tag::compound());
        return Ok(());
    };
    if let Tag::Compound(entries) = &mut maps {
        for (_, value) in entries.iter_mut() {
            if let Tag::LongArray(longs) = value {
                let heights = unpack(longs, 9, 256);
                *longs = pack_spanning(heights.into_iter(), 9);
            }
        }
    }
    nbt::write_named(w, &maps);
    Ok(())
}

/// LEVEL_CHUNK.
fn level_chunk(p: &[u8]) -> Result<Vec<u8>> {
    let mut r = Reader::new(p);
    let mut w = Writer::with_capacity(p.len());
    w.i32(r.i32()?).i32(r.i32()?);
    let full = r.bool()?;
    w.bool(full);
    r.bool()?; // forget the old light
    let mask = varint_copy(&mut r, &mut w)?;
    height_maps(&mut r, &mut w)?;
    if full {
        for _ in 0..1024 {
            // the Nether's new biomes are the Nether to 1.15
            let biome = r.i32()?;
            w.i32(if (170..=173).contains(&biome) { NETHER_WASTES } else { biome });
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

/// LIGHT_UPDATE: 1.15 has no "trust the edges".
fn light_update(p: &[u8]) -> Result<Vec<u8>> {
    let mut r = Reader::new(p);
    let mut w = Writer::with_capacity(p.len());
    varint_copy(&mut r, &mut w)?;
    varint_copy(&mut r, &mut w)?;
    r.bool()?;
    w.raw(r.remaining());
    Ok(w.into_inner())
}

/// CHUNK_BLOCKS_UPDATE: the same layout, with 1.15's block numbers.
fn chunk_blocks_update(p: &[u8]) -> Result<Vec<u8>> {
    let mut r = Reader::new(p);
    let mut w = Writer::with_capacity(p.len());
    w.raw(r.bytes(8)?);
    let n = varint_copy(&mut r, &mut w)?;
    for _ in 0..n.max(0) {
        w.raw(r.bytes(2)?);
        w.varint(block_state(r.varint()?));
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

/// BLOCK_EVENT: a position, two bytes, then the block by its number (not its state).
fn block_event(p: &[u8]) -> Result<Vec<u8>> {
    let mut r = Reader::new(p);
    let mut w = Writer::with_capacity(p.len());
    w.raw(r.bytes(10)?);
    w.varint(lookup(&d::BLOCKS, r.varint()?, 1));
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

/// A particle's data, by 1.16's number for the particle.
fn particle_data(id: i32, r: &mut Reader, w: &mut Writer) -> Result<()> {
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

fn particle_id(id: i32) -> i32 {
    lookup(&d::PARTICLES, id, 0)
}

fn level_particles(p: &[u8]) -> Result<Vec<u8>> {
    let mut r = Reader::new(p);
    let mut w = Writer::with_capacity(p.len());
    let id = r.i32()?;
    w.i32(particle_id(id)).raw(r.bytes(1 + 24 + 12 + 4 + 4)?);
    particle_data(id, &mut r, &mut w)?;
    Ok(w.into_inner())
}

// ---------------------------------------------------------------------------------------------
// Entities

/// What ADD_ENTITY becomes: 1.15's packet for it, and its 1.16 type.
fn add_entity(p: &[u8], mob: bool) -> Result<(i32, i32, Packet)> {
    let mut r = Reader::new(p);
    let mut w = Writer::with_capacity(p.len());
    let id = r.varint()?;
    let uuid = r.bytes(16)?;
    let kind = r.varint()?;
    if !mob && kind == LIGHTNING_BOLT {
        // lightning, which 1.15 is told of as a "global" entity
        w.varint(id).u8(1).raw(r.bytes(24)?);
        return Ok((id, kind, Packet::new(OLD_ADD_GLOBAL_ENTITY, w.into_inner())));
    }
    w.varint(id).raw(uuid).varint(lookup(&d::ENTITIES, kind, 0));
    if !mob && kind == FALLING_BLOCK {
        w.raw(r.bytes(24 + 2)?); // position, two angles
        w.i32(block_state(r.i32()?));
    }
    w.raw(r.remaining());
    Ok((id, kind, Packet::new(CLIENTBOUND[if mob { ADD_MOB } else { ADD_ENTITY } as usize], w.into_inner())))
}

/// One value of an entity's data, copied with its contents in 1.15's numbers.
fn data_value(ty: i32, kind: Option<Kind>, index: u8, r: &mut Reader, w: &mut Writer) -> Result<()> {
    match ty {
        0 | 7 => {
            w.raw(r.bytes(1)?);
        }
        1 => {
            let v = r.varint()?;
            // the block a minecart shows
            w.varint(if index == 10 && kind == Some(Kind::Minecart) { block_state(v) } else { v });
        }
        11 | 17 | 18 => {
            varint_copy(r, w)?;
        }
        2 => {
            w.raw(r.bytes(4)?);
        }
        3 => string_copy(r, w)?,
        4 => component_copy(r, w)?,
        5 => optional_component(r, w)?,
        6 => item(r, w)?,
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
            let state = r.varint()?;
            w.varint(if state == 0 { 0 } else { block_state(state) });
        }
        14 => nbt_copy(r, w)?,
        15 => {
            let id = r.varint()?;
            w.varint(particle_id(id));
            particle_data(id, r, w)?;
        }
        16 => {
            for _ in 0..3 {
                varint_copy(r, w)?;
            }
        }
        other => return Err(err(format!("entity value of type {other}"))),
    }
    Ok(())
}

/// SET_ENTITY_DATA for an entity this step may know more of. Returns the packet, and the
/// entity's kind as it now stands (a wolf's flags change).
fn entity_data(p: &[u8], mut kind: Option<Kind>) -> Result<(Vec<u8>, Option<Kind>)> {
    let mut r = Reader::new(p);
    let mut w = Writer::with_capacity(p.len());
    varint_copy(&mut r, &mut w)?;
    loop {
        let index = r.u8()?;
        if index == 0xff {
            w.u8(0xff);
            break;
        }
        let ty = r.varint()?;
        let mut value = Writer::new();
        data_value(ty, kind, index, &mut r, &mut value)?;
        let index = match kind {
            // 1.15 keeps the owner's UUID at 8, before everything from there on
            Some(Kind::Arrow) if index >= 8 => index + 1,
            // "biting" is new
            Some(Kind::FishingBobber) if index == 8 => continue,
            Some(Kind::StandIn(from)) if index >= from => continue,
            // a wolf's flags: 1.15 has "angry" among them, where 1.16 counts its anger down
            Some(Kind::Wolf(_)) if index == 16 && ty == 0 => {
                kind = Some(Kind::Wolf(value.buf[0]));
                index
            }
            Some(Kind::Wolf(flags)) if index == 20 => {
                let angry = Reader::new(&value.buf).varint()? > 0;
                let flags = if angry { flags | 2 } else { flags & !2 };
                kind = Some(Kind::Wolf(flags));
                w.u8(16).varint(0).u8(flags);
                continue;
            }
            _ => index,
        };
        w.u8(index).varint(ty).raw(&value.buf);
    }
    Ok((w.into_inner(), kind))
}

/// SET_EQUIPMENT: one 1.15 packet for each piece.
fn set_equipment(p: &[u8], out: &mut Vec<Packet>) -> Result<()> {
    let mut r = Reader::new(p);
    let entity = r.varint()?;
    loop {
        let slot = r.u8()?;
        let mut w = Writer::with_capacity(32);
        w.varint(entity).varint(i32::from(slot & 0x7f));
        item(&mut r, &mut w)?;
        out.push(Packet::new(CLIENTBOUND[SET_EQUIPMENT as usize], w.into_inner()));
        if slot & 0x80 == 0 {
            return Ok(());
        }
    }
}

/// UPDATE_ATTRIBUTES: "minecraft:generic.max_health" is "generic.maxHealth" to 1.15.
fn update_attributes(p: &[u8]) -> Result<Vec<u8>> {
    let mut r = Reader::new(p);
    let mut w = Writer::with_capacity(p.len());
    varint_copy(&mut r, &mut w)?;
    let n = r.i32()?;
    w.i32(n);
    for _ in 0..n.max(0) {
        let name = r.string()?.trim_start_matches("minecraft:");
        let mut old = String::with_capacity(name.len());
        let mut upper = false;
        for c in name.chars() {
            match c {
                '_' => upper = true,
                c if upper => {
                    old.extend(c.to_uppercase());
                    upper = false;
                }
                c => old.push(c),
            }
        }
        w.string(&old);
        w.raw(r.bytes(8)?); // base
        let modifiers = varint_copy(&mut r, &mut w)?;
        w.raw(r.bytes(modifiers.max(0) as usize * (16 + 8 + 1))?);
    }
    Ok(w.into_inner())
}

// ---------------------------------------------------------------------------------------------
// Lists and the rest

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

/// SOUND and SOUND_ENTITY; `None` for a sound 1.15 has nothing like.
fn sound(p: &[u8]) -> Result<Option<Vec<u8>>> {
    let mut r = Reader::new(p);
    let Some(id) = sound_id(r.varint()?) else { return Ok(None) };
    let mut w = Writer::with_capacity(p.len());
    w.varint(id).raw(r.remaining());
    Ok(Some(w.into_inner()))
}

/// AWARD_STATS: blocks, items and mobs by their numbers, and the plain statistics by theirs.
fn award_stats(p: &[u8]) -> Result<Vec<u8>> {
    let mut r = Reader::new(p);
    let n = r.varint()?;
    let mut body = Writer::with_capacity(p.len());
    let mut kept = 0;
    for _ in 0..n.max(0) {
        let (category, id, value) = (r.varint()?, r.varint()?, r.varint()?);
        let old = match category {
            0 => same_name(&d::BLOCKS, &d::BLOCKS_REVERSE, id),
            1..=5 => same_name(&d::ITEMS, &d::ITEMS_REVERSE, id),
            6 | 7 => same_name(&d::ENTITIES, &d::ENTITIES_REVERSE, id),
            // the plain statistics: 1.16 added riding a strider (at 19), hitting a target
            // and using a smithing table (at the end)
            _ => match id {
                19 | 72.. => None,
                id if id > 19 => Some(id - 1),
                id => Some(id),
            },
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

/// UPDATE_TAGS: four lists (blocks, items, fluids, entities), the blocks, items and entities
/// by 1.15's numbers; what 1.15 lacks is left out.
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
                    0 => same_name(&d::BLOCKS, &d::BLOCKS_REVERSE, id),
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

fn ingredient(r: &mut Reader, w: &mut Writer) -> Result<()> {
    let n = varint_copy(r, w)?;
    for _ in 0..n.max(0) {
        item(r, w)?;
    }
    Ok(())
}

/// UPDATE_RECIPES with 1.15's item numbers, and without the smithing table's recipes.
fn update_recipes(p: &[u8]) -> Result<Vec<u8>> {
    let mut r = Reader::new(p);
    let n = r.varint()?;
    let mut body = Writer::with_capacity(p.len());
    let mut kept = 0;
    for _ in 0..n.max(0) {
        let kind = r.string()?;
        let id = r.string()?;
        let mut w = Writer::new();
        w.string(kind).string(id);
        match kind.strip_prefix("minecraft:").unwrap_or(kind) {
            "crafting_shapeless" => {
                string_copy(&mut r, &mut w)?;
                let n = varint_copy(&mut r, &mut w)?;
                for _ in 0..n.max(0) {
                    ingredient(&mut r, &mut w)?;
                }
                item(&mut r, &mut w)?;
            }
            "crafting_shaped" => {
                let width = varint_copy(&mut r, &mut w)?;
                let height = varint_copy(&mut r, &mut w)?;
                string_copy(&mut r, &mut w)?;
                for _ in 0..width.max(0).saturating_mul(height.max(0)) {
                    ingredient(&mut r, &mut w)?;
                }
                item(&mut r, &mut w)?;
            }
            "smelting" | "blasting" | "smoking" | "campfire_cooking" => {
                string_copy(&mut r, &mut w)?;
                ingredient(&mut r, &mut w)?;
                item(&mut r, &mut w)?;
                w.raw(r.bytes(4)?);
                varint_copy(&mut r, &mut w)?;
            }
            "stonecutting" => {
                string_copy(&mut r, &mut w)?;
                ingredient(&mut r, &mut w)?;
                item(&mut r, &mut w)?;
            }
            "smithing" => {
                let mut skip = Writer::new();
                ingredient(&mut r, &mut skip)?;
                ingredient(&mut r, &mut skip)?;
                item(&mut r, &mut skip)?;
                continue;
            }
            _ => {}
        }
        body.raw(&w.buf);
        kept += 1;
    }
    let mut w = Writer::with_capacity(body.buf.len() + 5);
    w.varint(kept).raw(&body.buf);
    Ok(w.into_inner())
}

fn number_range(r: &mut Reader, w: &mut Writer, size: usize) -> Result<()> {
    let present = r.u8()?;
    w.u8(present);
    w.raw(r.bytes(size * usize::from(present & 1) + size * usize::from((present >> 1) & 1))?);
    Ok(())
}

/// COMMANDS: a UUID, which 1.15 does not know, is typed as one word.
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
            varint_copy(&mut r, &mut w)?;
        }
        let node = flags & 0x03;
        if node == 1 || node == 2 {
            string_copy(&mut r, &mut w)?;
        }
        if node == 2 {
            let parser = r.string()?;
            match parser.trim_start_matches("minecraft:") {
                "uuid" => {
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
            string_copy(&mut r, &mut w)?;
        }
    }
    varint_copy(&mut r, &mut w)?;
    Ok(w.into_inner())
}

// ---------------------------------------------------------------------------------------------
// From the client

/// An item in front, with the number 1.16 has for it.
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

/// 1.16 → 1.15.
pub struct V1_16To1_15 {
    /// 1.15's protocol number: 573, 575 or 578.
    to: i32,
    /// Entities whose data this step changes.
    kinds: HashMap<i32, Kind>,
    /// Whether the player holds sneak: 1.16 is told with each use of an entity.
    sneaking: bool,
    /// The world the player is in: 1.15's number for it, and its own name.
    world: (i32, String),
}

impl V1_16To1_15 {
    pub fn new(to: i32) -> Self {
        Self { to, kinds: HashMap::new(), sneaking: false, world: (0, String::new()) }
    }

    fn play_clientbound(&mut self, pkt: &mut Packet, out: &mut Vec<Packet>) -> TResult {
        let p = &pkt.payload[..];
        let e = |e: DecodeError| format!("clientbound 0x{:02x}: {e}", pkt.id);
        let id = *CLIENTBOUND.get(pkt.id as usize).ok_or_else(|| format!("clientbound packet 0x{:02x} 1.16 does not have", pkt.id))?;
        let payload = match pkt.id {
            LEVEL_CHUNK => level_chunk(p).map_err(e)?,
            LIGHT_UPDATE => light_update(p).map_err(e)?,
            CHUNK_BLOCKS_UPDATE => chunk_blocks_update(p).map_err(e)?,
            BLOCK_UPDATE | BLOCK_BREAK_ACK => block_update(p).map_err(e)?,
            BLOCK_EVENT => block_event(p).map_err(e)?,
            LEVEL_EVENT => level_event(p).map_err(e)?,
            LEVEL_PARTICLES => level_particles(p).map_err(e)?,
            LOGIN => {
                self.kinds.clear();
                let (packet, world) = login(p).map_err(e)?;
                self.world = world;
                packet
            }
            RESPAWN => {
                self.kinds.clear();
                let (packet, world) = respawn(p).map_err(e)?;
                // 1.15 only begins a world anew when its number changes: into another of the
                // same number, players go by way of a third.
                if world.0 == self.world.0 && world.1 != self.world.1 {
                    let mut between = packet.clone();
                    between[..4].copy_from_slice(&if world.0 == 0 { -1i32 } else { 0 }.to_be_bytes());
                    out.push(Packet { id, payload: between.into() });
                }
                self.world = world;
                packet
            }
            ADD_ENTITY | ADD_MOB => {
                let (entity, kind, packet) = add_entity(p, pkt.id == ADD_MOB).map_err(e)?;
                match kind_of(kind) {
                    Some(k) => self.kinds.insert(entity, k),
                    None => self.kinds.remove(&entity),
                };
                out.push(packet);
                return Ok(());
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
                let (payload, kind) = entity_data(p, self.kinds.get(&entity).copied()).map_err(e)?;
                if let Some(kind) = kind {
                    self.kinds.insert(entity, kind);
                }
                payload
            }
            SET_EQUIPMENT => return set_equipment(p, out).map_err(e),
            UPDATE_ATTRIBUTES => update_attributes(p).map_err(e)?,
            CONTAINER_SET_CONTENT => container_set_content(p).map_err(e)?,
            CONTAINER_SET_SLOT => container_set_slot(p).map_err(e)?,
            COOLDOWN => cooldown(p).map_err(e)?,
            MERCHANT_OFFERS => merchant_offers(p, item_id).map_err(e)?,
            UPDATE_ADVANCEMENTS => update_advancements(p, item_id).map_err(e)?,
            UPDATE_RECIPES => super::memo::cached(11615, p, || update_recipes(p)).map_err(e)?,
            UPDATE_TAGS => update_tags(p).map_err(e)?,
            AWARD_STATS => award_stats(p).map_err(e)?,
            SOUND | SOUND_ENTITY => match sound(p).map_err(e)? {
                Some(payload) => payload,
                None => return Ok(()),
            },
            COMMANDS => commands(p).map_err(e)?,
            OPEN_SCREEN => open_screen(p).map_err(e)?,
            CHAT => chat(p).map_err(e)?,
            DISCONNECT => leading_component(p, 0).map_err(e)?,
            SET_TITLES => set_titles(p).map_err(e)?,
            BOSS_EVENT => boss_event(p).map_err(e)?,
            TAB_LIST => tab_list(p).map_err(e)?,
            PLAYER_INFO => player_info(p).map_err(e)?,
            SET_OBJECTIVE => set_objective(p).map_err(e)?,
            SET_PLAYER_TEAM => set_player_team(p).map_err(e)?,
            PLAYER_COMBAT => player_combat(p).map_err(e)?,
            _ => std::mem::take(&mut pkt.payload),
        };
        out.push(Packet::new(id, payload));
        Ok(())
    }

    fn play_serverbound(&mut self, pkt: &mut Packet, out: &mut Vec<Packet>) -> TResult {
        let p = &pkt.payload[..];
        let e = |e: DecodeError| format!("serverbound 0x{:02x}: {e}", pkt.id);
        let payload = match pkt.id {
            OLD_PLAYER_COMMAND => {
                let mut r = Reader::new(p);
                r.varint().map_err(e)?;
                match r.varint().map_err(e)? {
                    0 => self.sneaking = true,
                    1 => self.sneaking = false,
                    _ => {}
                }
                std::mem::take(&mut pkt.payload)
            }
            OLD_INTERACT => {
                let mut payload = std::mem::take(&mut pkt.payload);
                payload.push(u8::from(self.sneaking));
                payload
            }
            // 1.16 is told only whether the player flies
            OLD_PLAYER_ABILITIES => vec![p.first().copied().unwrap_or(0) & 2],
            // a jigsaw block's settings, laid out anew in 1.16: left alone
            OLD_SET_JIGSAW_BLOCK => return Ok(()),
            OLD_CONTAINER_CLICK => container_click(p).map_err(e)?,
            OLD_EDIT_BOOK => item_first(p, 0).map_err(e)?,
            OLD_SET_CREATIVE_MODE_SLOT => item_first(p, 2).map_err(e)?,
            _ => std::mem::take(&mut pkt.payload),
        };
        let id = if pkt.id >= 15 { pkt.id + 1 } else { pkt.id };
        out.push(Packet::new(id, payload));
        Ok(())
    }
}

impl Translator for V1_16To1_15 {
    fn from(&self) -> Version {
        Version { protocol: 735 }
    }
    fn to(&self) -> Version {
        Version { protocol: self.to }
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

/// Between versions that differ only in their number (1.15.2, 1.15.1 and 1.15).
pub struct Renumber {
    pub from: i32,
    pub to: i32,
}

impl Translator for Renumber {
    fn from(&self) -> Version {
        Version { protocol: self.from }
    }
    fn to(&self) -> Version {
        Version { protocol: self.to }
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
mod tests;
