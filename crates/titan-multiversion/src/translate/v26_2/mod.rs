//! 26.3 (protocol 777) ↔ 26.2 (protocol 776).
//!
//! Packet layout differences follow the vanilla protocol changes between these versions; registry id tables are
//! generated from the game's registry mapping data (see `tools/gen_mappings.py`).

pub mod entity;
pub mod ids;
pub mod items;
pub mod misc;
pub mod text;
pub mod world;

use super::{data_26_2, Packet, State, TResult, Translator};
use crate::proto::buf::{Reader, Writer};
use crate::proto::version::Version;
use entity::Entities;
use ids::new;
use items::{Dir, Items};
use misc::Misc;
use world::World;

pub struct V26_3To26_2 {
    to_client: Items,
    to_server: Items,
    entities: Entities,
    misc: Misc,
    /// Teleport id the client acknowledged; sent to the server with its next position packet.
    pending_teleport: Option<i32>,
}

impl V26_3To26_2 {
    pub fn new() -> Self {
        Self {
            to_client: Items::new(Dir::ToClient),
            to_server: Items::new(Dir::ToServer),
            entities: Entities::default(),
            misc: Misc::new(),
            pending_teleport: None,
        }
    }

    /// For a client on 26.3, which gets Pumpkin's packets untranslated: returns the packet's
    /// payload with the item lists a client would reject put right, or `None` if it is fine as
    /// it is (nearly always). Only packets that carry items are looked at.
    pub fn repair_native(&mut self, pkt: &Packet) -> Option<Vec<u8>> {
        let carries_items = matches!(
            pkt.id,
            new::CONTAINER_SET_CONTENT | new::CONTAINER_SET_SLOT | new::SET_CURSOR_ITEM | new::SET_PLAYER_INVENTORY | new::SET_EQUIPMENT | new::SET_ENTITY_DATA | new::MERCHANT_OFFERS
        );
        // Entity data is read by entity type, so follow which entities exist.
        let tracks_entities = matches!(pkt.id, new::ADD_ENTITY | new::REMOVE_ENTITIES | new::LOGIN | new::RESPAWN);
        if !carries_items && !tracks_entities {
            return None;
        }
        let mut payload: Option<Vec<u8>> = None;
        // An item inside a repaired list can need repair itself (a crossbow in a bundle): go
        // round again until nothing is left to correct.
        for round in 0..4 {
            let mut current = Packet::new(pkt.id, payload.clone().unwrap_or_else(|| pkt.payload.clone()));
            let length = current.payload.len();
            self.to_client.take_repairs();
            // Only the corrections are wanted; the 26.2 packet this produces is thrown away, and
            // a packet this step cannot read is left for the client to judge. The corrections
            // say where in `current` they belong, so it is `current` itself that is read.
            let read = self.play_clientbound(&mut current, &mut Vec::new());
            let mut repairs = self.to_client.take_repairs();
            if current.payload.len() != length {
                // handed on without being read: nothing in it was looked at, nothing to correct
                break;
            }
            if let Err(why) = &read
                && carries_items
                && pkt.id != new::SET_ENTITY_DATA
            {
                // Not readable here, so the careful repair cannot be trusted to have reached
                // every item. Fall back to looking for Pumpkin's broken crossbow bytes directly.
                let hex: String = current.payload.iter().take(160).map(|b| format!("{b:02x}")).collect();
                crate::log::warn_once(
                    &format!("native-item:{}:{why}", pkt.id),
                    &format!("could not read an item packet from Pumpkin (id {}, {why}); please report this line: {hex}", pkt.id),
                );
                // Only where the packet holds a single item: among many, an ordinary run of
                // bytes (51 of an item, then empty slots) could look the same.
                let single_item = matches!(pkt.id, new::CONTAINER_SET_SLOT | new::SET_CURSOR_ITEM | new::SET_PLAYER_INVENTORY);
                if single_item && let Some(fixed) = items::replace_empty_projectiles(&current.payload) {
                    return Some(fixed);
                }
            }
            if round > 0 {
                // Already made in the first round; making them again would change the result.
                repairs.retain(|r| r.settles);
            }
            // A painting's spawn position is corrected too (see `entity::painting_anchor`).
            if !(carries_items || pkt.id == new::ADD_ENTITY) || repairs.is_empty() {
                break;
            }
            payload = Some(apply_repairs(&current.payload, repairs)?);
        }
        payload
    }

    fn play_clientbound(&mut self, pkt: &mut Packet, out: &mut Vec<Packet>) -> TResult {
        let items = &self.to_client;
        let p = &pkt.payload[..];
        let e = |e: crate::proto::buf::DecodeError| format!("clientbound 0x{:02x}: {e}", pkt.id);
        // Packets that change shape or carry ids.
        let translated: Option<Vec<u8>> = match pkt.id {
            new::ADD_ENTITY => {
                let mut produced = Vec::new();
                self.entities.add_entity(items, p, &mut produced).map_err(e)?;
                for (id, payload) in produced {
                    let mapped = ids::play_clientbound(id).ok_or("unmapped id")?;
                    out.push(Packet::new(mapped, payload));
                }
                return Ok(());
            }
            new::REMOVE_ENTITIES => {
                self.entities.remove_entities(p).map_err(e)?;
                Some(p.to_vec())
            }
            new::SET_ENTITY_DATA => Some(self.entities.set_entity_data(items, &self.misc, p).map_err(e)?),
            new::MOVE_ENTITY_POS => Some(Entities::move_entity(p, false).map_err(e)?),
            new::MOVE_ENTITY_POS_ROT => Some(Entities::move_entity(p, true).map_err(e)?),
            new::MOVE_ENTITY_ROT => Some(Entities::move_entity_rot(p).map_err(e)?),
            new::ENTITY_POSITION_SYNC => Some(Entities::entity_position_sync(p).map_err(e)?),
            new::LOGIN => {
                self.entities.clear();
                Some(Entities::login(p).map_err(e)?)
            }
            new::RESPAWN => {
                self.entities.clear();
                Some(Entities::respawn(p).map_err(e)?)
            }
            new::ANIMATE => Some(Entities::animate(p).map_err(e)?),
            new::SWING_ANIMATION => {
                if let Some(payload) = Entities::swing_animation(p).map_err(e)? {
                    out.push(Packet::new(ids::old::ANIMATE, payload));
                }
                return Ok(());
            }
            new::SET_EQUIPMENT => Some(Entities::set_equipment(items, p).map_err(e)?),
            new::LEVEL_CHUNK_WITH_LIGHT => Some(World::level_chunk_with_light(items, p).map_err(e)?),
            new::LIGHT_UPDATE => Some(World::light_update(p).map_err(e)?),
            new::BLOCK_UPDATE => Some(World::block_update(items, p).map_err(e)?),
            new::SECTION_BLOCKS_UPDATE => Some(World::section_blocks_update(items, p).map_err(e)?),
            new::BLOCK_EVENT => Some(World::block_event(items, p).map_err(e)?),
            new::LEVEL_EVENT => Some(World::level_event(items, p).map_err(e)?),
            new::BLOCK_ENTITY_DATA => Some(World::block_entity_data(p).map_err(e)?),
            new::UPDATE_TAGS => Some(World::update_tags(items, p).map_err(e)?),
            new::LEVEL_PARTICLES => match self.misc.level_particles(items, p) {
                Ok(v) => Some(v),
                Err(err) => {
                    // A particle is only a visual effect: drop it rather than disconnect the player.
                    let id = crate::proto::buf::Reader::new(p).varint().unwrap_or(-1);
                    let name = super::data_26_2::NEW_PARTICLE_NAMES.get(id.max(0) as usize).copied().unwrap_or("?");
                    crate::log::warn_once(&format!("particle:{name}"), &format!("dropped a {name} particle the 26.3 -> 26.2 step could not decode ({err}); please report this"));
                    return Ok(());
                }
            },
            new::SOUND | new::SOUND_ENTITY => Some(self.misc.sound(items, p).map_err(e)?),
            new::EXPLODE => Some(self.misc.explode(items, p).map_err(e)?),
            new::OPEN_SCREEN => Some(self.misc.open_screen(p).map_err(e)?),
            new::CONTAINER_SET_DATA => match self.misc.container_set_data(p).map_err(e)? {
                Some(v) => Some(v),
                None => return Ok(()),
            },
            new::CONTAINER_SET_CONTENT => Some(self.misc.container_set_content(items, p).map_err(e)?),
            new::CONTAINER_SET_SLOT => Some(self.misc.container_set_slot(items, p).map_err(e)?),
            new::SET_CURSOR_ITEM => Some(self.misc.single_item(items, p, 0).map_err(e)?),
            new::SET_PLAYER_INVENTORY => Some(self.misc.single_item(items, p, 1).map_err(e)?),
            new::MERCHANT_OFFERS => Some(self.misc.merchant_offers(items, p).map_err(e)?),
            new::COMMANDS => Some(self.misc.commands(p).map_err(e)?),
            new::RECIPE_BOOK_ADD => Some(super::memo::cached(2620, p, || self.misc.recipe_book_add(items, p)).map_err(e)?),
            new::PLACE_GHOST_RECIPE => Some(self.misc.place_ghost_recipe(items, p).map_err(e)?),
            new::UPDATE_RECIPES => Some(self.misc.update_recipes(items, p).map_err(e)?),
            new::UPDATE_ADVANCEMENTS => Some(self.misc.update_advancements(items, p).map_err(e)?),
            new::MAP_ITEM_DATA => Some(self.misc.map_item_data(p).map_err(e)?),
            new::OPEN_SIGN_EDITOR => Some(self.misc.open_sign_editor(p).map_err(e)?),
            new::PLAYER_CHAT => Some(self.misc.player_chat(items, p).map_err(e)?),
            // Text components: hover events name items and entities (see `text`).
            new::SYSTEM_CHAT | new::SET_TITLE_TEXT | new::SET_SUBTITLE_TEXT | new::SET_ACTION_BAR_TEXT | new::DISCONNECT | new::SERVER_DATA => {
                Some(text::leading_text(items, p).map_err(e)?)
            }
            new::DISGUISED_CHAT => Some(text::disguised_chat(items, p).map_err(e)?),
            new::BOSS_EVENT => Some(text::boss_event(items, p).map_err(e)?),
            new::TAB_LIST => Some(text::tab_list(items, p).map_err(e)?),
            new::SET_OBJECTIVE => Some(text::set_objective(items, p).map_err(e)?),
            new::SET_SCORE => Some(text::set_score(items, p).map_err(e)?),
            new::SET_PLAYER_TEAM => Some(text::set_player_team(items, p).map_err(e)?),
            new::PLAYER_INFO_UPDATE => Some(text::player_info_update(items, p).map_err(e)?),
            new::PLAYER_COMBAT_KILL => Some(text::player_combat_kill(items, p).map_err(e)?),
            new::ADD_TRANSIENT_BLOCK | new::POST_EFFECTS => return Ok(()),
            _ => None,
        };
        let Some(mapped) = ids::play_clientbound(pkt.id) else {
            return Err(format!("no 26.2 equivalent for clientbound play packet 0x{:02x}", pkt.id));
        };
        out.push(Packet::new(mapped, translated.unwrap_or_else(|| std::mem::take(&mut pkt.payload))));
        Ok(())
    }

    fn config_clientbound(&mut self, pkt: &mut Packet, out: &mut Vec<Packet>) -> TResult {
        let e = |e: crate::proto::buf::DecodeError| format!("config 0x{:02x}: {e}", pkt.id);
        let payload = match pkt.id {
            new::CONFIG_REGISTRY_DATA => match World::registry_data(&self.to_client, &pkt.payload).map_err(e)? {
                Some(v) => v,
                None => return Ok(()),
            },
            new::CONFIG_UPDATE_TAGS => World::update_tags(&self.to_client, &pkt.payload).map_err(e)?,
            new::CONFIG_POST_EFFECTS => return Ok(()),
            new::CONFIG_DISCONNECT => text::leading_text(&self.to_client, &pkt.payload).map_err(e)?,
            _ => std::mem::take(&mut pkt.payload),
        };
        let mapped = ids::config_clientbound(pkt.id).ok_or_else(|| format!("no 26.2 config packet for 0x{:02x}", pkt.id))?;
        out.push(Packet::new(mapped, payload));
        Ok(())
    }

    fn play_serverbound(&mut self, pkt: &mut Packet, out: &mut Vec<Packet>) -> TResult {
        let e = |e: crate::proto::buf::DecodeError| format!("serverbound 0x{:02x}: {e}", pkt.id);
        let items = &self.to_server;
        let p = &pkt.payload[..];
        match pkt.id {
            ids::old::S_SWING => {
                // 26.3 "punch" has no hand; off-hand swings have no equivalent.
                let hand = Reader::new(p).varint().map_err(e)?;
                if hand == 0 {
                    out.push(Packet::new(new::S_PUNCH, Vec::new()));
                }
                Ok(())
            }
            ids::old::S_PLAYER_ACTION => {
                let mut r = Reader::new(p);
                let action = r.varint().map_err(e)?;
                let mut w = Writer::new();
                w.varint(if action >= 1 { action + 1 } else { action });
                w.raw(r.remaining());
                out.push(Packet::new(new::S_PLAYER_ACTION, w.into_inner()));
                Ok(())
            }
            ids::old::S_ACCEPT_TELEPORTATION => {
                // 26.3 wants the position with the ack; the client sends it right after.
                self.pending_teleport = Some(Reader::new(p).varint().map_err(e)?);
                Ok(())
            }
            ids::old::S_MOVE_PLAYER_POS_ROT => {
                if let Some(id) = self.pending_teleport.take() {
                    let mut r = Reader::new(p);
                    let mut w = Writer::new();
                    w.varint(id);
                    w.raw(r.bytes(24 + 8).map_err(e)?); // x y z yaw pitch
                    out.push(Packet::new(new::S_ACCEPT_TELEPORTATION, w.into_inner()));
                } else {
                    out.push(Packet::new(new::S_MOVE_PLAYER_POS_ROT, p.to_vec()));
                }
                Ok(())
            }
            ids::old::S_SIGN_UPDATE => {
                out.push(Packet::new(new::S_SIGN_UPDATE, self.misc.sign_update(p).map_err(e)?));
                Ok(())
            }
            ids::old::S_SET_CREATIVE_MODE_SLOT => {
                out.push(Packet::new(new::S_SET_CREATIVE_MODE_SLOT, self.misc.set_creative_slot(items, p).map_err(e)?));
                Ok(())
            }
            ids::old::S_CONTAINER_CLICK => {
                out.push(Packet::new(new::S_CONTAINER_CLICK, self.misc.container_click(items, p).map_err(e)?));
                Ok(())
            }
            _ => {
                let mapped = ids::play_serverbound(pkt.id).ok_or_else(|| format!("unknown serverbound play packet 0x{:02x}", pkt.id))?;
                out.push(Packet::new(mapped, std::mem::take(&mut pkt.payload)));
                Ok(())
            }
        }
    }
}

impl Default for V26_3To26_2 {
    fn default() -> Self {
        Self::new()
    }
}

impl Translator for V26_3To26_2 {
    fn from(&self) -> Version {
        Version { protocol: 777 }
    }
    fn to(&self) -> Version {
        Version { protocol: 776 }
    }
    fn clientbound(&mut self, state: State, pkt: &mut Packet, out: &mut Vec<Packet>) -> TResult {
        match state {
            State::Play => self.play_clientbound(pkt, out),
            State::Configuration => self.config_clientbound(pkt, out),
        }
    }
    fn serverbound(&mut self, state: State, pkt: &mut Packet, out: &mut Vec<Packet>) -> TResult {
        match state {
            State::Play => self.play_serverbound(pkt, out),
            // Configuration serverbound ids are identical in 26.2 and 26.3.
            State::Configuration => {
                out.push(Packet::new(pkt.id, std::mem::take(&mut pkt.payload)));
                Ok(())
            }
        }
    }
}

/// `payload` with each repair's stretch replaced. Repairs inside another repair's stretch are
/// left for the next round. `None` if a repair does not point into `payload`.
fn apply_repairs(payload: &[u8], mut repairs: Vec<items::Repair>) -> Option<Vec<u8>> {
    let base = payload.as_ptr() as usize;
    repairs.sort_by_key(|r| (r.start, std::cmp::Reverse(r.end)));
    let mut out = Vec::with_capacity(payload.len());
    let mut done = 0;
    for r in repairs {
        let (start, end) = (r.start.checked_sub(base)?, r.end.checked_sub(base)?);
        if end > payload.len() || start > end {
            return None;
        }
        if start < done {
            continue; // inside the one just replaced
        }
        out.extend_from_slice(&payload[done..start]);
        out.extend_from_slice(&r.with);
        done = end;
    }
    out.extend_from_slice(&payload[done..]);
    Some(out)
}

/// The entity data type number for a painting's variant in 26.3 (for tests elsewhere).
#[cfg(test)]
pub fn entity_type_painting_variant() -> i32 {
    entity::ty::PAINTING_VARIANT
}

#[allow(dead_code)]
fn _data_used() -> usize {
    data_26_2::ITEMS.len()
}

#[cfg(test)]
mod capture_replay {
    use super::*;

    #[test]
    fn a_teleport_answer_has_where_but_not_whether_on_ground() {
        let mut step = V26_3To26_2::new();
        let mut ack = Writer::new();
        ack.varint(7);
        let mut out = Vec::new();
        step.serverbound(State::Play, &mut Packet::new(ids::old::S_ACCEPT_TELEPORTATION, ack.into_inner()), &mut out).unwrap();
        assert!(out.is_empty());

        let mut pos = Writer::new();
        pos.raw(&[0; 24]).raw(&[0; 8]).u8(1); // x y z yaw pitch on_ground
        step.serverbound(State::Play, &mut Packet::new(ids::old::S_MOVE_PLAYER_POS_ROT, pos.into_inner()), &mut out).unwrap();
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].id, new::S_ACCEPT_TELEPORTATION);
        let mut r = Reader::new(&out[0].payload);
        assert_eq!(r.varint().unwrap(), 7);
        assert_eq!(r.remaining().len(), 24 + 8, "the newer packet has no place for it");
    }

    /// Replays item packets captured from a real Pumpkin server (MULTIVERSION_ITEMS=file, records
    /// of big-endian id, length, payload) and reports any the repair leaves unreadable.
    #[test]
    #[ignore]
    fn captured_item_packets_are_repaired() {
        let Ok(path) = std::env::var("MULTIVERSION_ITEMS") else { return };
        let data = std::fs::read(path).unwrap();
        let mut t = V26_3To26_2::new();
        let (mut i, mut n, mut bad, mut fixed) = (0, 0, 0, 0);
        while i + 8 <= data.len() {
            let id = i32::from_be_bytes(data[i..i + 4].try_into().unwrap());
            let len = i32::from_be_bytes(data[i + 4..i + 8].try_into().unwrap()) as usize;
            let payload = data[i + 8..i + 8 + len].to_vec();
            i += 8 + len;
            n += 1;
            let pkt = Packet::new(id, payload.clone());
            let out = t.repair_native(&pkt);
            if out.is_some() {
                fixed += 1;
            }
            let after = Packet::new(id, out.clone().unwrap_or(payload.clone()));
            // what is sent must now read cleanly and need nothing more
            t.to_client.take_repairs();
            let read = t.play_clientbound(&mut after.clone(), &mut Vec::new());
            let left = t.to_client.take_repairs().len();
            if read.is_err() || left > 0 {
                bad += 1;
                println!("#{n} id {id}: read {:?}, {left} repairs left\n  in  {}\n  out {}", read.err(), hex(&payload), hex(&after.payload));
            }
        }
        println!("{n} packets, {fixed} repaired, {bad} still bad");
        assert_eq!(bad, 0);
    }

    fn hex(b: &[u8]) -> String {
        b.iter().take(60).map(|x| format!("{x:02x}")).collect()
    }
}
