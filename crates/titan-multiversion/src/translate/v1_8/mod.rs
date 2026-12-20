//! 1.9 (protocol 107) ↔ 1.8 (47).
//!
//! 1.9 is the combat update, and it changed most of what goes over the wire:
//! - Positions are numbers with fractions in 1.9; 1.8 counts entities in 32nds of a block, and
//!   moves them by bytes of those (1.9 by shorts of 4096ths). This step keeps where each entity
//!   is in both and sends 1.8 the difference, or the whole position when the move is too far.
//! - Chunks list every block in 1.8 (two bytes each), then all the block light, then the sky's,
//!   with no palette; an empty chunk unloads one. Spawning names no UUID for mobs and objects.
//! - 1.8 has no second hand, no boss bars, no cooldowns, no passengers (one rider, "attached"),
//!   and does not confirm teleports: this step confirms them for it. Sounds are played by name
//!   ("mob.zombie.say") from 1.8's list, and the world's sound events have other numbers.
//! - Entity data is a different format altogether (see `entity`), and potions and spawn eggs are
//!   told apart by their damage (see `items`).
//! - From the client: using an item and placing a block are one packet in 1.8, the arm swing and
//!   using an entity name no hand, and a sign's lines are text components.

mod entity;
mod items;
#[cfg(test)]
mod tests;

use super::data_1_8 as d;
use super::legacy::{self as l, Changes};
use super::v1_17_1::varint_copy;
use super::{Packet, State, TResult, Translator};
use crate::proto::buf::{Reader, Result, Writer};
use crate::proto::version::Version;
use entity::{Flags, Kind};
use std::collections::HashMap;

// Clientbound packets of 1.9 (protocol 107; 1.9.4's numbers with the sign packet at 70).
const SPAWN_OBJECT: i32 = 0;
const SPAWN_XP_ORB: i32 = 1;
const SPAWN_GLOBAL: i32 = 2;
const SPAWN_MOB: i32 = 3;
const SPAWN_PAINTING: i32 = 4;
const SPAWN_PLAYER: i32 = 5;
const ANIMATION: i32 = 6;
const BLOCK_ENTITY_DATA: i32 = 9;
const BLOCK_ACTION: i32 = 10;
const BLOCK_CHANGE: i32 = 11;
const MULTI_BLOCK_CHANGE: i32 = 16;
const WINDOW_ITEMS: i32 = 20;
const SET_SLOT: i32 = 22;
const CUSTOM_PAYLOAD: i32 = 24;
const CUSTOM_SOUND: i32 = 25;
const UNLOAD_CHUNK: i32 = 29;
const CHUNK_DATA: i32 = 32;
const EFFECT: i32 = 33;
const PARTICLES: i32 = 34;
const JOIN_GAME: i32 = 35;
const MAP: i32 = 36;
const REL_MOVE: i32 = 37;
const LOOK_MOVE: i32 = 38;
const PLAYER_POS_LOOK: i32 = 46;
const DESTROY_ENTITIES: i32 = 48;
const RESPAWN: i32 = 51;
const ENTITY_METADATA: i32 = 57;
const ATTACH: i32 = 58;
const ENTITY_EQUIPMENT: i32 = 60;
const SET_PASSENGERS: i32 = 64;
const TEAMS: i32 = 65;
const SOUND_EFFECT: i32 = 71;
const ENTITY_TELEPORT: i32 = 74;
const ENTITY_EFFECT: i32 = 76;

/// 1.8's number for each 1.9 clientbound packet (-1: none, or made here).
const CLIENTBOUND: [i32; 77] = [
    14, 17, 44, 15, 16, 12, 11, 55, 37, 53, 36, 35, -1, 65, 58, 2, 34, 50, 46, 45, 48, 49, 47, -1, 63, 41, 64, 26, 39, 33, 43, 0, 33, 40, 42, 1, 52, 21, 23, 22, 20, -1, 54, 57, 66, 56, 8, 10,
    19, 30, 72, 7, 25, 68, 67, 9, 61, 28, 27, 18, 4, 31, 6, 59, 27, 62, 60, 5, 3, 69, 51, 41, 71, 13, 24, 32, 29,
];

/// 1.9's number for each 1.8 serverbound packet.
const SERVERBOUND: [i32; 26] = [11, 2, 10, 15, 12, 14, 13, 19, 28, 23, 26, 20, 21, 8, 7, 5, 24, 6, 25, 18, 1, 4, 3, 9, 27, 22];
// 1.8's serverbound packets this step changes.
const SB_USE_ENTITY: i32 = 2;
const SB_PLACEMENT: i32 = 8;
const SB_ANIMATION: i32 = 10;
const SB_ENTITY_ACTION: i32 = 11;
const SB_CLICK_WINDOW: i32 = 14;
const SB_CREATIVE: i32 = 16;
const SB_UPDATE_SIGN: i32 = 18;
const SB_TAB_COMPLETE: i32 = 20;
const SB_SETTINGS: i32 = 21;
const SB_CUSTOM_PAYLOAD: i32 = 23;
// 1.9's.
const TELEPORT_CONFIRM: i32 = 0;
const USE_ITEM: i32 = 29;

// Object types 1.8 lacks.
const OBJECT_CLOUD: u8 = 3;
const OBJECT_SHULKER_BULLET: u8 = 67;
const OBJECT_SPECTRAL_ARROW: u8 = 91;
const OBJECT_DRAGON_FIREBALL: u8 = 93;
const SLIME: u8 = 55;

fn same_item(_: i16, _: i16) -> Option<(i16, i16)> {
    None
}

/// Blocks only: items are changed by `items` (potions and eggs need more than an item's number).
const CHANGES: Changes = Changes { block: items::block, item: same_item, tag_down: l::keep_tag, tag_up: l::keep_tag };

fn fixed(v: f64) -> i32 {
    (v * 32.0).floor() as i32
}

/// Where an entity is: exactly (in 4096ths, as 1.9 moves it) and as 1.8 was last told (32nds).
#[derive(Clone, Copy, Default)]
struct Place {
    exact: [i64; 3],
    told: [i32; 3],
}

impl Place {
    fn at(x: f64, y: f64, z: f64) -> Self {
        let exact = [(x * 4096.0).round() as i64, (y * 4096.0).round() as i64, (z * 4096.0).round() as i64];
        Place { exact, told: [fixed(x), fixed(y), fixed(z)] }
    }
}

/// 1.9 → 1.8.
pub struct V1_9To1_8 {
    kinds: HashMap<i32, Kind>,
    places: HashMap<i32, Place>,
    flags: HashMap<i32, Flags>,
    /// Each vehicle's riders, to tell 1.8 who sits on what.
    riders: HashMap<i32, Vec<i32>>,
    sky: bool,
    /// The player's own entity.
    me: i32,
    replies: Vec<(State, Packet)>,
}

impl Default for V1_9To1_8 {
    fn default() -> Self {
        Self { kinds: HashMap::new(), places: HashMap::new(), flags: HashMap::new(), riders: HashMap::new(), sky: true, me: -1, replies: Vec::new() }
    }
}

fn attach(rider: i32, vehicle: i32, leash: bool) -> Packet {
    let mut w = Writer::with_capacity(9);
    w.i32(rider).i32(vehicle).bool(leash);
    Packet::new(27, w.into_inner())
}

/// A 1.9 chunk section's blocks, as 1.8's two bytes each (low first).
fn section_blocks(r: &mut Reader, out: &mut Vec<u8>) -> Result<()> {
    let bits = u32::from(r.u8()?);
    let n = r.varint()?;
    let mut palette = Vec::with_capacity(n.max(0) as usize);
    for _ in 0..n.max(0) {
        palette.push(r.varint()? as u32);
    }
    let longs = r.long_array()?;
    let mask = if bits == 0 { 0 } else { (1u64 << bits) - 1 };
    for i in 0..4096usize {
        let v = if bits == 0 {
            0
        } else {
            let at = i * bits as usize;
            let (word, offset) = (at / 64, (at % 64) as u32);
            let mut v = (longs.get(word).copied().unwrap_or(0) as u64) >> offset;
            if offset + bits > 64 {
                v |= (longs.get(word + 1).copied().unwrap_or(0) as u64) << (64 - offset);
            }
            (v & mask) as u32
        };
        let state = if palette.is_empty() { v } else { palette.get(v as usize).copied().unwrap_or(0) };
        let state = items::block(state) as u16;
        out.extend_from_slice(&state.to_le_bytes());
    }
    Ok(())
}

/// CHUNK_DATA in 1.8's layout: every section's blocks, then their block light, then sky light.
fn chunk(p: &[u8], sky: bool) -> Result<Vec<u8>> {
    let mut r = Reader::new(p);
    let (x, z) = (r.i32()?, r.i32()?);
    let full = r.bool()?;
    let mask = r.varint()?;
    let mut sr = Reader::new(r.byte_array()?);
    let mut blocks = Vec::with_capacity(8192 * 8);
    let mut light = Vec::with_capacity(2048 * 8);
    let mut sky_light = Vec::with_capacity(2048 * 8);
    for y in 0..16 {
        if mask & 1 << y == 0 {
            continue;
        }
        section_blocks(&mut sr, &mut blocks)?;
        light.extend_from_slice(sr.bytes(2048)?);
        if sky {
            sky_light.extend_from_slice(sr.bytes(2048)?);
        }
    }
    let mut w = Writer::with_capacity(blocks.len() + light.len() * 2 + 300);
    w.i32(x).i32(z).bool(full).u16(mask as u16);
    let biomes = if full { sr.bytes(256)? } else { &[][..] };
    w.varint((blocks.len() + light.len() + sky_light.len() + biomes.len()) as i32);
    w.raw(&blocks).raw(&light).raw(&sky_light).raw(biomes);
    Ok(w.into_inner())
}

/// An empty full chunk: how 1.8 unloads one.
fn unload(p: &[u8]) -> Result<Vec<u8>> {
    let mut r = Reader::new(p);
    let mut w = Writer::with_capacity(12);
    w.i32(r.i32()?).i32(r.i32()?).bool(true).u16(0).varint(0);
    Ok(w.into_inner())
}

/// The world's sound events by 1.8's numbers (None: 1.8 has none).
fn event(id: i32) -> Option<i32> {
    Some(match id {
        1000..=1002 => id,
        1003 | 1004 => 1002,
        1005..=1008 | 1037 => 1003,
        1011..=1014 | 1036 => 1006,
        1009 => 1004,
        1010 => 1005,
        1015 => 1007,
        1016 | 1017 => 1008,
        1018 => 1009,
        1019 => 1010,
        1020 => 1011,
        1021 | 1022 => 1012,
        1023 => 1013,
        1024 => 1014,
        1025 => 1015,
        1026 => 1016,
        1027 => 1017,
        1028 => 1018,
        1029..=1031 => id - 9,
        2000..=2005 => id,
        _ => return None,
    })
}

fn particle(id: i32) -> i32 {
    match id {
        42 => 13, // dragon breath: a spell
        43 => 3,  // end rod: a firework spark
        44 => 9,  // damage indicator: a hit
        45 => 0,  // sweep: a puff
        other => other,
    }
}

fn sound_name(id: i32) -> Option<&'static str> {
    d::SOUNDS.get(usize::try_from(id).ok()?).map(|s| s.1).filter(|s| !s.is_empty())
}

impl V1_9To1_8 {
    pub fn new() -> Self {
        Self::default()
    }

    fn metadata(&mut self, eid: i32, r: &mut Reader, w: &mut Writer) -> Result<()> {
        let kind = self.kinds.get(&eid).copied().unwrap_or(Kind::Mob(0));
        let entries = l::read_data(r, &CHANGES, false)?;
        let flags = self.flags.entry(eid).or_default();
        let values = entity::convert(kind, &entries, flags, items::block);
        entity::write(w, &values);
        Ok(())
    }

    fn forget(&mut self, eid: i32) {
        self.kinds.remove(&eid);
        self.places.remove(&eid);
        self.flags.remove(&eid);
        self.riders.remove(&eid);
    }

    /// A move by 4096ths: as a move by 32nds, or the whole place if that is too far.
    fn moved(&mut self, eid: i32, delta: [i64; 3], look: Option<(u8, u8)>, ground: bool, out: &mut Vec<Packet>) {
        let place = self.places.entry(eid).or_default();
        let mut step = [0i32; 3];
        let mut far = false;
        for a in 0..3 {
            place.exact[a] += delta[a];
            let now = place.exact[a].div_euclid(128) as i32;
            step[a] = now - place.told[a];
            far |= !(-128..=127).contains(&step[a]);
            place.told[a] = now;
        }
        let mut w = Writer::with_capacity(24);
        w.varint(eid);
        if far {
            let (yaw, pitch) = look.unwrap_or((0, 0));
            w.i32(place.told[0]).i32(place.told[1]).i32(place.told[2]).u8(yaw).u8(pitch).bool(ground);
            out.push(Packet::new(24, w.into_inner()));
            return;
        }
        w.i8(step[0] as i8).i8(step[1] as i8).i8(step[2] as i8);
        match look {
            Some((yaw, pitch)) => {
                w.u8(yaw).u8(pitch).bool(ground);
                out.push(Packet::new(23, w.into_inner()));
            }
            None => {
                w.bool(ground);
                out.push(Packet::new(21, w.into_inner()));
            }
        }
    }

    fn play_clientbound(&mut self, pkt: &mut Packet, out: &mut Vec<Packet>) -> Result<()> {
        let Some(&old) = CLIENTBOUND.get(pkt.id as usize) else { return Ok(()) };
        let p = &pkt.payload[..];
        let c = &CHANGES;
        let payload = match pkt.id {
            JOIN_GAME | RESPAWN => {
                let dimension = if pkt.id == JOIN_GAME { p.get(5).map(|d| *d as i8 as i32) } else { Reader::new(p).i32().ok() };
                self.sky = dimension.unwrap_or(0) == 0;
                if pkt.id == JOIN_GAME {
                    self.me = Reader::new(p).i32()?;
                }
                self.kinds.clear();
                self.places.clear();
                self.flags.clear();
                self.riders.clear();
                std::mem::take(&mut pkt.payload)
            }
            SPAWN_OBJECT => {
                let mut r = Reader::new(p);
                let eid = r.varint()?;
                r.uuid()?;
                let ty = r.u8()?;
                let (x, y, z) = (r.f64()?, r.f64()?, r.f64()?);
                let (pitch, yaw) = (r.u8()?, r.u8()?);
                let data = r.i32()?;
                let velocity = r.bytes(6)?;
                let old_ty = match ty {
                    OBJECT_CLOUD => return Ok(()),
                    OBJECT_SPECTRAL_ARROW => 60,
                    OBJECT_DRAGON_FIREBALL => 63,
                    OBJECT_SHULKER_BULLET => 61,
                    other => other,
                };
                self.kinds.insert(eid, Kind::Object(ty, data));
                self.places.insert(eid, Place::at(x, y, z));
                let data = if ty == l::OBJECT_FALLING_BLOCK { l::block_state_id(c, data) } else { data };
                let mut w = Writer::with_capacity(40);
                w.varint(eid).u8(old_ty).i32(fixed(x)).i32(fixed(y)).i32(fixed(z)).u8(pitch).u8(yaw).i32(data);
                if data > 0 {
                    w.raw(velocity);
                }
                w.into_inner()
            }
            SPAWN_MOB => {
                let mut r = Reader::new(p);
                let eid = r.varint()?;
                r.uuid()?;
                let ty = r.u8()?;
                let (x, y, z) = (r.f64()?, r.f64()?, r.f64()?);
                let angles = r.bytes(3 + 6)?;
                self.kinds.insert(eid, Kind::Mob(ty));
                self.places.insert(eid, Place::at(x, y, z));
                let mut w = Writer::with_capacity(p.len());
                w.varint(eid).u8(if ty == entity::SHULKER { SLIME } else { ty }).i32(fixed(x)).i32(fixed(y)).i32(fixed(z)).raw(angles);
                let entries = l::read_data(&mut r, c, false)?;
                let flags = self.flags.entry(eid).or_default();
                let mut values = entity::convert(Kind::Mob(ty), &entries, flags, items::block);
                if ty == entity::SHULKER {
                    values.push(entity::Value { ty: 0, index: 16, bytes: vec![1] });
                }
                entity::write(&mut w, &values);
                w.into_inner()
            }
            SPAWN_PLAYER => {
                let mut r = Reader::new(p);
                let eid = r.varint()?;
                let uuid = r.uuid()?;
                let (x, y, z) = (r.f64()?, r.f64()?, r.f64()?);
                let angles = r.bytes(2)?;
                self.kinds.insert(eid, Kind::Player);
                self.places.insert(eid, Place::at(x, y, z));
                let mut w = Writer::with_capacity(p.len());
                w.varint(eid).uuid(uuid).i32(fixed(x)).i32(fixed(y)).i32(fixed(z)).raw(angles).i16(0);
                self.metadata(eid, &mut r, &mut w)?;
                w.into_inner()
            }
            SPAWN_PAINTING => {
                let mut r = Reader::new(p);
                let mut w = Writer::with_capacity(p.len());
                varint_copy(&mut r, &mut w)?;
                r.uuid()?;
                w.raw(r.remaining());
                w.into_inner()
            }
            SPAWN_XP_ORB | SPAWN_GLOBAL => {
                let mut r = Reader::new(p);
                let mut w = Writer::with_capacity(p.len());
                varint_copy(&mut r, &mut w)?;
                if pkt.id == SPAWN_GLOBAL {
                    w.u8(r.u8()?);
                }
                w.i32(fixed(r.f64()?)).i32(fixed(r.f64()?)).i32(fixed(r.f64()?)).raw(r.remaining());
                w.into_inner()
            }
            ENTITY_TELEPORT => {
                let mut r = Reader::new(p);
                let eid = r.varint()?;
                let (x, y, z) = (r.f64()?, r.f64()?, r.f64()?);
                let place = Place::at(x, y, z);
                self.places.insert(eid, place);
                let mut w = Writer::with_capacity(20);
                w.varint(eid).i32(place.told[0]).i32(place.told[1]).i32(place.told[2]).raw(r.remaining());
                w.into_inner()
            }
            REL_MOVE | LOOK_MOVE => {
                let mut r = Reader::new(p);
                let eid = r.varint()?;
                let delta = [i64::from(r.i16()?), i64::from(r.i16()?), i64::from(r.i16()?)];
                let look = if pkt.id == LOOK_MOVE { Some((r.u8()?, r.u8()?)) } else { None };
                let ground = r.bool()?;
                self.moved(eid, delta, look, ground, out);
                return Ok(());
            }
            DESTROY_ENTITIES => {
                let mut r = Reader::new(p);
                for e in r.list(|r| r.varint())? {
                    self.forget(e);
                }
                std::mem::take(&mut pkt.payload)
            }
            ENTITY_METADATA => {
                let mut r = Reader::new(p);
                let mut w = Writer::with_capacity(p.len());
                let eid = varint_copy(&mut r, &mut w)?;
                if eid == self.me {
                    // the player's own entity, never spawned to itself
                    self.kinds.insert(eid, Kind::Player);
                }
                self.metadata(eid, &mut r, &mut w)?;
                w.into_inner()
            }
            ENTITY_EQUIPMENT => {
                let mut r = Reader::new(p);
                let eid = r.varint()?;
                let slot = r.varint()?;
                let old_slot = match slot {
                    0 => 0,
                    1 => return Ok(()), // the other hand
                    s => s - 1,
                };
                let mut w = Writer::with_capacity(p.len());
                w.varint(eid).i16(old_slot as i16);
                items::item_down(&mut r, &mut w)?;
                w.into_inner()
            }
            WINDOW_ITEMS => {
                let mut r = Reader::new(p);
                let window = r.u8()?;
                let n = r.i16()?;
                // the player's own inventory has no slot for the other hand in 1.8
                let kept = if window == 0 { n.min(45) } else { n };
                let mut w = Writer::with_capacity(p.len());
                w.u8(window).i16(kept);
                for i in 0..n.max(0) {
                    if i < kept {
                        items::item_down(&mut r, &mut w)?;
                    } else {
                        items::item_down(&mut r, &mut Writer::new())?;
                    }
                }
                w.into_inner()
            }
            SET_SLOT => {
                let mut r = Reader::new(p);
                let window = r.i8()?;
                let slot = r.i16()?;
                if window == 0 && slot == 45 {
                    return Ok(());
                }
                let mut w = Writer::with_capacity(p.len());
                w.i8(window).i16(slot);
                items::item_down(&mut r, &mut w)?;
                w.into_inner()
            }
            CUSTOM_PAYLOAD => {
                let mut r = Reader::new(p);
                match r.string()? {
                    "MC|TrList" => {
                        let mut w = Writer::with_capacity(p.len());
                        w.string("MC|TrList").i32(r.i32()?);
                        let n = r.u8()?;
                        w.u8(n);
                        for _ in 0..n {
                            items::item_down(&mut r, &mut w)?;
                            items::item_down(&mut r, &mut w)?;
                            let third = r.bool()?;
                            w.bool(third);
                            if third {
                                items::item_down(&mut r, &mut w)?;
                            }
                            w.raw(r.bytes(1 + 4 + 4)?);
                        }
                        w.into_inner()
                    }
                    "MC|BOpen" => {
                        let mut w = Writer::new();
                        w.string("MC|BOpen");
                        w.into_inner()
                    }
                    "MC|StopSound" => return Ok(()),
                    _ => std::mem::take(&mut pkt.payload),
                }
            }
            CHUNK_DATA => chunk(p, self.sky)?,
            UNLOAD_CHUNK => unload(p)?,
            BLOCK_CHANGE => l::block_change(p, c)?,
            MULTI_BLOCK_CHANGE => l::multi_block_change(p, c)?,
            BLOCK_ACTION => l::block_action(p, c)?,
            BLOCK_ENTITY_DATA => {
                if p.get(8).is_some_and(|a| *a > 6) {
                    return Ok(());
                }
                std::mem::take(&mut pkt.payload)
            }
            EFFECT => {
                let mut r = Reader::new(p);
                let Some(id) = event(r.i32()?) else { return Ok(()) };
                let pos = r.i64()?;
                let data = r.i32()?;
                let data = match id {
                    2001 => l::block_state_id(c, data),
                    _ => data,
                };
                let mut w = Writer::with_capacity(p.len());
                w.i32(id).i64(pos).i32(data).raw(r.remaining());
                w.into_inner()
            }
            PARTICLES => {
                let mut r = Reader::new(p);
                let id = r.i32()?;
                let mut w = Writer::with_capacity(p.len());
                w.i32(particle(id)).raw(r.bytes(1 + 4 * 7 + 4)?);
                match id {
                    l::PARTICLE_ICON_CRACK => {
                        let (item, damage, _) = items::down(r.varint()? as i16, r.varint()? as i16, None);
                        w.varint(i32::from(item)).varint(i32::from(damage));
                    }
                    l::PARTICLE_BLOCK_CRACK | l::PARTICLE_BLOCK_DUST => {
                        w.varint(l::block_state_id(c, r.varint()?));
                    }
                    _ => {}
                }
                w.into_inner()
            }
            SOUND_EFFECT => {
                let mut r = Reader::new(p);
                let Some(name) = sound_name(r.varint()?) else { return Ok(()) };
                r.varint()?; // the category
                let mut w = Writer::with_capacity(p.len() + name.len());
                w.string(name).raw(r.remaining());
                w.into_inner()
            }
            CUSTOM_SOUND => {
                let mut r = Reader::new(p);
                let name = r.string()?;
                let short = name.strip_prefix("minecraft:").unwrap_or(name);
                let name = d::SOUNDS.iter().find(|(n, _)| *n == short).map_or(name, |(_, o)| *o);
                if name.is_empty() {
                    return Ok(());
                }
                r.varint()?;
                let mut w = Writer::with_capacity(p.len());
                w.string(name).raw(r.remaining());
                w.into_inner()
            }
            ANIMATION => {
                let mut r = Reader::new(p);
                let eid = r.varint()?;
                let what = r.u8()?;
                let mut w = Writer::with_capacity(6);
                w.varint(eid).u8(if what == 3 { 0 } else { what });
                w.into_inner()
            }
            MAP => {
                let mut r = Reader::new(p);
                let mut w = Writer::with_capacity(p.len());
                varint_copy(&mut r, &mut w)?;
                w.u8(r.u8()?);
                r.bool()?; // whether players are tracked
                w.raw(r.remaining());
                w.into_inner()
            }
            TEAMS => {
                let mut r = Reader::new(p);
                let mut w = Writer::with_capacity(p.len());
                w.string(r.string()?);
                let mode = r.u8()?;
                w.u8(mode);
                if mode == 0 || mode == 2 {
                    for _ in 0..3 {
                        w.string(r.string()?);
                    }
                    w.u8(r.u8()?).string(r.string()?);
                    r.string()?; // who teammates push
                    w.u8(r.u8()?);
                }
                w.raw(r.remaining());
                w.into_inner()
            }
            ENTITY_EFFECT => {
                let mut r = Reader::new(p);
                let eid = r.varint()?;
                let effect = r.u8()?;
                if effect > 23 {
                    return Ok(());
                }
                let amplifier = r.u8()?;
                let duration = r.varint()?;
                let flags = r.u8()?;
                let mut w = Writer::with_capacity(p.len());
                w.varint(eid).u8(effect).u8(amplifier).varint(duration).bool(flags & 2 == 0);
                w.into_inner()
            }
            ATTACH => {
                let mut r = Reader::new(p);
                out.push(attach(r.i32()?, r.i32()?, true));
                return Ok(());
            }
            SET_PASSENGERS => {
                let mut r = Reader::new(p);
                let vehicle = r.varint()?;
                let riders = r.list(|r| r.varint())?;
                let before = self.riders.insert(vehicle, riders.clone()).unwrap_or_default();
                for gone in before.iter().filter(|b| !riders.contains(b)) {
                    out.push(attach(*gone, -1, false));
                }
                if let Some(first) = riders.first() {
                    out.push(attach(*first, vehicle, false));
                }
                return Ok(());
            }
            PLAYER_POS_LOOK => {
                let mut r = Reader::new(p);
                let head = r.bytes(8 * 3 + 4 * 2 + 1)?;
                let teleport = r.varint()?;
                let mut w = Writer::with_capacity(5);
                w.varint(teleport);
                self.replies.push((State::Play, Packet::new(TELEPORT_CONFIRM, w.into_inner())));
                head.to_vec()
            }
            _ => {
                if old < 0 {
                    return Ok(());
                }
                std::mem::take(&mut pkt.payload)
            }
        };
        if old >= 0 {
            out.push(Packet::new(old, payload));
        }
        Ok(())
    }

    fn play_serverbound(&mut self, pkt: &mut Packet, out: &mut Vec<Packet>) -> Result<()> {
        let Some(&new_id) = SERVERBOUND.get(pkt.id as usize) else { return Ok(()) };
        let p = &pkt.payload[..];
        let payload = match pkt.id {
            SB_USE_ENTITY => {
                let mut r = Reader::new(p);
                let mut w = Writer::with_capacity(p.len() + 1);
                varint_copy(&mut r, &mut w)?;
                let action = varint_copy(&mut r, &mut w)?;
                w.raw(r.remaining());
                if action != 1 {
                    w.varint(0); // the main hand
                }
                w.into_inner()
            }
            SB_ANIMATION => vec![0],
            SB_PLACEMENT => {
                let mut r = Reader::new(p);
                let pos = r.i64()?;
                let face = r.u8()?;
                let mut held = Writer::new();
                items::item_up(&mut r, &mut held)?;
                let cursor = r.bytes(3)?;
                let held_id = Reader::new(&held.buf).i16().unwrap_or(-1);
                if pos == -1 && face == 255 {
                    out.push(Packet::new(USE_ITEM, vec![0]));
                    return Ok(());
                }
                let mut w = Writer::with_capacity(16);
                w.i64(pos).varint(i32::from(face)).varint(0).raw(cursor);
                out.push(Packet::new(new_id, w.into_inner()));
                // 1.8 uses the item in the same packet: food, bows and the like
                if held_id >= 256 {
                    out.push(Packet::new(USE_ITEM, vec![0]));
                }
                return Ok(());
            }
            SB_ENTITY_ACTION => {
                let mut r = Reader::new(p);
                let eid = r.varint()?;
                let action = r.varint()?;
                let boost = r.varint()?;
                let mut w = Writer::with_capacity(8);
                match action {
                    5 => {
                        // a horse's jump: started and let go at once
                        w.varint(eid).varint(5).varint(boost);
                        out.push(Packet::new(new_id, w.into_inner()));
                        let mut w = Writer::with_capacity(8);
                        w.varint(eid).varint(6).varint(0);
                        w.into_inner()
                    }
                    6 => {
                        w.varint(eid).varint(7).varint(boost);
                        w.into_inner()
                    }
                    a => {
                        w.varint(eid).varint(a).varint(boost);
                        w.into_inner()
                    }
                }
            }
            SB_CLICK_WINDOW => {
                let mut r = Reader::new(p);
                let mut w = Writer::with_capacity(p.len());
                w.raw(r.bytes(1 + 2 + 1 + 2 + 1)?);
                items::item_up(&mut r, &mut w)?;
                w.into_inner()
            }
            SB_CREATIVE => {
                let mut r = Reader::new(p);
                let mut w = Writer::with_capacity(p.len());
                w.raw(r.bytes(2)?);
                items::item_up(&mut r, &mut w)?;
                w.into_inner()
            }
            SB_UPDATE_SIGN => {
                let mut r = Reader::new(p);
                let mut w = Writer::with_capacity(p.len());
                w.i64(r.i64()?);
                for _ in 0..4 {
                    // 1.9 takes the lines as plain text
                    let line = super::v1_12::legacy_text(r.string()?);
                    w.string(&line.replace('§', ""));
                }
                w.into_inner()
            }
            SB_TAB_COMPLETE => {
                let mut r = Reader::new(p);
                let mut w = Writer::with_capacity(p.len() + 1);
                w.string(r.string()?).bool(false).raw(r.remaining());
                w.into_inner()
            }
            SB_SETTINGS => {
                let mut r = Reader::new(p);
                let mut w = Writer::with_capacity(p.len() + 2);
                w.string(r.string()?).u8(r.u8()?).varint(i32::from(r.u8()?)).bool(r.bool()?).u8(r.u8()?).varint(1);
                w.into_inner()
            }
            SB_CUSTOM_PAYLOAD => {
                let mut r = Reader::new(p);
                let channel = r.string()?;
                if channel == "MC|BEdit" || channel == "MC|BSign" {
                    let mut w = Writer::with_capacity(p.len());
                    w.string(channel);
                    items::item_up(&mut r, &mut w)?;
                    w.into_inner()
                } else {
                    std::mem::take(&mut pkt.payload)
                }
            }
            _ => std::mem::take(&mut pkt.payload),
        };
        out.push(Packet::new(new_id, payload));
        Ok(())
    }
}

impl Translator for V1_9To1_8 {
    fn from(&self) -> Version {
        Version { protocol: 107 }
    }
    fn to(&self) -> Version {
        Version { protocol: 47 }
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
        if state != State::Play {
            out.push(Packet::new(pkt.id, std::mem::take(&mut pkt.payload)));
            return Ok(());
        }
        let id = pkt.id;
        self.play_serverbound(pkt, out).map_err(|e| format!("serverbound 0x{id:02x}: {e}"))
    }
    fn take_replies(&mut self) -> Vec<(State, Packet)> {
        std::mem::take(&mut self.replies)
    }
}
