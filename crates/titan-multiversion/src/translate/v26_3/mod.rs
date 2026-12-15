//! 26.4 (protocol 778) ↔ 26.3 (protocol 777).
//!
//! Packet layout differences follow the vanilla protocol changes between these versions (as
//! ViaBackwards' `Protocol26_4To26_3` documents them); registry id tables are generated from the
//! game's registry mapping data (see `tools/gen_mappings.py`).

pub mod entity;
pub mod ids;
pub mod items;
pub mod misc;
pub mod text;
pub mod world;

use super::{data_26_3, Packet, State, TResult, Translator};
use crate::proto::buf::{Reader, Writer};
use crate::proto::version::Version;
use entity::Entities;
use ids::new;
use items::{Dir, Items};
use misc::Misc;
use world::World;

/// 26.4's player action "stop using the item early" sits at 7; the later ones moved up by one.
const NEW_PLAYER_ACTION: i32 = 7;

pub struct V26_4To26_3 {
    to_client: Items,
    to_server: Items,
    entities: Entities,
    misc: Misc,
    /// The player's own entity id (from the login): the only one a 26.4 push is for.
    own_entity: Option<i32>,
    /// How wide a biome named directly in a chunk is (from the server's biome list).
    biome_bits: u32,
}

impl V26_4To26_3 {
    pub fn new() -> Self {
        Self {
            to_client: Items::new(Dir::ToClient),
            to_server: Items::new(Dir::ToServer),
            entities: Entities::default(),
            misc: Misc::new(),
            own_entity: None,
            // vanilla's 65 biomes
            biome_bits: World::biome_bits(65),
        }
    }

    /// For a client on 26.4, which gets Pumpkin's packets untranslated: returns the packet's
    /// payload with what Pumpkin gets wrong put right (a crossbow's empty projectiles, a
    /// painting's spawn position), or `None` if it is fine as it is (nearly always).
    pub fn repair_native(&mut self, pkt: &Packet) -> Option<Vec<u8>> {
        let carries_items = matches!(
            pkt.id,
            new::CONTAINER_SET_CONTENT | new::CONTAINER_SET_SLOT | new::SET_CURSOR_ITEM | new::SET_PLAYER_INVENTORY | new::SET_EQUIPMENT | new::SET_ENTITY_DATA | new::MERCHANT_OFFERS
        );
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
            // Only the corrections are wanted; the 26.3 packet this produces is thrown away. The
            // corrections say where in `current` they belong, so `current` itself is read.
            let read = self.play_clientbound(&mut current, &mut Vec::new());
            let mut repairs = self.to_client.take_repairs();
            if current.payload.len() != length || read.is_err() {
                break;
            }
            if round > 0 {
                repairs.retain(|r| r.settles);
            }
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
        let translated: Option<Vec<u8>> = match pkt.id {
            new::ADD_ENTITY => Some(self.entities.add_entity(items, p).map_err(e)?),
            new::ADD_ENTITY_MOTION => {
                // only a push on the player itself has a 26.3 form
                if Some(Misc::knockback_entity(p).map_err(e)?) == self.own_entity {
                    out.push(Packet::new(ids::old::EXPLODE, self.misc.knockback(p).map_err(e)?));
                }
                return Ok(());
            }
            new::REMOVE_ENTITIES => {
                self.entities.remove_entities(p).map_err(e)?;
                None
            }
            new::SET_ENTITY_DATA => Some(self.entities.set_entity_data(items, &self.misc, p).map_err(e)?),
            new::MOVE_ENTITY_POS | new::MOVE_ENTITY_POS_ROT => Some(Entities::move_entity(p).map_err(e)?),
            new::ENTITY_POSITION_SYNC => {
                let (sync, head) = Entities::entity_position_sync(p).map_err(e)?;
                out.push(Packet::new(ids::play_clientbound(pkt.id).ok_or("unmapped id")?, sync));
                out.push(Packet::new(ids::old::ROTATE_HEAD, head));
                return Ok(());
            }
            new::LOGIN => {
                self.entities.clear();
                self.own_entity = Some(Reader::new(p).i32().map_err(e)?);
                Some(Entities::login(p).map_err(e)?)
            }
            new::RESPAWN => {
                self.entities.clear();
                Some(Entities::respawn(p).map_err(e)?)
            }
            new::SET_EQUIPMENT => Some(Entities::set_equipment(items, p).map_err(e)?),
            new::LEVEL_CHUNK_WITH_LIGHT => Some(World::level_chunk_with_light(items, self.biome_bits, p).map_err(e)?),
            new::CHUNKS_BIOMES => Some(World::chunks_biomes(self.biome_bits, p).map_err(e)?),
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
                    let id = Reader::new(p).varint().unwrap_or(-1);
                    let name = data_26_3::NEW_PARTICLE_NAMES.get(id.max(0) as usize).copied().unwrap_or("?");
                    crate::log::warn_once(&format!("particle:{name}"), &format!("dropped a {name} particle the 26.4 -> 26.3 step could not decode ({err}); please report this"));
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
            new::RECIPE_BOOK_ADD => Some(super::memo::cached(2630, p, || self.misc.recipe_book_add(items, p)).map_err(e)?),
            new::PLACE_GHOST_RECIPE => Some(self.misc.place_ghost_recipe(items, p).map_err(e)?),
            new::UPDATE_RECIPES => Some(self.misc.update_recipes(items, p).map_err(e)?),
            new::UPDATE_ADVANCEMENTS => Some(self.misc.update_advancements(items, p).map_err(e)?),
            new::TRANSFER => Some(self.misc.transfer(p).map_err(e)?),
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
            new::PLAYER_CHAT => Some(text::player_chat(items, p).map_err(e)?),
            // debug views only
            new::DEBUG_ENTITY_VALUE => return Ok(()),
            _ => None,
        };
        let Some(mapped) = ids::play_clientbound(pkt.id) else {
            return Err(format!("no 26.3 equivalent for clientbound play packet 0x{:02x}", pkt.id));
        };
        out.push(Packet::new(mapped, translated.unwrap_or_else(|| std::mem::take(&mut pkt.payload))));
        Ok(())
    }

    fn config_clientbound(&mut self, pkt: &mut Packet, out: &mut Vec<Packet>) -> TResult {
        let e = |e: crate::proto::buf::DecodeError| format!("config 0x{:02x}: {e}", pkt.id);
        let payload = match pkt.id {
            new::CONFIG_REGISTRY_DATA => match World::registry_data(&pkt.payload).map_err(e)? {
                (Some(v), biomes) => {
                    if let Some(n) = biomes {
                        self.biome_bits = World::biome_bits(n);
                    }
                    v
                }
                (None, _) => return Ok(()),
            },
            new::CONFIG_UPDATE_TAGS => World::update_tags(&self.to_client, &pkt.payload).map_err(e)?,
            new::CONFIG_DISCONNECT => text::leading_text(&self.to_client, &pkt.payload).map_err(e)?,
            new::TRANSFER_CONFIG => self.misc.transfer(&pkt.payload).map_err(e)?,
            new::CONFIG_COMMANDS => return Ok(()),
            _ => std::mem::take(&mut pkt.payload),
        };
        let mapped = ids::config_clientbound(pkt.id).ok_or_else(|| format!("no 26.3 config packet for 0x{:02x}", pkt.id))?;
        out.push(Packet::new(mapped, payload));
        Ok(())
    }

    fn play_serverbound(&mut self, pkt: &mut Packet, out: &mut Vec<Packet>) -> TResult {
        let e = |e: crate::proto::buf::DecodeError| format!("serverbound 0x{:02x}: {e}", pkt.id);
        let items = &self.to_server;
        let p = &pkt.payload[..];
        let payload = match pkt.id {
            new::S_PLAYER_ACTION => {
                let mut r = Reader::new(p);
                let action = r.varint().map_err(e)?;
                let mut w = Writer::new();
                w.varint(if action >= NEW_PLAYER_ACTION { action + 1 } else { action });
                w.raw(r.remaining());
                w.into_inner()
            }
            new::S_SET_CREATIVE_MODE_SLOT => self.misc.set_creative_slot(items, p).map_err(e)?,
            new::S_CONTAINER_CLICK => self.misc.container_click(items, p).map_err(e)?,
            _ => std::mem::take(&mut pkt.payload),
        };
        out.push(Packet::new(pkt.id, payload));
        Ok(())
    }
}

impl Default for V26_4To26_3 {
    fn default() -> Self {
        Self::new()
    }
}

impl Translator for V26_4To26_3 {
    fn from(&self) -> Version {
        Version { protocol: 778 }
    }
    fn to(&self) -> Version {
        Version { protocol: 777 }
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
            // Configuration serverbound packets are the same in both.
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
    data_26_3::ITEMS.len()
}

