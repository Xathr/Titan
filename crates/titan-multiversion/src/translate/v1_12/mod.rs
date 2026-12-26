//! 1.13 (protocol 393) ↔ 1.12.2 (340).
//!
//! 1.13 is "the flattening": it renumbered every block and item, so most of what this step does
//! is look things up in tables made from ViaVersion's mapping data (see `items` and `world`).
//! Besides that:
//! - Commands are typed and tab-completed the old way: 1.12.2 has no command tree, asks for
//!   completions of what is typed and gets back a plain list. Tags, the recipe list and the
//!   recipe book's unlocks are left out; 1.12.2 numbers its recipes itself.
//! - Plugin channels have "MC|" names ("MC|Brand"), and some things 1.13 made packets of go
//!   over them in 1.12.2: villager trades, opening a book, stopping a sound, and from the client
//!   writing a book, choosing a trade, a beacon's powers, naming an item and picking a block.
//! - Statistics are sent by name ("stat.walkOneCm"), scoreboards and teams with plain text,
//!   paintings by name, map markers in one byte, and sounds and particles by 1.12.2's numbers.

mod complete;
mod entity;
mod items;
mod world;
#[cfg(test)]
mod tests;

pub use items::{item_down, item_up, legacy_text, text_from_legacy};

use super::data_1_12 as d;
use super::v1_13::minor::{advancements, equipment, items as item_list, Ops};
use super::v1_16_4::lookup;
use super::v1_17_1::{string_copy, varint_copy};
use super::{Packet, State, TResult, Translator};
use crate::proto::buf::{Reader, Result, Writer};
use crate::proto::nbt;
use crate::proto::version::Version;
use entity::Kind;
use std::collections::HashMap;
use world::Specials;

// Clientbound play packets of 1.13 this step looks at.
const SPAWN_OBJECT: i32 = 0;
const SPAWN_MOB: i32 = 3;
const SPAWN_PAINTING: i32 = 4;
const SPAWN_PLAYER: i32 = 5;
const STATISTICS: i32 = 7;
const BLOCK_ENTITY_DATA: i32 = 9;
const BLOCK_ACTION: i32 = 10;
const BLOCK_CHANGE: i32 = 11;
const MULTI_BLOCK_CHANGE: i32 = 15;
const TAB_COMPLETE: i32 = 16;
const COMMANDS: i32 = 17;
const OPEN_WINDOW: i32 = 20;
const WINDOW_ITEMS: i32 = 21;
const WINDOW_PROPERTY: i32 = 22;
const SET_SLOT: i32 = 23;
const CUSTOM_PAYLOAD: i32 = 25;
const UNLOAD_CHUNK: i32 = 31;
const CHUNK_DATA: i32 = 34;
const EFFECT: i32 = 35;
const PARTICLES: i32 = 36;
const JOIN_GAME: i32 = 37;
const MAP: i32 = 38;
const PLACE_GHOST_RECIPE: i32 = 45;
const PLAYER_LIST_ITEM: i32 = 48;
const RECIPE_BOOK: i32 = 52;
const DESTROY_ENTITIES: i32 = 53;
const RESPAWN: i32 = 56;
const ENTITY_METADATA: i32 = 63;
const ENTITY_EQUIPMENT: i32 = 66;
const SCOREBOARD_OBJECTIVE: i32 = 69;
const TEAMS: i32 = 71;
const STOP_SOUND: i32 = 76;
const SOUND_EFFECT: i32 = 77;
const ADVANCEMENTS: i32 = 81;

/// 1.12.2's number for each 1.13 clientbound packet (-1: 1.12.2 has none).
const CLIENTBOUND: [i32; 86] = [
    0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 15, 16, 14, -1, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, -1, 28, 29, 30, 31, 32, 33, 34, 35, 36, 37, 38, 39, 40, 41, 42, 43, 44, 45, 46, -1, 47, 48, 49, 50, 51, 52,
    53, 54, 55, 56, 57, 58, 59, 60, 61, 62, 63, 64, 65, 66, 67, 68, 69, 70, 71, 72, -1, 73, 74, 75, 76, 77, 78, 79, -1, -1,
];
const OLD_BLOCK_ENTITY_DATA: i32 = 9;
const OLD_CUSTOM_PAYLOAD: i32 = 24;

/// 1.13's number for each 1.12.2 serverbound packet.
const SERVERBOUND: [i32; 33] = [0, 5, 2, 3, 4, 6, 7, 8, 9, 10, 13, 14, 15, 16, 17, 18, 19, 20, 22, 23, 24, 25, 26, 27, 29, 30, 33, 36, 38, 39, 40, 41, 42];
const OLD_TAB_COMPLETE: i32 = 1;
const OLD_CLICK_WINDOW: i32 = 7;
const OLD_CUSTOM_PAYLOAD_SB: i32 = 9;
const OLD_PLACE_RECIPE: i32 = 18;
const OLD_RECIPE_INFO: i32 = 23;
const OLD_CREATIVE_ACTION: i32 = 27;
// Serverbound packets of 1.13 that 1.12.2 sends over plugin channels.
const SET_COMMAND_BLOCK: i32 = 0x22;
const SET_COMMAND_MINECART: i32 = 0x23;
const SET_STRUCTURE_BLOCK: i32 = 0x25;
const EDIT_BOOK: i32 = 11;
const PICK_ITEM: i32 = 21;
const RENAME_ITEM: i32 = 28;
const SELECT_TRADE: i32 = 31;
const SET_BEACON: i32 = 32;

const OPS: Ops = Ops { item: item_down, block_state: world::block_state, item_id: |id| id };

/// Text cut to what 1.12.2 takes (`max` characters).
fn cut(text: String, max: usize) -> String {
    if text.chars().count() <= max {
        text
    } else {
        text.chars().take(max).collect()
    }
}

/// BLOCK_CHANGE, and the block entity 1.12.2 needs for the new block, if any.
fn block_change(p: &[u8], specials: &mut Specials, out: &mut Vec<Packet>) -> Result<()> {
    let mut r = Reader::new(p);
    let pos = r.i64()?;
    let state = r.varint()?;
    let mut w = Writer::with_capacity(p.len());
    w.i64(pos).varint(world::block_state(state));
    out.push(Packet::new(CLIENTBOUND[BLOCK_CHANGE as usize], w.into_inner()));
    if let Some(tag) = specials.set(pos, state) {
        out.push(block_entity_packet(pos, state, &tag));
    }
    Ok(())
}

fn block_entity_packet(pos: i64, state: i32, tag: &nbt::Tag) -> Packet {
    let action = world::special_kind(state).map_or(0, world::block_entity_action);
    let mut w = Writer::new();
    w.i64(pos).u8(action);
    nbt::write_named(&mut w, tag);
    Packet::new(OLD_BLOCK_ENTITY_DATA, w.into_inner())
}

fn multi_block_change(p: &[u8], specials: &mut Specials, extra: &mut Vec<Packet>) -> Result<Vec<u8>> {
    let mut r = Reader::new(p);
    let mut w = Writer::with_capacity(p.len());
    let (cx, cz) = (r.i32()?, r.i32()?);
    w.i32(cx).i32(cz);
    let n = varint_copy(&mut r, &mut w)?;
    for _ in 0..n.max(0) {
        let (xz, y) = (r.u8()?, r.u8()?);
        let state = r.varint()?;
        w.u8(xz).u8(y).varint(world::block_state(state));
        let (x, z) = (cx * 16 + i32::from(xz >> 4), cz * 16 + i32::from(xz & 15));
        let pos = (i64::from(x) & 0x3ff_ffff) << 38 | (i64::from(y) & 0xfff) << 26 | (i64::from(z) & 0x3ff_ffff);
        if let Some(tag) = specials.set(pos, state) {
            extra.push(block_entity_packet(pos, state, &tag));
        }
    }
    Ok(w.into_inner())
}

/// BLOCK_ENTITY_DATA: a conduit's is left out (1.12.2's number 5 is a flower pot's), and a
/// head, bed or banner gets what 1.12.2 keeps in its block entity.
fn block_entity_data(p: &[u8], specials: &Specials) -> Result<Option<Vec<u8>>> {
    let mut r = Reader::new(p);
    let pos = r.i64()?;
    let action = r.u8()?;
    if action == 5 {
        return Ok(None);
    }
    let Some(state) = specials.at(pos) else { return Ok(Some(p.to_vec())) };
    let tag = nbt::read_named_optional(&mut r)?;
    let Some(tag) = world::block_entity(pos, state, tag) else { return Ok(Some(p.to_vec())) };
    let mut w = Writer::with_capacity(p.len() + 32);
    w.i64(pos).u8(action);
    nbt::write_named(&mut w, &tag);
    Ok(Some(w.into_inner()))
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
        1010 => items::item_id(data).0,
        2001 => world::block_state_id(data),
        _ => data,
    });
    w.raw(r.remaining());
    Ok(w.into_inner())
}

/// PARTICLES: by 1.12.2's numbers, with its arguments; a coloured dust sends its colour where
/// 1.12.2 reads it (the spread, with no count), once for each of a few of the particles.
fn particles(p: &[u8], out: &mut Vec<Packet>) -> Result<()> {
    let mut r = Reader::new(p);
    let id = r.i32()?;
    let long = r.bool()?;
    let at = [r.f32()?, r.f32()?, r.f32()?];
    let spread = [r.f32()?, r.f32()?, r.f32()?];
    let speed = r.f32()?;
    let count = r.i32()?;
    let (args, colour) = entity::particle_args(id, &mut r)?;
    let old = entity::particle_id(id);
    let packet = |at: [f32; 3], spread: [f32; 3], speed: f32, count: i32| {
        let mut w = Writer::with_capacity(48);
        w.i32(old).bool(long).f32(at[0]).f32(at[1]).f32(at[2]).f32(spread[0]).f32(spread[1]).f32(spread[2]).f32(speed).i32(count);
        for a in &args {
            w.varint(*a);
        }
        Packet::new(CLIENTBOUND[PARTICLES as usize], w.into_inner())
    };
    match colour {
        Some(c) => {
            let c = [c[0].max(0.001), c[1], c[2]];
            let n = count.clamp(1, 8);
            let mut seed = (at[0].to_bits() ^ at[1].to_bits().rotate_left(11) ^ at[2].to_bits().rotate_left(22)) | 1;
            let mut next = || {
                seed ^= seed << 13;
                seed ^= seed >> 17;
                seed ^= seed << 5;
                (seed % 2001) as f32 / 1000.0 - 1.0
            };
            for i in 0..n {
                let here = if i == 0 && count <= 1 { at } else { [at[0] + next() * spread[0], at[1] + next() * spread[1], at[2] + next() * spread[2]] };
                out.push(packet(here, c, 1.0, 0));
            }
        }
        None => out.push(packet(at, spread, speed, count)),
    }
    Ok(())
}

/// STATISTICS: by 1.12.2's names.
fn statistics(p: &[u8]) -> Result<Vec<u8>> {
    let mut r = Reader::new(p);
    let n = r.varint()?;
    let mut body = Writer::with_capacity(p.len() * 3);
    let mut kept = 0;
    let name_of = |id: i32| d::NAMES.binary_search_by_key(&(id as u16), |e| e.0).ok().map(|i| d::NAMES[i].1);
    for _ in 0..n.max(0) {
        let (category, id, value) = (r.varint()?, r.varint()?, r.varint()?);
        let name = match category {
            0 => name_of(lookup(&d::BLOCKS, id, 0)).map(|n| format!("stat.mineBlock.minecraft.{n}")),
            1..=5 => {
                let prefix = ["", "craftItem", "useItem", "breakItem", "pickup", "drop"][category as usize];
                name_of(items::item_id(id).0).map(|n| format!("stat.{prefix}.minecraft.{n}"))
            }
            6 | 7 => {
                let creature = d::ENTITY_STAT_NAMES.get(id as usize).copied().unwrap_or("");
                (!creature.is_empty()).then(|| format!("stat.{}.{creature}", if category == 6 { "killEntity" } else { "entityKilledBy" }))
            }
            8 => d::CUSTOM_STATS.get(id as usize).filter(|s| !s.is_empty()).map(|s| s.to_string()),
            _ => None,
        };
        if let Some(name) = name {
            body.string(&name).varint(value);
            kept += 1;
        }
    }
    let mut w = Writer::with_capacity(body.buf.len() + 5);
    w.varint(kept).raw(&body.buf);
    Ok(w.into_inner())
}

/// SCOREBOARD_OBJECTIVE: its title as plain text, its look by name.
fn scoreboard_objective(p: &[u8]) -> Result<Vec<u8>> {
    let mut r = Reader::new(p);
    let mut w = Writer::with_capacity(p.len());
    string_copy(&mut r, &mut w)?;
    let mode = r.u8()?;
    w.u8(mode);
    if mode == 0 || mode == 2 {
        w.string(&cut(items::legacy_text(r.string()?), 32));
        w.string(if r.varint()? == 1 { "hearts" } else { "integer" });
    }
    Ok(w.into_inner())
}

/// TEAMS: names as plain text (prefix and suffix first), the colour as a byte.
fn teams(p: &[u8]) -> Result<Vec<u8>> {
    let mut r = Reader::new(p);
    let mut w = Writer::with_capacity(p.len());
    string_copy(&mut r, &mut w)?;
    let mode = r.u8()?;
    w.u8(mode);
    if mode == 0 || mode == 2 {
        let display = cut(items::legacy_text(r.string()?), 32);
        let flags = r.u8()?;
        let visibility = r.string()?;
        let collision = r.string()?;
        let colour = r.varint()?;
        let prefix = cut(items::legacy_text(r.string()?), 16);
        let suffix = cut(items::legacy_text(r.string()?), 16);
        w.string(&display).string(&prefix).string(&suffix).u8(flags).string(visibility).string(collision);
        w.i8(if (0..16).contains(&colour) { colour as i8 } else { -1 });
    }
    w.raw(r.remaining());
    Ok(w.into_inner())
}

/// MAP: each marker in one byte (kind and turn), and none of the kinds 1.12.2 lacks.
fn map(p: &[u8]) -> Result<Vec<u8>> {
    let mut r = Reader::new(p);
    let mut w = Writer::with_capacity(p.len());
    varint_copy(&mut r, &mut w)?;
    w.raw(r.bytes(2)?);
    let n = r.varint()?;
    let mut icons = Writer::new();
    let mut kept = 0;
    for _ in 0..n.max(0) {
        let kind = r.varint()?;
        let (x, z, turn) = (r.u8()?, r.u8()?, r.u8()?);
        if r.bool()? {
            r.string()?;
        }
        let kind = match kind {
            0..=9 => kind,
            26 => 4, // a red X
            _ => continue,
        };
        icons.u8(((kind as u8) << 4) | (turn & 15)).u8(x).u8(z);
        kept += 1;
    }
    w.varint(kept).raw(&icons.buf).raw(r.remaining());
    Ok(w.into_inner())
}

/// CUSTOM_PAYLOAD: channels by their 1.12.2 names; trades with 1.12.2's items. Others 1.12.2
/// cannot name are left out.
fn custom_payload(p: &[u8]) -> Result<Option<Vec<u8>>> {
    let mut r = Reader::new(p);
    let channel = r.string()?;
    let mut w = Writer::with_capacity(p.len());
    match channel {
        "minecraft:brand" => {
            w.string("MC|Brand").raw(r.remaining());
        }
        "minecraft:book_open" => {
            w.string("MC|BOpen").raw(r.remaining());
        }
        "minecraft:register" | "minecraft:unregister" => {
            w.string(if channel == "minecraft:register" { "REGISTER" } else { "UNREGISTER" }).raw(r.remaining());
        }
        "minecraft:trader_list" => {
            w.string("MC|TrList").i32(r.i32()?);
            let n = r.u8()?;
            w.u8(n);
            for _ in 0..n {
                item_down(&mut r, &mut w)?;
                item_down(&mut r, &mut w)?;
                let third = r.bool()?;
                w.bool(third);
                if third {
                    item_down(&mut r, &mut w)?;
                }
                w.raw(r.bytes(1 + 4 + 4)?);
            }
        }
        name if name.chars().count() <= 20 => {
            w.string(name).raw(r.remaining());
        }
        _ => return Ok(None),
    }
    Ok(Some(w.into_inner()))
}

const SOUND_CATEGORIES: [&str; 10] = ["master", "music", "record", "weather", "block", "hostile", "neutral", "player", "ambient", "voice"];

/// STOP_SOUND: over 1.12.2's plugin channel.
fn stop_sound(p: &[u8]) -> Result<Vec<u8>> {
    let mut r = Reader::new(p);
    let flags = r.u8()?;
    let source = if flags & 1 != 0 { SOUND_CATEGORIES.get(r.varint()? as usize).copied().unwrap_or("") } else { "" };
    let sound = if flags & 2 != 0 { r.string()? } else { "" };
    let mut w = Writer::with_capacity(p.len() + 16);
    w.string("MC|StopSound").string(source).string(sound);
    Ok(w.into_inner())
}

fn sound_effect(p: &[u8]) -> Result<Option<Vec<u8>>> {
    let mut r = Reader::new(p);
    let id = lookup(&d::SOUNDS, r.varint()?, 0xffff);
    if id == 0xffff {
        return Ok(None);
    }
    let mut w = Writer::with_capacity(p.len());
    w.varint(id).raw(r.remaining());
    Ok(Some(w.into_inner()))
}

/// 1.13 → 1.12.2.
pub struct V1_13To1_12_2 {
    kinds: HashMap<i32, Kind>,
    specials: Specials,
    sky: bool,
    /// Enchanting tables open, by window.
    enchanting: Vec<u8>,
    completer: complete::Completer,
    /// Tab completions answered here, for the client.
    answers: Vec<Packet>,
}

impl Default for V1_13To1_12_2 {
    fn default() -> Self {
        Self { kinds: HashMap::new(), specials: Specials::default(), sky: true, enchanting: Vec::new(), completer: complete::Completer::default(), answers: Vec::new() }
    }
}

impl V1_13To1_12_2 {
    pub fn new() -> Self {
        Self::default()
    }

    fn play_clientbound(&mut self, pkt: &mut Packet, out: &mut Vec<Packet>) -> Result<()> {
        let p = &pkt.payload[..];
        match pkt.id {
            COMMANDS => self.completer.commands(p)?,
            PLAYER_LIST_ITEM => self.completer.player_list(p)?,
            _ => {}
        }
        let Some(&old_id) = CLIENTBOUND.get(pkt.id as usize) else { return Ok(()) };
        if old_id < 0 {
            return Ok(());
        }
        let payload = match pkt.id {
            JOIN_GAME | RESPAWN => {
                let dimension = if pkt.id == JOIN_GAME { Reader::new(&p[5.min(p.len())..]).i32()? } else { Reader::new(p).i32()? };
                self.sky = dimension == 0;
                self.kinds.clear();
                self.specials.clear();
                self.enchanting.clear();
                std::mem::take(&mut pkt.payload)
            }
            SPAWN_OBJECT => {
                let (id, ty, payload) = entity::spawn_object(p)?;
                self.kinds.insert(id, entity::object_kind(ty));
                payload
            }
            SPAWN_MOB => {
                let (id, ty, payload) = entity::spawn_mob(p)?;
                self.kinds.insert(id, entity::mob_kind(ty));
                payload
            }
            SPAWN_PLAYER => entity::spawn_player(p)?,
            SPAWN_PAINTING => entity::spawn_painting(p)?,
            DESTROY_ENTITIES => {
                let mut r = Reader::new(p);
                for id in r.list(|r| r.varint())? {
                    self.kinds.remove(&id);
                }
                std::mem::take(&mut pkt.payload)
            }
            ENTITY_METADATA => {
                let mut r = Reader::new(p);
                let mut w = Writer::with_capacity(p.len());
                let id = varint_copy(&mut r, &mut w)?;
                entity::data_list(&mut r, &mut w, self.kinds.get(&id).copied().unwrap_or(Kind::Plain))?;
                w.into_inner()
            }
            ENTITY_EQUIPMENT => equipment(p, &OPS)?,
            WINDOW_ITEMS => item_list(p, 1, true, &OPS)?,
            SET_SLOT => item_list(p, 3, false, &OPS)?,
            ADVANCEMENTS => advancements(p, &OPS)?,
            OPEN_WINDOW => {
                let mut r = Reader::new(p);
                let window = r.u8()?;
                self.enchanting.retain(|w| *w != window);
                if r.string()? == "minecraft:enchanting_table" {
                    self.enchanting.push(window);
                }
                std::mem::take(&mut pkt.payload)
            }
            WINDOW_PROPERTY => {
                let mut r = Reader::new(p);
                let (window, property, value) = (r.u8()?, r.i16()?, r.i16()?);
                let value = if (4..=6).contains(&property) && self.enchanting.contains(&window) && value >= 0 { d::ENCHANTMENTS.get(value as usize).copied().unwrap_or(-1) } else { value };
                let mut w = Writer::with_capacity(5);
                w.u8(window).i16(property).i16(value);
                w.into_inner()
            }
            CHUNK_DATA => world::chunk(p, self.sky, &mut self.specials)?,
            UNLOAD_CHUNK => {
                let mut r = Reader::new(p);
                self.specials.unload((r.i32()?, r.i32()?));
                std::mem::take(&mut pkt.payload)
            }
            BLOCK_CHANGE => return block_change(p, &mut self.specials, out),
            MULTI_BLOCK_CHANGE => {
                let mut extra = Vec::new();
                let payload = multi_block_change(p, &mut self.specials, &mut extra)?;
                out.push(Packet::new(old_id, payload));
                out.append(&mut extra);
                return Ok(());
            }
            BLOCK_ENTITY_DATA => match block_entity_data(p, &self.specials)? {
                Some(payload) => payload,
                None => return Ok(()),
            },
            BLOCK_ACTION => block_action(p)?,
            EFFECT => effect(p)?,
            PARTICLES => return particles(p, out),
            STATISTICS => statistics(p)?,
            SCOREBOARD_OBJECTIVE => scoreboard_objective(p)?,
            TEAMS => teams(p)?,
            MAP => map(p)?,
            CUSTOM_PAYLOAD => match custom_payload(p)? {
                Some(payload) => payload,
                None => return Ok(()),
            },
            STOP_SOUND => {
                out.push(Packet::new(OLD_CUSTOM_PAYLOAD, stop_sound(p)?));
                return Ok(());
            }
            SOUND_EFFECT => match sound_effect(p)? {
                Some(payload) => payload,
                None => return Ok(()),
            },
            TAB_COMPLETE => return Ok(()),
            PLACE_GHOST_RECIPE | RECIPE_BOOK => return Ok(()),
            _ => std::mem::take(&mut pkt.payload),
        };
        out.push(Packet::new(old_id, payload));
        Ok(())
    }

    fn play_serverbound(&mut self, pkt: &mut Packet, out: &mut Vec<Packet>) -> Result<()> {
        let p = &pkt.payload[..];
        let Some(&new_id) = SERVERBOUND.get(pkt.id as usize) else { return Ok(()) };
        let payload = match pkt.id {
            OLD_TAB_COMPLETE => {
                let typed = Reader::new(p).string()?;
                let matches = self.completer.complete(typed);
                let mut w = Writer::with_capacity(matches.iter().map(|m| m.len() + 1).sum::<usize>() + 2);
                w.varint(matches.len() as i32);
                for m in &matches {
                    w.string(m);
                }
                self.answers.push(Packet::new(CLIENTBOUND[TAB_COMPLETE as usize], w.into_inner()));
                return Ok(());
            }
            OLD_CLICK_WINDOW => {
                let mut r = Reader::new(p);
                let mut w = Writer::with_capacity(p.len());
                w.raw(r.bytes(1 + 2 + 1 + 2)?);
                varint_copy(&mut r, &mut w)?;
                item_up(&mut r, &mut w)?;
                w.into_inner()
            }
            OLD_CREATIVE_ACTION => {
                let mut r = Reader::new(p);
                let mut w = Writer::with_capacity(p.len());
                w.raw(r.bytes(2)?);
                item_up(&mut r, &mut w)?;
                w.into_inner()
            }
            OLD_CUSTOM_PAYLOAD_SB => {
                if let Some(pkt) = serverbound_payload(p)? {
                    out.push(pkt);
                }
                return Ok(());
            }
            OLD_PLACE_RECIPE => return Ok(()),
            OLD_RECIPE_INFO => {
                let mut r = Reader::new(p);
                if r.varint()? != 1 {
                    return Ok(());
                }
                let mut w = Writer::with_capacity(5);
                w.varint(1).bool(r.bool()?).bool(r.bool()?).bool(false).bool(false);
                w.into_inner()
            }
            _ => std::mem::take(&mut pkt.payload),
        };
        out.push(Packet::new(new_id, payload));
        Ok(())
    }
}

/// A block's place as three numbers, packed as 1.13 has it.
fn old_position(r: &mut Reader) -> Result<i64> {
    let (x, y, z) = (i64::from(r.i32()?), i64::from(r.i32()?), i64::from(r.i32()?));
    Ok((x & 0x3FF_FFFF) << 38 | (y & 0xFFF) << 26 | (z & 0x3FF_FFFF))
}

/// Which of these names it is.
fn nth(names: &[&str], name: &str) -> Result<i32> {
    names.iter().position(|n| *n == name).map(|i| i as i32).ok_or_else(|| crate::proto::buf::DecodeError::Other("unknown name in a plugin message".to_owned()))
}

/// A plugin message from 1.12.2: its channel's 1.13 name, or the packet 1.13 has for it.
fn serverbound_payload(p: &[u8]) -> Result<Option<Packet>> {
    let mut r = Reader::new(p);
    let channel = r.string()?;
    let mut w = Writer::with_capacity(p.len());
    let id = match channel {
        "MC|Brand" => {
            w.string("minecraft:brand").raw(r.remaining());
            SERVERBOUND[OLD_CUSTOM_PAYLOAD_SB as usize]
        }
        "REGISTER" | "UNREGISTER" => {
            w.string(if channel == "REGISTER" { "minecraft:register" } else { "minecraft:unregister" }).raw(r.remaining());
            SERVERBOUND[OLD_CUSTOM_PAYLOAD_SB as usize]
        }
        "MC|BEdit" | "MC|BSign" => {
            item_up(&mut r, &mut w)?;
            w.bool(channel == "MC|BSign");
            EDIT_BOOK
        }
        "MC|TrSel" => {
            w.varint(r.i32()?);
            SELECT_TRADE
        }
        "MC|Beacon" => {
            w.varint(r.i32()?).varint(r.i32()?);
            SET_BEACON
        }
        "MC|ItemName" => {
            w.string(if r.is_empty() { "" } else { r.string()? });
            RENAME_ITEM
        }
        "MC|PickItem" => {
            w.varint(r.varint()?);
            PICK_ITEM
        }
        // The screens of command blocks and structure blocks.
        "MC|AutoCmd" => {
            w.i64(old_position(&mut r)?).string(r.string()?);
            let tracked = r.bool()?;
            w.varint(nth(&["SEQUENCE", "AUTO", "REDSTONE"], r.string()?)?);
            let (conditional, always) = (r.bool()?, r.bool()?);
            w.u8(u8::from(tracked) | u8::from(conditional) << 1 | u8::from(always) << 2);
            SET_COMMAND_BLOCK
        }
        "MC|AdvCmd" => {
            if r.u8()? == 1 {
                w.varint(r.i32()?).string(r.string()?).bool(r.bool()?);
                SET_COMMAND_MINECART
            } else {
                // (Only 1.8 has this for blocks, and knows no kinds of them: 3 has the server
                // leave the block the kind it is.)
                w.i64(old_position(&mut r)?).string(r.string()?).varint(3).u8(u8::from(r.bool()?));
                SET_COMMAND_BLOCK
            }
        }
        "MC|Struct" => {
            w.i64(old_position(&mut r)?);
            // (1 updates, 2 saves, 3 loads, 4 measures; 1.13 counts from 0.)
            w.varint(i32::from(r.u8()?) - 1);
            w.varint(nth(&["SAVE", "LOAD", "CORNER", "DATA"], r.string()?)?).string(r.string()?);
            for _ in 0..6 {
                w.i8(r.i32()?.clamp(-48, 48) as i8);
            }
            w.varint(nth(&["NONE", "LEFT_RIGHT", "FRONT_BACK"], r.string()?)?);
            w.varint(nth(&["NONE", "CLOCKWISE_90", "CLOCKWISE_180", "COUNTERCLOCKWISE_90"], r.string()?)?);
            w.string(r.string()?);
            let ignore_entities = r.bool()?;
            // (1.9 ends here.)
            let more = !r.is_empty();
            let (air, bounds) = if more { (r.bool()?, r.bool()?) } else { (false, true) };
            let (integrity, seed) = if more { (r.f32()?, r.varlong()?) } else { (1.0, 0) };
            w.f32(integrity).varlong(seed).u8(u8::from(ignore_entities) | u8::from(air) << 1 | u8::from(bounds) << 2);
            SET_STRUCTURE_BLOCK
        }
        name if name.contains(':') => {
            w.raw(p);
            SERVERBOUND[OLD_CUSTOM_PAYLOAD_SB as usize]
        }
        _ => return Ok(None),
    };
    Ok(Some(Packet::new(id, w.into_inner())))
}

impl Translator for V1_13To1_12_2 {
    fn from(&self) -> Version {
        Version { protocol: 393 }
    }
    fn to(&self) -> Version {
        Version { protocol: 340 }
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
    fn take_answers(&mut self) -> Vec<Packet> {
        std::mem::take(&mut self.answers)
    }
}

/// 1.12.2 (340) → 1.12.1 (338): keep-alive numbers are varints, and that is all.
#[derive(Default)]
pub struct V1_12_2To1_12_1;

const KEEP_ALIVE_CB: i32 = 31;
const KEEP_ALIVE_SB: i32 = 11;

impl Translator for V1_12_2To1_12_1 {
    fn from(&self) -> Version {
        Version { protocol: 340 }
    }
    fn to(&self) -> Version {
        Version { protocol: 338 }
    }
    fn clientbound(&mut self, state: State, pkt: &mut Packet, out: &mut Vec<Packet>) -> TResult {
        if state == State::Play && pkt.id == KEEP_ALIVE_CB {
            let v = Reader::new(&pkt.payload).i64().map_err(|e| format!("clientbound keep-alive: {e}"))?;
            let mut w = Writer::with_capacity(5);
            w.varint(v as i32);
            out.push(Packet::new(pkt.id, w.into_inner()));
        } else {
            out.push(Packet::new(pkt.id, std::mem::take(&mut pkt.payload)));
        }
        Ok(())
    }
    fn serverbound(&mut self, state: State, pkt: &mut Packet, out: &mut Vec<Packet>) -> TResult {
        if state == State::Play && pkt.id == KEEP_ALIVE_SB {
            let v = Reader::new(&pkt.payload).varint().map_err(|e| format!("serverbound keep-alive: {e}"))?;
            let mut w = Writer::with_capacity(8);
            w.i64(i64::from(v));
            out.push(Packet::new(pkt.id, w.into_inner()));
        } else {
            out.push(Packet::new(pkt.id, std::mem::take(&mut pkt.payload)));
        }
        Ok(())
    }
}

/// 1.12.1 (338) → 1.12 (335): 1.12 has no "craft recipe response" (1.12.1's clientbound 43),
/// and its serverbound 1 prepares a crafting grid, which 1.12.1 replaced with its own recipe
/// request at 18, so 1.12's 2 to 18 are one less in 1.12.1. Nothing else changed.
#[derive(Default)]
pub struct V1_12_1To1_12;

const GHOST_RECIPE_1_12_1: i32 = 43;
const PREPARE_GRID_1_12: i32 = 1;
const PLACE_RECIPE_1_12_1: i32 = 18;

impl Translator for V1_12_1To1_12 {
    fn from(&self) -> Version {
        Version { protocol: 338 }
    }
    fn to(&self) -> Version {
        Version { protocol: 335 }
    }
    fn clientbound(&mut self, state: State, pkt: &mut Packet, out: &mut Vec<Packet>) -> TResult {
        let id = match (state, pkt.id) {
            (State::Play, GHOST_RECIPE_1_12_1) => return Ok(()),
            (State::Play, id) if id > GHOST_RECIPE_1_12_1 => id - 1,
            (_, id) => id,
        };
        out.push(Packet::new(id, std::mem::take(&mut pkt.payload)));
        Ok(())
    }
    fn serverbound(&mut self, state: State, pkt: &mut Packet, out: &mut Vec<Packet>) -> TResult {
        let id = match (state, pkt.id) {
            (State::Play, PREPARE_GRID_1_12) => return Ok(()),
            (State::Play, id) if id > PREPARE_GRID_1_12 && id <= PLACE_RECIPE_1_12_1 => id - 1,
            (_, id) => id,
        };
        out.push(Packet::new(id, std::mem::take(&mut pkt.payload)));
        Ok(())
    }
}
