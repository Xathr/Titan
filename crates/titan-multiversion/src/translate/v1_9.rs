//! 1.10 (protocol 210) ↔ 1.9.4 (110) ↔ 1.9.2 (109) ↔ 1.9.1 (108) ↔ 1.9 (107).
//!
//! 1.10 gave every entity a "no gravity" value, the sixth, which moved the rest of their data
//! one place on; 1.9.4 has the old places. It added the polar bear (a cow here), the stray and
//! the husk (kinds of skeleton and zombie, the plain ones here), magma, bone and nether wart
//! blocks and red nether bricks (netherrack, quartz, red wool and nether bricks), sound pitches
//! as a number with a fraction (1.9.4 sends 63rds in a byte), and a resource pack answer
//! without the pack's hash.
//!
//! 1.9.2 and older have no block entities in a chunk: each comes in a packet of its own after
//! it, a sign's in a packet just for signs. 1.9 numbers the world it logs into with one byte.

use super::data_1_9 as d;
use super::legacy::{self as l, Changes, Entry};
use super::v1_11::egg_up;
use super::v1_16_4::lookup;
use super::v1_17_1::varint_copy;
use super::{Packet, State, TResult, Translator};
use crate::proto::buf::{Reader, Result, Writer};
use crate::proto::nbt::{self, Tag};
use crate::proto::version::Version;
use std::collections::HashMap;

const SKELETON: u8 = 51;
const ZOMBIE: u8 = 54;
const COW: u8 = 92;
const POLAR_BEAR: u8 = 102;
const OBJECT_CLOUD: u8 = 3;
const FALLING_DUST: i32 = 46;
const BLOCK_DUST: i32 = 38;

fn block_1_10(v: u32) -> u32 {
    match v >> 4 {
        213 => 87 << 4,
        214 => 35 << 4 | 14,
        215 => 112 << 4,
        216 => 155 << 4,
        217 => 0,
        _ => v,
    }
}

fn item_1_10(id: i16, _damage: i16) -> Option<(i16, i16)> {
    match id {
        213 => Some((87, 0)),
        214 => Some((35, 14)),
        215 => Some((112, 0)),
        216 => Some((155, 0)),
        217 => Some((166, 0)),
        _ => None,
    }
}

fn eggs_down(tag: &mut Tag) {
    let Some(entity) = tag.get_mut("EntityTag") else { return };
    if entity.get("id").and_then(Tag::as_str) == Some("PolarBear") {
        entity.insert("id", Tag::String("Cow".into()));
        tag.insert("Titan|Egg", Tag::String("PolarBear".into()));
    }
}

const CHANGES: Changes = Changes { block: block_1_10, item: item_1_10, tag_down: eggs_down, tag_up: egg_up };

#[derive(Clone, Copy, PartialEq)]
enum Ent {
    Mob(u8),
    Object(u8),
}

/// Values in 1.9.4's places: no "no gravity" (5), the rest one place back.
fn data(kind: Option<Ent>, entries: Vec<Entry>) -> Vec<Entry> {
    entries
        .into_iter()
        .filter_map(|mut e| {
            match (kind, e.index) {
                (_, 5) => return None,
                (Some(Ent::Object(OBJECT_CLOUD)), 10 | 11) => return None,
                (Some(Ent::Mob(POLAR_BEAR)), i) if i > 12 => return None,
                // a husk and a stray: the plain zombie and skeleton
                (Some(Ent::Mob(ZOMBIE)), 13) if e.as_varint() == 6 => e = Entry::varint(13, 0),
                (Some(Ent::Mob(SKELETON)), 12) if e.as_varint() == 2 => e = Entry::varint(12, 0),
                _ => {}
            }
            if e.index > 5 {
                e.index -= 1;
            }
            Some(e)
        })
        .collect()
}

/// A sound's pitch as 1.9.4 sends it: 63rds, in a byte.
fn pitch(v: f32) -> u8 {
    (v * 63.0).clamp(0.0, 255.0) as u8
}

/// 1.10 → 1.9.4.
pub struct V1_10To1_9_4 {
    entities: HashMap<i32, Ent>,
    sky: bool,
}

impl Default for V1_10To1_9_4 {
    fn default() -> Self {
        Self { entities: HashMap::new(), sky: true }
    }
}

impl V1_10To1_9_4 {
    pub fn new() -> Self {
        Self::default()
    }

    fn play_clientbound(&mut self, pkt: &mut Packet) -> Result<Option<Vec<u8>>> {
        let p = &pkt.payload[..];
        let c = &CHANGES;
        Ok(Some(match pkt.id {
            l::JOIN_GAME | l::RESPAWN => {
                self.sky = l::sky_of(pkt.id, p);
                self.entities.clear();
                std::mem::take(&mut pkt.payload)
            }
            l::SPAWN_OBJECT => {
                let (eid, ty, payload) = l::spawn_object(p, c)?;
                self.entities.insert(eid, Ent::Object(ty));
                payload
            }
            l::SPAWN_MOB => {
                let mut r = Reader::new(p);
                let mut w = Writer::with_capacity(p.len());
                let eid = varint_copy(&mut r, &mut w)?;
                w.raw(r.bytes(16)?);
                let ty = r.u8()?;
                self.entities.insert(eid, Ent::Mob(ty));
                w.u8(if ty == POLAR_BEAR { COW } else { ty });
                w.raw(r.bytes(24 + 3 + 6)?);
                let entries = l::read_data(&mut r, c, false)?;
                l::write_data(&mut w, &data(Some(Ent::Mob(ty)), entries));
                w.into_inner()
            }
            l::SPAWN_PLAYER | l::ENTITY_METADATA => {
                let mut r = Reader::new(p);
                let mut w = Writer::with_capacity(p.len());
                let eid = varint_copy(&mut r, &mut w)?;
                if pkt.id == l::SPAWN_PLAYER {
                    w.raw(r.bytes(16 + 24 + 2)?);
                }
                let kind = self.entities.get(&eid).copied();
                let entries = l::read_data(&mut r, c, kind == Some(Ent::Object(l::OBJECT_MINECART)))?;
                l::write_data(&mut w, &data(kind, entries));
                w.into_inner()
            }
            l::DESTROY_ENTITIES => {
                let mut r = Reader::new(p);
                for e in r.list(|r| r.varint())? {
                    self.entities.remove(&e);
                }
                std::mem::take(&mut pkt.payload)
            }
            l::CHUNK_DATA => {
                let (mut w, entities) = l::chunk(p, self.sky, c, true)?;
                l::write_entities(&mut w, &entities);
                w.into_inner()
            }
            l::BLOCK_CHANGE => l::block_change(p, c)?,
            l::MULTI_BLOCK_CHANGE => l::multi_block_change(p, c)?,
            l::BLOCK_ACTION => l::block_action(p, c)?,
            l::EFFECT => l::effect(p, c)?,
            l::PARTICLES => l::particles(p, c, |p| if p == FALLING_DUST { BLOCK_DUST } else { p })?,
            l::WINDOW_ITEMS => l::window_items(p, c)?,
            l::SET_SLOT => l::set_slot(p, c)?,
            l::ENTITY_EQUIPMENT => l::equipment(p, c)?,
            l::CUSTOM_PAYLOAD => l::custom_payload(p, c)?,
            l::SOUND_EFFECT => {
                let mut r = Reader::new(p);
                let sound = lookup(&d::SOUNDS_1_10_TO_1_9_4, r.varint()?, 0xffff);
                if sound == 0xffff {
                    return Ok(None);
                }
                let mut w = Writer::with_capacity(p.len());
                w.varint(sound);
                varint_copy(&mut r, &mut w)?;
                w.raw(r.bytes(12 + 4)?).u8(pitch(r.f32()?));
                w.into_inner()
            }
            l::CUSTOM_SOUND => {
                let mut r = Reader::new(p);
                let mut w = Writer::with_capacity(p.len());
                w.string(r.string()?);
                varint_copy(&mut r, &mut w)?;
                w.raw(r.bytes(12 + 4)?).u8(pitch(r.f32()?));
                w.into_inner()
            }
            _ => std::mem::take(&mut pkt.payload),
        }))
    }
}

impl Translator for V1_10To1_9_4 {
    fn from(&self) -> Version {
        Version { protocol: 210 }
    }
    fn to(&self) -> Version {
        Version { protocol: 110 }
    }
    fn clientbound(&mut self, state: State, pkt: &mut Packet, out: &mut Vec<Packet>) -> TResult {
        if state != State::Play {
            out.push(Packet::new(pkt.id, std::mem::take(&mut pkt.payload)));
            return Ok(());
        }
        let id = pkt.id;
        if let Some(payload) = self.play_clientbound(pkt).map_err(|e| format!("clientbound 0x{id:02x}: {e}"))? {
            out.push(Packet::new(id, payload));
        }
        Ok(())
    }
    fn serverbound(&mut self, state: State, pkt: &mut Packet, out: &mut Vec<Packet>) -> TResult {
        if state != State::Play {
            out.push(Packet::new(pkt.id, std::mem::take(&mut pkt.payload)));
            return Ok(());
        }
        let payload = if pkt.id == l::SB_RESOURCE_PACK {
            // 1.9.4 names the pack's hash first
            let mut r = Reader::new(&pkt.payload);
            r.string().map_err(|e| format!("serverbound resource pack: {e}"))?;
            r.remaining().to_vec()
        } else {
            match l::serverbound_items(pkt.id, &pkt.payload, &CHANGES).map_err(|e| format!("serverbound 0x{:02x}: {e}", pkt.id))? {
                Some(p) => p,
                None => std::mem::take(&mut pkt.payload),
            }
        };
        out.push(Packet::new(pkt.id, payload));
        Ok(())
    }
}

/// 1.9.2's packet just for signs.
const UPDATE_SIGN: i32 = 70;

/// What 1.9.2's block entity packet numbers each kind of block entity (signs have their own).
fn block_entity_action(id: &str) -> Option<u8> {
    Some(match id {
        "MobSpawner" => 1,
        "Control" => 2,
        "Beacon" => 3,
        "Skull" => 4,
        "FlowerPot" => 5,
        "Banner" => 6,
        "Structure" => 7,
        "EndGateway" => 8,
        _ => return None,
    })
}

fn update_sign(pos: i64, tag: &Tag) -> Packet {
    let mut w = Writer::with_capacity(64);
    w.i64(pos);
    for key in ["Text1", "Text2", "Text3", "Text4"] {
        w.string(tag.get(key).and_then(Tag::as_str).unwrap_or(r#"{"text":""}"#));
    }
    Packet::new(UPDATE_SIGN, w.into_inner())
}

fn position_of(tag: &Tag) -> Option<i64> {
    let (x, y, z) = (tag.get("x")?.as_i32()?, tag.get("y")?.as_i32()?, tag.get("z")?.as_i32()?);
    Some((i64::from(x) & 0x3ff_ffff) << 38 | (i64::from(y) & 0xfff) << 26 | (i64::from(z) & 0x3ff_ffff))
}

/// 1.9.4 → 1.9.2: block entities each in their own packet, after their chunk.
#[derive(Default)]
pub struct V1_9_4To1_9_2;

const SIGN_ACTION: u8 = 9;

impl V1_9_4To1_9_2 {
    fn play_clientbound(&mut self, pkt: &mut Packet, out: &mut Vec<Packet>) -> Result<()> {
        let p = &pkt.payload[..];
        match pkt.id {
            l::CHUNK_DATA => {
                let mut r = Reader::new(p);
                r.bytes(8)?;
                r.bool()?;
                r.varint()?;
                r.byte_array()?;
                let end = r.position();
                let n = r.varint()?;
                out.push(Packet::new(l::CHUNK_DATA, p[..end].to_vec()));
                for _ in 0..n.max(0) {
                    let Some(tag) = nbt::read_named_optional(&mut r)? else { continue };
                    let Some(pos) = position_of(&tag) else { continue };
                    match tag.get("id").and_then(Tag::as_str) {
                        Some("Sign") => out.push(update_sign(pos, &tag)),
                        Some(id) => {
                            if let Some(action) = block_entity_action(id) {
                                let mut w = Writer::new();
                                w.i64(pos).u8(action);
                                nbt::write_named(&mut w, &tag);
                                out.push(Packet::new(l::BLOCK_ENTITY_DATA, w.into_inner()));
                            }
                        }
                        None => {}
                    }
                }
            }
            l::BLOCK_ENTITY_DATA if p.get(8) == Some(&SIGN_ACTION) => {
                let mut r = Reader::new(p);
                let pos = r.i64()?;
                r.u8()?;
                if let Some(tag) = nbt::read_named_optional(&mut r)? {
                    out.push(update_sign(pos, &tag));
                }
            }
            id => out.push(Packet::new(if id >= UPDATE_SIGN { id + 1 } else { id }, std::mem::take(&mut pkt.payload))),
        }
        Ok(())
    }
}

impl Translator for V1_9_4To1_9_2 {
    fn from(&self) -> Version {
        Version { protocol: 110 }
    }
    fn to(&self) -> Version {
        Version { protocol: 109 }
    }
    fn clientbound(&mut self, state: State, pkt: &mut Packet, out: &mut Vec<Packet>) -> TResult {
        if state != State::Play {
            out.push(Packet::new(pkt.id, std::mem::take(&mut pkt.payload)));
            return Ok(());
        }
        let id = pkt.id;
        self.play_clientbound(pkt, out).map_err(|e| format!("clientbound 0x{id:02x}: {e}"))
    }
    fn serverbound(&mut self, _state: State, pkt: &mut Packet, out: &mut Vec<Packet>) -> TResult {
        out.push(Packet::new(pkt.id, std::mem::take(&mut pkt.payload)));
        Ok(())
    }
}

/// 1.9.1 → 1.9: the world logged into is one byte.
#[derive(Default)]
pub struct V1_9_1To1_9;

impl Translator for V1_9_1To1_9 {
    fn from(&self) -> Version {
        Version { protocol: 108 }
    }
    fn to(&self) -> Version {
        Version { protocol: 107 }
    }
    fn clientbound(&mut self, state: State, pkt: &mut Packet, out: &mut Vec<Packet>) -> TResult {
        if state == State::Play && pkt.id == l::JOIN_GAME {
            let p = &pkt.payload;
            let mut r = Reader::new(p);
            let fail = |e| format!("clientbound join game: {e}");
            let mut w = Writer::with_capacity(p.len());
            w.raw(r.bytes(5).map_err(fail)?).i8(r.i32().map_err(fail)? as i8).raw(r.remaining());
            out.push(Packet::new(pkt.id, w.into_inner()));
        } else {
            out.push(Packet::new(pkt.id, std::mem::take(&mut pkt.payload)));
        }
        Ok(())
    }
    fn serverbound(&mut self, _state: State, pkt: &mut Packet, out: &mut Vec<Packet>) -> TResult {
        out.push(Packet::new(pkt.id, std::mem::take(&mut pkt.payload)));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn data_moves_back_a_place() {
        let entries = vec![Entry { index: 0, ty: 0, value: vec![0] }, Entry { index: 5, ty: 6, value: vec![1] }, Entry::varint(12, 2), Entry { index: 13, ty: 6, value: vec![1] }];
        assert_eq!(data(Some(Ent::Mob(SKELETON)), entries), vec![Entry { index: 0, ty: 0, value: vec![0] }, Entry::varint(11, 0), Entry { index: 12, ty: 6, value: vec![1] }]);
    }

    #[test]
    fn a_signs_text_comes_in_its_own_packet() {
        let sign = Tag::Compound(vec![
            ("id".into(), Tag::String("Sign".into())),
            ("x".into(), Tag::Int(1)),
            ("y".into(), Tag::Int(64)),
            ("z".into(), Tag::Int(2)),
            ("Text1".into(), Tag::String(r#"{"text":"hi"}"#.into())),
        ]);
        let mut w = Writer::new();
        w.i32(0).i32(0).bool(true).varint(0).byte_array(&[0; 256]);
        l::write_entities(&mut w, &[sign]);
        let mut step = V1_9_4To1_9_2;
        let mut out = Vec::new();
        step.clientbound(State::Play, &mut Packet::new(l::CHUNK_DATA, w.into_inner()), &mut out).unwrap();
        assert_eq!(out.iter().map(|p| p.id).collect::<Vec<_>>(), vec![l::CHUNK_DATA, UPDATE_SIGN]);
        let mut r = Reader::new(&out[1].payload);
        assert_eq!(r.i64().unwrap(), 1 << 38 | 64 << 26 | 2);
        assert_eq!(r.string().unwrap(), r#"{"text":"hi"}"#);
        // and packets from 70 on move up one
        let mut out = Vec::new();
        step.clientbound(State::Play, &mut Packet::new(70, vec![]), &mut out).unwrap();
        assert_eq!(out[0].id, 71);
    }

    #[test]
    fn pitch_is_in_63rds() {
        assert_eq!(pitch(1.0), 63);
        assert_eq!(pitch(2.0), 126);
    }
}
