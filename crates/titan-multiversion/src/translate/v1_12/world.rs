//! The world between 1.13 and 1.12.2: chunks, block changes and the blocks 1.12.2 draws from a
//! block entity.
//!
//! 1.13 numbers every block state on its own; 1.12.2 numbers a block and gives it four bits of
//! "metadata", and works the rest out itself from the blocks around (how a fence joins, which
//! way stairs turn). A chunk section names its blocks in a palette in both, or with the full
//! number when there are too many; that number is fourteen bits in 1.13 and thirteen in 1.12.2.
//! Biomes are one byte each in 1.12.2.
//!
//! Some blocks became plain blocks in 1.13 where 1.12.2 keeps what they look like in a block
//! entity: a flower pot's plant, a bed's colour, a head's kind and turn, a banner's colour.
//! This step remembers where those blocks are and gives 1.12.2 the block entity it needs.

use super::super::data_1_12 as d;
use super::super::v1_16_4::lookup;
use super::super::v1_17_1::varint_copy;
use crate::proto::buf::{Reader, Result, Writer};
use crate::proto::nbt::{self, Tag};
use std::collections::HashMap;

const OLD_GLOBAL_BITS: u32 = 13;

/// 1.13 block state → 1.12.2's id << 4 | metadata.
pub fn block_state(state: i32) -> i32 {
    lookup(&d::BLOCK_STATES, state, 1 << 4)
}

/// 1.13 block state → 1.12.2's id + (metadata << 12), as entity data and effects number it.
pub fn block_state_id(state: i32) -> i32 {
    let v = block_state(state);
    (v >> 4) | ((v & 15) << 12)
}

fn special(state: i32) -> Option<(u8, u8, u8)> {
    let s = u16::try_from(state).ok()?;
    d::SPECIAL.binary_search_by_key(&s, |e| e.0).ok().map(|i| (d::SPECIAL[i].1, d::SPECIAL[i].2, d::SPECIAL[i].3))
}

fn biome(id: i32) -> u8 {
    match id {
        40..=43 => 9,      // the end's islands: the end
        44..=46 => 0,      // warm, lukewarm and cold ocean: ocean
        47..=50 => 24,     // their deep ones: deep ocean
        _ => id.clamp(0, 255) as u8,
    }
}

pub fn position(p: i64) -> (i32, i32, i32) {
    ((p >> 38) as i32, (p << 26 >> 52) as i32, (p << 38 >> 38) as i32)
}

fn chunk_of(p: i64) -> (i32, i32) {
    let (x, _, z) = position(p);
    (x >> 4, z >> 4)
}

/// Where the blocks that need a block entity are, by chunk.
#[derive(Default)]
pub struct Specials {
    chunks: HashMap<(i32, i32), HashMap<i64, i32>>,
}

impl Specials {
    pub fn clear(&mut self) {
        self.chunks.clear();
    }
    pub fn unload(&mut self, chunk: (i32, i32)) {
        self.chunks.remove(&chunk);
    }
    pub fn at(&self, p: i64) -> Option<i32> {
        self.chunks.get(&chunk_of(p))?.get(&p).copied()
    }
    /// Notes a block change; returns the block entity 1.12.2 needs for it, if any.
    pub fn set(&mut self, p: i64, state: i32) -> Option<Tag> {
        let chunk = chunk_of(p);
        if special(state).is_some() {
            self.chunks.entry(chunk).or_default().insert(p, state);
            block_entity(p, state, None)
        } else {
            if let Some(c) = self.chunks.get_mut(&chunk) {
                c.remove(&p);
            }
            None
        }
    }
}

fn pos_tag(p: i64) -> Vec<(String, Tag)> {
    let (x, y, z) = position(p);
    vec![("x".into(), Tag::Int(x)), ("y".into(), Tag::Int(y)), ("z".into(), Tag::Int(z))]
}

/// The block entity 1.12.2 needs for a block, built on the one 1.13 sent (if any).
pub fn block_entity(p: i64, state: i32, existing: Option<Tag>) -> Option<Tag> {
    let (kind, a, b) = special(state)?;
    let mut tag = existing.unwrap_or_else(|| Tag::Compound(pos_tag(p)));
    match kind {
        1 => {
            tag.insert("id", Tag::String("minecraft:flower_pot".into()));
            tag.insert("Item", Tag::String(d::POT_ITEMS.get(usize::from(a)).copied().unwrap_or("minecraft:air").to_string()));
            tag.insert("Data", Tag::Int(i32::from(b)));
        }
        2 => {
            tag.insert("id", Tag::String("minecraft:bed".into()));
            tag.insert("color", Tag::Int(i32::from(a)));
        }
        3 => {
            tag.insert("id", Tag::String("minecraft:skull".into()));
            tag.insert("SkullType", Tag::Byte(a as i8));
            tag.insert("Rot", Tag::Byte(b as i8));
        }
        _ => {
            tag.insert("id", Tag::String("minecraft:banner".into()));
            tag.insert("Base", Tag::Int(i32::from(a)));
            for pattern in tag.get_mut("Patterns").and_then(Tag::as_list_mut).into_iter().flatten() {
                if let Some(Tag::Int(c)) = pattern.get_mut("Color") {
                    *c = 15 - *c;
                }
            }
        }
    }
    Some(tag)
}

/// What a 1.12.2 block entity packet numbers each kind of block entity.
pub fn block_entity_action(kind: u8) -> u8 {
    match kind {
        1 => 5,
        2 => 11,
        3 => 4,
        _ => 6,
    }
}

pub fn special_kind(state: i32) -> Option<u8> {
    special(state).map(|s| s.0)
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

/// One section; notes where its special blocks are (`base` is the position of its corner).
fn section(r: &mut Reader, w: &mut Writer, sky: bool, base: (i32, i32, i32), found: &mut Vec<(i64, i32)>) -> Result<()> {
    let bits = u32::from(r.u8()?);
    if bits <= 8 {
        w.u8(bits as u8);
        let n = r.varint()?;
        w.varint(n);
        let mut palette = Vec::with_capacity(n.max(0) as usize);
        for _ in 0..n.max(0) {
            let state = r.varint()?;
            palette.push(state);
            w.varint(block_state(state));
        }
        let longs = r.long_array()?;
        if bits > 0 && palette.iter().any(|s| special(*s).is_some()) {
            for (i, v) in unpack(&longs, bits).into_iter().enumerate() {
                if let Some(&state) = palette.get(v as usize) {
                    if special(state).is_some() {
                        found.push((at(base, i), state));
                    }
                }
            }
        }
        w.long_array(&longs);
    } else {
        let longs = r.long_array()?;
        let states = unpack(&longs, bits);
        for (i, s) in states.iter().enumerate() {
            if special(*s as i32).is_some() {
                found.push((at(base, i), *s as i32));
            }
        }
        w.u8(OLD_GLOBAL_BITS as u8).varint(0);
        let old = states.iter().map(|s| block_state(*s as i32) as u32);
        w.long_array(&super::super::v1_15::pack_spanning(old, OLD_GLOBAL_BITS));
    }
    w.raw(r.bytes(2048 * if sky { 2 } else { 1 })?);
    Ok(())
}

fn at(base: (i32, i32, i32), i: usize) -> i64 {
    let (x, y, z) = (base.0 + (i & 15) as i32, base.1 + (i >> 8) as i32, base.2 + ((i >> 4) & 15) as i32);
    (i64::from(x) & 0x3ff_ffff) << 38 | (i64::from(y) & 0xfff) << 26 | (i64::from(z) & 0x3ff_ffff)
}

/// CHUNK_DATA: renumbers its blocks and biomes, and adds the block entities 1.12.2 needs.
pub fn chunk(p: &[u8], sky: bool, specials: &mut Specials) -> Result<Vec<u8>> {
    let mut r = Reader::new(p);
    let mut w = Writer::with_capacity(p.len());
    let (cx, cz) = (r.i32()?, r.i32()?);
    w.i32(cx).i32(cz);
    let full = r.bool()?;
    w.bool(full);
    let mask = varint_copy(&mut r, &mut w)?;
    let mut sr = Reader::new(r.byte_array()?);
    let mut sections = Writer::with_capacity(sr.len());
    let mut found = Vec::new();
    for y in 0..16 {
        if mask & 1 << y != 0 {
            section(&mut sr, &mut sections, sky, (cx * 16, y * 16, cz * 16), &mut found)?;
        }
    }
    if full {
        for _ in 0..256 {
            sections.u8(biome(sr.i32()?));
        }
    }
    w.byte_array(&sections.buf);
    let chunk = specials.chunks.entry((cx, cz)).or_default();
    if full {
        chunk.clear();
    } else {
        // a part of a chunk: forget the sections it sends again
        chunk.retain(|p, _| mask & 1 << ((position(*p).1 >> 4) & 15) == 0);
    }
    chunk.extend(found.iter().copied());
    let n = r.varint()?;
    let mut entities = Vec::with_capacity(n.max(0) as usize);
    for _ in 0..n.max(0) {
        if let Some(tag) = nbt::read_named_optional(&mut r)? {
            entities.push(tag);
        }
    }
    let mut out = Vec::with_capacity(entities.len() + found.len());
    for tag in entities {
        let p = match (tag.get("x").and_then(Tag::as_i32), tag.get("y").and_then(Tag::as_i32), tag.get("z").and_then(Tag::as_i32)) {
            (Some(x), Some(y), Some(z)) => (i64::from(x) & 0x3ff_ffff) << 38 | (i64::from(y) & 0xfff) << 26 | (i64::from(z) & 0x3ff_ffff),
            _ => {
                out.push(tag);
                continue;
            }
        };
        if tag.get("id").and_then(Tag::as_str).is_some_and(|id| id.ends_with("conduit")) {
            continue;
        }
        match found.iter().position(|f| f.0 == p) {
            Some(i) => {
                let (_, state) = found.swap_remove(i);
                out.extend(block_entity(p, state, Some(tag)));
            }
            None => out.push(tag),
        }
    }
    for (p, state) in found {
        out.extend(block_entity(p, state, None));
    }
    w.varint(out.len() as i32);
    for tag in &out {
        nbt::write_named(&mut w, tag);
    }
    Ok(w.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The 1.13 state numbers the tests need.
    fn state(name: &str) -> i32 {
        match name {
            "stone" => 1,
            "potted_poppy" => 5274,
            _ => unreachable!(),
        }
    }

    #[test]
    fn blocks_are_renumbered_and_a_flower_pot_gets_its_plant() {
        assert_eq!(block_state(state("stone")), 1 << 4);
        assert_eq!(block_state(state("potted_poppy")), 140 << 4);
        let mut w = Writer::new();
        w.i32(0).i32(0).bool(true).varint(1);
        let mut section = Writer::new();
        section.u8(4).varint(2).varint(0).varint(state("potted_poppy"));
        let mut longs = vec![0i64; 256];
        longs[0] = 1; // the first block is the pot
        section.long_array(&longs);
        section.raw(&[0; 4096]);
        for _ in 0..256 {
            section.i32(1);
        }
        w.byte_array(&section.buf);
        w.varint(0);
        let mut specials = Specials::default();
        let out = chunk(&w.buf, true, &mut specials).unwrap();
        let mut r = Reader::new(&out);
        assert_eq!((r.i32().unwrap(), r.i32().unwrap(), r.bool().unwrap(), r.varint().unwrap()), (0, 0, true, 1));
        let data = r.byte_array().unwrap();
        let mut s = Reader::new(data);
        assert_eq!(s.u8().unwrap(), 4);
        assert_eq!(s.varint().unwrap(), 2);
        assert_eq!((s.varint().unwrap(), s.varint().unwrap()), (0, 140 << 4));
        assert_eq!(s.long_array().unwrap(), longs);
        s.bytes(4096).unwrap();
        assert_eq!(s.remaining(), &[1u8; 256][..]);
        assert_eq!(r.varint().unwrap(), 1);
        let tag = nbt::read_named_optional(&mut r).unwrap().unwrap();
        assert_eq!(tag.get("Item").and_then(Tag::as_str), Some("minecraft:red_flower"));
        assert_eq!(specials.at(0), Some(state("potted_poppy")));
    }
}
