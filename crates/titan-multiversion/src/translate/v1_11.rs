//! 1.12 (protocol 335) ↔ 1.11.2 (316) ↔ 1.11 (315).
//!
//! 1.12 is the colour update: glazed terracotta and concrete (shown to 1.11 as stained clay and
//! wool of the same colour), beds of every colour (red in 1.11), parrots (bats) and the
//! illusioner (an evoker). It brought the recipe book and advancements, which 1.11 does not
//! have, and a player can carry parrots on their shoulders (left out). Otherwise the packets
//! are the same, numbered differently. 1.11.1 only added the iron nugget, shown to 1.11 as a
//! gold one.

use super::data_1_9 as d;
use super::legacy::{self as l, Changes, Entry};
use super::v1_16_4::lookup;
use super::v1_17_1::varint_copy;
use super::{Packet, State, TResult, Translator};
use crate::proto::buf::{Reader, Result, Writer};
use crate::proto::nbt::Tag;
use crate::proto::version::Version;
use std::collections::HashMap;

/// 1.11's number for each 1.12 clientbound packet (-1: 1.11 has none).
const CLIENTBOUND: [i32; 79] = [
    0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31, 32, 33, 34, 35, 36, 40, 37, 38, 39, 41, 42, 43, 44, 45, 46, 47, -1, 48, 49, 50, 51, 52, -1, 53, 54, 55, 56,
    57, 58, 59, 60, 61, 62, 63, 64, 65, 66, 67, 68, 69, 70, 71, 72, 73, -1, 74, 75,
];
/// 1.12's number for each 1.11 serverbound packet.
const SERVERBOUND: [i32; 30] = [0, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 14, 15, 16, 13, 17, 18, 19, 20, 21, 22, 24, 26, 27, 28, 29, 30, 31, 32];

const EVOKER: i32 = 34;
const ILLUSIONER: i32 = 37;
const BAT: i32 = 65;
const PARROT: i32 = 105;
const BED_ACTION: u8 = 11;

fn block_1_12(v: u32) -> u32 {
    let (id, meta) = (v >> 4, v & 15);
    match id {
        235..=250 => 159 << 4 | (id - 235),
        251 => 159 << 4 | meta,
        252 => 35 << 4 | meta,
        _ => v,
    }
}

fn item_1_12(id: i16, damage: i16) -> Option<(i16, i16)> {
    match id {
        235..=250 => Some((159, id - 235)),
        251 => Some((159, damage)),
        252 => Some((35, damage)),
        453 => Some((340, 0)),
        355 if damage != 0 => Some((355, 0)),
        _ => None,
    }
}

/// A spawn egg's creature that 1.11 lacks, shown as another; the note puts it back.
fn egg_down(tag: &mut Tag, renames: &[(&str, &str)]) {
    let Some(entity) = tag.get_mut("EntityTag") else { return };
    let Some(id) = entity.get("id").and_then(Tag::as_str).map(str::to_string) else { return };
    if let Some((_, to)) = renames.iter().find(|(from, _)| *from == id) {
        entity.insert("id", Tag::String((*to).to_string()));
        tag.insert("Titan|Egg", Tag::String(id));
    }
}

pub fn egg_up(tag: &mut Tag) {
    if let Some(Tag::String(original)) = tag.remove("Titan|Egg") {
        if let Some(entity) = tag.get_mut("EntityTag") {
            entity.insert("id", Tag::String(original));
        }
    }
}

fn eggs_1_12(tag: &mut Tag) {
    egg_down(tag, &[("minecraft:parrot", "minecraft:bat"), ("minecraft:illusion_illager", "minecraft:evocation_illager")]);
}

const CHANGES_1_12: Changes = Changes { block: block_1_12, item: item_1_12, tag_down: eggs_1_12, tag_up: egg_up };

fn same_block(v: u32) -> u32 {
    v
}

fn item_1_11_1(id: i16, _damage: i16) -> Option<(i16, i16)> {
    (id == 452).then_some((371, 0))
}

const CHANGES_1_11_1: Changes = Changes { block: same_block, item: item_1_11_1, tag_down: l::keep_tag, tag_up: l::keep_tag };

/// What an entity is, for its data.
#[derive(Clone, Copy)]
enum Ent {
    Mob(i32),
    Object(u8),
    Player,
}

/// 1.12 → 1.11.2.
#[derive(Default)]
pub struct V1_12To1_11_1 {
    entities: HashMap<i32, Ent>,
    sky: bool,
}

impl V1_12To1_11_1 {
    pub fn new() -> Self {
        Self { entities: HashMap::new(), sky: true }
    }

    fn data(&self, entity: Option<Ent>, entries: Vec<Entry>) -> Vec<Entry> {
        entries
            .into_iter()
            .filter(|e| e.ty != 13) // a player's shoulder parrots
            .filter_map(|mut e| {
                match entity {
                    Some(Ent::Mob(EVOKER | ILLUSIONER)) => match e.index {
                        12 => return None,
                        13 => e.index = 12,
                        _ => {}
                    },
                    Some(Ent::Mob(PARROT)) if e.index >= 12 => return None,
                    _ => {}
                }
                Some(e)
            })
            .collect()
    }

    fn metadata(&self, p: &[u8], entity: Option<i32>, head: usize) -> Result<Vec<u8>> {
        let mut r = Reader::new(p);
        let mut w = Writer::with_capacity(p.len());
        let id = varint_copy(&mut r, &mut w)?;
        w.raw(r.bytes(head)?);
        let kind = entity.map(|_| ()).and(self.entities.get(&id).copied());
        let minecart = matches!(kind, Some(Ent::Object(l::OBJECT_MINECART)));
        let entries = l::read_data(&mut r, &CHANGES_1_12, minecart)?;
        l::write_data(&mut w, &self.data(kind, entries));
        Ok(w.into_inner())
    }

    fn play_clientbound(&mut self, pkt: &mut Packet, out: &mut Vec<Packet>) -> Result<()> {
        let Some(&id) = CLIENTBOUND.get(pkt.id as usize) else { return Ok(()) };
        if id < 0 {
            return Ok(());
        }
        let p = &pkt.payload[..];
        let c = &CHANGES_1_12;
        let payload = match id {
            l::JOIN_GAME | l::RESPAWN => {
                self.sky = l::sky_of(id, p);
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
                let ty = r.varint()?;
                self.entities.insert(eid, Ent::Mob(ty));
                w.varint(match ty {
                    PARROT => BAT,
                    ILLUSIONER => EVOKER,
                    other => other,
                });
                w.raw(r.bytes(24 + 3 + 6)?);
                let entries = l::read_data(&mut r, c, false)?;
                l::write_data(&mut w, &self.data(Some(Ent::Mob(ty)), entries));
                w.into_inner()
            }
            l::SPAWN_PLAYER => {
                let mut r = Reader::new(p);
                let eid = r.varint()?;
                self.entities.insert(eid, Ent::Player);
                self.metadata(p, Some(eid), 16 + 24 + 2)?
            }
            l::DESTROY_ENTITIES => {
                let mut r = Reader::new(p);
                for e in r.list(|r| r.varint())? {
                    self.entities.remove(&e);
                }
                std::mem::take(&mut pkt.payload)
            }
            l::ENTITY_METADATA => {
                let eid = Reader::new(p).varint()?;
                self.metadata(p, Some(eid), 0)?
            }
            l::CHUNK_DATA => {
                let (mut w, entities) = l::chunk(p, self.sky, c, true)?;
                let kept: Vec<Tag> = entities.into_iter().filter(|t| t.get("id").and_then(Tag::as_str) != Some("minecraft:bed")).collect();
                l::write_entities(&mut w, &kept);
                w.into_inner()
            }
            l::BLOCK_ENTITY_DATA => {
                if p.get(8) == Some(&BED_ACTION) {
                    return Ok(());
                }
                std::mem::take(&mut pkt.payload)
            }
            l::BLOCK_CHANGE => l::block_change(p, c)?,
            l::MULTI_BLOCK_CHANGE => l::multi_block_change(p, c)?,
            l::BLOCK_ACTION => l::block_action(p, c)?,
            l::EFFECT => l::effect(p, c)?,
            l::PARTICLES => l::particles(p, c, |p| p)?,
            l::WINDOW_ITEMS => l::window_items(p, c)?,
            l::SET_SLOT => l::set_slot(p, c)?,
            l::ENTITY_EQUIPMENT => l::equipment(p, c)?,
            l::CUSTOM_PAYLOAD => l::custom_payload(p, c)?,
            l::SOUND_EFFECT => {
                let mut r = Reader::new(p);
                let sound = lookup(&d::SOUNDS_1_12_TO_1_11, r.varint()?, 0xffff);
                if sound == 0xffff {
                    return Ok(());
                }
                let mut w = Writer::with_capacity(p.len());
                w.varint(sound).raw(r.remaining());
                w.into_inner()
            }
            _ => std::mem::take(&mut pkt.payload),
        };
        out.push(Packet::new(id, payload));
        Ok(())
    }
}

impl Translator for V1_12To1_11_1 {
    fn from(&self) -> Version {
        Version { protocol: 335 }
    }
    fn to(&self) -> Version {
        Version { protocol: 316 }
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
        let Some(&new_id) = SERVERBOUND.get(pkt.id as usize) else { return Ok(()) };
        let payload = match l::serverbound_items(pkt.id, &pkt.payload, &CHANGES_1_12).map_err(|e| format!("serverbound 0x{:02x}: {e}", pkt.id))? {
            Some(p) => p,
            None => std::mem::take(&mut pkt.payload),
        };
        out.push(Packet::new(new_id, payload));
        Ok(())
    }
}

/// Copies every item a 1.11 packet carries with `changes`; nothing else changes. For steps
/// whose only change is items.
pub fn items_only(changes: &Changes, objects: &mut HashMap<i32, u8>, pkt: &mut Packet) -> Result<Vec<u8>> {
    let p = &pkt.payload[..];
    Ok(match pkt.id {
        l::SPAWN_OBJECT => {
            let (eid, ty, payload) = l::spawn_object(p, changes)?;
            objects.insert(eid, ty);
            payload
        }
        l::JOIN_GAME | l::RESPAWN => {
            objects.clear();
            std::mem::take(&mut pkt.payload)
        }
        l::SPAWN_MOB | l::SPAWN_PLAYER | l::ENTITY_METADATA => {
            let mut r = Reader::new(p);
            let mut w = Writer::with_capacity(p.len());
            let eid = varint_copy(&mut r, &mut w)?;
            match pkt.id {
                l::SPAWN_MOB => {
                    w.raw(r.bytes(16)?);
                    varint_copy(&mut r, &mut w)?;
                    w.raw(r.bytes(24 + 3 + 6)?);
                }
                l::SPAWN_PLAYER => {
                    w.raw(r.bytes(16 + 24 + 2)?);
                }
                _ => {}
            }
            let entries = l::read_data(&mut r, changes, objects.get(&eid) == Some(&l::OBJECT_MINECART))?;
            l::write_data(&mut w, &entries);
            w.into_inner()
        }
        l::WINDOW_ITEMS => l::window_items(p, changes)?,
        l::SET_SLOT => l::set_slot(p, changes)?,
        l::ENTITY_EQUIPMENT => l::equipment(p, changes)?,
        l::CUSTOM_PAYLOAD => l::custom_payload(p, changes)?,
        l::PARTICLES => l::particles(p, changes, |p| p)?,
        _ => std::mem::take(&mut pkt.payload),
    })
}

/// 1.11.2 → 1.11: the iron nugget is a gold one.
#[derive(Default)]
pub struct V1_11_1To1_11 {
    objects: HashMap<i32, u8>,
}

impl Translator for V1_11_1To1_11 {
    fn from(&self) -> Version {
        Version { protocol: 316 }
    }
    fn to(&self) -> Version {
        Version { protocol: 315 }
    }
    fn clientbound(&mut self, state: State, pkt: &mut Packet, out: &mut Vec<Packet>) -> TResult {
        let payload = if state == State::Play {
            items_only(&CHANGES_1_11_1, &mut self.objects, pkt).map_err(|e| format!("clientbound 0x{:02x}: {e}", pkt.id))?
        } else {
            std::mem::take(&mut pkt.payload)
        };
        out.push(Packet::new(pkt.id, payload));
        Ok(())
    }
    fn serverbound(&mut self, state: State, pkt: &mut Packet, out: &mut Vec<Packet>) -> TResult {
        let payload = match (state == State::Play).then(|| l::serverbound_items(pkt.id, &pkt.payload, &CHANGES_1_11_1)).transpose().map_err(|e| format!("serverbound 0x{:02x}: {e}", pkt.id))?.flatten() {
            Some(p) => p,
            None => std::mem::take(&mut pkt.payload),
        };
        out.push(Packet::new(pkt.id, payload));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn concrete_and_terracotta_are_clay_and_come_back() {
        assert_eq!(block_1_12(251 << 4 | 5), 159 << 4 | 5);
        assert_eq!(block_1_12(240 << 4 | 2), 159 << 4 | 5);
        let mut w = Writer::new();
        w.u8(0).i16(36).i16(252).i8(3).i16(14).u8(0);
        let mut step = V1_12To1_11_1::new();
        let mut out = Vec::new();
        step.clientbound(State::Play, &mut Packet::new(22, w.into_inner()), &mut out).unwrap();
        let mut r = Reader::new(&out[0].payload);
        r.bytes(3).unwrap();
        assert_eq!((r.i16().unwrap(), r.i8().unwrap(), r.i16().unwrap()), (35, 3, 14));
        // the same item, back from the client in creative mode
        let mut back = Vec::new();
        let mut w = Writer::new();
        w.i16(36);
        w.raw(&out[0].payload[3..]);
        step.serverbound(State::Play, &mut Packet::new(l::SB_CREATIVE_ACTION, w.into_inner()), &mut back).unwrap();
        assert_eq!(back[0].id, 27);
        let mut r = Reader::new(&back[0].payload);
        r.i16().unwrap();
        assert_eq!((r.i16().unwrap(), r.i8().unwrap(), r.i16().unwrap(), r.u8().unwrap()), (252, 3, 14, 0));
    }

    #[test]
    fn a_parrot_is_a_bat_and_shoulders_are_left_out() {
        let mut step = V1_12To1_11_1::new();
        let mut w = Writer::new();
        w.varint(7).uuid(0).varint(PARROT).f64(0.0).f64(0.0).f64(0.0).raw(&[0; 3 + 6]);
        w.u8(12).varint(6).bool(false).u8(15).varint(1).varint(2).u8(0xff);
        let mut out = Vec::new();
        step.clientbound(State::Play, &mut Packet::new(3, w.into_inner()), &mut out).unwrap();
        let mut r = Reader::new(&out[0].payload);
        r.varint().unwrap();
        r.uuid().unwrap();
        assert_eq!(r.varint().unwrap(), BAT);
        r.bytes(24 + 3 + 6).unwrap();
        assert_eq!(r.u8().unwrap(), 0xff);
        let mut w = Writer::new();
        w.u8(15).varint(13).u8(10).u16(0).u8(0).u8(0xff);
        let mut meta = Writer::new();
        meta.varint(1).raw(&w.buf);
        let mut out = Vec::new();
        step.clientbound(State::Play, &mut Packet::new(59, meta.into_inner()), &mut out).unwrap();
        assert_eq!((out[0].id, out[0].payload.clone()), (57, vec![1, 0xff]));
    }
}
