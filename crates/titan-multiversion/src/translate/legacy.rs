//! What the steps from 1.12 down to 1.9 share.
//!
//! From 1.9 to 1.12 the game numbered blocks and items the same way (a block is its id << 4 |
//! its metadata, an item its id and a damage), wrote items, chunks and entity data alike, and
//! 1.9.4, 1.10 and 1.11 even number their clientbound packets the same. What each of these
//! versions adds is a handful of blocks, items and creatures, so each step names what changes
//! and these walkers find every place it appears.

use super::v1_17_1::{nbt_copy, string_copy, varint_copy};
use super::Packet;
use crate::proto::buf::{DecodeError, Reader, Result, Writer};
use crate::proto::nbt::{self, Tag};

// Clientbound packets of 1.11, 1.10 and 1.9.4 (1.12's are renumbered to these first).
pub const SPAWN_OBJECT: i32 = 0;
pub const SPAWN_MOB: i32 = 3;
pub const SPAWN_PLAYER: i32 = 5;
pub const BLOCK_ENTITY_DATA: i32 = 9;
pub const BLOCK_ACTION: i32 = 10;
pub const BLOCK_CHANGE: i32 = 11;
pub const CHAT: i32 = 15;
pub const MULTI_BLOCK_CHANGE: i32 = 16;
pub const OPEN_WINDOW: i32 = 19;
pub const WINDOW_ITEMS: i32 = 20;
pub const SET_SLOT: i32 = 22;
pub const CUSTOM_PAYLOAD: i32 = 24;
pub const CUSTOM_SOUND: i32 = 25;
pub const UNLOAD_CHUNK: i32 = 29;
pub const CHUNK_DATA: i32 = 32;
pub const EFFECT: i32 = 33;
pub const PARTICLES: i32 = 34;
pub const JOIN_GAME: i32 = 35;
pub const DESTROY_ENTITIES: i32 = 48;
pub const RESPAWN: i32 = 51;
pub const ENTITY_METADATA: i32 = 57;
pub const ENTITY_EQUIPMENT: i32 = 60;
pub const TITLE: i32 = 69;
pub const SOUND_EFFECT: i32 = 70;
pub const COLLECT_ITEM: i32 = 72;
// Serverbound.
pub const SB_CLICK_WINDOW: i32 = 7;
pub const SB_CUSTOM_PAYLOAD: i32 = 9;
pub const SB_RESOURCE_PACK: i32 = 22;
pub const SB_CREATIVE_ACTION: i32 = 24;
pub const SB_USE_ITEM_ON: i32 = 28;

/// Falling blocks, minecarts and the like.
pub const OBJECT_FALLING_BLOCK: u8 = 70;
pub const OBJECT_MINECART: u8 = 10;

// Particles that carry numbers.
pub const PARTICLE_ICON_CRACK: i32 = 36;
pub const PARTICLE_BLOCK_CRACK: i32 = 37;
pub const PARTICLE_BLOCK_DUST: i32 = 38;
pub const PARTICLE_FALLING_DUST: i32 = 46;

/// The note an item that a version lacks carries: the item it was (id << 16 | damage).
const ORIGINAL: &str = "Titan|Old";

pub fn err(msg: impl Into<String>) -> DecodeError {
    DecodeError::Other(msg.into())
}

/// What one step changes about blocks and items.
pub struct Changes {
    /// A block, as id << 4 | metadata.
    pub block: fn(u32) -> u32,
    /// An item (id, damage) → the one shown, or None if it stays.
    pub item: fn(i16, i16) -> Option<(i16, i16)>,
    /// Renames inside an item's data (a spawn egg's creature), down and back up.
    pub tag_down: fn(&mut Tag),
    pub tag_up: fn(&mut Tag),
}

pub fn keep_tag(_: &mut Tag) {}

/// A block as entity data and effects number it (id | metadata << 12), changed.
pub fn block_state_id(changes: &Changes, v: i32) -> i32 {
    let state = ((v as u32 & 0xfff) << 4) | ((v as u32 >> 12) & 15);
    let out = (changes.block)(state);
    ((out >> 4) | ((out & 15) << 12)) as i32
}

/// Copies an item (id, count, damage, data) with what the step changes.
pub fn item_down(r: &mut Reader, w: &mut Writer, changes: &Changes) -> Result<()> {
    let id = r.i16()?;
    if id < 0 {
        w.i16(id);
        return Ok(());
    }
    let count = r.i8()?;
    let damage = r.i16()?;
    let mut tag = nbt::read_named_optional(r)?;
    let (new_id, new_damage) = match (changes.item)(id, damage) {
        Some(shown) => {
            tag.get_or_insert_with(Tag::compound).insert(ORIGINAL, Tag::Int(i32::from(id) << 16 | i32::from(damage as u16)));
            shown
        }
        None => (id, damage),
    };
    if let Some(t) = tag.as_mut() {
        (changes.tag_down)(t);
    }
    w.i16(new_id).i8(count).i16(new_damage);
    write_tag(w, tag.as_ref());
    Ok(())
}

/// Copies an item from the client back, as it was before the step showed it otherwise.
pub fn item_up(r: &mut Reader, w: &mut Writer, changes: &Changes) -> Result<()> {
    let mut id = r.i16()?;
    if id < 0 {
        w.i16(id);
        return Ok(());
    }
    let count = r.i8()?;
    let mut damage = r.i16()?;
    let mut tag = nbt::read_named_optional(r)?;
    if let Some(t) = tag.as_mut() {
        if let Some(original) = t.remove(ORIGINAL).and_then(|v| v.as_i32()) {
            id = (original >> 16) as i16;
            damage = original as i16;
        }
        (changes.tag_up)(t);
    }
    if tag.as_ref().is_some_and(|t| matches!(t, Tag::Compound(e) if e.is_empty())) {
        tag = None;
    }
    w.i16(id).i8(count).i16(damage);
    write_tag(w, tag.as_ref());
    Ok(())
}

pub fn write_tag(w: &mut Writer, tag: Option<&Tag>) {
    match tag {
        Some(t) => nbt::write_named(w, t),
        None => {
            w.u8(0);
        }
    }
}

/// WINDOW_ITEMS, SET_SLOT and ENTITY_EQUIPMENT.
pub fn window_items(p: &[u8], changes: &Changes) -> Result<Vec<u8>> {
    let mut r = Reader::new(p);
    let mut w = Writer::with_capacity(p.len());
    w.u8(r.u8()?);
    let n = r.i16()?;
    w.i16(n);
    for _ in 0..n.max(0) {
        item_down(&mut r, &mut w, changes)?;
    }
    Ok(w.into_inner())
}

pub fn set_slot(p: &[u8], changes: &Changes) -> Result<Vec<u8>> {
    let mut r = Reader::new(p);
    let mut w = Writer::with_capacity(p.len());
    w.raw(r.bytes(3)?);
    item_down(&mut r, &mut w, changes)?;
    Ok(w.into_inner())
}

pub fn equipment(p: &[u8], changes: &Changes) -> Result<Vec<u8>> {
    let mut r = Reader::new(p);
    let mut w = Writer::with_capacity(p.len());
    varint_copy(&mut r, &mut w)?;
    varint_copy(&mut r, &mut w)?;
    item_down(&mut r, &mut w, changes)?;
    Ok(w.into_inner())
}

/// The trade list on "MC|TrList"; other plugin messages as they are.
pub fn custom_payload(p: &[u8], changes: &Changes) -> Result<Vec<u8>> {
    let mut r = Reader::new(p);
    if r.string()? != "MC|TrList" {
        return Ok(p.to_vec());
    }
    let mut w = Writer::with_capacity(p.len());
    w.string("MC|TrList").i32(r.i32()?);
    let n = r.u8()?;
    w.u8(n);
    for _ in 0..n {
        item_down(&mut r, &mut w, changes)?;
        item_down(&mut r, &mut w, changes)?;
        let third = r.bool()?;
        w.bool(third);
        if third {
            item_down(&mut r, &mut w, changes)?;
        }
        w.raw(r.bytes(1 + 4 + 4)?);
    }
    Ok(w.into_inner())
}

/// Serverbound packets that carry an item, put back as they were.
pub fn serverbound_items(id: i32, p: &[u8], changes: &Changes) -> Result<Option<Vec<u8>>> {
    let mut r = Reader::new(p);
    let mut w = Writer::with_capacity(p.len() + 8);
    match id {
        SB_CLICK_WINDOW => {
            w.raw(r.bytes(1 + 2 + 1 + 2 + 1)?);
            item_up(&mut r, &mut w, changes)?;
        }
        SB_CREATIVE_ACTION => {
            w.raw(r.bytes(2)?);
            item_up(&mut r, &mut w, changes)?;
        }
        SB_CUSTOM_PAYLOAD => {
            let channel = r.string()?;
            if channel != "MC|BEdit" && channel != "MC|BSign" {
                return Ok(None);
            }
            w.string(channel);
            item_up(&mut r, &mut w, changes)?;
        }
        _ => return Ok(None),
    }
    w.raw(r.remaining());
    Ok(Some(w.into_inner()))
}

fn unpack(longs: &[i64], bits: u32) -> Vec<u32> {
    let mask = (1u64 << bits) - 1;
    (0..4096usize)
        .map(|i| {
            let at = i * bits as usize;
            let (word, offset) = (at / 64, (at % 64) as u32);
            let mut v = (longs.get(word).copied().unwrap_or(0) as u64) >> offset;
            if offset + bits > 64 {
                v |= (longs.get(word + 1).copied().unwrap_or(0) as u64) << (64 - offset);
            }
            (v & mask) as u32
        })
        .collect()
}

/// CHUNK_DATA up to its block entities: its blocks changed. Returns the packet without the list
/// of block entities, and that list.
pub fn chunk(p: &[u8], sky: bool, changes: &Changes, with_entities: bool) -> Result<(Writer, Vec<Tag>)> {
    let mut r = Reader::new(p);
    let mut w = Writer::with_capacity(p.len());
    w.raw(r.bytes(8)?);
    let full = r.bool()?;
    w.bool(full);
    let mask = varint_copy(&mut r, &mut w)?;
    let mut sr = Reader::new(r.byte_array()?);
    let mut s = Writer::with_capacity(sr.len());
    for y in 0..16 {
        if mask & 1 << y == 0 {
            continue;
        }
        let bits = u32::from(sr.u8()?);
        s.u8(bits as u8);
        let n = sr.varint()?;
        s.varint(n);
        for _ in 0..n.max(0) {
            s.varint((changes.block)(sr.varint()? as u32) as i32);
        }
        let longs = sr.long_array()?;
        if n == 0 && bits > 0 {
            let states = unpack(&longs, bits).into_iter().map(|v| (changes.block)(v));
            s.long_array(&super::v1_15::pack_spanning(states, bits));
        } else {
            s.long_array(&longs);
        }
        s.raw(sr.bytes(2048 * if sky { 2 } else { 1 })?);
    }
    s.raw(sr.remaining()); // biomes
    w.byte_array(&s.buf);
    let mut entities = Vec::new();
    if with_entities {
        let n = r.varint()?;
        for _ in 0..n.max(0) {
            if let Some(tag) = nbt::read_named_optional(&mut r)? {
                entities.push(tag);
            }
        }
    }
    Ok((w, entities))
}

pub fn write_entities(w: &mut Writer, entities: &[Tag]) {
    w.varint(entities.len() as i32);
    for tag in entities {
        nbt::write_named(w, tag);
    }
}

pub fn block_change(p: &[u8], changes: &Changes) -> Result<Vec<u8>> {
    let mut r = Reader::new(p);
    let mut w = Writer::with_capacity(p.len());
    w.i64(r.i64()?).varint((changes.block)(r.varint()? as u32) as i32);
    Ok(w.into_inner())
}

pub fn multi_block_change(p: &[u8], changes: &Changes) -> Result<Vec<u8>> {
    let mut r = Reader::new(p);
    let mut w = Writer::with_capacity(p.len());
    w.raw(r.bytes(8)?);
    let n = varint_copy(&mut r, &mut w)?;
    for _ in 0..n.max(0) {
        w.raw(r.bytes(2)?);
        w.varint((changes.block)(r.varint()? as u32) as i32);
    }
    Ok(w.into_inner())
}

pub fn block_action(p: &[u8], changes: &Changes) -> Result<Vec<u8>> {
    let mut r = Reader::new(p);
    let mut w = Writer::with_capacity(p.len());
    w.raw(r.bytes(10)?);
    let block = r.varint()?;
    w.varint(((changes.block)((block as u32) << 4) >> 4) as i32);
    Ok(w.into_inner())
}

pub fn effect(p: &[u8], changes: &Changes) -> Result<Vec<u8>> {
    let mut r = Reader::new(p);
    let mut w = Writer::with_capacity(p.len());
    let event = r.i32()?;
    w.i32(event).raw(r.bytes(8)?);
    let data = r.i32()?;
    w.i32(match event {
        2001 => block_state_id(changes, data),
        1010 => (changes.item)(data as i16, 0).map_or(data, |(id, _)| i32::from(id)),
        _ => data,
    });
    w.raw(r.remaining());
    Ok(w.into_inner())
}

/// PARTICLES: the blocks and items in their numbers changed; `id` renumbers the particle.
pub fn particles(p: &[u8], changes: &Changes, id: fn(i32) -> i32) -> Result<Vec<u8>> {
    let mut r = Reader::new(p);
    let mut w = Writer::with_capacity(p.len());
    let particle = r.i32()?;
    w.i32(id(particle)).raw(r.bytes(1 + 4 * 7 + 4)?);
    match particle {
        PARTICLE_ICON_CRACK => {
            let (item, damage) = (r.varint()?, r.varint()?);
            let (item, damage) = (changes.item)(item as i16, damage as i16).map_or((item, damage), |(i, d)| (i32::from(i), i32::from(d)));
            w.varint(item).varint(damage);
        }
        PARTICLE_BLOCK_CRACK | PARTICLE_BLOCK_DUST | PARTICLE_FALLING_DUST => {
            w.varint(block_state_id(changes, r.varint()?));
        }
        _ => {}
    }
    w.raw(r.remaining());
    Ok(w.into_inner())
}

/// SPAWN_OBJECT: a falling block's block changed. Returns the entity, its type and the packet.
pub fn spawn_object(p: &[u8], changes: &Changes) -> Result<(i32, u8, Vec<u8>)> {
    let mut r = Reader::new(p);
    let mut w = Writer::with_capacity(p.len());
    let id = varint_copy(&mut r, &mut w)?;
    w.raw(r.bytes(16)?);
    let ty = r.u8()?;
    w.u8(ty).raw(r.bytes(24 + 2)?);
    let data = r.i32()?;
    w.i32(if ty == OBJECT_FALLING_BLOCK { block_state_id(changes, data) } else { data });
    w.raw(r.remaining());
    Ok((id, ty, w.into_inner()))
}

/// One entity value.
#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub index: u8,
    pub ty: i32,
    pub value: Vec<u8>,
}

impl Entry {
    pub fn varint(index: u8, v: i32) -> Self {
        let mut w = Writer::new();
        w.varint(v);
        Entry { index, ty: 1, value: w.into_inner() }
    }
    pub fn byte(index: u8, v: u8) -> Self {
        Entry { index, ty: 0, value: vec![v] }
    }
    pub fn as_varint(&self) -> i32 {
        Reader::new(&self.value).varint().unwrap_or(0)
    }
    pub fn as_bool(&self) -> bool {
        self.value.first().is_some_and(|b| *b != 0)
    }
}

/// Reads a list of entity values (ended by 0xff), with blocks and items changed as it goes.
pub fn read_data(r: &mut Reader, changes: &Changes, minecart: bool) -> Result<Vec<Entry>> {
    // a minecart's block is its value 9 in 1.10 to 1.12
    let mut out = Vec::new();
    loop {
        let index = r.u8()?;
        if index == 0xff {
            return Ok(out);
        }
        let ty = r.varint()?;
        let mut v = Writer::new();
        match ty {
            0 | 6 => {
                v.raw(r.bytes(1)?);
            }
            1 => {
                // a minecart's block, as id | metadata << 12
                let n = r.varint()?;
                v.varint(if minecart && index == 9 { block_state_id(changes, n) } else { n });
            }
            2 => {
                v.raw(r.bytes(4)?);
            }
            3 | 4 => string_copy(r, &mut v)?,
            5 => item_down(r, &mut v, changes)?,
            7 => {
                v.raw(r.bytes(12)?);
            }
            8 => {
                v.raw(r.bytes(8)?);
            }
            9 => {
                let present = r.bool()?;
                v.bool(present);
                if present {
                    v.raw(r.bytes(8)?);
                }
            }
            10 => {
                varint_copy(r, &mut v)?;
            }
            11 => {
                let present = r.bool()?;
                v.bool(present);
                if present {
                    v.raw(r.bytes(16)?);
                }
            }
            12 => {
                let state = r.varint()?;
                v.varint(if state == 0 { 0 } else { block_state_id(changes, state) });
            }
            13 => nbt_copy(r, &mut v)?,
            other => return Err(err(format!("entity value of type {other}"))),
        }
        out.push(Entry { index, ty, value: v.into_inner() });
    }
}

pub fn write_data(w: &mut Writer, entries: &[Entry]) {
    for e in entries {
        w.u8(e.index).varint(e.ty).raw(&e.value);
    }
    w.u8(0xff);
}

/// The packets of a step that are only renumbered: `table[new id]` is the old one (-1: none).
pub fn renumber(table: &[i32], pkt: &mut Packet, out: &mut Vec<Packet>) {
    if let Some(&id) = table.get(pkt.id as usize) {
        if id >= 0 {
            out.push(Packet::new(id, std::mem::take(&mut pkt.payload)));
        }
    }
}

/// The dimension a JOIN_GAME (1.9.1 and later) or RESPAWN is for: true where there is sky.
pub fn sky_of(id: i32, p: &[u8]) -> bool {
    let at = if id == JOIN_GAME { 5 } else { 0 };
    Reader::new(p.get(at..).unwrap_or(&[])).i32().map_or(true, |d| d == 0)
}
