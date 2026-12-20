//! 1.15 (protocol 573) ↔ 1.14.4 (498).
//!
//! 1.15 is the bee update. What it changed, and what 1.14.4 gets here:
//! - A chunk's biomes are 1024, a quarter of a block across and up; 1.14.4 has one for each
//!   column, 256, at the end of the chunk's data.
//! - Mobs and players are spawned without their entity data, which follows on its own; 1.14.4
//!   reads it in the spawn packet itself, and is given none there.
//! - Every living thing has a count of the bee stingers in it at 12, which moves what follows
//!   up by one; an enderman knows whether it is being stared at, and a wolf no longer keeps its
//!   health apart (1.14.4 wags its tail by it).
//! - The login and respawn carry the seed's hash, and the login whether to show the death
//!   screen; the game rule "immediate respawn" is new.
//! - Particles are placed with doubles; 1.14.4 takes floats.
//! - Bees, honey and hives are new: a bee shows as a pufferfish, honey as slime, hives as wood.
//! - The packet acknowledging a block broken moved from the end of the list to 8.

use super::data_1_14 as d;
use super::v1_16_4::{lookup, same_name};
use super::v1_17_1::{item_with, merchant_offers, string_copy, update_advancements, varint_copy};
use super::{Packet, State, TResult, Translator};
use crate::proto::buf::{DecodeError, Reader, Result, Writer};
use crate::proto::version::Version;
use std::collections::HashMap;

// Clientbound play packets of 1.15 this step looks at.
const ADD_ENTITY: i32 = 0;
const ADD_MOB: i32 = 3;
const ADD_PLAYER: i32 = 5;
const AWARD_STATS: i32 = 7;
const BLOCK_BREAK_ACK: i32 = 8;
const BLOCK_EVENT: i32 = 11;
const BLOCK_UPDATE: i32 = 12;
const CHUNK_BLOCKS_UPDATE: i32 = 16;
const CONTAINER_SET_CONTENT: i32 = 21;
const CONTAINER_SET_SLOT: i32 = 23;
const COOLDOWN: i32 = 24;
const GAME_EVENT: i32 = 31;
const LEVEL_CHUNK: i32 = 34;
const LEVEL_EVENT: i32 = 35;
const LEVEL_PARTICLES: i32 = 36;
const LOGIN: i32 = 38;
const MERCHANT_OFFERS: i32 = 40;
const REMOVE_ENTITIES: i32 = 56;
const RESPAWN: i32 = 59;
const SET_ENTITY_DATA: i32 = 68;
const SET_EQUIPPED_ITEM: i32 = 71;
const SOUND_ENTITY: i32 = 81;
const SOUND: i32 = 82;
const UPDATE_ADVANCEMENTS: i32 = 88;
const UPDATE_RECIPES: i32 = 91;
const UPDATE_TAGS: i32 = 92;
/// Where 1.14.4 has the block-broken acknowledgement.
const OLD_BLOCK_BREAK_ACK: i32 = 92;

// Serverbound play packets (the same numbers in both).
const CONTAINER_CLICK: i32 = 9;
const EDIT_BOOK: i32 = 12;
const SET_CREATIVE_MODE_SLOT: i32 = 38;

// 1.15 entity types this step treats specially.
const ARMOR_STAND: i32 = 1;
const BEE: i32 = 4;
const ENDERMAN: i32 = 20;
const FALLING_BLOCK: i32 = 26;
const MINECARTS: std::ops::RangeInclusive<i32> = 42..=48;
const WOLF: i32 = 94;

// Particles that carry data (the same numbers in both).
const PARTICLE_BLOCK: i32 = 3;
const PARTICLE_DUST: i32 = 14;
const PARTICLE_FALLING_DUST: i32 = 23;
const PARTICLE_ITEM: i32 = 32;

/// "Immediate respawn", a game event 1.14.4 does not have.
const EVENT_IMMEDIATE_RESPAWN: u8 = 11;
/// The height of the layer of 1.15's biomes that 1.14.4's are taken from (in quarters: 64).
const BIOME_LAYER: usize = 16;

/// What this step knows of an entity.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// Anything alive, which has the stinger count at 12.
    Living,
    Bee,
    Enderman,
    Wolf,
    Minecart,
}

fn err(msg: impl Into<String>) -> DecodeError {
    DecodeError::Other(msg.into())
}

/// 1.14.4 item id for a 1.15 one.
pub fn item_id(id: i32) -> i32 {
    lookup(&d::ITEMS, id, 1)
}

/// 1.15 item id for a 1.14.4 one.
pub fn item_id_to_server(id: i32) -> i32 {
    lookup(&d::ITEMS_REVERSE, id, 1)
}

fn block_state(id: i32) -> i32 {
    lookup(&d::BLOCK_STATES, id, 0)
}

fn item(r: &mut Reader, w: &mut Writer) -> Result<()> {
    item_with(r, w, item_id)
}

/// LOGIN without the seed's hash and the death screen setting.
fn login(p: &[u8]) -> Result<Vec<u8>> {
    let mut r = Reader::new(p);
    let mut w = Writer::with_capacity(p.len());
    w.raw(r.bytes(4 + 1 + 4)?); // entity, game mode, world
    r.i64()?;
    w.u8(r.u8()?);
    string_copy(&mut r, &mut w)?; // level type
    varint_copy(&mut r, &mut w)?; // view distance
    w.bool(r.bool()?); // reduced debug information
    Ok(w.into_inner())
}

fn respawn(p: &[u8]) -> Result<Vec<u8>> {
    let mut r = Reader::new(p);
    let mut w = Writer::with_capacity(p.len());
    w.i32(r.i32()?);
    r.i64()?;
    w.raw(r.remaining());
    Ok(w.into_inner())
}

/// One section of a chunk with 1.14.4's block numbers (packed the same way).
fn section(r: &mut Reader, w: &mut Writer) -> Result<()> {
    w.i16(r.i16()?);
    let bits = r.u8()?;
    w.u8(bits);
    if bits == 0 || bits > 32 {
        return Err(err(format!("a section {bits} bits wide")));
    }
    if bits <= 8 {
        let n = varint_copy(r, w)?;
        for _ in 0..n.max(0) {
            w.varint(block_state(r.varint()?));
        }
        w.long_array_raw(r.long_array_raw()?);
    } else {
        // the global numbers, which may need more or fewer bits: unpacked and packed again
        let bits = u32::from(bits);
        let longs = r.long_array()?;
        let mask = (1u64 << bits) - 1;
        let states = (0..4096usize).map(|i| {
            let at = i * bits as usize;
            let (word, offset) = (at / 64, (at % 64) as u32);
            let mut v = (longs[word] as u64) >> offset;
            if offset + bits > 64 {
                v |= (longs[word + 1] as u64) << (64 - offset);
            }
            block_state((v & mask) as i32) as u32
        });
        w.long_array(&super::v1_15::pack_spanning(states, bits));
    }
    Ok(())
}

/// LEVEL_CHUNK: the biomes, one for each column, go after the sections.
fn level_chunk(p: &[u8]) -> Result<Vec<u8>> {
    let mut r = Reader::new(p);
    let mut w = Writer::with_capacity(p.len());
    w.raw(r.bytes(8)?);
    let full = r.bool()?;
    w.bool(full);
    let mask = varint_copy(&mut r, &mut w)?;
    super::v1_17_1::nbt_copy(&mut r, &mut w)?; // height maps
    let mut biomes = Vec::new();
    if full {
        let all: Vec<i32> = (0..1024).map(|_| r.i32()).collect::<Result<_>>()?;
        for z in 0..16 {
            for x in 0..16 {
                biomes.push(all[BIOME_LAYER << 4 | (z >> 2) << 2 | x >> 2]);
            }
        }
    }
    let mut sr = Reader::new(r.byte_array()?);
    let mut sections = Writer::with_capacity(sr.len() + biomes.len() * 4);
    for _ in 0..mask.count_ones() {
        section(&mut sr, &mut sections)?;
    }
    for biome in biomes {
        sections.i32(biome);
    }
    w.byte_array(&sections.buf);
    w.raw(r.remaining());
    Ok(w.into_inner())
}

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

fn block_update(p: &[u8]) -> Result<Vec<u8>> {
    let mut r = Reader::new(p);
    let mut w = Writer::with_capacity(p.len());
    w.i64(r.i64()?).varint(block_state(r.varint()?)).raw(r.remaining());
    Ok(w.into_inner())
}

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

/// LEVEL_PARTICLES: the position as floats.
fn level_particles(p: &[u8]) -> Result<Vec<u8>> {
    let mut r = Reader::new(p);
    let mut w = Writer::with_capacity(p.len());
    let id = r.i32()?;
    w.i32(particle_id(id)).bool(r.bool()?);
    for _ in 0..3 {
        w.f32(r.f64()? as f32);
    }
    w.raw(r.bytes(12 + 4 + 4)?); // spread, speed, count
    particle_data(id, &mut r, &mut w)?;
    Ok(w.into_inner())
}

/// ADD_ENTITY and ADD_MOB: (id, 1.15 type, packet). Mobs and players end with their entity
/// data in 1.14.4: none is given there, it follows in its own packet.
fn add_entity(p: &[u8], mob: bool) -> Result<(i32, i32, Vec<u8>)> {
    let mut r = Reader::new(p);
    let mut w = Writer::with_capacity(p.len() + 1);
    let id = varint_copy(&mut r, &mut w)?;
    w.raw(r.bytes(16)?);
    let kind = r.varint()?;
    w.varint(lookup(&d::ENTITIES, kind, 0));
    if !mob && kind == FALLING_BLOCK {
        w.raw(r.bytes(24 + 2)?);
        w.i32(block_state(r.i32()?));
    }
    w.raw(r.remaining());
    if mob {
        w.u8(0xff);
    }
    Ok((id, kind, w.into_inner()))
}

fn kind_of(ty: i32, alive: bool) -> Option<Kind> {
    Some(match ty {
        BEE => Kind::Bee,
        ENDERMAN => Kind::Enderman,
        WOLF => Kind::Wolf,
        t if MINECARTS.contains(&t) && !alive => Kind::Minecart,
        ARMOR_STAND => Kind::Living,
        _ if alive => Kind::Living,
        _ => return None,
    })
}

/// One value of an entity's data with 1.14.4's numbers inside it.
fn data_value(ty: i32, minecart_block: bool, r: &mut Reader, w: &mut Writer) -> Result<()> {
    match ty {
        0 | 7 => {
            w.raw(r.bytes(1)?);
        }
        1 => {
            let v = r.varint()?;
            w.varint(if minecart_block { block_state(v) } else { v });
        }
        11 | 17 | 18 => {
            varint_copy(r, w)?;
        }
        2 => {
            w.raw(r.bytes(4)?);
        }
        3 | 4 => string_copy(r, w)?,
        5 => {
            let present = r.bool()?;
            w.bool(present);
            if present {
                string_copy(r, w)?;
            }
        }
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
        14 => super::v1_17_1::nbt_copy(r, w)?,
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

/// SET_ENTITY_DATA under 1.14.4's indexes.
fn entity_data(p: &[u8], kind: Option<Kind>) -> Result<Vec<u8>> {
    let mut r = Reader::new(p);
    let mut w = Writer::with_capacity(p.len());
    varint_copy(&mut r, &mut w)?;
    let alive = kind.is_some_and(|k| k != Kind::Minecart);
    loop {
        let index = r.u8()?;
        if index == 0xff {
            w.u8(0xff);
            break;
        }
        let ty = r.varint()?;
        let mut value = Writer::new();
        data_value(ty, kind == Some(Kind::Minecart) && index == 10, &mut r, &mut value)?;
        let index = match kind {
            // the stingers in it
            _ if alive && index == 12 => continue,
            Some(Kind::Enderman) if index == 17 => continue,
            // a bee shows as a pufferfish: nothing past what every mob has
            Some(Kind::Bee) if index >= 15 => continue,
            // a wolf's two values after its owner keep their places, past the health 1.14.4
            // keeps there
            Some(Kind::Wolf) if index >= 18 => index,
            _ if alive && index > 12 => index - 1,
            _ => index,
        };
        w.u8(index).varint(ty).raw(&value.buf);
        // a wolf's health, which 1.14.4 also keeps at 17
        if kind == Some(Kind::Wolf) && index == 8 && ty == 2 {
            w.u8(17).varint(2).raw(&value.buf);
        }
    }
    Ok(w.into_inner())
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

fn set_equipped_item(p: &[u8]) -> Result<Vec<u8>> {
    let mut r = Reader::new(p);
    let mut w = Writer::with_capacity(p.len());
    varint_copy(&mut r, &mut w)?;
    varint_copy(&mut r, &mut w)?;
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
            // the plain statistics: 1.15 added using an anvil and a grindstone, at the end
            _ => (id < 69).then_some(id),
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

/// GAME_EVENT; `None` for "immediate respawn", which 1.14.4 does not have.
fn game_event(p: &[u8]) -> Option<Vec<u8>> {
    (p.first() != Some(&EVENT_IMMEDIATE_RESPAWN)).then(|| p.to_vec())
}

fn item_first(p: &[u8], skip: usize) -> Result<Vec<u8>> {
    let mut r = Reader::new(p);
    let mut w = Writer::with_capacity(p.len());
    w.raw(r.bytes(skip)?);
    item_with(&mut r, &mut w, item_id_to_server)?;
    w.raw(r.remaining());
    Ok(w.into_inner())
}

fn container_click(p: &[u8]) -> Result<Vec<u8>> {
    let mut r = Reader::new(p);
    let mut w = Writer::with_capacity(p.len());
    w.raw(r.bytes(1 + 2 + 1 + 2)?);
    varint_copy(&mut r, &mut w)?;
    item_with(&mut r, &mut w, item_id_to_server)?;
    Ok(w.into_inner())
}

/// 1.15 → 1.14.4.
#[derive(Default)]
pub struct V1_15To1_14_4 {
    kinds: HashMap<i32, Kind>,
}

impl V1_15To1_14_4 {
    pub fn new() -> Self {
        Self::default()
    }

    fn play_clientbound(&mut self, pkt: &mut Packet, out: &mut Vec<Packet>) -> TResult {
        let p = &pkt.payload[..];
        let e = |e: DecodeError| format!("clientbound 0x{:02x}: {e}", pkt.id);
        let id = match pkt.id {
            BLOCK_BREAK_ACK => OLD_BLOCK_BREAK_ACK,
            id if id > BLOCK_BREAK_ACK => id - 1,
            id => id,
        };
        let payload = match pkt.id {
            LEVEL_CHUNK => level_chunk(p).map_err(e)?,
            CHUNK_BLOCKS_UPDATE => chunk_blocks_update(p).map_err(e)?,
            BLOCK_UPDATE | BLOCK_BREAK_ACK => block_update(p).map_err(e)?,
            BLOCK_EVENT => block_event(p).map_err(e)?,
            LEVEL_EVENT => level_event(p).map_err(e)?,
            LEVEL_PARTICLES => level_particles(p).map_err(e)?,
            LOGIN => {
                self.kinds.clear();
                // the player is alive too
                let me = Reader::new(p).i32().map_err(e)?;
                self.kinds.insert(me, Kind::Living);
                login(p).map_err(e)?
            }
            RESPAWN => {
                // the player keeps their entity; everything else goes
                self.kinds.retain(|_, k| *k == Kind::Living);
                respawn(p).map_err(e)?
            }
            ADD_ENTITY | ADD_MOB => {
                let (entity, kind, payload) = add_entity(p, pkt.id == ADD_MOB).map_err(e)?;
                match kind_of(kind, pkt.id == ADD_MOB) {
                    Some(k) => self.kinds.insert(entity, k),
                    None => self.kinds.remove(&entity),
                };
                payload
            }
            ADD_PLAYER => {
                let entity = Reader::new(p).varint().map_err(e)?;
                self.kinds.insert(entity, Kind::Living);
                let mut payload = std::mem::take(&mut pkt.payload);
                payload.push(0xff);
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
            GAME_EVENT => match game_event(p) {
                Some(payload) => payload,
                None => return Ok(()),
            },
            SET_EQUIPPED_ITEM => set_equipped_item(p).map_err(e)?,
            CONTAINER_SET_CONTENT => container_set_content(p).map_err(e)?,
            CONTAINER_SET_SLOT => container_set_slot(p).map_err(e)?,
            COOLDOWN => cooldown(p).map_err(e)?,
            MERCHANT_OFFERS => merchant_offers(p, item_id).map_err(e)?,
            UPDATE_ADVANCEMENTS => update_advancements(p, item_id).map_err(e)?,
            UPDATE_RECIPES => super::memo::cached(11514, p, || super::v1_17_1::update_recipes(p, item_id)).map_err(e)?,
            UPDATE_TAGS => update_tags(p).map_err(e)?,
            AWARD_STATS => award_stats(p).map_err(e)?,
            SOUND | SOUND_ENTITY => sound(p).map_err(e)?,
            _ => std::mem::take(&mut pkt.payload),
        };
        out.push(Packet::new(id, payload));
        Ok(())
    }

    fn play_serverbound(&mut self, pkt: &mut Packet, out: &mut Vec<Packet>) -> TResult {
        let p = &pkt.payload[..];
        let e = |e: DecodeError| format!("serverbound 0x{:02x}: {e}", pkt.id);
        let payload = match pkt.id {
            CONTAINER_CLICK => container_click(p).map_err(e)?,
            EDIT_BOOK => item_first(p, 0).map_err(e)?,
            SET_CREATIVE_MODE_SLOT => item_first(p, 2).map_err(e)?,
            _ => std::mem::take(&mut pkt.payload),
        };
        out.push(Packet::new(pkt.id, payload));
        Ok(())
    }
}

impl Translator for V1_15To1_14_4 {
    fn from(&self) -> Version {
        Version { protocol: 573 }
    }
    fn to(&self) -> Version {
        Version { protocol: 498 }
    }
    fn clientbound(&mut self, state: State, pkt: &mut Packet, out: &mut Vec<Packet>) -> TResult {
        match state {
            State::Play => self.play_clientbound(pkt, out),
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

/// 1.14.4's villager trades, per offer: two items wanted, maybe a third, then whether it is
/// sold out, uses, most uses, experience and the special price (copied by `copy_offer`), then
/// the price multiplier and (from 1.14.4) the demand; then the level, experience, whether it
/// is a villager and (from 1.14.3) whether it can restock. `drop_demand` leaves out a demand
/// that is there, `drop_restock` the last.
fn merchant_offers_without(p: &[u8], drop_demand: bool, drop_restock: bool) -> Result<Vec<u8>> {
    let mut r = Reader::new(p);
    let mut w = Writer::with_capacity(p.len());
    varint_copy(&mut r, &mut w)?; // window
    let n = r.u8()?;
    w.u8(n);
    for _ in 0..n {
        let any = |r: &mut Reader, w: &mut Writer| item_with(r, w, |id| id);
        any(&mut r, &mut w)?;
        any(&mut r, &mut w)?;
        let third = r.bool()?;
        w.bool(third);
        if third {
            any(&mut r, &mut w)?;
        }
        w.raw(r.bytes(1 + 4 * 4 + 4)?); // sold out, uses, most uses, experience, special price, multiplier
        if drop_demand {
            r.bytes(4)?;
        }
    }
    varint_copy(&mut r, &mut w)?; // level
    varint_copy(&mut r, &mut w)?; // experience
    w.bool(r.bool()?); // a villager (not a wandering trader)
    if !drop_restock {
        w.raw(r.remaining());
    }
    Ok(w.into_inner())
}

/// 1.14.4's villager trades packet.
const MERCHANT_OFFERS_1_14_4: i32 = 39;

/// 1.14.4 → 1.14.3: no acknowledgement of a block broken (1.14.3 guesses), and a villager's
/// offers have no demand.
#[derive(Default)]
pub struct V1_14_4To1_14_3;

impl Translator for V1_14_4To1_14_3 {
    fn from(&self) -> Version {
        Version { protocol: 498 }
    }
    fn to(&self) -> Version {
        Version { protocol: 490 }
    }
    fn clientbound(&mut self, state: State, pkt: &mut Packet, out: &mut Vec<Packet>) -> TResult {
        if state == State::Play {
            match pkt.id {
                OLD_BLOCK_BREAK_ACK => return Ok(()),
                MERCHANT_OFFERS_1_14_4 => {
                    let payload = merchant_offers_without(&pkt.payload, true, false).map_err(|e| format!("clientbound 0x27: {e}"))?;
                    out.push(Packet::new(pkt.id, payload));
                    return Ok(());
                }
                _ => {}
            }
        }
        out.push(Packet::new(pkt.id, std::mem::take(&mut pkt.payload)));
        Ok(())
    }
    fn serverbound(&mut self, _: State, pkt: &mut Packet, out: &mut Vec<Packet>) -> TResult {
        out.push(Packet::new(pkt.id, std::mem::take(&mut pkt.payload)));
        Ok(())
    }
}

/// 1.14.3 → 1.14.2: a villager's offers do not say whether it can restock.
#[derive(Default)]
pub struct V1_14_3To1_14_2;

impl Translator for V1_14_3To1_14_2 {
    fn from(&self) -> Version {
        Version { protocol: 490 }
    }
    fn to(&self) -> Version {
        Version { protocol: 485 }
    }
    fn clientbound(&mut self, state: State, pkt: &mut Packet, out: &mut Vec<Packet>) -> TResult {
        if state == State::Play && pkt.id == MERCHANT_OFFERS_1_14_4 {
            let payload = merchant_offers_without(&pkt.payload, false, true).map_err(|e| format!("clientbound 0x27: {e}"))?;
            out.push(Packet::new(pkt.id, payload));
            return Ok(());
        }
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
