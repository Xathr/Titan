//! 1.17 (protocol 755) ↔ 1.16.4 / 1.16.5 (protocol 754).
//!
//! 1.17 is the "Caves & Cliffs" update. What it changed:
//! - Worlds can be taller than 256 blocks and reach below Y 0. 1.16 cannot show that: it is
//!   sent the sixteen sections from Y 0 to 255, and nothing outside them.
//! - New blocks, items, mobs, particles and sounds. Each is sent as the nearest thing 1.16 has
//!   (deepslate as blackstone, an axolotl as a tropical fish, a goat as a sheep).
//! - Chunks say which sections they hold with a list of longs, light packets likewise.
//! - Titles, the world border and combat messages each became several packets; 1.16 has one
//!   packet for each with a number in front saying what it is.
//! - Every entity has one more value ("ticks frozen"), which moved all later ones up by one.
//! - Tags are sent per registry by name; 1.16 takes four fixed lists.
//! - Inventory clicks no longer carry a transaction number, and the server no longer confirms
//!   them. The server's "ping" is sent to 1.16 as such a confirmation, which it answers.

use super::data_1_16_4 as d;
use super::v1_17_1::{bits_for, item_with, merchant_offers, nbt_copy, set_equipment, string_copy, unpack, update_advancements, update_recipes, varint_copy};
use super::{Packet, State, TResult, Translator};
use crate::proto::buf::{DecodeError, Reader, Result, Writer};
use crate::proto::nbt::{self, Tag};
use crate::proto::version::Version;
use std::collections::HashMap;

// Clientbound play packets of 1.17 this step looks at.
const ADD_ENTITY: i32 = 0;
const ADD_MOB: i32 = 2;
const AWARD_STATS: i32 = 7;
const BLOCK_BREAK_ACK: i32 = 8;
const BLOCK_DESTRUCTION: i32 = 9;
const BLOCK_ENTITY_DATA: i32 = 10;
const BLOCK_EVENT: i32 = 11;
const BLOCK_UPDATE: i32 = 12;
const CLEAR_TITLES: i32 = 16;
const CONTAINER_SET_CONTENT: i32 = 20;
const CONTAINER_SET_SLOT: i32 = 22;
const COOLDOWN: i32 = 23;
const EXPLODE: i32 = 28;
const INITIALIZE_BORDER: i32 = 32;
const LEVEL_CHUNK: i32 = 34;
const LEVEL_EVENT: i32 = 35;
const LEVEL_PARTICLES: i32 = 36;
const LIGHT_UPDATE: i32 = 37;
const LOGIN: i32 = 38;
const MAP_ITEM_DATA: i32 = 39;
const MERCHANT_OFFERS: i32 = 40;
const PING: i32 = 48;
const PLAYER_COMBAT_END: i32 = 51;
const PLAYER_COMBAT_ENTER: i32 = 52;
const PLAYER_COMBAT_KILL: i32 = 53;
const PLAYER_POSITION: i32 = 56;
const REMOVE_ENTITY: i32 = 58;
const RESOURCE_PACK: i32 = 60;
const RESPAWN: i32 = 61;
const SECTION_BLOCKS_UPDATE: i32 = 63;
const SET_ACTION_BAR_TEXT: i32 = 65;
const SET_BORDER_CENTER: i32 = 66;
const SET_BORDER_LERP_SIZE: i32 = 67;
const SET_BORDER_SIZE: i32 = 68;
const SET_BORDER_WARNING_DELAY: i32 = 69;
const SET_BORDER_WARNING_DISTANCE: i32 = 70;
const SET_DEFAULT_SPAWN_POSITION: i32 = 75;
const SET_ENTITY_DATA: i32 = 77;
const SET_EQUIPMENT: i32 = 80;
const SET_SUBTITLE_TEXT: i32 = 87;
const SET_TITLE_TEXT: i32 = 89;
const SET_TITLES_ANIMATION: i32 = 90;
const SOUND_ENTITY: i32 = 91;
const SOUND: i32 = 92;
const UPDATE_ADVANCEMENTS: i32 = 98;
const UPDATE_ATTRIBUTES: i32 = 99;
const UPDATE_RECIPES: i32 = 101;
const UPDATE_TAGS: i32 = 102;

/// The 1.16 number of each 1.17 clientbound play packet; -1 where 1.16 has none.
const OLD_ID: [i8; 103] = [
    0, 1, 2, 3, 4, -1, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 79, 15, 16, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 61, 31, 32, 33, 34, 35, 36, 37, 38, 39, 40, 41, 43, 44, 45, 46, 17, 47, 48, 49,
    49, 49, 50, 51, 52, 53, 54, 55, 56, 57, 58, 59, 60, 79, 61, 61, 61, 61, 61, 62, 63, 64, 65, 66, 67, 68, 69, 70, 71, 72, 73, 74, 75, 76, 77, 79, 78, 79, 79, 80, 81, 82, 83, 84, 85, 86, 87, 88, 89,
    90, 91,
];

// Serverbound play packets of 1.16.
const CLIENT_INFORMATION: i32 = 5;
const CONTAINER_ACK: i32 = 7;
const CONTAINER_CLICK: i32 = 9;
const EDIT_BOOK: i32 = 12;
const PLAYER_INPUT: i32 = 29;
const SET_CREATIVE_MODE_SLOT: i32 = 40;
/// 1.17's answer to a ping.
const PONG: i32 = 29;

// 1.17 entity types this step treats specially.
const AXOLOTL: i32 = 3;
const FALLING_BLOCK: i32 = 27;
const GLOW_ITEM_FRAME: i32 = 32;
const GLOW_SQUID: i32 = 33;
const GOAT: i32 = 34;
const ITEM_FRAME: i32 = 42;
const MARKER: i32 = 49;
const MINECARTS: std::ops::RangeInclusive<i32> = 50..=56;
const SHULKER: i32 = 75;

// 1.17 particles that carry data.
const PARTICLE_BLOCK: i32 = 4;
const PARTICLE_DUST: i32 = 15;
const PARTICLE_DUST_TRANSITION: i32 = 16;
const PARTICLE_FALLING_DUST: i32 = 25;
const PARTICLE_ITEM: i32 = 36;
const PARTICLE_VIBRATION: i32 = 37;

/// 1.17 sounds with nothing like them in 1.16: the amethyst chime, the sculk sensor going
/// quiet and the spyglass being put away.
const SILENT_SOUNDS: [i32; 3] = [23, 885, 1000];

/// What 1.16 can show of a world: sixteen sections of blocks, with a section of light below
/// and above them.
const SECTIONS: usize = 16;
const LIGHT_SECTIONS: usize = SECTIONS + 2;
const TOP: i32 = 255;
const BLOCKS_PER_SECTION: usize = 4096;
const BIOMES: usize = 1024;
/// Bits per block where a section lists its blocks without a palette (the same in both).
const DIRECT_BITS: u32 = 15;

/// Map colours 1.17 added, and the nearest 1.16 one.
const MAP_COLOURS: [(u8, u8); 12] = [(236, 85), (237, 27), (238, 45), (239, 84), (240, 144), (241, 145), (242, 146), (243, 147), (244, 127), (245, 226), (246, 124), (247, 227)];

fn err(msg: impl Into<String>) -> DecodeError {
    DecodeError::Other(msg.into())
}

pub(super) fn lookup(table: &[u32], id: i32, missing: i32) -> i32 {
    usize::try_from(id).ok().and_then(|i| table.get(i)).map_or(missing, |v| *v as i32)
}

/// 1.16 item id for a 1.17 one.
pub fn item_id(id: i32) -> i32 {
    lookup(&d::ITEMS, id, 1)
}

/// 1.17 item id for a 1.16 one.
pub fn item_id_to_server(id: i32) -> i32 {
    lookup(&d::ITEMS_REVERSE, id, 1)
}

fn block_state(id: i32) -> i32 {
    lookup(&d::BLOCK_STATES, id, 0)
}

fn item(r: &mut Reader, w: &mut Writer) -> Result<()> {
    item_with(r, w, item_id)
}

/// The 1.16 id of something that has the same name in both versions; `None` for what 1.17
/// added, which a list of ids (a tag, a statistic) leaves out.
pub(super) fn same_name(table: &[u32], reverse: &[u32], id: i32) -> Option<i32> {
    let old = *table.get(usize::try_from(id).ok()?)?;
    (reverse.get(old as usize).copied() == Some(id as u32)).then_some(old as i32)
}

/// The Y of a packed block position.
fn position_y(position: i64) -> i32 {
    (position << 52 >> 52) as i32
}

fn visible(y: i32) -> bool {
    (0..=TOP).contains(&y)
}

/// The world the player is in, as far as its height goes.
#[derive(Clone, Copy)]
struct World {
    min_y: i32,
    height: i32,
}

impl Default for World {
    fn default() -> Self {
        Self { min_y: 0, height: 256 }
    }
}

impl World {
    fn of(dimension: &Tag) -> Self {
        let field = |name: &str, default: i32| dimension.get(name).and_then(Tag::as_i32).unwrap_or(default);
        Self { min_y: field("min_y", 0), height: field("height", 256).clamp(16, 4096) }
    }
    /// How many of the world's sections lie below Y 0.
    fn sections_below(self) -> usize {
        (-(self.min_y >> 4)).max(0) as usize
    }
}

/// A dimension as 1.16 can show it: no taller than 256 blocks.
fn lower(dimension: &mut Tag) {
    for name in ["height", "logical_height"] {
        if dimension.get(name).and_then(Tag::as_i32).is_some_and(|v| v > 256) {
            dimension.insert(name, Tag::Int(256));
        }
    }
}

fn bit(mask: &[i64], i: usize) -> bool {
    mask.get(i / 64).is_some_and(|word| (*word as u64) >> (i % 64) & 1 == 1)
}

/// `count` bits of a mask starting at `from`, as 1.16's plain number.
fn cut_mask(mask: &[i64], from: usize, count: usize) -> i32 {
    (0..count).filter(|i| bit(mask, from + i)).fold(0, |acc, i| acc | 1 << i)
}

/// Values packed `bits` wide, none of them across two longs.
pub(super) fn pack(values: impl ExactSizeIterator<Item = u32>, bits: u32) -> Vec<i64> {
    let per_long = (64 / bits) as usize;
    let mut out = vec![0i64; values.len().div_ceil(per_long)];
    for (i, v) in values.enumerate() {
        out[i / per_long] |= (u64::from(v) << ((i % per_long) as u32 * bits)) as i64;
    }
    out
}

/// One section of a 1.17 chunk, written for 1.16 into `keep` or skipped.
fn section(r: &mut Reader, keep: Option<&mut Writer>) -> Result<()> {
    let non_air = r.i16()?;
    let bits = u32::from(r.u8()?);
    if bits == 0 || bits > 32 {
        return Err(err(format!("a section {bits} bits wide")));
    }
    if bits <= 8 {
        let palette = r.list(|r| r.varint())?;
        let longs = r.long_array_raw()?;
        if let Some(w) = keep {
            w.i16(non_air).u8(bits as u8).varint(palette.len() as i32);
            for state in palette {
                w.varint(block_state(state));
            }
            w.long_array_raw(longs);
        }
    } else {
        let longs = r.long_array()?;
        if let Some(w) = keep {
            let states = unpack(&longs, bits, BLOCKS_PER_SECTION);
            w.i16(non_air).u8(DIRECT_BITS as u8);
            w.long_array(&pack(states.into_iter().map(|s| block_state(s as i32) as u32), DIRECT_BITS));
        }
    }
    Ok(())
}

/// A height map counted from Y 0 and no higher than 1.16 goes.
fn height_map(longs: &[i64], world: World) -> Vec<i64> {
    let bits = bits_for(world.height as u32 + 1).clamp(1, 32);
    let heights = unpack(longs, bits, 256);
    pack(heights.into_iter().map(|h| (h as i32 + world.min_y).clamp(0, TOP) as u32), 9)
}

/// LEVEL_CHUNK: the sixteen sections from Y 0 up, with the blocks, biomes, height maps and
/// block entities that go with them.
fn level_chunk(p: &[u8], world: World) -> Result<Vec<u8>> {
    let mut r = Reader::new(p);
    let (x, z) = (r.i32()?, r.i32()?);
    let mask = r.long_array()?;
    let mut heightmaps = nbt::read_named_optional(&mut r)?;
    let biomes = r.list(|r| r.varint())?;
    let mut sr = Reader::new(r.byte_array()?);
    let below = world.sections_below();
    let mut sections = Writer::with_capacity(sr.len());
    let mut old_mask = 0i32;
    for i in (0..mask.len() * 64).filter(|i| bit(&mask, *i)) {
        if (below..below + SECTIONS).contains(&i) {
            old_mask |= 1 << (i - below);
            section(&mut sr, Some(&mut sections))?;
        } else {
            section(&mut sr, None)?;
        }
    }
    if let Some(Tag::Compound(maps)) = &mut heightmaps {
        for (_, map) in maps.iter_mut() {
            if let Tag::LongArray(longs) = map {
                *longs = height_map(longs, world);
            }
        }
    }
    let mut w = Writer::with_capacity(p.len());
    w.i32(x).i32(z).bool(true).varint(old_mask);
    match &heightmaps {
        Some(tag) => nbt::write_named(&mut w, tag),
        None => {
            w.u8(0);
        }
    }
    // four by four by four blocks share a biome: 64 to a section
    w.varint(BIOMES as i32);
    let last = biomes.last().copied().unwrap_or(1);
    for i in 0..BIOMES {
        w.varint(biomes.get(below * 64 + i).copied().unwrap_or(last));
    }
    w.byte_array(&sections.buf);
    let n = r.varint()?;
    let mut entities = Writer::new();
    let mut kept = 0;
    for _ in 0..n.max(0) {
        let Some(tag) = nbt::read_named_optional(&mut r)? else { continue };
        if tag.get("y").and_then(Tag::as_i32).is_none_or(visible) {
            nbt::write_named(&mut entities, &tag);
            kept += 1;
        }
    }
    w.varint(kept).raw(&entities.buf);
    Ok(w.into_inner())
}

/// LIGHT_UPDATE: the light of the sections 1.16 has, and of the one below and above them.
fn light_update(p: &[u8], world: World) -> Result<Vec<u8>> {
    let mut r = Reader::new(p);
    let mut w = Writer::with_capacity(p.len());
    varint_copy(&mut r, &mut w)?;
    varint_copy(&mut r, &mut w)?;
    w.bool(r.bool()?); // trust the edges
    // a light mask starts one section below the world's first
    let from = world.sections_below();
    let masks = [r.long_array()?, r.long_array()?, r.long_array()?, r.long_array()?];
    for mask in &masks {
        w.varint(cut_mask(mask, from, LIGHT_SECTIONS));
    }
    // sky, then block: each a list of the sections its mask names
    for mask in &masks[..2] {
        let n = r.varint()?;
        let mut sections = (0..mask.len() * 64).filter(|i| bit(mask, *i));
        for _ in 0..n.max(0) {
            let light = r.byte_array()?;
            if sections.next().is_some_and(|i| (from..from + LIGHT_SECTIONS).contains(&i)) {
                w.byte_array(light);
            }
        }
    }
    Ok(w.into_inner())
}

/// SECTION_BLOCKS_UPDATE. `None` for a section 1.16 does not have.
fn section_blocks_update(p: &[u8]) -> Result<Option<Vec<u8>>> {
    let mut r = Reader::new(p);
    let section = r.i64()?;
    if !(0..SECTIONS as i64).contains(&(section << 44 >> 44)) {
        return Ok(None);
    }
    let mut w = Writer::with_capacity(p.len());
    w.i64(section).bool(r.bool()?);
    let n = varint_copy(&mut r, &mut w)?;
    for _ in 0..n.max(0) {
        let change = r.varlong()?;
        w.varlong(i64::from(block_state((change >> 12) as i32)) << 12 | change & 0xfff);
    }
    Ok(Some(w.into_inner()))
}

/// A packet that starts with a block's position (after `skip` varints): `None` when 1.16 has
/// no such block.
fn at_position(p: &[u8], skip: usize) -> Result<Option<Vec<u8>>> {
    let mut r = Reader::new(p);
    for _ in 0..skip {
        r.varint()?;
    }
    Ok(visible(position_y(r.i64()?)).then(|| p.to_vec()))
}

/// BLOCK_UPDATE and BLOCK_BREAK_ACK: a position, then the block's state.
fn block_update(p: &[u8]) -> Result<Option<Vec<u8>>> {
    let mut r = Reader::new(p);
    let position = r.i64()?;
    if !visible(position_y(position)) {
        return Ok(None);
    }
    let mut w = Writer::with_capacity(p.len());
    w.i64(position).varint(block_state(r.varint()?)).raw(r.remaining());
    Ok(Some(w.into_inner()))
}

/// BLOCK_EVENT (a chest opening, a note block playing): it names the kind of block.
fn block_event(p: &[u8]) -> Result<Option<Vec<u8>>> {
    let mut r = Reader::new(p);
    let position = r.i64()?;
    if !visible(position_y(position)) {
        return Ok(None);
    }
    let mut w = Writer::with_capacity(p.len());
    w.i64(position).raw(r.bytes(2)?);
    let Some(block) = same_name(&d::BLOCKS, &d::BLOCKS_REVERSE, r.varint()?) else { return Ok(None) };
    w.varint(block);
    Ok(Some(w.into_inner()))
}

/// LEVEL_EVENT: a block breaking names its state, a record playing its item.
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

/// A particle's data. Returns its 1.16 id, or `None` for one 1.16 cannot show (a vibration).
fn particle(id: i32, r: &mut Reader, w: &mut Writer) -> Result<Option<i32>> {
    match id {
        PARTICLE_BLOCK | PARTICLE_FALLING_DUST => {
            w.varint(block_state(r.varint()?));
        }
        PARTICLE_DUST => {
            w.raw(r.bytes(16)?);
        }
        PARTICLE_DUST_TRANSITION => {
            // the colour it starts with and its size; 1.16's dust does not change colour
            w.raw(r.bytes(16)?);
            r.bytes(12)?;
        }
        PARTICLE_ITEM => item(r, w)?,
        PARTICLE_VIBRATION => {
            r.bytes(8)?; // where it starts
            match r.string()?.trim_start_matches("minecraft:") {
                "block" => {
                    r.bytes(8)?;
                }
                "entity" => {
                    r.varint()?;
                }
                other => return Err(err(format!("vibration towards a {other}"))),
            }
            r.varint()?; // ticks
            return Ok(None);
        }
        _ => {}
    }
    Ok(Some(lookup(&d::PARTICLES, id, 0)))
}

/// LEVEL_PARTICLES. `None` for a particle 1.16 cannot show.
fn level_particles(p: &[u8]) -> Result<Option<Vec<u8>>> {
    let mut r = Reader::new(p);
    let id = r.i32()?;
    let head = r.bytes(1 + 24 + 12 + 4 + 4)?; // far, position, spread, speed, count
    let mut data = Writer::new();
    let Some(old) = particle(id, &mut r, &mut data)? else { return Ok(None) };
    let mut w = Writer::with_capacity(p.len());
    w.i32(old).raw(head).raw(&data.buf);
    Ok(Some(w.into_inner()))
}

/// SET_ENTITY_DATA for an entity of type `kind` (where this step has to know it).
fn entity_data(p: &[u8], kind: Option<i32>) -> Result<Vec<u8>> {
    let mut r = Reader::new(p);
    let mut w = Writer::with_capacity(p.len());
    varint_copy(&mut r, &mut w)?;
    loop {
        let index = r.u8()?;
        if index == 0xff {
            w.u8(index);
            break;
        }
        // values 1.16's stand-in for this entity has no place for
        let dropped = index == 7
            || match kind {
                Some(AXOLOTL) => (17..=19).contains(&index),
                Some(GLOW_SQUID) => index == 16,
                Some(GOAT) => index == 17,
                _ => false,
            };
        // 1.16's shulker has one more value in the middle; "ticks frozen" (7) is new to all
        let mut old_index = index;
        if kind == Some(SHULKER) && index >= 17 {
            old_index += 1;
        }
        if index > 7 {
            old_index -= 1;
        }
        let mut value = Writer::new();
        let ty = r.varint()?;
        value.varint(ty);
        match ty {
            0 | 7 => {
                value.raw(r.bytes(1)?);
            }
            1 => {
                let v = r.varint()?;
                // the block a minecart shows
                value.varint(if index == 11 && kind.is_some_and(|k| MINECARTS.contains(&k)) { block_state(v) } else { v });
            }
            11 | 17 => {
                varint_copy(&mut r, &mut value)?;
            }
            2 => {
                value.raw(r.bytes(4)?);
            }
            3 | 4 => string_copy(&mut r, &mut value)?,
            5 => {
                let present = r.bool()?;
                value.bool(present);
                if present {
                    string_copy(&mut r, &mut value)?;
                }
            }
            6 => item(&mut r, &mut value)?,
            8 => {
                value.raw(r.bytes(12)?);
            }
            9 => {
                value.raw(r.bytes(8)?);
            }
            10 => {
                let present = r.bool()?;
                value.bool(present);
                if present {
                    value.raw(r.bytes(8)?);
                }
            }
            12 => {
                let present = r.bool()?;
                value.bool(present);
                if present {
                    value.raw(r.bytes(16)?);
                }
            }
            13 => {
                // a block state, or 0 for none
                let state = r.varint()?;
                value.varint(if state == 0 { 0 } else { block_state(state) });
            }
            14 => nbt_copy(&mut r, &mut value)?,
            15 => {
                let id = r.varint()?;
                let mut data = Writer::new();
                match particle(id, &mut r, &mut data)? {
                    Some(old) => {
                        value.varint(old).raw(&data.buf);
                    }
                    None => {
                        value.varint(0);
                    }
                }
            }
            16 => {
                for _ in 0..3 {
                    varint_copy(&mut r, &mut value)?;
                }
            }
            18 => {
                // 1.17 put the goat's long jump in at 6
                let pose = r.varint()?;
                value.varint(match pose {
                    6 => 1,
                    pose if pose > 6 => pose - 1,
                    pose => pose,
                });
            }
            other => return Err(err(format!("entity value of type {other}"))),
        }
        if !dropped {
            w.u8(old_index).raw(&value.buf);
        }
    }
    Ok(w.into_inner())
}

/// ADD_ENTITY (everything that is not a mob). Returns the entity's id, its 1.17 type and the
/// packet; no packet for a type 1.16 has nothing for.
fn add_entity(p: &[u8]) -> Result<(i32, i32, Option<Vec<u8>>)> {
    let mut r = Reader::new(p);
    let mut w = Writer::with_capacity(p.len());
    let id = varint_copy(&mut r, &mut w)?;
    w.raw(r.bytes(16)?);
    let kind = r.varint()?;
    if kind == MARKER {
        return Ok((id, kind, None));
    }
    w.varint(lookup(&d::ENTITIES, kind, 0));
    w.raw(r.bytes(24)?);
    let (mut pitch, mut yaw) = (r.i8()?, r.i8()?);
    let mut data = r.i32()?;
    match kind {
        FALLING_BLOCK => data = block_state(data),
        ITEM_FRAME | GLOW_ITEM_FRAME => {
            // 1.16 turns a frame by these two angles, not by the side it hangs on
            let (p, y) = match data.rem_euclid(6) {
                0 => (90.0, 0.0),
                1 => (-90.0, 0.0),
                2 => (0.0, 180.0),
                4 => (0.0, 90.0),
                5 => (0.0, 270.0),
                _ => (0.0, 0.0),
            };
            pitch = (p * 256.0f32 / 360.0) as i32 as i8;
            yaw = (y * 256.0f32 / 360.0) as i32 as i8;
        }
        _ => {}
    }
    w.i8(pitch).i8(yaw).i32(data).raw(r.remaining());
    Ok((id, kind, Some(w.into_inner())))
}

/// ADD_MOB: (id, 1.17 type, packet).
fn add_mob(p: &[u8]) -> Result<(i32, i32, Vec<u8>)> {
    let mut r = Reader::new(p);
    let mut w = Writer::with_capacity(p.len());
    let id = varint_copy(&mut r, &mut w)?;
    w.raw(r.bytes(16)?);
    let kind = r.varint()?;
    w.varint(lookup(&d::ENTITIES, kind, 0)).raw(r.remaining());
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

/// AWARD_STATS: each statistic names a block, an item, a mob or one of the general counts.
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
            // 1.17 added one general count ("total world time", number 2) and renamed another
            8 => (id != 2).then(|| lookup(&d::STATISTICS, id, 0)),
            _ => None,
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

/// UPDATE_TAGS: 1.16 takes the block, item, fluid and entity tags, in that order, and nothing
/// else. A tag lists ids, and only the things 1.16 has are left in it.
fn update_tags(p: &[u8]) -> Result<Vec<u8>> {
    let mut r = Reader::new(p);
    let mut lists: [Option<Vec<u8>>; 4] = [None, None, None, None];
    let registries = r.varint()?;
    for _ in 0..registries.max(0) {
        let registry = r.string()?.trim_start_matches("minecraft:");
        let slot = ["block", "item", "fluid", "entity_type"].iter().position(|name| *name == registry);
        let mut w = Writer::new();
        let tags = varint_copy(&mut r, &mut w)?;
        for _ in 0..tags.max(0) {
            string_copy(&mut r, &mut w)?;
            let n = r.varint()?;
            let mut ids = Vec::new();
            for _ in 0..n.max(0) {
                let id = r.varint()?;
                let old = match slot {
                    Some(0) => same_name(&d::BLOCKS, &d::BLOCKS_REVERSE, id),
                    Some(1) => same_name(&d::ITEMS, &d::ITEMS_REVERSE, id),
                    Some(3) => same_name(&d::ENTITIES, &d::ENTITIES_REVERSE, id),
                    _ => Some(id),
                };
                ids.extend(old);
            }
            w.varint(ids.len() as i32);
            for id in ids {
                w.varint(id);
            }
        }
        if let Some(slot) = slot {
            lists[slot] = Some(w.into_inner());
        }
    }
    let mut w = Writer::with_capacity(p.len());
    for list in lists {
        match list {
            Some(list) => w.raw(&list),
            None => w.varint(0),
        };
    }
    Ok(w.into_inner())
}

/// SOUND and SOUND_ENTITY. `None` for a sound with nothing like it in 1.16.
fn sound(p: &[u8]) -> Result<Option<Vec<u8>>> {
    let mut r = Reader::new(p);
    let id = r.varint()?;
    if SILENT_SOUNDS.contains(&id) {
        return Ok(None);
    }
    let mut w = Writer::with_capacity(p.len());
    w.varint(lookup(&d::SOUNDS, id, 0)).raw(r.remaining());
    Ok(Some(w.into_inner()))
}

/// EXPLODE: the number of blocks blown up is a full number in 1.16.
fn explode(p: &[u8]) -> Result<Vec<u8>> {
    let mut r = Reader::new(p);
    let mut w = Writer::with_capacity(p.len() + 4);
    w.raw(r.bytes(16)?).i32(r.varint()?).raw(r.remaining());
    Ok(w.into_inner())
}

/// UPDATE_ATTRIBUTES: likewise the number of attributes.
fn update_attributes(p: &[u8]) -> Result<Vec<u8>> {
    let mut r = Reader::new(p);
    let mut w = Writer::with_capacity(p.len() + 4);
    varint_copy(&mut r, &mut w)?;
    w.i32(r.varint()?).raw(r.remaining());
    Ok(w.into_inner())
}

/// MAP_ITEM_DATA: 1.16 always lists the markers, says whether the map follows the player,
/// and lacks a few colours.
fn map_item_data(p: &[u8]) -> Result<Vec<u8>> {
    let mut r = Reader::new(p);
    let mut w = Writer::with_capacity(p.len() + 2);
    varint_copy(&mut r, &mut w)?;
    w.i8(r.i8()?).bool(true).bool(r.bool()?);
    if r.bool()? {
        let n = varint_copy(&mut r, &mut w)?;
        for _ in 0..n.max(0) {
            varint_copy(&mut r, &mut w)?;
            w.raw(r.bytes(3)?); // x, z, direction
            let named = r.bool()?;
            w.bool(named);
            if named {
                string_copy(&mut r, &mut w)?;
            }
        }
    } else {
        w.varint(0);
    }
    let columns = r.u8()?;
    w.u8(columns);
    if columns > 0 {
        w.raw(r.bytes(3)?); // rows, x, z
        let colours = r.byte_array()?;
        w.varint(colours.len() as i32);
        w.buf.extend(colours.iter().map(|c| MAP_COLOURS.iter().find(|(new, _)| new == c).map_or(*c, |(_, old)| *old)));
    }
    Ok(w.into_inner())
}

/// Whether 1.16 knows a sound or particle a biome names; it refuses to join over one it
/// does not.
fn known(names: &[&str], name: &str) -> bool {
    names.contains(&name.trim_start_matches("minecraft:"))
}

/// A biome as 1.16 reads it.
fn old_biome(biome: &mut Tag) {
    if biome.get("category").and_then(Tag::as_str) == Some("underground") {
        biome.insert("category", Tag::String("none".into()));
    }
    let Some(effects) = biome.get_mut("effects") else { return };
    let sound_of = |tag: &Tag| tag.as_str().or_else(|| tag.get("sound").and_then(Tag::as_str)).map(str::to_owned);
    for name in ["music", "ambient_sound", "additions_sound", "mood_sound"] {
        if effects.get(name).and_then(sound_of).is_some_and(|sound| !known(&d::OLD_SOUND_NAMES, &sound)) {
            effects.remove(name);
        }
    }
    let particle = effects.get("particle").and_then(|p| p.get("options")).and_then(|o| o.get("type")).and_then(Tag::as_str).map(str::to_owned);
    if particle.is_some_and(|particle| !known(&d::OLD_PARTICLE_NAMES, &particle)) {
        effects.remove("particle");
    }
}

/// What a registry in the login packet lists.
fn elements<'a>(registries: &'a mut Tag, name: &str) -> impl Iterator<Item = &'a mut Tag> {
    let list = registries.get_mut(name).and_then(|registry| registry.get_mut("value")).and_then(Tag::as_list_mut);
    list.into_iter().flatten().filter_map(|entry| entry.get_mut("element"))
}

/// LOGIN: the worlds no taller than 256 blocks, and the biomes as 1.16 reads them. Returns
/// the packet and the world the player is in.
fn login(p: &[u8]) -> Result<(Vec<u8>, World)> {
    let mut r = Reader::new(p);
    let mut w = Writer::with_capacity(p.len());
    w.i32(r.i32()?).bool(r.bool()?).u8(r.u8()?);
    // 1.16 has no "none" for the game mode played before
    w.i8(r.i8()?.max(0));
    let worlds = varint_copy(&mut r, &mut w)?;
    for _ in 0..worlds.max(0) {
        string_copy(&mut r, &mut w)?;
    }
    let mut registries = nbt::read_named_optional(&mut r)?.ok_or_else(|| err("login has no registries"))?;
    elements(&mut registries, "minecraft:worldgen/biome").for_each(old_biome);
    elements(&mut registries, "minecraft:dimension_type").for_each(lower);
    nbt::write_named(&mut w, &registries);
    let mut dimension = nbt::read_named_optional(&mut r)?.ok_or_else(|| err("login has no dimension"))?;
    let world = World::of(&dimension);
    lower(&mut dimension);
    nbt::write_named(&mut w, &dimension);
    w.raw(r.remaining());
    Ok((w.into_inner(), world))
}

/// RESPAWN: (packet, the world the player is now in).
fn respawn(p: &[u8]) -> Result<(Vec<u8>, World)> {
    let mut r = Reader::new(p);
    let mut dimension = nbt::read_named_optional(&mut r)?.ok_or_else(|| err("respawn has no dimension"))?;
    let world = World::of(&dimension);
    lower(&mut dimension);
    let mut w = Writer::with_capacity(p.len());
    nbt::write_named(&mut w, &dimension);
    w.raw(r.remaining());
    Ok((w.into_inner(), world))
}

/// RESOURCE_PACK: 1.16 is not told whether the pack is required, or why.
fn resource_pack(p: &[u8]) -> Result<Vec<u8>> {
    let mut r = Reader::new(p);
    let mut w = Writer::with_capacity(p.len());
    string_copy(&mut r, &mut w)?;
    string_copy(&mut r, &mut w)?;
    Ok(w.into_inner())
}

/// A packet with `action` in front: what 1.16's one title, border or combat packet is doing.
fn with_action(action: i32, p: &[u8]) -> Vec<u8> {
    let mut w = Writer::with_capacity(p.len() + 1);
    w.varint(action).raw(p);
    w.into_inner()
}

/// The 1.17 number of a 1.16 serverbound play packet (all but the click confirmation).
fn server_id(id: i32) -> i32 {
    if (CONTAINER_ACK..=PLAYER_INPUT).contains(&id) { id - 1 } else { id }
}

/// CONTAINER_CLICK: 1.17 has no transaction number, and wants the slots the client thinks it
/// changed and what it now holds. 1.16 only says what it clicked: that is sent as held, and
/// the server corrects the client where it differs.
fn container_click(p: &[u8]) -> Result<Vec<u8>> {
    let mut r = Reader::new(p);
    let mut w = Writer::with_capacity(p.len());
    w.u8(r.u8()?).i16(r.i16()?).i8(r.i8()?);
    r.i16()?; // transaction
    varint_copy(&mut r, &mut w)?; // mode
    w.varint(0);
    item_with(&mut r, &mut w, item_id_to_server)?;
    Ok(w.into_inner())
}

fn edit_book(p: &[u8]) -> Result<Vec<u8>> {
    let mut r = Reader::new(p);
    let mut w = Writer::with_capacity(p.len());
    item_with(&mut r, &mut w, item_id_to_server)?;
    w.raw(r.remaining());
    Ok(w.into_inner())
}

fn set_creative_slot(p: &[u8]) -> Result<Vec<u8>> {
    let mut r = Reader::new(p);
    let mut w = Writer::with_capacity(p.len());
    w.i16(r.i16()?);
    item_with(&mut r, &mut w, item_id_to_server)?;
    Ok(w.into_inner())
}

#[derive(Default)]
pub struct V1_17To1_16_4 {
    world: World,
    /// The 1.17 type of each entity whose values differ in 1.16.
    kinds: HashMap<i32, i32>,
    /// Answers to pings that 1.16 could not be asked for.
    replies: Vec<(State, Packet)>,
}

impl V1_17To1_16_4 {
    pub fn new() -> Self {
        Self::default()
    }

    fn remember(&mut self, id: i32, kind: i32) {
        if matches!(kind, AXOLOTL | GLOW_SQUID | GOAT | SHULKER) || MINECARTS.contains(&kind) {
            self.kinds.insert(id, kind);
        } else {
            self.kinds.remove(&id);
        }
    }

    fn play_clientbound(&mut self, pkt: &mut Packet, out: &mut Vec<Packet>) -> TResult {
        let p = &pkt.payload[..];
        let e = |e: DecodeError| format!("clientbound 0x{:02x}: {e}", pkt.id);
        let Some(id) = usize::try_from(pkt.id).ok().and_then(|i| OLD_ID.get(i)).filter(|id| **id >= 0).map(|id| i32::from(*id)) else {
            return Ok(()); // 1.16 has no such packet (a sculk sensor's vibration)
        };
        let payload = match pkt.id {
            LEVEL_CHUNK => Some(level_chunk(p, self.world).map_err(e)?),
            LIGHT_UPDATE => Some(light_update(p, self.world).map_err(e)?),
            SECTION_BLOCKS_UPDATE => section_blocks_update(p).map_err(e)?,
            BLOCK_UPDATE | BLOCK_BREAK_ACK => block_update(p).map_err(e)?,
            BLOCK_EVENT => block_event(p).map_err(e)?,
            BLOCK_ENTITY_DATA => at_position(p, 0).map_err(e)?,
            BLOCK_DESTRUCTION => at_position(p, 1).map_err(e)?,
            LEVEL_EVENT => Some(level_event(p).map_err(e)?),
            LEVEL_PARTICLES => level_particles(p).map_err(e)?,
            LOGIN => {
                let (payload, world) = login(p).map_err(e)?;
                self.world = world;
                self.kinds.clear();
                Some(payload)
            }
            RESPAWN => {
                let (payload, world) = respawn(p).map_err(e)?;
                self.world = world;
                self.kinds.clear();
                Some(payload)
            }
            ADD_ENTITY => {
                let (entity, kind, payload) = add_entity(p).map_err(e)?;
                self.remember(entity, kind);
                payload
            }
            ADD_MOB => {
                let (entity, kind, payload) = add_mob(p).map_err(e)?;
                self.remember(entity, kind);
                Some(payload)
            }
            REMOVE_ENTITY => {
                // 1.16 takes a list
                let entity = Reader::new(p).varint().map_err(e)?;
                self.kinds.remove(&entity);
                let mut w = Writer::new();
                w.varint(1).varint(entity);
                Some(w.into_inner())
            }
            SET_ENTITY_DATA => {
                let entity = Reader::new(p).varint().map_err(e)?;
                Some(entity_data(p, self.kinds.get(&entity).copied()).map_err(e)?)
            }
            SET_EQUIPMENT => Some(set_equipment(p, item_id).map_err(e)?),
            CONTAINER_SET_CONTENT => Some(container_set_content(p).map_err(e)?),
            CONTAINER_SET_SLOT => Some(container_set_slot(p).map_err(e)?),
            COOLDOWN => Some(cooldown(p).map_err(e)?),
            MERCHANT_OFFERS => Some(merchant_offers(p, item_id).map_err(e)?),
            UPDATE_ADVANCEMENTS => Some(update_advancements(p, item_id).map_err(e)?),
            UPDATE_RECIPES => Some(super::memo::cached(11617, p, || update_recipes(p, item_id)).map_err(e)?),
            UPDATE_TAGS => Some(update_tags(p).map_err(e)?),
            AWARD_STATS => Some(award_stats(p).map_err(e)?),
            SOUND | SOUND_ENTITY => sound(p).map_err(e)?,
            EXPLODE => Some(explode(p).map_err(e)?),
            UPDATE_ATTRIBUTES => Some(update_attributes(p).map_err(e)?),
            MAP_ITEM_DATA => Some(map_item_data(p).map_err(e)?),
            RESOURCE_PACK => Some(resource_pack(p).map_err(e)?),
            // the last field is new: whether to leave a vehicle, or the angle to face
            PLAYER_POSITION => Some(p[..p.len().saturating_sub(1)].to_vec()),
            SET_DEFAULT_SPAWN_POSITION => Some(p[..p.len().min(8)].to_vec()),
            SET_TITLE_TEXT => Some(with_action(0, p)),
            SET_SUBTITLE_TEXT => Some(with_action(1, p)),
            SET_ACTION_BAR_TEXT => Some(with_action(2, p)),
            SET_TITLES_ANIMATION => Some(with_action(3, p)),
            // hide the title, or also forget it
            CLEAR_TITLES => Some(with_action(if p.first() == Some(&1) { 5 } else { 4 }, &[])),
            SET_BORDER_SIZE => Some(with_action(0, p)),
            SET_BORDER_LERP_SIZE => Some(with_action(1, p)),
            SET_BORDER_CENTER => Some(with_action(2, p)),
            INITIALIZE_BORDER => Some(with_action(3, p)),
            SET_BORDER_WARNING_DELAY => Some(with_action(4, p)),
            SET_BORDER_WARNING_DISTANCE => Some(with_action(5, p)),
            PLAYER_COMBAT_ENTER => Some(with_action(0, p)),
            PLAYER_COMBAT_END => Some(with_action(1, p)),
            PLAYER_COMBAT_KILL => Some(with_action(2, p)),
            PING => {
                let ping = Reader::new(p).i32().map_err(e)?;
                match i16::try_from(ping) {
                    // 1.16 answers a refused inventory transaction with the same number
                    Ok(number) => {
                        let mut w = Writer::new();
                        w.u8(0).i16(number).bool(false);
                        Some(w.into_inner())
                    }
                    Err(_) => {
                        self.replies.push((State::Play, Packet::new(PONG, ping.to_be_bytes().to_vec())));
                        None
                    }
                }
            }
            _ => Some(std::mem::take(&mut pkt.payload)),
        };
        if let Some(payload) = payload {
            out.push(Packet::new(id, payload));
        }
        Ok(())
    }

    fn play_serverbound(&mut self, pkt: &mut Packet, out: &mut Vec<Packet>) -> TResult {
        let p = &pkt.payload[..];
        let e = |e: DecodeError| format!("serverbound 0x{:02x}: {e}", pkt.id);
        let payload = match pkt.id {
            CONTAINER_ACK => {
                // the answer to a ping (above); 1.17 has no other use for it
                let mut r = Reader::new(p);
                let (window, number, accepted) = (r.i8().map_err(e)?, r.i16().map_err(e)?, r.bool().map_err(e)?);
                if window == 0 && accepted {
                    out.push(Packet::new(PONG, i32::from(number).to_be_bytes().to_vec()));
                }
                return Ok(());
            }
            CLIENT_INFORMATION => {
                // 1.17 also asks whether chat is filtered
                let mut out = p.to_vec();
                out.push(0);
                out
            }
            CONTAINER_CLICK => container_click(p).map_err(e)?,
            EDIT_BOOK => edit_book(p).map_err(e)?,
            SET_CREATIVE_MODE_SLOT => set_creative_slot(p).map_err(e)?,
            _ => std::mem::take(&mut pkt.payload),
        };
        out.push(Packet::new(server_id(pkt.id), payload));
        Ok(())
    }
}

impl Translator for V1_17To1_16_4 {
    fn from(&self) -> Version {
        Version { protocol: 755 }
    }
    fn to(&self) -> Version {
        Version { protocol: 754 }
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
    fn take_replies(&mut self) -> Vec<(State, Packet)> {
        std::mem::take(&mut self.replies)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Kelp, a block both versions have under different numbers.
    const KELP: i32 = 9720;
    const OLD_KELP: i32 = 9474;
    const TALL: World = World { min_y: -64, height: 384 };

    fn stack(w: &mut Writer, id: i32) {
        w.bool(true).varint(id).i8(1).u8(0); // no data
    }

    fn clientbound(step: &mut V1_17To1_16_4, id: i32, payload: Vec<u8>) -> Vec<Packet> {
        let mut out = Vec::new();
        step.clientbound(State::Play, &mut Packet::new(id, payload), &mut out).unwrap();
        out
    }

    fn serverbound(step: &mut V1_17To1_16_4, id: i32, payload: Vec<u8>) -> Vec<Packet> {
        let mut out = Vec::new();
        step.serverbound(State::Play, &mut Packet::new(id, payload), &mut out).unwrap();
        out
    }

    fn position(x: i64, y: i64, z: i64) -> i64 {
        (x & 0x3ff_ffff) << 38 | (z & 0x3ff_ffff) << 12 | y & 0xfff
    }

    #[test]
    fn packets_keep_their_meaning_under_1_16s_numbers() {
        let mut step = V1_17To1_16_4::new();
        // keep alive, and the last packet of each list
        assert_eq!(clientbound(&mut step, 33, vec![7])[0].id, 31);
        assert_eq!(OLD_ID[102], 91);
        // a sculk sensor's vibration has no place in 1.16
        assert!(clientbound(&mut step, 5, vec![1, 2, 3]).is_empty());
        assert!(clientbound(&mut step, 400, vec![]).is_empty());
        // serverbound: the click confirmation is gone from 1.17, so what follows it moves down
        assert_eq!(serverbound(&mut step, 6, vec![1])[0].id, 6);
        assert_eq!(serverbound(&mut step, 16, vec![1])[0].id, 15); // keep alive
        assert_eq!(serverbound(&mut step, 29, vec![1])[0].id, 28);
        assert_eq!(serverbound(&mut step, 30, vec![1])[0].id, 30);
        assert_eq!(serverbound(&mut step, 47, vec![1])[0].id, 47);
    }

    #[test]
    fn ids_become_what_1_16_has() {
        assert_eq!((block_state(0), block_state(1), block_state(KELP)), (0, 1, OLD_KELP));
        // deepslate is shown as blackstone, a goat as a sheep
        let deepslate = d::NEW_BLOCK_NAMES.iter().position(|n| *n == "deepslate").unwrap() as i32;
        let blackstone = d::OLD_BLOCK_NAMES.iter().position(|n| *n == "blackstone").unwrap() as i32;
        assert_eq!(lookup(&d::BLOCKS, deepslate, 0), blackstone);
        assert_eq!(same_name(&d::BLOCKS, &d::BLOCKS_REVERSE, deepslate), None);
        assert_eq!(lookup(&d::ENTITIES, GOAT, 0), 69);
        assert_eq!(lookup(&d::ENTITIES, AXOLOTL, 0), 90);
        // an item both have comes back as itself
        let diamond = d::NEW_ITEM_NAMES.iter().position(|n| *n == "diamond").unwrap() as i32;
        assert_eq!(d::OLD_ITEM_NAMES[item_id(diamond) as usize], "diamond");
        assert_eq!(item_id_to_server(item_id(diamond)), diamond);
        let spyglass = d::NEW_ITEM_NAMES.iter().position(|n| *n == "spyglass").unwrap() as i32;
        assert_eq!(same_name(&d::ITEMS, &d::ITEMS_REVERSE, spyglass), None);
        assert!((item_id(-1), item_id(1_000_000)) == (1, 1));
    }

    /// A 1.17 chunk of a tall world with sections 3, 4 and 5 (Y -16 to 31).
    fn tall_chunk() -> Vec<u8> {
        let mut w = Writer::new();
        w.i32(3).i32(-2);
        w.long_array(&[0b111000]);
        let mut maps = Tag::compound();
        // every column 70 blocks above the bottom: Y 6
        maps.insert("MOTION_BLOCKING", Tag::LongArray(pack((0..256).map(|_| 70), 9)));
        nbt::write_named(&mut w, &maps);
        w.varint(1536);
        for i in 0..1536 {
            w.varint(i / 64); // each section its own biome
        }
        let mut sections = Writer::new();
        for (palette, bits) in [(vec![0, 1], 4u32), (vec![0, KELP], 4), (vec![], 15)] {
            sections.i16(5).u8(bits as u8);
            if bits <= 8 {
                sections.varint(palette.len() as i32);
                for state in &palette {
                    sections.varint(*state);
                }
                sections.long_array(&pack((0..4096u32).map(|i| i % 2), bits));
            } else {
                sections.long_array(&pack((0..4096u32).map(|i| if i == 9 { KELP as u32 } else { 1 }), bits));
            }
        }
        w.byte_array(&sections.buf);
        w.varint(2);
        for y in [-5, 20] {
            let mut entity = Tag::compound();
            entity.insert("id", Tag::String("minecraft:chest".into()));
            entity.insert("y", Tag::Int(y));
            nbt::write_named(&mut w, &entity);
        }
        w.into_inner()
    }

    #[test]
    fn a_tall_chunk_is_cut_to_the_sixteen_sections_from_y_0() {
        let out = level_chunk(&tall_chunk(), TALL).unwrap();
        let mut r = Reader::new(&out);
        assert_eq!((r.i32().unwrap(), r.i32().unwrap()), (3, -2));
        assert!(r.bool().unwrap(), "1.16 is told the chunk is whole");
        // sections 4 and 5 of the tall world are the two lowest 1.16 has
        assert_eq!(r.varint().unwrap(), 0b11);
        let maps = nbt::read_named_optional(&mut r).unwrap().unwrap();
        let Some(Tag::LongArray(heights)) = maps.get("MOTION_BLOCKING") else { panic!("no height map") };
        assert_eq!(heights.len(), 37);
        assert!(unpack(heights, 9, 256).iter().all(|h| *h == 6));
        let biomes = r.list(|r| r.varint()).unwrap();
        assert_eq!((biomes.len(), biomes[0], biomes[64], biomes[1023]), (1024, 4, 5, 19));
        let mut sections = Reader::new(r.byte_array().unwrap());
        // the section with a palette: the same places, kelp under its 1.16 number
        assert_eq!((sections.i16().unwrap(), sections.u8().unwrap()), (5, 4));
        assert_eq!(sections.list(|r| r.varint()).unwrap(), [0, OLD_KELP]);
        assert_eq!(unpack(&sections.long_array().unwrap(), 4, 4096)[..4], [0, 1, 0, 1]);
        // the section without one
        assert_eq!((sections.i16().unwrap(), sections.u8().unwrap()), (5, 15));
        let states = unpack(&sections.long_array().unwrap(), 15, 4096);
        assert_eq!((states[8], states[9], states[10]), (1, OLD_KELP as u32, 1));
        assert!(sections.is_empty());
        // the chest below Y 0 is not sent
        assert_eq!(r.varint().unwrap(), 1);
        assert_eq!(nbt::read_named_optional(&mut r).unwrap().unwrap().get("y"), Some(&Tag::Int(20)));
        assert!(r.is_empty());
        // a world of 1.16's own height is left as it is
        let mut same = Writer::new();
        same.i32(0).i32(0).long_array(&[]).u8(0).varint(0).byte_array(&[]).varint(0);
        let out = level_chunk(&same.into_inner(), World::default()).unwrap();
        assert_eq!(out[..10], [0, 0, 0, 0, 0, 0, 0, 0, 1, 0]);
        for cut in 0..40 {
            assert!(level_chunk(&tall_chunk()[..cut], TALL).is_err(), "{cut}");
        }
    }

    #[test]
    fn light_is_cut_the_same_way() {
        let mut w = Writer::new();
        w.varint(3).varint(-2).bool(true);
        // sky light for sections -5 (bit 0), -1 (bit 4), 0 (bit 5) and 20 (bit 25)
        w.long_array(&[1 | 1 << 4 | 1 << 5 | 1 << 25]);
        w.long_array(&[1 << 6]);
        w.long_array(&[1 << 3 | 1 << 21]);
        w.long_array(&[]);
        w.varint(4);
        for fill in [1u8, 2, 3, 4] {
            w.byte_array(&[fill; 2048]);
        }
        w.varint(1).byte_array(&[9; 2048]);
        let out = light_update(&w.into_inner(), TALL).unwrap();
        let mut r = Reader::new(&out);
        assert_eq!((r.varint().unwrap(), r.varint().unwrap(), r.bool().unwrap()), (3, -2, true));
        // 1.16's bit 0 is the section below Y 0, bit 17 the one above Y 255
        assert_eq!([r.varint().unwrap(), r.varint().unwrap(), r.varint().unwrap(), r.varint().unwrap()], [0b11, 0b100, 1 << 17, 0]);
        for fill in [2u8, 3, 9] {
            assert_eq!(r.byte_array().unwrap(), [fill; 2048]);
        }
        assert!(r.is_empty());
    }

    #[test]
    fn blocks_outside_1_16s_height_are_not_sent() {
        let mut step = V1_17To1_16_4::new();
        let update = |y: i64, state: i32| {
            let mut w = Writer::new();
            w.i64(position(10, y, -3)).varint(state);
            w.into_inner()
        };
        assert!(clientbound(&mut step, BLOCK_UPDATE, update(-1, 1)).is_empty());
        assert!(clientbound(&mut step, BLOCK_UPDATE, update(256, 1)).is_empty());
        let out = clientbound(&mut step, BLOCK_UPDATE, update(255, KELP));
        assert_eq!((out[0].id, &out[0].payload), (11, &update(255, OLD_KELP)));
        // a block entity's data and a block cracking
        assert!(clientbound(&mut step, BLOCK_ENTITY_DATA, position(0, -20, 0).to_be_bytes().to_vec()).is_empty());
        assert_eq!(clientbound(&mut step, BLOCK_ENTITY_DATA, position(0, 20, 0).to_be_bytes().to_vec())[0].id, 9);
        let mut crack = vec![0x85, 0x01];
        crack.extend(position(0, 300, 0).to_be_bytes());
        assert!(clientbound(&mut step, BLOCK_DESTRUCTION, crack).is_empty());
        // several blocks of one section: section Y -1 is dropped, section Y 2 mapped
        let section = |y: i64| {
            let mut w = Writer::new();
            w.i64(5 << 42 | (7 & 0x3f_ffff) << 20 | y & 0xf_ffff).bool(false).varint(1).varlong(i64::from(KELP) << 12 | 0x123);
            w.into_inner()
        };
        assert!(clientbound(&mut step, SECTION_BLOCKS_UPDATE, section(-1)).is_empty());
        assert!(clientbound(&mut step, SECTION_BLOCKS_UPDATE, section(16)).is_empty());
        let out = clientbound(&mut step, SECTION_BLOCKS_UPDATE, section(2));
        let mut r = Reader::new(&out[0].payload);
        r.bytes(9).unwrap();
        assert_eq!((out[0].id, r.varint().unwrap(), r.varlong().unwrap()), (59, 1, i64::from(OLD_KELP) << 12 | 0x123));
    }

    #[test]
    fn entity_values_move_down_past_ticks_frozen() {
        let values = |entries: &[(u8, i32, &[u8])]| {
            let mut w = Writer::new();
            w.varint(40);
            for (index, ty, value) in entries {
                w.u8(*index).varint(*ty).raw(value);
            }
            w.u8(0xff);
            w.into_inner()
        };
        // any entity: 0 stays, 7 goes, 8 becomes 7; a goat's long jump (pose 6) and what follows
        let out = entity_data(&values(&[(0, 0, &[2]), (6, 18, &[6]), (7, 1, &[9]), (8, 2, &[0, 0, 0, 0]), (9, 18, &[7])]), None).unwrap();
        assert_eq!(out, values(&[(0, 0, &[2]), (6, 18, &[1]), (7, 2, &[0, 0, 0, 0]), (8, 18, &[6])]));
        // a goat is a sheep without the goat's own value; an axolotl a fish without its three
        assert_eq!(entity_data(&values(&[(16, 7, &[1]), (17, 7, &[1])]), Some(GOAT)).unwrap(), values(&[(15, 7, &[1])]));
        assert_eq!(entity_data(&values(&[(17, 1, &[2]), (18, 7, &[0]), (19, 7, &[1])]), Some(AXOLOTL)).unwrap(), values(&[]));
        assert_eq!(entity_data(&values(&[(16, 1, &[5])]), Some(GLOW_SQUID)).unwrap(), values(&[]));
        // 1.16's shulker has a value at 16 that 1.17 dropped
        assert_eq!(entity_data(&values(&[(16, 11, &[1]), (17, 0, &[3]), (18, 0, &[4])]), Some(SHULKER)).unwrap(), values(&[(15, 11, &[1]), (17, 0, &[3]), (18, 0, &[4])]));
        // the block in a minecart, the block an enderman carries, an item
        let kelp = [0xf8, 0x4b];
        let old_kelp = [0x82, 0x4a];
        assert_eq!(entity_data(&values(&[(11, 1, &kelp)]), Some(50)).unwrap(), values(&[(10, 1, &old_kelp)]));
        assert_eq!(entity_data(&values(&[(11, 1, &kelp)]), None).unwrap(), values(&[(10, 1, &kelp)]));
        assert_eq!(entity_data(&values(&[(16, 13, &kelp), (17, 13, &[0])]), None).unwrap(), values(&[(15, 13, &old_kelp), (16, 13, &[0])]));
        let diamond = d::NEW_ITEM_NAMES.iter().position(|n| *n == "diamond").unwrap() as i32;
        let (mut new, mut old) = (Writer::new(), Writer::new());
        stack(&mut new, diamond);
        stack(&mut old, item_id(diamond));
        assert_eq!(entity_data(&values(&[(8, 6, &new.buf)]), None).unwrap(), values(&[(7, 6, &old.buf)]));
        // a dust particle that changes colour keeps its first colour; a vibration is nothing
        let mut dust = vec![PARTICLE_DUST_TRANSITION as u8];
        dust.extend([1u8; 16]);
        dust.extend([2u8; 12]);
        let mut old_dust = vec![14u8];
        old_dust.extend([1u8; 16]);
        assert_eq!(entity_data(&values(&[(9, 15, &dust)]), None).unwrap(), values(&[(8, 15, &old_dust)]));
        assert!(entity_data(&values(&[(9, 99, &[])]), None).is_err());
        assert!(entity_data(&[1, 0], None).is_err());
    }

    #[test]
    fn the_step_remembers_which_entities_need_it() {
        let mut step = V1_17To1_16_4::new();
        let mob = |id: i32, kind: i32| {
            let mut w = Writer::new();
            w.varint(id).uuid(1).varint(kind).raw(&[0; 24 + 3 + 6]);
            w.into_inner()
        };
        let out = clientbound(&mut step, ADD_MOB, mob(40, GOAT));
        assert_eq!((out[0].id, out[0].payload[17]), (2, 69)); // a sheep
        let goat_values = vec![40, 17, 7, 1, 0xff];
        assert_eq!(clientbound(&mut step, SET_ENTITY_DATA, goat_values.clone())[0].payload, [40, 0xff]);
        // gone, and its number given to something else
        let out = clientbound(&mut step, REMOVE_ENTITY, vec![40]);
        assert_eq!((out[0].id, &out[0].payload[..]), (54, &[1u8, 40][..]));
        assert_eq!(clientbound(&mut step, SET_ENTITY_DATA, goat_values)[0].payload, [40, 16, 7, 1, 0xff]);
        // a marker is never shown; a falling block names its block; a frame is turned by angles
        let object = |kind: i32, data: i32| {
            let mut w = Writer::new();
            w.varint(41).uuid(1).varint(kind).raw(&[0; 24]).i8(0).i8(0).i32(data).raw(&[0; 6]);
            w.into_inner()
        };
        assert!(clientbound(&mut step, ADD_ENTITY, object(MARKER, 0)).is_empty());
        let out = clientbound(&mut step, ADD_ENTITY, object(FALLING_BLOCK, KELP));
        assert_eq!((out[0].payload[17], &out[0].payload[44..48]), (26, &OLD_KELP.to_be_bytes()[..]));
        let out = clientbound(&mut step, ADD_ENTITY, object(GLOW_ITEM_FRAME, 4));
        assert_eq!(out[0].payload[17..18], [38]);
        assert_eq!(out[0].payload[42..44], [0, 64]); // facing west: a quarter turn
        let out = clientbound(&mut step, ADD_ENTITY, object(ITEM_FRAME, 1));
        assert_eq!(out[0].payload[42..44], [(-64i8) as u8, 0]); // on the floor, facing up
    }

    #[test]
    fn tags_become_1_16s_four_lists() {
        let tag = |name: &str, ids: &[i32]| {
            let mut w = Writer::new();
            w.string(name).varint(ids.len() as i32);
            for id in ids {
                w.varint(*id);
            }
            w.into_inner()
        };
        let stone = d::NEW_ITEM_NAMES.iter().position(|n| *n == "stone").unwrap() as i32;
        let spyglass = d::NEW_ITEM_NAMES.iter().position(|n| *n == "spyglass").unwrap() as i32;
        let deepslate = d::NEW_BLOCK_NAMES.iter().position(|n| *n == "deepslate").unwrap() as i32;
        let mut w = Writer::new();
        w.varint(4);
        w.string("minecraft:item").varint(1).raw(&tag("minecraft:a", &[stone, spyglass]));
        w.string("minecraft:game_event").varint(1).raw(&tag("minecraft:vibrations", &[1, 2]));
        w.string("minecraft:block").varint(2).raw(&tag("minecraft:b", &[1, deepslate])).raw(&tag("minecraft:c", &[]));
        w.string("minecraft:entity_type").varint(1).raw(&tag("minecraft:d", &[GOAT, 74]));
        let out = update_tags(&w.into_inner()).unwrap();
        let mut want = Writer::new();
        want.varint(2).raw(&tag("minecraft:b", &[1])).raw(&tag("minecraft:c", &[]));
        want.varint(1).raw(&tag("minecraft:a", &[item_id(stone)]));
        want.varint(0); // no fluid tags were sent
        want.varint(1).raw(&tag("minecraft:d", &[69]));
        assert_eq!(out, want.buf);
    }

    #[test]
    fn split_packets_become_one_with_a_number_in_front() {
        let mut step = V1_17To1_16_4::new();
        let one = |step: &mut V1_17To1_16_4, id: i32, payload: &[u8]| {
            let out = clientbound(step, id, payload.to_vec());
            (out[0].id, out[0].payload.clone())
        };
        assert_eq!(one(&mut step, SET_TITLE_TEXT, b"\x04\"hi\""), (79, b"\x00\x04\"hi\"".to_vec()));
        assert_eq!(one(&mut step, SET_SUBTITLE_TEXT, &[9]), (79, vec![1, 9]));
        assert_eq!(one(&mut step, SET_ACTION_BAR_TEXT, &[9]), (79, vec![2, 9]));
        assert_eq!(one(&mut step, SET_TITLES_ANIMATION, &[0; 12]).1.len(), 13);
        assert_eq!(one(&mut step, CLEAR_TITLES, &[0]), (79, vec![4]));
        assert_eq!(one(&mut step, CLEAR_TITLES, &[1]), (79, vec![5]));
        assert_eq!(one(&mut step, SET_BORDER_SIZE, &[7; 8]).0, 61);
        for (id, action) in [(SET_BORDER_SIZE, 0), (SET_BORDER_LERP_SIZE, 1), (SET_BORDER_CENTER, 2), (INITIALIZE_BORDER, 3), (SET_BORDER_WARNING_DELAY, 4), (SET_BORDER_WARNING_DISTANCE, 5)] {
            assert_eq!(one(&mut step, id, &[7]), (61, vec![action, 7]));
        }
        for (id, action) in [(PLAYER_COMBAT_ENTER, 0), (PLAYER_COMBAT_END, 1), (PLAYER_COMBAT_KILL, 2)] {
            assert_eq!(one(&mut step, id, &[7]), (49, vec![action, 7]));
        }
    }

    #[test]
    fn small_layout_changes() {
        let mut step = V1_17To1_16_4::new();
        // the teleport's "leave the vehicle" and the spawn point's angle are new
        let mut teleport = vec![0u8; 34];
        teleport.push(1);
        assert_eq!(clientbound(&mut step, PLAYER_POSITION, teleport)[0].payload.len(), 34);
        assert_eq!(clientbound(&mut step, SET_DEFAULT_SPAWN_POSITION, vec![1; 12])[0].payload, [1; 8]);
        // counts that are full numbers in 1.16
        let mut explosion = vec![0u8; 16];
        explosion.extend([2, 1, 1, 1, 2, 2, 2]);
        explosion.extend([0; 12]);
        let out = explode(&explosion).unwrap();
        assert_eq!((out.len(), &out[16..20]), (16 + 4 + 6 + 12, &[0u8, 0, 0, 2][..]));
        assert_eq!(update_attributes(&[40, 1, 9, 9]).unwrap(), [40, 0, 0, 0, 1, 9, 9]);
        // a required resource pack with a reason
        let mut w = Writer::new();
        w.string("http://x").string("hash").bool(true).bool(true).string("\"why\"");
        let mut want = Writer::new();
        want.string("http://x").string("hash");
        assert_eq!(resource_pack(&w.into_inner()).unwrap(), want.buf);
        // a map without markers still says how many, and its new colours become old ones
        let mut w = Writer::new();
        w.varint(5).i8(2).bool(true).bool(false).u8(2).u8(1).u8(0).u8(0).byte_array(&[1, 236]);
        let mut want = Writer::new();
        want.varint(5).i8(2).bool(true).bool(true).varint(0).u8(2).u8(1).u8(0).u8(0).byte_array(&[1, 85]);
        assert_eq!(map_item_data(&w.into_inner()).unwrap(), want.buf);
        // sounds: one 1.16 has nothing for, and one it has under another number
        assert_eq!(sound(&[23, 0]).unwrap(), None);
        let cave = d::NEW_SOUND_NAMES.iter().position(|n| *n == "ambient.cave").unwrap() as u8;
        assert_eq!(sound(&[cave, 5]).unwrap().unwrap(), [d::OLD_SOUND_NAMES.iter().position(|n| *n == "ambient.cave").unwrap() as u8, 5]);
        // statistics: a mined block 1.16 lacks is left out, "total world time" too
        let deepslate = d::NEW_BLOCK_NAMES.iter().position(|n| *n == "deepslate").unwrap() as i32;
        let mut w = Writer::new();
        w.varint(4).varint(0).varint(deepslate).varint(3).varint(0).varint(1).varint(4).varint(8).varint(2).varint(5).varint(8).varint(3).varint(6);
        assert_eq!(award_stats(&w.into_inner()).unwrap(), [2, 0, 1, 4, 8, 2, 6]);
    }

    #[test]
    fn a_ping_is_asked_as_an_inventory_confirmation() {
        let mut step = V1_17To1_16_4::new();
        let out = clientbound(&mut step, PING, 300i32.to_be_bytes().to_vec());
        assert_eq!((out[0].id, &out[0].payload[..]), (17, &[0u8, 1, 44, 0][..]));
        // the client says "accepted" with the same number: that is the pong
        let out = serverbound(&mut step, CONTAINER_ACK, vec![0, 1, 44, 1]);
        assert_eq!((out[0].id, &out[0].payload[..]), (PONG, &300i32.to_be_bytes()[..]));
        // any other confirmation has no meaning to 1.17
        assert!(serverbound(&mut step, CONTAINER_ACK, vec![2, 0, 5, 1]).is_empty());
        // a number too large for 1.16 is answered here
        assert!(clientbound(&mut step, PING, 70_000i32.to_be_bytes().to_vec()).is_empty());
        let replies = step.take_replies();
        assert_eq!((replies.len(), replies[0].1.id, &replies[0].1.payload[..]), (1, PONG, &70_000i32.to_be_bytes()[..]));
        assert!(step.take_replies().is_empty());
    }

    #[test]
    fn what_the_client_sends() {
        let mut step = V1_17To1_16_4::new();
        let diamond = d::NEW_ITEM_NAMES.iter().position(|n| *n == "diamond").unwrap() as i32;
        // a click: window 2, slot 5, left button, transaction 77, mode 0, a diamond
        let mut w = Writer::new();
        w.u8(2).i16(5).i8(0).i16(77).varint(0);
        stack(&mut w, item_id(diamond));
        let mut want = Writer::new();
        want.u8(2).i16(5).i8(0).varint(0).varint(0);
        stack(&mut want, diamond);
        let out = serverbound(&mut step, CONTAINER_CLICK, w.into_inner());
        assert_eq!((out[0].id, &out[0].payload), (8, &want.buf));
        // settings gain "filter chat: no"
        assert_eq!(serverbound(&mut step, CLIENT_INFORMATION, vec![1, 2, 3])[0].payload, [1, 2, 3, 0]);
        // creative mode: an item by its 1.17 number
        let mut w = Writer::new();
        w.i16(36);
        stack(&mut w, item_id(diamond));
        let mut want = Writer::new();
        want.i16(36);
        stack(&mut want, diamond);
        assert_eq!(serverbound(&mut step, SET_CREATIVE_MODE_SLOT, w.into_inner())[0].payload, want.buf);
        assert!(step.serverbound(State::Play, &mut Packet::new(CONTAINER_CLICK, vec![1]), &mut Vec::new()).is_err());
    }

    #[test]
    fn the_login_fits_1_16() {
        let mut biome = Tag::compound();
        biome.insert("category", Tag::String("underground".into()));
        let mut effects = Tag::compound();
        let mut music = Tag::compound();
        music.insert("sound", Tag::String("minecraft:music.overworld.lush_caves".into()));
        effects.insert("music", music);
        effects.insert("ambient_sound", Tag::String("minecraft:ambient.cave".into()));
        let mut particle = Tag::compound();
        let mut options = Tag::compound();
        options.insert("type", Tag::String("minecraft:spore_blossom_air".into()));
        particle.insert("options", options);
        effects.insert("particle", particle);
        biome.insert("effects", effects);
        old_biome(&mut biome);
        assert_eq!(biome.get("category").and_then(Tag::as_str), Some("none"));
        let effects = biome.get("effects").unwrap();
        assert!(effects.get("music").is_none() && effects.get("particle").is_none());
        assert!(effects.get("ambient_sound").is_some());

        let dimension = |height: i32| {
            let mut tag = Tag::compound();
            tag.insert("min_y", Tag::Int(-64));
            tag.insert("height", Tag::Int(height));
            tag.insert("logical_height", Tag::Int(height));
            tag
        };
        let entry = |element: Tag| {
            let mut entry = Tag::compound();
            entry.insert("element", element);
            entry
        };
        let mut registries = Tag::compound();
        let mut dimensions = Tag::compound();
        dimensions.insert("value", Tag::List(vec![entry(dimension(384))]));
        registries.insert("minecraft:dimension_type", dimensions);
        let mut w = Writer::new();
        w.i32(9).bool(false).u8(1).i8(-1).varint(1).string("minecraft:overworld");
        nbt::write_named(&mut w, &registries);
        nbt::write_named(&mut w, &dimension(384));
        w.string("minecraft:overworld").raw(&[7; 12]);
        let (out, world) = login(&w.into_inner()).unwrap();
        assert_eq!((world.min_y, world.height, world.sections_below()), (-64, 384, 4));
        let mut r = Reader::new(&out);
        assert_eq!((r.i32().unwrap(), r.bool().unwrap(), r.u8().unwrap(), r.i8().unwrap()), (9, false, 1, 0));
        r.list(|r| r.string().map(|_| ())).unwrap();
        let registries = nbt::read_named_optional(&mut r).unwrap().unwrap();
        let listed = registries.get("minecraft:dimension_type").unwrap().get("value").unwrap().as_list().unwrap()[0].get("element").unwrap().clone();
        assert_eq!((listed.get("height"), listed.get("logical_height"), listed.get("min_y")), (Some(&Tag::Int(256)), Some(&Tag::Int(256)), Some(&Tag::Int(-64))));
        let current = nbt::read_named_optional(&mut r).unwrap().unwrap();
        assert_eq!(current.get("height"), Some(&Tag::Int(256)));
        assert_eq!(r.string().unwrap(), "minecraft:overworld");
        assert_eq!(r.remaining(), [7; 12]);
        // a respawn carries the same dimension
        let mut w = Writer::new();
        nbt::write_named(&mut w, &dimension(256));
        w.raw(&[1, 2, 3]);
        let (out, world) = respawn(&w.buf).unwrap();
        assert_eq!((out, world.height), (w.buf.clone(), 256));
    }
}
