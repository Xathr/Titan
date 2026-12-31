//! World data 26.4 → 26.3: chunks, block updates, block entities, tags, registry data.
//!
//! What 26.4 changed here: a section's biomes are given per block (16 × 16 × 16) where 26.3
//! has one per 4 × 4 × 4 cube; water and lava are one fluid each where 26.3 has a still and a
//! flowing one; two registries are new. Everything else only needs its ids renumbered.

use super::data_26_3 as d;
use super::items::Items;
use crate::proto::buf::{DecodeError, Reader, Result, Writer};
use crate::proto::nbt::{self, Tag};

const BLOCKS_PER_SECTION: usize = 4096;
/// 26.4: a biome per block.
const NEW_BIOMES_PER_SECTION: usize = 4096;
/// 26.3: a biome per 4 × 4 × 4 cube.
const OLD_BIOMES_PER_SECTION: usize = 64;
/// The widest palette of its own a 26.4 biome container has; wider ones name biomes directly.
const NEW_BIOME_PALETTE_BITS: u32 = 8;
/// The same for 26.3.
const OLD_BIOME_PALETTE_BITS: u32 = 3;

fn err(msg: &str) -> DecodeError {
    DecodeError::Other(msg.to_string())
}

fn bits_for(count: u32) -> u32 {
    32 - (count.max(2) - 1).leading_zeros()
}

/// Global palette widths: ceil(log2(state count)).
fn new_block_bits() -> u32 {
    bits_for(d::NEW_BLOCK_STATE_COUNT)
}
fn old_block_bits() -> u32 {
    bits_for(d::OLD_BLOCK_STATE_COUNT)
}

/// Unpacks a vanilla "no values span longs" compact array.
fn unpack(longs: &[i64], bits: u32, count: usize) -> Vec<u32> {
    let per_long = 64 / (bits as usize).clamp(1, 64);
    let mask = if bits >= 32 { u64::from(u32::MAX) } else { (1u64 << bits) - 1 };
    let mut out = Vec::with_capacity(count);
    'outer: for l in longs {
        let v = *l as u64;
        for i in 0..per_long {
            if out.len() == count {
                break 'outer;
            }
            out.push(((v >> (i as u32 * bits)) & mask) as u32);
        }
    }
    out.resize(count, 0);
    out
}

fn pack(values: &[u32], bits: u32) -> Vec<i64> {
    let per_long = 64 / (bits as usize).clamp(1, 64);
    let mask = if bits >= 32 { u64::from(u32::MAX) } else { (1u64 << bits) - 1 };
    let mut out = Vec::with_capacity(values.len().div_ceil(per_long));
    for chunk in values.chunks(per_long) {
        let mut v: u64 = 0;
        for (i, x) in chunk.iter().enumerate() {
            v |= (u64::from(*x) & mask) << (i as u32 * bits);
        }
        out.push(v as i64);
    }
    out
}

/// Number of longs a 1.21.5+ paletted container occupies (no length prefix on the wire).
fn packed_len(bits: u32, count: usize) -> usize {
    if bits == 0 {
        return 0;
    }
    count.div_ceil(64 / (bits as usize).clamp(1, 64))
}

fn read_longs(r: &mut Reader, n: usize) -> Result<Vec<i64>> {
    if n > r.len() / 8 {
        return Err(err("palette longer than the packet"));
    }
    (0..n).map(|_| r.i64()).collect()
}

/// A paletted container read into one value per entry, palette resolved.
fn read_container(r: &mut Reader, count: usize, max_palette_bits: u32) -> Result<Vec<u32>> {
    let bits = u32::from(r.u8()?);
    if bits == 0 {
        let value = r.varint()? as u32;
        return Ok(vec![value; count]);
    }
    if bits > 32 {
        return Err(err("container wider than 32 bits"));
    }
    let palette = if bits <= max_palette_bits { Some(r.list(|r| r.varint().map(|v| v as u32))?) } else { None };
    let values = unpack(&read_longs(r, packed_len(bits, count))?, bits, count);
    Ok(match palette {
        Some(palette) => values.iter().map(|v| palette.get(*v as usize).copied().unwrap_or(0)).collect(),
        None => values,
    })
}

/// Writes values as a paletted container: one value, a palette of up to `max_palette_bits`
/// bits (at least `min_palette_bits`), or directly `direct_bits` wide.
fn write_container(w: &mut Writer, values: &[u32], min_palette_bits: u32, max_palette_bits: u32, direct_bits: u32) {
    let mut palette: Vec<u32> = Vec::new();
    for v in values {
        if !palette.contains(v) {
            palette.push(*v);
            if palette.len() > 1 << max_palette_bits {
                break;
            }
        }
    }
    if palette.len() == 1 {
        w.u8(0).varint(palette[0] as i32);
        return;
    }
    let bits = bits_for(palette.len() as u32).max(min_palette_bits);
    if bits <= max_palette_bits {
        let index: Vec<u32> = values.iter().map(|v| palette.iter().position(|p| p == v).unwrap_or(0) as u32).collect();
        w.u8(bits as u8).varint(palette.len() as i32);
        for p in &palette {
            w.varint(*p as i32);
        }
        for l in pack(&index, bits) {
            w.i64(l);
        }
    } else {
        w.u8(direct_bits as u8);
        for l in pack(values, direct_bits) {
            w.i64(l);
        }
    }
}

pub struct World;

impl World {
    /// One chunk section: block palette renumbered, biomes brought down to 26.3's resolution.
    fn section(items: &Items, biome_bits: u32, r: &mut Reader, w: &mut Writer) -> Result<()> {
        w.i16(r.i16()?); // non-air block count
        w.i16(r.i16()?); // fluid count
        Self::block_palette(items, r, w)?;
        Self::biomes(biome_bits, r, w)
    }

    fn block_palette(items: &Items, r: &mut Reader, w: &mut Writer) -> Result<()> {
        let bits = u32::from(r.u8()?);
        if bits == 0 {
            let state = r.varint()?;
            w.u8(0);
            w.varint(items.block_state(state));
            return Ok(());
        }
        if bits <= 8 {
            // Indirect palette: remap entries, keep the packed indexes as they are.
            let n = r.varint()?;
            if n < 0 || n as usize > r.len() {
                return Err(err("bad palette length"));
            }
            w.u8(bits as u8);
            w.varint(n);
            for _ in 0..n {
                w.varint(items.block_state(r.varint()?));
            }
            w.raw(r.bytes(packed_len(bits.max(4), BLOCKS_PER_SECTION) * 8)?);
            return Ok(());
        }
        // Direct palette: every value is a global state id; repacked in 26.3's width.
        let nbits = new_block_bits().max(bits);
        let values = unpack(&read_longs(r, packed_len(nbits, BLOCKS_PER_SECTION))?, nbits, BLOCKS_PER_SECTION);
        let mapped: Vec<u32> = values.iter().map(|v| items.block_state(*v as i32) as u32).collect();
        let obits = old_block_bits();
        w.u8(obits as u8);
        for l in pack(&mapped, obits) {
            w.i64(l);
        }
        Ok(())
    }

    /// A section's biomes: the 26.4 biome at the middle of each 4 × 4 × 4 cube becomes the
    /// cube's biome, as 26.3 has them. `biome_bits` is how wide a biome named directly is: it
    /// follows the number of biomes the server listed.
    fn biomes(biome_bits: u32, r: &mut Reader, w: &mut Writer) -> Result<()> {
        let all = read_container(r, NEW_BIOMES_PER_SECTION, NEW_BIOME_PALETTE_BITS)?;
        let mut cubes = Vec::with_capacity(OLD_BIOMES_PER_SECTION);
        for y in 0..4 {
            for z in 0..4 {
                for x in 0..4 {
                    let (bx, by, bz) = (x << 2 | 2, y << 2 | 2, z << 2 | 2);
                    cubes.push(all[(by << 8) | (bz << 4) | bx]);
                }
            }
        }
        write_container(w, &cubes, 1, OLD_BIOME_PALETTE_BITS, biome_bits);
        Ok(())
    }

    pub fn level_chunk_with_light(items: &Items, biome_bits: u32, payload: &[u8]) -> Result<Vec<u8>> {
        let mut r = Reader::new(payload);
        let mut w = Writer::with_capacity(payload.len());
        w.i32(r.i32()?);
        w.i32(r.i32()?);
        // height maps
        let n = r.varint()?;
        w.varint(n);
        for _ in 0..n.max(0) {
            w.varint(r.varint()?);
            w.long_array_raw(r.long_array_raw()?);
        }
        let data = r.byte_array()?;
        let mut sr = Reader::new(data);
        let mut sections = Writer::with_capacity(data.len());
        while !sr.is_empty() {
            Self::section(items, biome_bits, &mut sr, &mut sections)?;
        }
        w.byte_array(&sections.buf);
        // block entities
        let n = r.varint()?;
        w.varint(n);
        for _ in 0..n.max(0) {
            w.u8(r.u8()?);
            w.i16(r.i16()?);
            w.varint(Self::block_entity_type(r.varint()?));
            Items::copy_nbt(&mut r, &mut w)?;
        }
        // light: unchanged
        w.raw(r.remaining());
        Ok(w.into_inner())
    }

    /// CHUNKS_BIOMES: each chunk's sections' biomes, as in a chunk.
    pub fn chunks_biomes(biome_bits: u32, payload: &[u8]) -> Result<Vec<u8>> {
        let mut r = Reader::new(payload);
        let mut w = Writer::with_capacity(payload.len());
        let n = r.varint()?;
        w.varint(n);
        for _ in 0..n.max(0) {
            w.i64(r.i64()?);
            let data = r.byte_array()?;
            let mut br = Reader::new(data);
            let mut out = Writer::with_capacity(data.len());
            while !br.is_empty() {
                Self::biomes(biome_bits, &mut br, &mut out)?;
            }
            w.byte_array(&out.buf);
        }
        Ok(w.into_inner())
    }

    fn block_entity_type(id: i32) -> i32 {
        usize::try_from(id).ok().and_then(|i| d::BLOCK_ENTITIES.get(i)).map_or(id, |v| *v as i32)
    }

    pub fn block_update(items: &Items, payload: &[u8]) -> Result<Vec<u8>> {
        let mut r = Reader::new(payload);
        let mut w = Writer::new();
        w.i64(r.i64()?);
        w.varint(items.block_state(r.varint()?));
        Ok(w.into_inner())
    }

    pub fn section_blocks_update(items: &Items, payload: &[u8]) -> Result<Vec<u8>> {
        let mut r = Reader::new(payload);
        let mut w = Writer::new();
        w.i64(r.i64()?);
        let n = r.varint()?;
        w.varint(n);
        for _ in 0..n.max(0) {
            let v = r.varlong()?;
            let state = (v >> 12) as i32;
            w.varlong((i64::from(items.block_state(state)) << 12) | (v & 0xfff));
        }
        Ok(w.into_inner())
    }

    pub fn block_event(items: &Items, payload: &[u8]) -> Result<Vec<u8>> {
        let mut r = Reader::new(payload);
        let mut w = Writer::new();
        w.i64(r.i64()?);
        w.u8(r.u8()?);
        w.u8(r.u8()?);
        w.varint(items.block(r.varint()?));
        Ok(w.into_inner())
    }

    pub fn level_event(items: &Items, payload: &[u8]) -> Result<Vec<u8>> {
        let mut r = Reader::new(payload);
        let mut w = Writer::new();
        let event = r.i32()?;
        w.i32(event);
        w.i64(r.i64()?);
        let data = r.i32()?;
        w.i32(if event == 2001 { items.block_state(data) } else { data });
        w.raw(r.remaining());
        Ok(w.into_inner())
    }

    pub fn block_entity_data(payload: &[u8]) -> Result<Vec<u8>> {
        let mut r = Reader::new(payload);
        let mut w = Writer::new();
        w.i64(r.i64()?);
        w.varint(Self::block_entity_type(r.varint()?));
        w.raw(r.remaining());
        Ok(w.into_inner())
    }

    /// UPDATE_TAGS: block, item and entity ids renumbered; a fluid tag names still and flowing
    /// water (or lava) where 26.4 has one; tags of registries 26.3 lacks are left out.
    pub fn update_tags(items: &Items, payload: &[u8]) -> Result<Vec<u8>> {
        let mut r = Reader::new(payload);
        let n = r.varint()?;
        let mut kept = 0;
        let mut body = Writer::new();
        for _ in 0..n.max(0) {
            let registry = r.string()?.to_string();
            let key = registry.strip_prefix("minecraft:").unwrap_or(&registry).to_string();
            let tags = r.varint()?;
            if REMOVED_REGISTRIES.contains(&key.as_str()) {
                for _ in 0..tags.max(0) {
                    r.string()?;
                    r.list(|r| r.varint())?;
                }
                continue;
            }
            body.string(&registry);
            body.varint(tags);
            for _ in 0..tags.max(0) {
                body.string(r.string()?);
                let ids = r.list(|r| r.varint())?;
                let mut out = Vec::with_capacity(ids.len() * 2);
                for id in ids {
                    match key.as_str() {
                        "block" => out.push(items.block(id)),
                        "item" => out.push(items.item(id)),
                        "entity_type" => out.push(items.entity(id)),
                        // 26.3: 0 empty, 1 flowing water, 2 water, 3 flowing lava, 4 lava
                        "fluid" => match id {
                            1 | 2 => out.extend([id * 2 - 1, id * 2]),
                            other => out.push(other),
                        },
                        _ => out.push(id),
                    }
                }
                body.varint(out.len() as i32);
                for id in out {
                    body.varint(id);
                }
            }
            kept += 1;
        }
        let mut w = Writer::new();
        w.varint(kept);
        w.raw(&body.buf);
        Ok(w.into_inner())
    }

    /// How wide a biome named directly in a chunk is, for a server that listed `count` biomes.
    pub fn biome_bits(count: usize) -> u32 {
        bits_for(count as u32)
    }

    /// REGISTRY_DATA: `None` when the whole registry is one 26.3 lacks. Also returns how many
    /// biomes it lists, when it is the biome registry.
    pub fn registry_data(payload: &[u8]) -> Result<(Option<Vec<u8>>, Option<usize>)> {
        let mut r = Reader::new(payload);
        let registry = r.string()?.to_string();
        let key = registry.strip_prefix("minecraft:").unwrap_or(&registry).to_string();
        if REMOVED_REGISTRIES.contains(&key.as_str()) {
            return Ok((None, None));
        }
        let mut w = Writer::new();
        w.string(&registry);
        let n = r.varint()?;
        let biomes = (key == "worldgen/biome").then_some(n.max(0) as usize);
        w.varint(n);
        for _ in 0..n.max(0) {
            w.string(r.string()?);
            let present = r.bool()?;
            w.bool(present);
            if present {
                let mut tag = nbt::read(&mut r)?;
                Self::registry_entry(&key, &mut tag);
                nbt::write(&mut w, &tag);
            }
        }
        Ok((Some(w.into_inner()), biomes))
    }

    fn registry_entry(key: &str, tag: &mut Tag) {
        if matches!(key, "dimension_type" | "worldgen/biome")
            && let Some(Tag::Compound(attrs)) = tag.get_mut("attributes")
        {
            attrs.retain(|(name, _)| !d::REMOVED_ENVIRONMENT_ATTRIBUTES.contains(&name.as_str()));
        }
        // A sound the old game lacks makes it refuse the whole registry, and leave.
        if key == "jukebox_song" || key.ends_with("_sound_variant") {
            Self::swap_sounds(tag);
        }
    }

    /// Replaces the sounds 26.3 lacks with their nearest, wherever they are named in `tag`.
    fn swap_sounds(tag: &mut Tag) {
        match tag {
            Tag::String(name) => {
                let known = name.strip_prefix("minecraft:").unwrap_or(name);
                if let Some(at) = d::NEW_SOUND_NAMES.iter().position(|n| *n == known)
                    && let Some(old) = d::OLD_SOUND_NAMES.get(d::SOUNDS[at] as usize)
                {
                    *name = format!("minecraft:{old}");
                }
            }
            Tag::List(list) => list.iter_mut().for_each(Self::swap_sounds),
            Tag::Compound(entries) => entries.iter_mut().for_each(|(_, t)| Self::swap_sounds(t)),
            _ => {}
        }
    }
}

/// Registries that exist in 26.4 but not 26.3.
pub const REMOVED_REGISTRIES: &[&str] = &["block_sound_set", "dispense_behavior"];

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::items::Dir;

    #[test]
    fn pack_unpack_roundtrip() {
        let values: Vec<u32> = (0..4096).map(|i| (i * 7919) % 30000).collect();
        for bits in [15u32, 16] {
            assert_eq!(unpack(&pack(&values, bits), bits, 4096), values);
        }
    }

    #[test]
    fn sounds_the_old_game_lacks_are_swapped_in_registries() {
        let known = |name: &str| d::OLD_SOUND_NAMES.contains(&name.strip_prefix("minecraft:").unwrap());
        let sounded = |key: &str, field: &str, sound: &str| {
            let mut tag = Tag::compound();
            tag.insert(field, Tag::String(sound.into()));
            World::registry_entry(key, &mut tag);
            match tag.get(field) {
                Some(Tag::String(s)) => s.clone(),
                _ => panic!("the sound is gone"),
            }
        };
        assert!(known(&sounded("jukebox_song", "sound_event", "minecraft:music_disc.flurry")));
        assert!(known(&sounded("chicken_sound_variant", "step_sound", "minecraft:entity.chicken_picky.step")));
        // One it has, one of a resource pack and words that are no sound stay.
        for same in ["minecraft:music_disc.cat", "pack:music_disc.flurry", "jukebox_song.minecraft.cat"] {
            assert_eq!(sounded("jukebox_song", "sound_event", same), same);
        }
        // Inside others, as a chicken's are.
        let mut adult = Tag::compound();
        adult.insert("step_sound", Tag::String("minecraft:entity.chicken_picky.step".into()));
        let mut tag = Tag::compound();
        tag.insert("adult_sounds", adult);
        World::registry_entry("chicken_sound_variant", &mut tag);
        let Some(Tag::String(step)) = tag.get("adult_sounds").and_then(|t| t.get("step_sound")) else { panic!("the sound is gone") };
        assert!(known(step));
    }

    /// A 26.4 biome container of one biome per block, from `biome_at(x, y, z)`.
    fn biome_container(biome_at: impl Fn(usize, usize, usize) -> u32) -> Vec<u8> {
        let mut values = Vec::with_capacity(4096);
        for y in 0..16 {
            for z in 0..16 {
                for x in 0..16 {
                    values.push(biome_at(x, y, z));
                }
            }
        }
        let mut w = Writer::new();
        write_container(&mut w, &values, 1, NEW_BIOME_PALETTE_BITS, 7);
        w.into_inner()
    }

    #[test]
    fn biomes_come_down_to_one_per_cube() {
        // one biome throughout
        let mut out = Writer::new();
        World::biomes(7, &mut Reader::new(&biome_container(|_, _, _| 5)), &mut out).unwrap();
        assert_eq!(out.buf, [0, 5]);
        // the top half (y >= 8) another biome; a single odd block does not count
        let input = biome_container(|x, y, z| if (x, y, z) == (0, 0, 0) { 40 } else if y >= 8 { 9 } else { 3 });
        let mut out = Writer::new();
        World::biomes(7, &mut Reader::new(&input), &mut out).unwrap();
        let cubes = read_container(&mut Reader::new(&out.buf), OLD_BIOMES_PER_SECTION, OLD_BIOME_PALETTE_BITS).unwrap();
        assert_eq!(cubes.len(), 64);
        assert!(cubes[..32].iter().all(|b| *b == 3) && cubes[32..].iter().all(|b| *b == 9));
        assert_eq!(out.buf[0], 1, "two biomes need one bit");
        // many biomes: named directly, as wide as the server's biome list needs
        let input = biome_container(|x, y, z| ((x / 4) + 4 * (z / 4) + 16 * (y / 4)) as u32 % 64);
        let mut out = Writer::new();
        World::biomes(World::biome_bits(65), &mut Reader::new(&input), &mut out).unwrap();
        assert_eq!(out.buf[0], 7);
        assert_eq!(out.buf.len(), 1 + 8 * 64usize.div_ceil(64 / 7));
        let cubes = read_container(&mut Reader::new(&out.buf), OLD_BIOMES_PER_SECTION, OLD_BIOME_PALETTE_BITS).unwrap();
        assert_eq!(cubes, (0..64).collect::<Vec<u32>>());
    }

    #[test]
    fn a_section_keeps_its_counts_and_renumbers_blocks() {
        let items = Items::new(Dir::ToClient);
        let last = d::NEW_BLOCK_STATE_COUNT - 1;
        let mut section = Writer::new();
        section.i16(4096).i16(12);
        section.u8(4).varint(2).varint(1).varint(last as i32);
        for l in pack(&vec![1u32; 4096], 4) {
            section.i64(l);
        }
        section.raw(&biome_container(|_, _, _| 2));
        let mut out = Writer::new();
        World::section(&items, 7, &mut Reader::new(&section.buf), &mut out).unwrap();
        let mut r = Reader::new(&out.buf);
        assert_eq!((r.i16().unwrap(), r.i16().unwrap(), r.u8().unwrap()), (4096, 12, 4));
        assert_eq!(r.list(|r| r.varint()).unwrap(), [1, d::BLOCK_STATES[last as usize] as i32]);
        r.bytes(256 * 8).unwrap();
        assert_eq!(r.remaining(), [0, 2]);
    }

    #[test]
    fn fluid_tags_name_still_and_flowing_fluids() {
        let items = Items::new(Dir::ToClient);
        let mut w = Writer::new();
        w.varint(2);
        w.string("minecraft:fluid").varint(1).string("minecraft:water").varint(2).varint(1).varint(2);
        w.string("minecraft:dispense_behavior").varint(1).string("x").varint(1).varint(0);
        let out = World::update_tags(&items, &w.buf).unwrap();
        let mut want = Writer::new();
        want.varint(1).string("minecraft:fluid").varint(1).string("minecraft:water").varint(4).varint(1).varint(2).varint(3).varint(4);
        assert_eq!(out, want.buf);
        let mut reg = Writer::new();
        reg.string("minecraft:block_sound_set").varint(0);
        assert_eq!(World::registry_data(&reg.buf).unwrap(), (None, None));
    }
}
