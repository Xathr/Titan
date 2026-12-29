//! 1.13.2 (404) ↔ 1.13.1 (401) ↔ 1.13 (393).
//!
//! 1.13.2 wrote an item as "present", then its number as a varint; 1.13.1 and 1.13 write its
//! number as a short, -1 for none. 1.13.1 added the dead coral blocks, which moved block and
//! item numbers on, a few statistics, two command arguments (a column position and a world)
//! and an arrow's owner in its entity data; and editing a book says which hand holds it.
//!
//! Both steps walk the same packets (everything that carries an item or a block) with what
//! changes between them: how an item is read and written, and what a block, item, sound or
//! statistic is numbered.

use super::super::data_1_13 as d;
use super::super::v1_16_4::{lookup, same_name};
use super::super::v1_17_1::{nbt_copy, string_copy, varint_copy};
use super::super::{Packet, State, TResult, Translator};
use crate::proto::buf::{DecodeError, Reader, Result, Writer};
use crate::proto::version::Version;
use std::collections::HashMap;

// Clientbound play packets of 1.13.x.
const SPAWN_OBJECT: i32 = 0;
const SPAWN_MOB: i32 = 3;
const SPAWN_PLAYER: i32 = 5;
const STATISTICS: i32 = 7;
const BLOCK_ACTION: i32 = 10;
const BLOCK_CHANGE: i32 = 11;
const MULTI_BLOCK_CHANGE: i32 = 15;
const COMMAND_LIST: i32 = 17;
const WINDOW_ITEMS: i32 = 21;
const SET_SLOT: i32 = 23;
const CUSTOM_PAYLOAD: i32 = 25;
const CHUNK_DATA: i32 = 34;
const EFFECT: i32 = 35;
const PARTICLES: i32 = 36;
const DESTROY_ENTITIES: i32 = 53;
const ENTITY_METADATA: i32 = 63;
const ENTITY_EQUIPMENT: i32 = 66;
const SOUND_EFFECT: i32 = 77;
const ADVANCEMENTS: i32 = 81;
const UPDATE_RECIPES: i32 = 84;
const TAGS: i32 = 85;
// Serverbound.
const CLICK_WINDOW: i32 = 8;
const EDIT_BOOK: i32 = 11;
const CREATIVE_ACTION: i32 = 36;

// Particles that carry data, by 1.13's numbers (the same in all three).
const PARTICLE_BLOCK: i32 = 3;
const PARTICLE_DUST: i32 = 11;
const PARTICLE_FALLING_DUST: i32 = 20;
const PARTICLE_ITEM: i32 = 27;

// Objects (by 1.13's own list) whose data this cares about.
const OBJECT_MINECART: u8 = 10;
const OBJECT_FALLING_BLOCK: u8 = 70;
const OBJECT_ARROWS: [u8; 3] = [60, 91, 94];

/// 1.13's number for each 1.13.1 statistic (-1: none), in 1.13.1's order.
const STATISTICS_1_13: [i32; 58] = [
    0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, -1, -1, 22, -1, -1, -1, 23, 24, 25, 26, 27, 28, 29, 30, 31, 32, 33, 34, -1, 35, 36, 37, 38, 39, 40, 41, 42, 43, 44, 45, 46, 47, 48, 49, 50, 51,
];

/// What changes between two 1.13 versions, for the walkers below.
pub(crate) struct Ops {
    /// Copies an item from the newer version's layout to the older's.
    pub(crate) item: fn(&mut Reader, &mut Writer) -> Result<()>,
    pub(crate) block_state: fn(i32) -> i32,
    pub(crate) item_id: fn(i32) -> i32,
}

fn same(id: i32) -> i32 {
    id
}

/// 1.13.2's item (present, varint number, count, data) → 1.13.1's (short number or -1).
fn item_to_short(r: &mut Reader, w: &mut Writer) -> Result<()> {
    if !r.bool()? {
        w.i16(-1);
        return Ok(());
    }
    w.i16(r.varint()? as i16);
    w.i8(r.i8()?);
    nbt_copy(r, w)
}

/// 1.13.1's item → 1.13.2's.
fn item_from_short(r: &mut Reader, w: &mut Writer) -> Result<()> {
    let id = r.i16()?;
    if id < 0 {
        w.bool(false);
        return Ok(());
    }
    w.bool(true).varint(i32::from(id)).i8(r.i8()?);
    nbt_copy(r, w)
}

fn block_state_1_13(id: i32) -> i32 {
    lookup(&d::BLOCK_STATES, id, 0)
}

fn item_id_1_13(id: i32) -> i32 {
    lookup(&d::ITEMS, id, 1)
}

fn item_id_from_1_13(id: i32) -> i32 {
    lookup(&d::ITEMS_REVERSE, id, 1)
}

/// A 1.13.1 item, renumbered for 1.13.
fn item_short_1_13(r: &mut Reader, w: &mut Writer) -> Result<()> {
    let id = r.i16()?;
    if id < 0 {
        w.i16(-1);
        return Ok(());
    }
    w.i16(item_id_1_13(i32::from(id)) as i16).i8(r.i8()?);
    nbt_copy(r, w)
}

/// A 1.13 item, renumbered for 1.13.1.
fn item_short_from_1_13(r: &mut Reader, w: &mut Writer) -> Result<()> {
    let id = r.i16()?;
    if id < 0 {
        w.i16(-1);
        return Ok(());
    }
    w.i16(item_id_from_1_13(i32::from(id)) as i16).i8(r.i8()?);
    nbt_copy(r, w)
}

const TO_1_13_1: Ops = Ops { item: item_to_short, block_state: same, item_id: same };
const TO_1_13: Ops = Ops { item: item_short_1_13, block_state: block_state_1_13, item_id: item_id_1_13 };

fn err(msg: impl Into<String>) -> DecodeError {
    DecodeError::Other(msg.into())
}

pub(crate) fn items(p: &[u8], skip: usize, counted: bool, ops: &Ops) -> Result<Vec<u8>> {
    let mut r = Reader::new(p);
    let mut w = Writer::with_capacity(p.len());
    w.raw(r.bytes(skip)?);
    let n = if counted {
        let n = r.i16()?;
        w.i16(n);
        n.max(0)
    } else {
        1
    };
    for _ in 0..n {
        (ops.item)(&mut r, &mut w)?;
    }
    w.raw(r.remaining());
    Ok(w.into_inner())
}

pub(crate) fn equipment(p: &[u8], ops: &Ops) -> Result<Vec<u8>> {
    let mut r = Reader::new(p);
    let mut w = Writer::with_capacity(p.len());
    varint_copy(&mut r, &mut w)?;
    varint_copy(&mut r, &mut w)?;
    (ops.item)(&mut r, &mut w)?;
    Ok(w.into_inner())
}

fn particle_data(id: i32, r: &mut Reader, w: &mut Writer, ops: &Ops) -> Result<()> {
    match id {
        PARTICLE_BLOCK | PARTICLE_FALLING_DUST => {
            w.varint((ops.block_state)(r.varint()?));
        }
        PARTICLE_DUST => {
            w.raw(r.bytes(16)?);
        }
        PARTICLE_ITEM => (ops.item)(r, w)?,
        _ => {}
    }
    Ok(())
}

fn particles(p: &[u8], ops: &Ops) -> Result<Vec<u8>> {
    let mut r = Reader::new(p);
    let mut w = Writer::with_capacity(p.len());
    let id = r.i32()?;
    w.i32(id).raw(r.bytes(1 + 12 + 12 + 4 + 4)?);
    particle_data(id, &mut r, &mut w, ops)?;
    Ok(w.into_inner())
}

/// What a walker needs to know of an entity: its object type, if it is one.
type Objects = HashMap<i32, u8>;

/// A list of entity values (ended by 0xff). `arrow` drops an arrow's owner (1.13.1's index 7,
/// which 1.13 does not have).
fn data_list(r: &mut Reader, w: &mut Writer, object: Option<u8>, arrow_owner: bool, ops: &Ops) -> Result<()> {
    loop {
        let index = r.u8()?;
        if index == 0xff {
            w.u8(0xff);
            return Ok(());
        }
        let ty = r.varint()?;
        let mut v = Writer::new();
        match ty {
            0 | 7 => {
                v.raw(r.bytes(1)?);
            }
            1 => {
                let n = r.varint()?;
                // the block a minecart shows
                v.varint(if index == 9 && object == Some(OBJECT_MINECART) { (ops.block_state)(n) } else { n });
            }
            2 => {
                v.raw(r.bytes(4)?);
            }
            3 | 4 => string_copy(r, &mut v)?,
            5 => {
                let present = r.bool()?;
                v.bool(present);
                if present {
                    string_copy(r, &mut v)?;
                }
            }
            6 => (ops.item)(r, &mut v)?,
            8 => {
                v.raw(r.bytes(12)?);
            }
            9 => {
                v.raw(r.bytes(8)?);
            }
            10 => {
                let present = r.bool()?;
                v.bool(present);
                if present {
                    v.raw(r.bytes(8)?);
                }
            }
            11 => {
                varint_copy(r, &mut v)?;
            }
            12 => {
                let present = r.bool()?;
                v.bool(present);
                if present {
                    v.raw(r.bytes(16)?);
                }
            }
            13 => {
                let state = r.varint()?;
                v.varint(if state == 0 { 0 } else { (ops.block_state)(state) });
            }
            14 => nbt_copy(r, &mut v)?,
            15 => {
                let id = r.varint()?;
                v.varint(id);
                particle_data(id, r, &mut v, ops)?;
            }
            other => return Err(err(format!("entity value of type {other}"))),
        }
        let is_arrow = object.is_some_and(|o| OBJECT_ARROWS.contains(&o));
        let index = match index {
            7 if arrow_owner && is_arrow => continue,
            i if arrow_owner && is_arrow && i > 7 => i - 1,
            i => i,
        };
        w.u8(index).varint(ty).raw(&v.buf);
    }
}

fn metadata(p: &[u8], objects: &Objects, arrow_owner: bool, ops: &Ops) -> Result<Vec<u8>> {
    let mut r = Reader::new(p);
    let mut w = Writer::with_capacity(p.len());
    let entity = varint_copy(&mut r, &mut w)?;
    data_list(&mut r, &mut w, objects.get(&entity).copied(), arrow_owner, ops)?;
    Ok(w.into_inner())
}

fn spawn_with_data(p: &[u8], head: usize, ops: &Ops) -> Result<Vec<u8>> {
    let mut r = Reader::new(p);
    let mut w = Writer::with_capacity(p.len());
    varint_copy(&mut r, &mut w)?;
    w.raw(r.bytes(head)?);
    data_list(&mut r, &mut w, None, false, ops)?;
    Ok(w.into_inner())
}

/// The trade list, on its plugin channel; any other plugin message as it was.
fn custom_payload(p: &[u8], ops: &Ops) -> Result<Vec<u8>> {
    let mut r = Reader::new(p);
    let channel = r.string()?;
    if channel != "minecraft:trader_list" {
        return Ok(p.to_vec());
    }
    let mut w = Writer::with_capacity(p.len());
    w.string(channel).i32(r.i32()?);
    let n = r.u8()?;
    w.u8(n);
    for _ in 0..n {
        (ops.item)(&mut r, &mut w)?;
        (ops.item)(&mut r, &mut w)?;
        let third = r.bool()?;
        w.bool(third);
        if third {
            (ops.item)(&mut r, &mut w)?;
        }
        w.raw(r.bytes(1 + 4 + 4)?);
    }
    Ok(w.into_inner())
}

fn ingredient(r: &mut Reader, w: &mut Writer, ops: &Ops) -> Result<()> {
    let n = varint_copy(r, w)?;
    for _ in 0..n.max(0) {
        (ops.item)(r, w)?;
    }
    Ok(())
}

/// UPDATE_RECIPES in 1.13's layout (the id, then the kind).
fn recipes(p: &[u8], ops: &Ops) -> Result<Vec<u8>> {
    let mut r = Reader::new(p);
    let mut w = Writer::with_capacity(p.len());
    let n = varint_copy(&mut r, &mut w)?;
    for _ in 0..n.max(0) {
        string_copy(&mut r, &mut w)?;
        let kind = r.string()?;
        w.string(kind);
        match kind {
            "crafting_shapeless" => {
                string_copy(&mut r, &mut w)?;
                let n = varint_copy(&mut r, &mut w)?;
                for _ in 0..n.max(0) {
                    ingredient(&mut r, &mut w, ops)?;
                }
                (ops.item)(&mut r, &mut w)?;
            }
            "crafting_shaped" => {
                let width = varint_copy(&mut r, &mut w)?;
                let height = varint_copy(&mut r, &mut w)?;
                string_copy(&mut r, &mut w)?;
                for _ in 0..width.max(0).saturating_mul(height.max(0)) {
                    ingredient(&mut r, &mut w, ops)?;
                }
                (ops.item)(&mut r, &mut w)?;
            }
            "smelting" => {
                string_copy(&mut r, &mut w)?;
                ingredient(&mut r, &mut w, ops)?;
                (ops.item)(&mut r, &mut w)?;
                w.raw(r.bytes(4)?);
                varint_copy(&mut r, &mut w)?;
            }
            _ => {}
        }
    }
    Ok(w.into_inner())
}

/// ADVANCEMENTS: only an advancement's icon is an item.
pub(crate) fn advancements(p: &[u8], ops: &Ops) -> Result<Vec<u8>> {
    let mut r = Reader::new(p);
    let mut w = Writer::with_capacity(p.len());
    w.bool(r.bool()?); // reset
    let n = varint_copy(&mut r, &mut w)?;
    for _ in 0..n.max(0) {
        string_copy(&mut r, &mut w)?;
        let parent = r.bool()?;
        w.bool(parent);
        if parent {
            string_copy(&mut r, &mut w)?;
        }
        let display = r.bool()?;
        w.bool(display);
        if display {
            string_copy(&mut r, &mut w)?; // title
            string_copy(&mut r, &mut w)?; // description
            (ops.item)(&mut r, &mut w)?;
            varint_copy(&mut r, &mut w)?; // frame
            let flags = r.i32()?;
            w.i32(flags);
            if flags & 1 != 0 {
                string_copy(&mut r, &mut w)?; // background
            }
            w.raw(r.bytes(8)?); // where
        }
        let criteria = varint_copy(&mut r, &mut w)?;
        for _ in 0..criteria.max(0) {
            string_copy(&mut r, &mut w)?;
        }
        let requirements = varint_copy(&mut r, &mut w)?;
        for _ in 0..requirements.max(0) {
            let k = varint_copy(&mut r, &mut w)?;
            for _ in 0..k.max(0) {
                string_copy(&mut r, &mut w)?;
            }
        }
    }
    w.raw(r.remaining()); // removed, progress
    Ok(w.into_inner())
}

// ---------------------------------------------------------------------------------------------
// 1.13.2 → 1.13.1

/// 1.13.2 → 1.13.1: items as a short number.
#[derive(Default)]
pub struct V1_13_2To1_13_1;

impl V1_13_2To1_13_1 {
    fn play_clientbound(&mut self, pkt: &mut Packet) -> std::result::Result<Vec<u8>, DecodeError> {
        let p = &pkt.payload[..];
        let ops = &TO_1_13_1;
        Ok(match pkt.id {
            SPAWN_MOB => spawn_mob(p, ops)?,
            SPAWN_PLAYER => spawn_with_data(p, 16 + 24 + 2, ops)?,
            WINDOW_ITEMS => items(p, 1, true, ops)?,
            SET_SLOT => items(p, 3, false, ops)?,
            ENTITY_EQUIPMENT => equipment(p, ops)?,
            ENTITY_METADATA => metadata(p, &Objects::new(), false, ops)?,
            PARTICLES => particles(p, ops)?,
            CUSTOM_PAYLOAD => custom_payload(p, ops)?,
            ADVANCEMENTS => advancements(p, ops)?,
            UPDATE_RECIPES => recipes(p, ops)?,
            _ => std::mem::take(&mut pkt.payload),
        })
    }
}

/// SPAWN_MOB: id, uuid, type, position, angles, motion, then its data.
fn spawn_mob(p: &[u8], ops: &Ops) -> Result<Vec<u8>> {
    let mut r = Reader::new(p);
    let mut w = Writer::with_capacity(p.len());
    varint_copy(&mut r, &mut w)?;
    w.raw(r.bytes(16)?);
    varint_copy(&mut r, &mut w)?;
    w.raw(r.bytes(24 + 3 + 6)?);
    data_list(&mut r, &mut w, None, false, ops)?;
    Ok(w.into_inner())
}

fn serverbound_items(pkt: &mut Packet, item: fn(&mut Reader, &mut Writer) -> Result<()>, add_hand: bool) -> std::result::Result<Vec<u8>, DecodeError> {
    let p = &pkt.payload[..];
    let mut r = Reader::new(p);
    let mut w = Writer::with_capacity(p.len() + 1);
    match pkt.id {
        CLICK_WINDOW => {
            w.raw(r.bytes(1 + 2 + 1 + 2)?);
            varint_copy(&mut r, &mut w)?;
            item(&mut r, &mut w)?;
        }
        EDIT_BOOK => {
            item(&mut r, &mut w)?;
            w.bool(r.bool()?);
            if add_hand {
                w.varint(0); // the main hand: 1.13 edits only that one
            } else {
                w.raw(r.remaining());
            }
        }
        CREATIVE_ACTION => {
            w.raw(r.bytes(2)?);
            item(&mut r, &mut w)?;
        }
        _ => return Ok(std::mem::take(&mut pkt.payload)),
    }
    Ok(w.into_inner())
}

impl Translator for V1_13_2To1_13_1 {
    fn from(&self) -> Version {
        Version { protocol: 404 }
    }
    fn to(&self) -> Version {
        Version { protocol: 401 }
    }
    fn clientbound(&mut self, state: State, pkt: &mut Packet, out: &mut Vec<Packet>) -> TResult {
        let payload = if state == State::Play {
            self.play_clientbound(pkt).map_err(|e| format!("clientbound 0x{:02x}: {e}", pkt.id))?
        } else {
            std::mem::take(&mut pkt.payload)
        };
        out.push(Packet::new(pkt.id, payload));
        Ok(())
    }
    fn serverbound(&mut self, state: State, pkt: &mut Packet, out: &mut Vec<Packet>) -> TResult {
        let payload = if state == State::Play {
            serverbound_items(pkt, item_from_short, false).map_err(|e| format!("serverbound 0x{:02x}: {e}", pkt.id))?
        } else {
            std::mem::take(&mut pkt.payload)
        };
        out.push(Packet::new(pkt.id, payload));
        Ok(())
    }
}

// ---------------------------------------------------------------------------------------------
// 1.13.1 → 1.13

fn chunk_section(r: &mut Reader, w: &mut Writer, sky: bool) -> Result<()> {
    let bits = u32::from(r.u8()?);
    w.u8(bits as u8);
    if bits <= 8 {
        let n = varint_copy(r, w)?;
        for _ in 0..n.max(0) {
            w.varint(block_state_1_13(r.varint()?));
        }
        w.long_array_raw(r.long_array_raw()?);
    } else {
        // both have fewer than 16384 states: fourteen bits either way
        let longs = r.long_array()?;
        let mask = (1u64 << bits) - 1;
        let states = (0..4096usize).map(|i| {
            let at = i * bits as usize;
            let (word, offset) = (at / 64, (at % 64) as u32);
            let mut v = (longs.get(word).copied().unwrap_or(0) as u64) >> offset;
            if offset + bits > 64 {
                v |= (longs.get(word + 1).copied().unwrap_or(0) as u64) << (64 - offset);
            }
            block_state_1_13((v & mask) as i32) as u32
        });
        w.long_array(&super::super::v1_15::pack_spanning(states, bits));
    }
    w.raw(r.bytes(2048 * if sky { 2 } else { 1 })?);
    Ok(())
}

fn chunk_data(p: &[u8], sky: bool) -> Result<Vec<u8>> {
    let mut r = Reader::new(p);
    let mut w = Writer::with_capacity(p.len());
    w.raw(r.bytes(8)?);
    let full = r.bool()?;
    w.bool(full);
    let mask = varint_copy(&mut r, &mut w)?;
    let mut sr = Reader::new(r.byte_array()?);
    let mut sections = Writer::with_capacity(sr.len());
    for y in 0..16 {
        if mask & 1 << y != 0 {
            chunk_section(&mut sr, &mut sections, sky)?;
        }
    }
    sections.raw(sr.remaining()); // biomes
    w.byte_array(&sections.buf);
    w.raw(r.remaining());
    Ok(w.into_inner())
}

fn block_change(p: &[u8]) -> Result<Vec<u8>> {
    let mut r = Reader::new(p);
    let mut w = Writer::with_capacity(p.len());
    w.i64(r.i64()?).varint(block_state_1_13(r.varint()?));
    Ok(w.into_inner())
}

fn multi_block_change(p: &[u8]) -> Result<Vec<u8>> {
    let mut r = Reader::new(p);
    let mut w = Writer::with_capacity(p.len());
    w.raw(r.bytes(8)?);
    let n = varint_copy(&mut r, &mut w)?;
    for _ in 0..n.max(0) {
        w.raw(r.bytes(2)?);
        w.varint(block_state_1_13(r.varint()?));
    }
    Ok(w.into_inner())
}

fn block_action(p: &[u8]) -> Result<Vec<u8>> {
    let mut r = Reader::new(p);
    let mut w = Writer::with_capacity(p.len());
    w.raw(r.bytes(10)?);
    w.varint(lookup(&d::BLOCKS, r.varint()?, 1));
    Ok(w.into_inner())
}

fn effect(p: &[u8]) -> Result<Vec<u8>> {
    let mut r = Reader::new(p);
    let mut w = Writer::with_capacity(p.len());
    let event = r.i32()?;
    w.i32(event).raw(r.bytes(8)?);
    let data = r.i32()?;
    w.i32(match event {
        1010 => item_id_1_13(data),
        2001 => block_state_1_13(data),
        _ => data,
    });
    w.raw(r.remaining());
    Ok(w.into_inner())
}

fn spawn_object(p: &[u8]) -> Result<(i32, u8, Vec<u8>)> {
    let mut r = Reader::new(p);
    let mut w = Writer::with_capacity(p.len());
    let id = varint_copy(&mut r, &mut w)?;
    w.raw(r.bytes(16)?);
    let ty = r.u8()?;
    w.u8(ty).raw(r.bytes(24 + 2)?);
    let data = r.i32()?;
    w.i32(if ty == OBJECT_FALLING_BLOCK { block_state_1_13(data) } else { data });
    w.raw(r.remaining());
    Ok((id, ty, w.into_inner()))
}

fn statistics(p: &[u8]) -> Result<Vec<u8>> {
    let mut r = Reader::new(p);
    let n = r.varint()?;
    let mut body = Writer::with_capacity(p.len());
    let mut kept = 0;
    for _ in 0..n.max(0) {
        let (category, id, value) = (r.varint()?, r.varint()?, r.varint()?);
        let old = match category {
            0 => same_name(&d::BLOCKS, &d::BLOCKS_REVERSE, id),
            1..=5 => same_name(&d::ITEMS, &d::ITEMS_REVERSE, id),
            8 => STATISTICS_1_13.get(id as usize).copied().filter(|s| *s >= 0),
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

fn tags(p: &[u8]) -> Result<Vec<u8>> {
    let mut r = Reader::new(p);
    let mut w = Writer::with_capacity(p.len());
    for list in 0..3 {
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

fn sound_effect(p: &[u8]) -> Result<Vec<u8>> {
    let mut r = Reader::new(p);
    let mut w = Writer::with_capacity(p.len());
    w.varint(lookup(&d::SOUNDS, r.varint()?, 0)).raw(r.remaining());
    Ok(w.into_inner())
}

fn number_range(r: &mut Reader, w: &mut Writer, size: usize) -> Result<()> {
    let present = r.u8()?;
    w.u8(present);
    w.raw(r.bytes(size * usize::from(present & 1) + size * usize::from((present >> 1) & 1))?);
    Ok(())
}

/// COMMAND_LIST: a column position and a world are 1.13.1's; 1.13 takes them as text (the
/// position runs to the end, as it is two words).
fn command_list(p: &[u8]) -> Result<Vec<u8>> {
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
            match parser {
                "minecraft:column_pos" => {
                    w.string("brigadier:string").varint(2);
                }
                "minecraft:dimension" => {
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
                        "minecraft:entity" | "minecraft:score_holder" => {
                            w.u8(r.u8()?);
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

/// 1.13.1 → 1.13: numbers from before the dead coral, no arrow owner, and two command arguments.
pub struct V1_13_1To1_13 {
    objects: Objects,
    sky: bool,
}

impl Default for V1_13_1To1_13 {
    fn default() -> Self {
        Self { objects: Objects::new(), sky: true }
    }
}

const JOIN_GAME: i32 = 37;
const RESPAWN: i32 = 56;

impl V1_13_1To1_13 {
    fn play_clientbound(&mut self, pkt: &mut Packet, out: &mut Vec<Packet>) -> std::result::Result<(), DecodeError> {
        let p = &pkt.payload[..];
        let ops = &TO_1_13;
        let payload = match pkt.id {
            JOIN_GAME => {
                self.objects.clear();
                self.sky = Reader::new(&p[5.min(p.len())..]).i32()? == 0;
                std::mem::take(&mut pkt.payload)
            }
            RESPAWN => {
                self.objects.clear();
                self.sky = Reader::new(p).i32()? == 0;
                std::mem::take(&mut pkt.payload)
            }
            SPAWN_OBJECT => {
                let (id, ty, payload) = spawn_object(p)?;
                self.objects.insert(id, ty);
                payload
            }
            DESTROY_ENTITIES => {
                let mut r = Reader::new(p);
                for id in r.list(|r| r.varint())? {
                    self.objects.remove(&id);
                }
                std::mem::take(&mut pkt.payload)
            }
            SPAWN_MOB => spawn_mob(p, ops)?,
            SPAWN_PLAYER => spawn_with_data(p, 16 + 24 + 2, ops)?,
            WINDOW_ITEMS => items(p, 1, true, ops)?,
            SET_SLOT => items(p, 3, false, ops)?,
            ENTITY_EQUIPMENT => equipment(p, ops)?,
            ENTITY_METADATA => metadata(p, &self.objects, true, ops)?,
            PARTICLES => particles(p, ops)?,
            CUSTOM_PAYLOAD => custom_payload(p, ops)?,
            ADVANCEMENTS => advancements(p, ops)?,
            UPDATE_RECIPES => recipes(p, ops)?,
            CHUNK_DATA => chunk_data(p, self.sky)?,
            BLOCK_CHANGE => block_change(p)?,
            MULTI_BLOCK_CHANGE => multi_block_change(p)?,
            BLOCK_ACTION => block_action(p)?,
            EFFECT => effect(p)?,
            STATISTICS => statistics(p)?,
            TAGS => tags(p)?,
            SOUND_EFFECT => sound_effect(p)?,
            COMMAND_LIST => command_list(p)?,
            _ => std::mem::take(&mut pkt.payload),
        };
        out.push(Packet::new(pkt.id, payload));
        Ok(())
    }
}

impl Translator for V1_13_1To1_13 {
    fn from(&self) -> Version {
        Version { protocol: 401 }
    }
    fn to(&self) -> Version {
        Version { protocol: 393 }
    }
    fn clientbound(&mut self, state: State, pkt: &mut Packet, out: &mut Vec<Packet>) -> TResult {
        if state != State::Play {
            out.push(Packet::new(pkt.id, std::mem::take(&mut pkt.payload)));
            return Ok(());
        }
        let id = pkt.id;
        self.play_clientbound(pkt, out).map_err(|e| format!("clientbound 0x{id:02x}: {e}"))
    }
    fn serverbound(&mut self, state: State, pkt: &mut Packet, out: &mut Vec<Packet>) -> TResult {
        let payload = if state == State::Play {
            serverbound_items(pkt, item_short_from_1_13, true).map_err(|e| format!("serverbound 0x{:02x}: {e}", pkt.id))?
        } else {
            std::mem::take(&mut pkt.payload)
        };
        out.push(Packet::new(pkt.id, payload));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn items_are_written_with_a_short_number() {
        let mut w = Writer::new();
        w.i8(0).i16(5).bool(true).varint(300).i8(2).u8(0);
        let mut out = Vec::new();
        V1_13_2To1_13_1.clientbound(State::Play, &mut Packet::new(SET_SLOT, w.into_inner()), &mut out).unwrap();
        let mut expected = Writer::new();
        expected.i8(0).i16(5).i16(300).i8(2).u8(0);
        assert_eq!(out[0].payload, expected.buf);
        // and none is -1
        let mut out = Vec::new();
        V1_13_2To1_13_1.clientbound(State::Play, &mut Packet::new(SET_SLOT, vec![0, 0, 5, 0]), &mut out).unwrap();
        assert_eq!(out[0].payload, vec![0, 0, 5, 0xff, 0xff]);
        // the client's own come back the other way
        let mut back = Vec::new();
        V1_13_2To1_13_1.serverbound(State::Play, &mut Packet::new(CREATIVE_ACTION, vec![0, 9, 0x01, 0x2c, 1, 0]), &mut back).unwrap();
        let mut expected = Writer::new();
        expected.i16(9).bool(true).varint(300).i8(1).u8(0);
        assert_eq!(back[0].payload, expected.buf);
    }

    #[test]
    fn an_arrows_owner_is_left_out_and_a_book_is_edited_in_the_main_hand() {
        let mut step = V1_13_1To1_13::default();
        let mut w = Writer::new();
        w.varint(4).uuid(0).u8(60).f64(0.0).f64(0.0).f64(0.0).u8(0).u8(0).i32(0).i16(0).i16(0).i16(0);
        let mut out = Vec::new();
        step.clientbound(State::Play, &mut Packet::new(SPAWN_OBJECT, w.into_inner()), &mut out).unwrap();
        let mut w = Writer::new();
        w.varint(4).u8(6).varint(0).u8(1).u8(7).varint(12).bool(false).u8(8).varint(1).varint(3).u8(0xff);
        let mut out = Vec::new();
        step.clientbound(State::Play, &mut Packet::new(ENTITY_METADATA, w.into_inner()), &mut out).unwrap();
        assert_eq!(out[0].payload, vec![4, 6, 0, 1, 7, 1, 3, 0xff]);
        let mut back = Vec::new();
        step.serverbound(State::Play, &mut Packet::new(EDIT_BOOK, vec![0xff, 0xff, 1]), &mut back).unwrap();
        assert_eq!(back[0].payload, vec![0xff, 0xff, 1, 0]);
    }
}
