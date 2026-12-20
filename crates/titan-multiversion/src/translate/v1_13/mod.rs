//! 1.14 (protocol 477) ↔ 1.13.2 (404).
//!
//! 1.14 is the village and pillage update, and it reworked how the world reaches the client.
//! What it changed, and what 1.13.2 gets here:
//! - Light is its own packet; 1.13.2 reads it inside the chunk, each section followed by its
//!   block light and (in the overworld) its sky light. The light packet comes just before its
//!   chunk and is held until then; later light changes are left to 1.13.2, which works light out
//!   itself. Chunks also lose their height maps and their count of blocks per section.
//! - The client is told its view distance and the middle of its loaded area; 1.13.2 is not.
//!   The difficulty, which 1.14 sends on its own, goes back into the login and respawn.
//! - Objects are spawned by their entity type; 1.13.2 numbers them in a list of its own and
//!   names a minecart's kind in the spawn's data. Sounds can come from an entity; 1.13.2 plays
//!   them where the entity is, which this step keeps track of.
//! - Every entity has a pose and every living one where it sleeps, which moves the rest of its
//!   data along; a sleeping player is shown with 1.13.2's "use bed". Villagers have a type, a
//!   job and a level where 1.13.2 has one of six jobs; cats are new (ocelots in 1.13.2) and
//!   so are foxes, pandas, pillagers, ravagers and the wandering trader, shown as wolves,
//!   polar bears, villagers and cows.
//! - Screens are opened by number; 1.13.2 names them, and opens a horse's inventory the same
//!   way. The new blocks' screens show as the nearest it has (a smoker as a furnace). Villager
//!   offers and opening a book go over plugin channels in 1.13.2.
//! - Recipes name their kind first and with "minecraft:"; 1.13.2 has the id first and the
//!   kind bare, and none of the new cooking or stonecutting kinds. Tags have no entity list.
//! - Using an item on a block carries the hand first; 1.13.2 sends it after the face.

use super::data_1_13_2 as d;
use super::v1_16_4::{lookup, same_name};
use super::v1_17_1::{nbt_copy, string_copy, update_advancements, varint_copy};
use super::{Packet, State, TResult, Translator};
use crate::proto::buf::{DecodeError, Reader, Result, Writer};
use crate::proto::version::Version;
use std::collections::HashMap;

// Clientbound play packets of 1.14 this step looks at.
const ADD_ENTITY: i32 = 0;
const ADD_MOB: i32 = 3;
const ADD_PLAYER: i32 = 5;
const AWARD_STATS: i32 = 7;
const ADD_PAINTING: i32 = 4;
const BLOCK_DESTRUCTION: i32 = 8;
const BLOCK_ENTITY_DATA: i32 = 9;
const BLOCK_EVENT: i32 = 10;
const BLOCK_UPDATE: i32 = 11;
const CHANGE_DIFFICULTY: i32 = 13;
const CHUNK_BLOCKS_UPDATE: i32 = 15;
const COMMANDS: i32 = 17;
const CONTAINER_SET_CONTENT: i32 = 20;
const CONTAINER_SET_SLOT: i32 = 22;
const COOLDOWN: i32 = 23;
const HORSE_SCREEN_OPEN: i32 = 31;
const LEVEL_CHUNK: i32 = 33;
const LEVEL_EVENT: i32 = 34;
const LEVEL_PARTICLES: i32 = 35;
const LIGHT_UPDATE: i32 = 36;
const LOGIN: i32 = 37;
const MAP_ITEM_DATA: i32 = 38;
const MERCHANT_OFFERS: i32 = 39;
const MOVE_ENTITY_POS: i32 = 40;
const MOVE_ENTITY_POS_ROT: i32 = 41;
const OPEN_BOOK: i32 = 45;
const OPEN_SCREEN: i32 = 46;
const OPEN_SIGN_EDITOR: i32 = 47;
const REMOVE_ENTITIES: i32 = 55;
const RESPAWN: i32 = 58;
const SET_CHUNK_CACHE_CENTER: i32 = 64;
const SET_CHUNK_CACHE_RADIUS: i32 = 65;
const SET_ENTITY_DATA: i32 = 67;
const SET_SPAWN_POSITION: i32 = 77;
const SET_EQUIPPED_ITEM: i32 = 70;
const SOUND_ENTITY: i32 = 80;
const SOUND: i32 = 81;
const TELEPORT_ENTITY: i32 = 86;
const UPDATE_ADVANCEMENTS: i32 = 87;
const UPDATE_RECIPES: i32 = 90;
const UPDATE_TAGS: i32 = 91;

/// 1.13.2's number for each clientbound packet of 1.14 (-1: none, handled here).
const CLIENTBOUND: [i32; 92] = [
    0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 21, 22, 23, 24, 25, 26, 27, 28, 30, 31, 32, -1, 33, 34, 35, 36, -1, 37, 38, -1, 40, 41, 42, 39, 43, -1, -1, 44, 45, 46, 47, 48, 49, 50, 52, 53, 54, 55, 56, 57, 58, 59, 60, 61, -1, -1,
    62, 63, 64, 65, 66, 67, 68, 69, 70, 71, 72, 73, 74, 75, -1, 77, 76, 78, 29, 79, 80, 81, 82, 83, 84, 85,
];
const OLD_OPEN_WINDOW: i32 = 20;
const OLD_CUSTOM_PAYLOAD: i32 = 25;
const OLD_ANIMATE: i32 = 6;
const OLD_USE_BED: i32 = 51;
const OLD_SOUND: i32 = 77;

/// 1.14's number for each serverbound packet of 1.13.2.
const SERVERBOUND: [i32; 43] = [0, 1, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 20, 17, 18, 19, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31, 32, 33, 34, 35, 36, 37, 38, 40, 41, 42, 43, 44, 45];
const OLD_CONTAINER_CLICK: i32 = 8;
const OLD_EDIT_BOOK: i32 = 11;
const OLD_SET_CREATIVE_MODE_SLOT: i32 = 36;
const OLD_USE_ITEM_ON: i32 = 41;
const OLD_QUERY_BLOCK_NBT: i32 = 1;
const OLD_PLAYER_DIGGING: i32 = 24;
const OLD_UPDATE_COMMAND_BLOCK: i32 = 34;
const OLD_UPDATE_STRUCTURE_BLOCK: i32 = 37;
const OLD_UPDATE_SIGN: i32 = 38;

// 1.14 entity types this step treats specially.
const AREA_EFFECT_CLOUD: i32 = 0;
const ARMOR_STAND: i32 = 1;
const ARROW: i32 = 2;
const BOAT: i32 = 5;
const CAT: i32 = 6;
const DRAGON_FIREBALL: i32 = 14;
const DROWNED: i32 = 15;
const END_CRYSTAL: i32 = 17;
const EVOKER_FANGS: i32 = 21;
const EVOKER: i32 = 22;
const EYE_OF_ENDER: i32 = 24;
const FALLING_BLOCK: i32 = 25;
const FIREWORK_ROCKET: i32 = 26;
const FOX: i32 = 27;
const HUSK: i32 = 32;
const ILLUSIONER: i32 = 33;
const ITEM: i32 = 34;
const ITEM_FRAME: i32 = 35;
const FIREBALL: i32 = 36;
const LEASH_KNOT: i32 = 37;
const LLAMA_SPIT: i32 = 39;
const MINECART: i32 = 41;
const MOOSHROOM: i32 = 49;
const OCELOT: i32 = 50;
const PANDA: i32 = 52;
const SHULKER_BULLET: i32 = 63;
const SMALL_FIREBALL: i32 = 68;
const SNOWBALL: i32 = 70;
const SPECTRAL_ARROW: i32 = 71;
const TNT: i32 = 58;
const EGG: i32 = 78;
const ENDER_PEARL: i32 = 79;
const EXPERIENCE_BOTTLE: i32 = 80;
const POTION: i32 = 81;
const TRIDENT: i32 = 82;
const VILLAGER: i32 = 84;
const VINDICATOR: i32 = 86;
const PILLAGER: i32 = 87;
const WANDERING_TRADER: i32 = 88;
const WITCH: i32 = 89;
const WITHER_SKULL: i32 = 92;
const ZOMBIE: i32 = 94;
const ZOMBIE_PIGMAN: i32 = 56;
const ZOMBIE_VILLAGER: i32 = 96;
const RAVAGER: i32 = 98;
const FISHING_BOBBER: i32 = 101;

// Particles that carry data, by 1.14's numbers.
const PARTICLE_BLOCK: i32 = 3;
const PARTICLE_DUST: i32 = 14;
const PARTICLE_FALLING_DUST: i32 = 23;
const PARTICLE_ITEM: i32 = 32;

/// 1.13.2 has 8599 block states: fourteen bits name any of them.
const OLD_DIRECT_BITS: u32 = 14;
const BLOCKS_PER_SECTION: usize = 4096;
const LIGHT_BYTES: usize = 2048;

/// What this step knows of an entity, for its data.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    /// Anything else alive.
    Living,
    /// Anything else not alive.
    Thing,
    Arrow,
    /// Thrown things that show an item, which 1.13.2 draws by their type alone.
    Thrown,
    Firework,
    Minecart,
    Cat,
    Ocelot,
    Mooshroom,
    /// An evoker or illusioner.
    Caster,
    Vindicator,
    Witch,
    Villager,
    Zombie,
    ZombieVillager,
    /// One of 1.14's new creatures, shown as an older one: its data from this 1.14 index on is
    /// not the stand-in's, and is left out.
    StandIn(u8),
}

fn kind_of(ty: i32, alive: bool) -> Kind {
    match ty {
        ARROW | SPECTRAL_ARROW | TRIDENT => Kind::Arrow,
        EGG | ENDER_PEARL | EXPERIENCE_BOTTLE | EYE_OF_ENDER | FIREBALL | SMALL_FIREBALL | SNOWBALL => Kind::Thrown,
        FIREWORK_ROCKET => Kind::Firework,
        t if (MINECART..=MINECART + 6).contains(&t) => Kind::Minecart,
        CAT => Kind::Cat,
        OCELOT => Kind::Ocelot,
        MOOSHROOM => Kind::Mooshroom,
        EVOKER | ILLUSIONER => Kind::Caster,
        VINDICATOR => Kind::Vindicator,
        WITCH => Kind::Witch,
        VILLAGER => Kind::Villager,
        ZOMBIE | HUSK | DROWNED | ZOMBIE_PIGMAN => Kind::Zombie,
        ZOMBIE_VILLAGER => Kind::ZombieVillager,
        FOX | PANDA | WANDERING_TRADER => Kind::StandIn(15),
        PILLAGER | RAVAGER => Kind::StandIn(14),
        ARMOR_STAND => Kind::Living,
        _ if alive => Kind::Living,
        _ => Kind::Thing,
    }
}

fn alive(kind: Kind) -> bool {
    !matches!(kind, Kind::Thing | Kind::Arrow | Kind::Thrown | Kind::Firework | Kind::Minecart)
}

/// 1.13.2's list of objects, and the number each has there.
fn object_id(ty: i32) -> Option<i32> {
    Some(match ty {
        BOAT => 1,
        ITEM => 2,
        AREA_EFFECT_CLOUD => 3,
        t if (MINECART..=MINECART + 6).contains(&t) => 10,
        TNT => 50,
        END_CRYSTAL => 51,
        ARROW => 60,
        SNOWBALL => 61,
        EGG => 62,
        FIREBALL => 63,
        SMALL_FIREBALL => 64,
        ENDER_PEARL => 65,
        WITHER_SKULL => 66,
        SHULKER_BULLET => 67,
        LLAMA_SPIT => 68,
        FALLING_BLOCK => 70,
        ITEM_FRAME => 71,
        EYE_OF_ENDER => 72,
        POTION => 73,
        EXPERIENCE_BOTTLE => 75,
        FIREWORK_ROCKET => 76,
        LEASH_KNOT => 77,
        ARMOR_STAND => 78,
        EVOKER_FANGS => 79,
        FISHING_BOBBER => 90,
        SPECTRAL_ARROW => 91,
        DRAGON_FIREBALL => 93,
        TRIDENT => 94,
        _ => return None,
    })
}

/// 1.13.2's kind of minecart (a spawn's data) for 1.14's minecart types, in their order
/// (minecart, chest, command block, furnace, hopper, spawner, tnt).
const MINECART_KINDS: [i32; 7] = [0, 1, 6, 2, 5, 4, 3];

/// 1.13.2's six villager jobs (farmer, librarian, priest, smith, butcher, nitwit) for 1.14's
/// professions, in their order.
const PROFESSIONS: [i32; 15] = [0, 3, 4, 1, 2, 0, 0, 0, 4, 1, 3, 5, 0, 3, 3];

/// An ocelot's look in 1.13.2 (black, red and siamese) for each kind of 1.14 cat.
fn ocelot_variant(cat: i32) -> i32 {
    match cat {
        1 | 10 => 1,
        3 => 3,
        _ => 2,
    }
}

fn err(msg: impl Into<String>) -> DecodeError {
    DecodeError::Other(msg.into())
}

/// 1.13.2 item id for a 1.14 one.
pub fn item_id(id: i32) -> i32 {
    lookup(&d::ITEMS, id, 1)
}

/// 1.14 item id for a 1.13.2 one.
pub fn item_id_to_server(id: i32) -> i32 {
    lookup(&d::ITEMS_REVERSE, id, 1)
}

fn block_state(id: i32) -> i32 {
    lookup(&d::BLOCK_STATES, id, 0)
}

fn item(r: &mut Reader, w: &mut Writer) -> Result<()> {
    item_with_lore(r, w, item_id, super::v1_12::legacy_text)
}

/// An item, its number changed by `map`, each line of its lore by `text`: 1.14 keeps lore
/// as JSON text, 1.13.2 as plain text with colour codes.
fn item_with_lore(r: &mut Reader, w: &mut Writer, map: fn(i32) -> i32, text: fn(&str) -> String) -> Result<()> {
    let present = r.bool()?;
    w.bool(present);
    if !present {
        return Ok(());
    }
    w.varint(map(r.varint()?));
    w.i8(r.i8()?);
    match crate::proto::nbt::read_named_optional(r)? {
        None => {
            w.u8(0);
        }
        Some(mut tag) => {
            if let Some(lines) = tag.get_mut("display").and_then(|d| d.get_mut("Lore")).and_then(crate::proto::nbt::Tag::as_list_mut) {
                for line in lines {
                    if let crate::proto::nbt::Tag::String(s) = line {
                        *s = text(s);
                    }
                }
            }
            crate::proto::nbt::write_named(w, &tag);
        }
    }
    Ok(())
}

fn particle_id(id: i32) -> i32 {
    lookup(&d::PARTICLES, id, 0)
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

// ---------------------------------------------------------------------------------------------
// The world

/// LOGIN: the difficulty goes back in, the view distance goes.
fn login(p: &[u8], difficulty: u8) -> Result<(Vec<u8>, i32, i32)> {
    let mut r = Reader::new(p);
    let mut w = Writer::with_capacity(p.len() + 1);
    let me = r.i32()?;
    w.i32(me).u8(r.u8()?);
    let dimension = r.i32()?;
    w.i32(dimension).u8(difficulty).u8(r.u8()?);
    string_copy(&mut r, &mut w)?;
    r.varint()?;
    w.bool(r.bool()?);
    Ok((w.into_inner(), me, dimension))
}

fn respawn(p: &[u8], difficulty: u8) -> Result<(Vec<u8>, i32)> {
    let mut r = Reader::new(p);
    let mut w = Writer::with_capacity(p.len() + 1);
    let dimension = r.i32()?;
    w.i32(dimension).u8(difficulty).raw(r.remaining());
    Ok((w.into_inner(), dimension))
}

/// A chunk's light as the light packet gave it: for each of 18 sections (one below and one
/// above the world), its sky and block light, if sent.
#[derive(Default, Clone)]
struct Light {
    sky: Vec<Option<Vec<u8>>>,
    block: Vec<Option<Vec<u8>>>,
}

/// LIGHT_UPDATE: the chunk it is for, and the light.
fn light_update(p: &[u8]) -> Result<((i32, i32), Light)> {
    let mut r = Reader::new(p);
    let (x, z) = (r.varint()?, r.varint()?);
    let (sky_mask, block_mask) = (r.varint()?, r.varint()?);
    let (empty_sky, empty_block) = (r.varint()?, r.varint()?);
    let mut light = Light { sky: vec![None; 18], block: vec![None; 18] };
    for (mask, empty, into) in [(sky_mask, empty_sky, &mut light.sky), (block_mask, empty_block, &mut light.block)] {
        for (i, slot) in into.iter_mut().enumerate() {
            if mask & 1 << i != 0 {
                *slot = Some(r.byte_array()?.to_vec());
            } else if empty & 1 << i != 0 {
                *slot = Some(vec![0; LIGHT_BYTES]);
            }
        }
    }
    Ok(((x, z), light))
}

/// `values` packed end to end, as 1.13.2 packs them.
fn pack(values: impl ExactSizeIterator<Item = u32>, bits: u32) -> Vec<i64> {
    super::v1_15::pack_spanning(values, bits)
}

/// The values packed end to end in `longs`.
fn unpack(longs: &[i64], bits: u32, count: usize) -> Vec<u32> {
    let mask = (1u64 << bits) - 1;
    (0..count)
        .map(|i| {
            let at = i * bits as usize;
            let (word, offset) = (at / 64, (at % 64) as u32);
            let Some(&first) = longs.get(word) else { return 0 };
            let mut v = (first as u64) >> offset;
            if offset + bits > 64 {
                v |= (longs.get(word + 1).copied().unwrap_or(0) as u64) << (64 - offset);
            }
            (v & mask) as u32
        })
        .collect()
}

/// One section: its blocks in 1.13.2's numbers, then its light.
fn section(r: &mut Reader, w: &mut Writer, y: usize, light: Option<&Light>, sky: bool) -> Result<()> {
    r.i16()?; // blocks that are not air
    let bits = u32::from(r.u8()?);
    if bits == 0 || bits > 32 {
        return Err(err(format!("a section {bits} bits wide")));
    }
    if bits <= 8 {
        w.u8(bits as u8);
        let n = varint_copy(r, w)?;
        for _ in 0..n.max(0) {
            w.varint(block_state(r.varint()?));
        }
        w.long_array_raw(r.long_array_raw()?);
    } else {
        let states = unpack(&r.long_array()?, bits, BLOCKS_PER_SECTION);
        w.u8(OLD_DIRECT_BITS as u8);
        w.long_array(&pack(states.into_iter().map(|s| block_state(s as i32) as u32), OLD_DIRECT_BITS));
    }
    let take = |list: Option<&Vec<Option<Vec<u8>>>>, fill: u8| list.and_then(|l| l.get(y + 1)).cloned().flatten().filter(|b| b.len() == LIGHT_BYTES).unwrap_or_else(|| vec![fill; LIGHT_BYTES]);
    w.raw(&take(light.map(|l| &l.block), 0));
    if sky {
        w.raw(&take(light.map(|l| &l.sky), 0xff));
    }
    Ok(())
}

/// LEVEL_CHUNK with its light, without the height maps.
fn level_chunk(p: &[u8], light: Option<&Light>, sky: bool) -> Result<Vec<u8>> {
    let mut r = Reader::new(p);
    let mut w = Writer::with_capacity(p.len() + 16 * 4096);
    w.raw(r.bytes(8)?);
    let full = r.bool()?;
    w.bool(full);
    let mask = varint_copy(&mut r, &mut w)?;
    crate::proto::nbt::skip_named_optional(&mut r)?; // height maps
    let mut sr = Reader::new(r.byte_array()?);
    let mut sections = Writer::with_capacity(sr.len() + 16 * 4096);
    for y in 0..16 {
        if mask & 1 << y != 0 {
            section(&mut sr, &mut sections, y, light, sky)?;
        }
    }
    if full {
        // the biomes, one for each column, where only the bamboo jungle is new
        for _ in 0..256 {
            let biome = sr.i32()?;
            sections.i32(match biome {
                168 => 21,
                169 => 22,
                b => b,
            });
        }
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

/// BLOCK_ENTITY_DATA; `None` for the jigsaw and campfire, which 1.13.2 does not have.
fn block_entity_data(p: &[u8]) -> Option<Vec<u8>> {
    (!matches!(p.get(8), Some(12 | 13))).then(|| p.to_vec())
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

fn level_particles(p: &[u8]) -> Result<Vec<u8>> {
    let mut r = Reader::new(p);
    let mut w = Writer::with_capacity(p.len());
    let id = r.i32()?;
    w.i32(particle_id(id)).raw(r.bytes(1 + 12 + 12 + 4 + 4)?);
    particle_data(id, &mut r, &mut w)?;
    Ok(w.into_inner())
}

/// MAP_ITEM_DATA: 1.13.2 has no "locked".
fn map_item_data(p: &[u8]) -> Result<Vec<u8>> {
    let mut r = Reader::new(p);
    let mut w = Writer::with_capacity(p.len());
    varint_copy(&mut r, &mut w)?;
    w.raw(r.bytes(2)?); // scale, tracking position
    r.bool()?;
    w.raw(r.remaining());
    Ok(w.into_inner())
}

// ---------------------------------------------------------------------------------------------
// Entities

/// ADD_ENTITY → 1.13.2's object spawn: (id, 1.14 type, position, packet), or `None` for a
/// thing 1.13.2 cannot show.
fn add_entity(p: &[u8]) -> Result<Option<(i32, i32, (f64, f64, f64), Vec<u8>)>> {
    let mut r = Reader::new(p);
    let mut w = Writer::with_capacity(p.len());
    let id = varint_copy(&mut r, &mut w)?;
    w.raw(r.bytes(16)?);
    let ty = r.varint()?;
    let Some(object) = object_id(ty) else { return Ok(None) };
    w.u8(object as u8);
    let at = (r.f64()?, r.f64()?, r.f64()?);
    w.f64(at.0).f64(at.1).f64(at.2).raw(r.bytes(2)?);
    let data = r.i32()?;
    w.i32(match ty {
        FALLING_BLOCK => block_state(data),
        t if (MINECART..=MINECART + 6).contains(&t) => MINECART_KINDS[(t - MINECART) as usize],
        _ => data,
    });
    w.raw(r.remaining());
    Ok(Some((id, ty, at, w.into_inner())))
}

/// ADD_MOB and ADD_PLAYER: (id, 1.14 type, position, packet) with the mob's type in 1.13.2's
/// numbers and its data (if any) rewritten.
fn add_mob(p: &[u8], player: bool) -> Result<(i32, i32, (f64, f64, f64), Vec<u8>)> {
    let mut r = Reader::new(p);
    let mut w = Writer::with_capacity(p.len());
    let id = varint_copy(&mut r, &mut w)?;
    w.raw(r.bytes(16)?);
    let ty = if player { -1 } else { r.varint()? };
    if !player {
        w.varint(lookup(&d::ENTITIES, ty, 0));
    }
    let at = (r.f64()?, r.f64()?, r.f64()?);
    w.f64(at.0).f64(at.1).f64(at.2);
    w.raw(r.bytes(if player { 2 } else { 3 + 6 })?);
    let kind = if player { Kind::Living } else { kind_of(ty, true) };
    let mut extra = Vec::new();
    data_list(&mut r, &mut w, kind, id, &mut extra)?;
    Ok((id, ty, at, w.into_inner()))
}

/// One value of an entity's data with 1.13.2's numbers inside it.
/// A block position as 1.13.2 packs it (x, y, z from the top bit down; 1.14 packs x, z, y).
pub fn position_to_old(p: i64) -> i64 {
    let (x, y, z) = (p >> 38, p << 52 >> 52, p << 26 >> 38);
    (x & 0x3ff_ffff) << 38 | (y & 0xfff) << 26 | (z & 0x3ff_ffff)
}

/// A 1.13.2 block position as 1.14 packs it.
pub fn position_to_new(p: i64) -> i64 {
    let (x, y, z) = (p >> 38, p << 26 >> 52, p << 38 >> 38);
    (x & 0x3ff_ffff) << 38 | (z & 0x3ff_ffff) << 12 | (y & 0xfff)
}

/// Repacks the position `at` bytes into a packet (after `varints` varints there).
fn repack_position(payload: &mut [u8], varints: usize, at: usize, f: fn(i64) -> i64) -> Result<()> {
    let mut r = Reader::new(payload);
    for _ in 0..varints {
        r.varint()?;
    }
    let start = r.position() + at;
    let bytes: [u8; 8] = payload.get(start..start + 8).and_then(|b| b.try_into().ok()).ok_or_else(|| err("no position"))?;
    payload[start..start + 8].copy_from_slice(&f(i64::from_be_bytes(bytes)).to_be_bytes());
    Ok(())
}

fn data_value(ty: i32, minecart_block: bool, r: &mut Reader, w: &mut Writer) -> Result<()> {
    match ty {
        0 | 7 => {
            w.raw(r.bytes(1)?);
        }
        1 => {
            let v = r.varint()?;
            w.varint(if minecart_block { block_state(v) } else { v });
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
            w.i64(position_to_old(r.i64()?));
        }
        10 => {
            let present = r.bool()?;
            w.bool(present);
            if present {
                w.i64(position_to_old(r.i64()?));
            }
        }
        11 | 17 | 18 => {
            varint_copy(r, w)?;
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
        14 => nbt_copy(r, w)?,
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

/// Where a 1.14 value of an entity of this kind goes in 1.13.2: its index, and the value
/// rewritten if it must be (a new type or meaning). `None` to leave it out.
fn place(kind: Kind, index: u8, ty: i32, value: &[u8]) -> Option<(u8, i32, Vec<u8>)> {
    let same = |i: u8| Some((i, ty, value.to_vec()));
    let int = |i: u8, v: i32| {
        let mut w = Writer::new();
        w.varint(v);
        Some((i, 1, w.into_inner()))
    };
    let first_varint = |n: usize| -> Option<i32> {
        let mut r = Reader::new(value);
        let mut v = 0;
        for _ in 0..n {
            v = r.varint().ok()?;
        }
        Some(v)
    };
    match index {
        0..=5 => return same(index),
        6 => return None, // pose
        _ => {}
    }
    if !alive(kind) {
        return match (kind, index) {
            (Kind::Arrow, 9) => None, // pierce level
            (Kind::Arrow, i) if i > 9 => same(i - 2),
            (Kind::Thrown, 7) => None,
            (Kind::Firework, 8) => {
                // the entity it carries, as its id (1.14 counts from one, none being zero)
                let v = first_varint(1)?;
                int(7, if v > 0 { v - 1 } else { 0 })
            }
            (Kind::Firework, 9) => None,
            (_, i) => same(i - 1),
        };
    }
    match index {
        7..=11 => return same(index - 1),
        12 => return None, // where it sleeps: shown with "use bed"
        _ => {}
    }
    match (kind, index) {
        (Kind::StandIn(from), i) if i >= from => None,
        (Kind::Mooshroom | Kind::Ocelot, 15) => None,
        (Kind::Cat, 15) => same(13),
        (Kind::Cat, 16) => same(14),
        (Kind::Cat, 17) => int(15, ocelot_variant(first_varint(1)?)),
        (Kind::Cat, i) if i >= 18 => None,
        (Kind::Caster | Kind::Vindicator | Kind::Witch, 14) => None,
        (Kind::Caster, 15) => same(13),
        (Kind::Witch, 15) => same(12),
        (Kind::Villager, 15) => None,
        (Kind::Villager, 16) => int(13, PROFESSIONS.get(first_varint(2)? as usize).copied().unwrap_or(0)),
        (Kind::ZombieVillager, 18) => int(17, PROFESSIONS.get(first_varint(2)? as usize).copied().unwrap_or(0)),
        (Kind::Zombie | Kind::ZombieVillager, 15) => same(13),
        (Kind::Zombie | Kind::ZombieVillager, 16) => same(15),
        (Kind::ZombieVillager, 17) => same(16),
        (_, i) => same(i - 2),
    }
}

/// A list of entity values, ended by 0xff, rewritten for 1.13.2. `extra` gets the packets
/// some values become (a sleeping player's "use bed").
fn data_list(r: &mut Reader, w: &mut Writer, kind: Kind, entity: i32, extra: &mut Vec<Packet>) -> Result<()> {
    loop {
        let index = r.u8()?;
        if index == 0xff {
            w.u8(0xff);
            return Ok(());
        }
        let ty = r.varint()?;
        let mut value = Writer::new();
        data_value(ty, kind == Kind::Minecart && index == 10, r, &mut value)?;
        if alive(kind) && index == 12 && ty == 10 {
            // in bed (a position) or not
            let mut v = Reader::new(&value.buf);
            if v.bool()? {
                let mut bed = Writer::new();
                bed.varint(entity).raw(v.bytes(8)?);
                extra.push(Packet::new(OLD_USE_BED, bed.into_inner()));
            } else {
                let mut wake = Writer::new();
                wake.varint(entity).u8(2);
                extra.push(Packet::new(OLD_ANIMATE, wake.into_inner()));
            }
        }
        if let Some((index, ty, value)) = place(kind, index, ty, &value.buf) {
            w.u8(index).varint(ty).raw(&value);
        }
        // a zombie raises its arms when it is aggressive (a mob flag in 1.14)
        if matches!(kind, Kind::Zombie | Kind::ZombieVillager) && index == 13 && ty == 0 {
            w.u8(14).varint(7).bool(value.buf.first().is_some_and(|f| f & 4 != 0));
        }
    }
}

fn entity_data(p: &[u8], kind: Kind, out: &mut Vec<Packet>) -> Result<Vec<u8>> {
    let mut r = Reader::new(p);
    let mut w = Writer::with_capacity(p.len());
    let entity = varint_copy(&mut r, &mut w)?;
    data_list(&mut r, &mut w, kind, entity, out)?;
    Ok(w.into_inner())
}

// ---------------------------------------------------------------------------------------------
// Screens and lists

/// 1.13.2's name and slot count for each 1.14 menu, in their order; `None` for one it has
/// nothing for.
const SCREENS: [Option<(&str, u8)>; 23] = [
    Some(("minecraft:chest", 9)),
    Some(("minecraft:chest", 18)),
    Some(("minecraft:chest", 27)),
    Some(("minecraft:chest", 36)),
    Some(("minecraft:chest", 45)),
    Some(("minecraft:chest", 54)),
    Some(("minecraft:dispenser", 9)),
    Some(("minecraft:anvil", 0)),
    Some(("minecraft:beacon", 1)),
    Some(("minecraft:furnace", 3)), // blast furnace
    Some(("minecraft:brewing_stand", 5)),
    Some(("minecraft:crafting_table", 0)),
    Some(("minecraft:enchanting_table", 0)),
    Some(("minecraft:furnace", 3)),
    Some(("minecraft:furnace", 3)), // grindstone: two in, one out
    Some(("minecraft:hopper", 5)),
    None, // lectern
    None, // loom
    Some(("minecraft:villager", 3)),
    Some(("minecraft:shulker_box", 27)),
    Some(("minecraft:furnace", 3)), // smoker
    Some(("minecraft:furnace", 3)), // cartography table: two in, one out
    None, // stonecutter
];

/// OPEN_SCREEN → 1.13.2's, or `None` for a screen it cannot show.
fn open_screen(p: &[u8]) -> Result<Option<Vec<u8>>> {
    let mut r = Reader::new(p);
    let window = r.varint()?;
    let menu = r.varint()?;
    let Some(Some((name, slots))) = SCREENS.get(menu as usize) else { return Ok(None) };
    let mut w = Writer::with_capacity(p.len() + 24);
    w.u8(window as u8).string(name);
    string_copy(&mut r, &mut w)?;
    w.u8(*slots);
    Ok(Some(w.into_inner()))
}

/// HORSE_SCREEN_OPEN → 1.13.2's window for a horse.
fn horse_screen(p: &[u8]) -> Result<Vec<u8>> {
    let mut r = Reader::new(p);
    let window = r.u8()?;
    let slots = r.varint()?;
    let entity = r.i32()?;
    let mut w = Writer::with_capacity(48);
    w.u8(window).string("EntityHorse").string(r#"{"translate":"entity.minecraft.horse"}"#).u8(slots.clamp(0, 255) as u8).i32(entity);
    Ok(w.into_inner())
}

/// MERCHANT_OFFERS → 1.13.2's trade list, on its plugin channel.
fn trader_list(p: &[u8]) -> Result<Vec<u8>> {
    let mut r = Reader::new(p);
    let window = r.varint()?;
    let mut data = Writer::with_capacity(p.len());
    data.i32(window);
    let n = r.u8()?;
    data.u8(n);
    for _ in 0..n {
        item(&mut r, &mut data)?;
        item(&mut r, &mut data)?;
        let third = r.bool()?;
        data.bool(third);
        if third {
            item(&mut r, &mut data)?;
        }
        data.bool(r.bool()?); // sold out
        data.raw(r.bytes(8)?); // uses, most uses
        r.bytes(4 + 4 + 4)?; // experience, special price, multiplier
    }
    let mut w = Writer::with_capacity(data.buf.len() + 24);
    w.string("minecraft:trader_list").raw(&data.buf);
    Ok(w.into_inner())
}

/// OPEN_BOOK → 1.13.2's plugin message for it.
fn open_book(p: &[u8]) -> Vec<u8> {
    let mut w = Writer::with_capacity(24);
    w.string("minecraft:book_open").raw(p);
    w.into_inner()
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

/// 1.13.2's number for a sound; `None` for one of the few it has nothing like.
fn sound_id(id: i32) -> Option<i32> {
    let old = lookup(&d::SOUNDS, id, -1);
    (old > 0 || d::NEW_SOUND_NAMES.get(id as usize).is_some_and(|n| d::OLD_SOUND_NAMES.first() == Some(n))).then_some(old)
}

fn sound(p: &[u8]) -> Result<Option<Vec<u8>>> {
    let mut r = Reader::new(p);
    let Some(id) = sound_id(r.varint()?) else { return Ok(None) };
    let mut w = Writer::with_capacity(p.len());
    w.varint(id).raw(r.remaining());
    Ok(Some(w.into_inner()))
}

/// SOUND_ENTITY → a sound where the entity is (an eighth of a block, as 1.13.2 places them).
fn sound_entity(p: &[u8], at: (f64, f64, f64)) -> Result<Option<Vec<u8>>> {
    let mut r = Reader::new(p);
    let Some(id) = sound_id(r.varint()?) else { return Ok(None) };
    let source = r.varint()?;
    r.varint()?;
    let mut w = Writer::with_capacity(p.len() + 12);
    w.varint(id).varint(source).i32((at.0 * 8.0) as i32).i32((at.1 * 8.0) as i32).i32((at.2 * 8.0) as i32).raw(r.remaining());
    Ok(Some(w.into_inner()))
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
            // the plain statistics: 1.14's eleven new ones are at the end
            _ => (id < 58).then_some(id),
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

/// UPDATE_TAGS: 1.13.2 has the blocks, items and fluids, not the entities.
fn update_tags(p: &[u8]) -> Result<Vec<u8>> {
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

fn ingredient(r: &mut Reader, w: &mut Writer) -> Result<()> {
    let n = varint_copy(r, w)?;
    for _ in 0..n.max(0) {
        item(r, w)?;
    }
    Ok(())
}

/// The kinds of recipe 1.13.2 knows (the special ones by their own names).
const OLD_RECIPE_KINDS: [&str; 16] = [
    "crafting_shaped",
    "crafting_shapeless",
    "crafting_special_armordye",
    "crafting_special_bookcloning",
    "crafting_special_mapcloning",
    "crafting_special_mapextending",
    "crafting_special_firework_rocket",
    "crafting_special_firework_star",
    "crafting_special_firework_star_fade",
    "crafting_special_repairitem",
    "crafting_special_tippedarrow",
    "crafting_special_bannerduplicate",
    "crafting_special_banneraddpattern",
    "crafting_special_shielddecoration",
    "crafting_special_shulkerboxcoloring",
    "smelting",
];

/// UPDATE_RECIPES: the id first and the kind bare; what 1.13.2 cannot make is left out.
fn update_recipes(p: &[u8]) -> Result<Vec<u8>> {
    let mut r = Reader::new(p);
    let n = r.varint()?;
    let mut body = Writer::with_capacity(p.len());
    let mut kept = 0;
    for _ in 0..n.max(0) {
        let kind = r.string()?.trim_start_matches("minecraft:");
        let id = r.string()?;
        let mut w = Writer::new();
        w.string(id).string(kind);
        let known = OLD_RECIPE_KINDS.contains(&kind);
        match kind {
            "crafting_shapeless" => {
                string_copy(&mut r, &mut w)?;
                let n = varint_copy(&mut r, &mut w)?;
                for _ in 0..n.max(0) {
                    ingredient(&mut r, &mut w)?;
                }
                item(&mut r, &mut w)?;
            }
            "crafting_shaped" => {
                let width = varint_copy(&mut r, &mut w)?;
                let height = varint_copy(&mut r, &mut w)?;
                string_copy(&mut r, &mut w)?;
                for _ in 0..width.max(0).saturating_mul(height.max(0)) {
                    ingredient(&mut r, &mut w)?;
                }
                item(&mut r, &mut w)?;
            }
            "smelting" | "blasting" | "smoking" | "campfire_cooking" => {
                string_copy(&mut r, &mut w)?;
                ingredient(&mut r, &mut w)?;
                item(&mut r, &mut w)?;
                w.raw(r.bytes(4)?);
                varint_copy(&mut r, &mut w)?;
            }
            "stonecutting" => {
                string_copy(&mut r, &mut w)?;
                ingredient(&mut r, &mut w)?;
                item(&mut r, &mut w)?;
            }
            _ => {}
        }
        if known {
            body.raw(&w.buf);
            kept += 1;
        }
    }
    let mut w = Writer::with_capacity(body.buf.len() + 5);
    w.varint(kept).raw(&body.buf);
    Ok(w.into_inner())
}

fn number_range(r: &mut Reader, w: &mut Writer, size: usize) -> Result<()> {
    let present = r.u8()?;
    w.u8(present);
    w.raw(r.bytes(size * usize::from(present & 1) + size * usize::from((present >> 1) & 1))?);
    Ok(())
}

/// COMMANDS: 1.13.2 has one "nbt" for 1.14's two, and no time (typed as a word).
fn commands(p: &[u8]) -> Result<Vec<u8>> {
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
            match parser.trim_start_matches("minecraft:") {
                "nbt_compound_tag" | "nbt_tag" => {
                    w.string("minecraft:nbt");
                }
                "time" => {
                    w.string("brigadier:string").varint(0);
                }
                name => {
                    w.string(parser);
                    match name {
                        "brigadier:float" | "brigadier:integer" => number_range(&mut r, &mut w, 4)?,
                        "brigadier:double" => number_range(&mut r, &mut w, 8)?,
                        "brigadier:long" => {
                            // 1.13.2 has no whole numbers this long: typed as a word
                            number_range(&mut r, &mut Writer::new(), 8)?;
                            w.buf.truncate(w.buf.len() - (1 + parser.len()));
                            w.string("brigadier:string").varint(0);
                        }
                        "brigadier:string" => {
                            varint_copy(&mut r, &mut w)?;
                        }
                        "entity" | "score_holder" => {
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

// ---------------------------------------------------------------------------------------------
// From the client

fn item_first(p: &[u8], skip: usize) -> Result<Vec<u8>> {
    let mut r = Reader::new(p);
    let mut w = Writer::with_capacity(p.len());
    w.raw(r.bytes(skip)?);
    item_with_lore(&mut r, &mut w, item_id_to_server, super::v1_12::text_from_legacy)?;
    w.raw(r.remaining());
    Ok(w.into_inner())
}

fn container_click(p: &[u8]) -> Result<Vec<u8>> {
    let mut r = Reader::new(p);
    let mut w = Writer::with_capacity(p.len());
    w.raw(r.bytes(1 + 2 + 1 + 2)?);
    varint_copy(&mut r, &mut w)?;
    item_with_lore(&mut r, &mut w, item_id_to_server, super::v1_12::text_from_legacy)?;
    Ok(w.into_inner())
}

/// USE_ITEM_ON: 1.13.2's position, face, hand and where on the block → 1.14's hand first,
/// and "inside the block" (no).
fn use_item_on(p: &[u8]) -> Result<Vec<u8>> {
    let mut r = Reader::new(p);
    let position = r.i64()?;
    let face = r.varint()?;
    let hand = r.varint()?;
    let mut w = Writer::with_capacity(p.len() + 2);
    w.varint(hand).i64(position).varint(face).raw(r.bytes(12)?).bool(false);
    Ok(w.into_inner())
}

/// 1.14 → 1.13.2.
pub struct V1_14To1_13_2 {
    kinds: HashMap<i32, Kind>,
    /// Where each entity is, for sounds that come from one.
    places: HashMap<i32, (f64, f64, f64)>,
    /// The light of the chunk about to arrive.
    light: Option<((i32, i32), Light)>,
    /// Whether the world has a sky (whose light goes in its chunks).
    sky: bool,
    difficulty: u8,
}

impl Default for V1_14To1_13_2 {
    fn default() -> Self {
        Self { kinds: HashMap::new(), places: HashMap::new(), light: None, sky: true, difficulty: 2 }
    }
}

impl V1_14To1_13_2 {
    pub fn new() -> Self {
        Self::default()
    }

    fn moved(&mut self, p: &[u8], absolute: bool) {
        let mut r = Reader::new(p);
        let Ok(id) = r.varint() else { return };
        if absolute {
            if let (Ok(x), Ok(y), Ok(z)) = (r.f64(), r.f64(), r.f64()) {
                self.places.insert(id, (x, y, z));
            }
        } else if let (Ok(dx), Ok(dy), Ok(dz), Some(at)) = (r.i16(), r.i16(), r.i16(), self.places.get_mut(&id)) {
            at.0 += f64::from(dx) / 4096.0;
            at.1 += f64::from(dy) / 4096.0;
            at.2 += f64::from(dz) / 4096.0;
        }
    }

    fn play_clientbound(&mut self, pkt: &mut Packet, out: &mut Vec<Packet>) -> TResult {
        let pid = pkt.id;
        let e = |e: DecodeError| format!("clientbound 0x{pid:02x}: {e}");
        let id = *CLIENTBOUND.get(pkt.id as usize).ok_or_else(|| format!("clientbound packet 0x{:02x} 1.14 does not have", pkt.id))?;
        // block positions are packed another way in 1.13.2
        let at = match pkt.id {
            ADD_PAINTING => Some((2, 16)),
            BLOCK_DESTRUCTION => Some((1, 0)),
            BLOCK_ENTITY_DATA | BLOCK_EVENT | BLOCK_UPDATE | OPEN_SIGN_EDITOR | SET_SPAWN_POSITION => Some((0, 0)),
            LEVEL_EVENT => Some((0, 4)),
            _ => None,
        };
        if let Some((varints, offset)) = at {
            if pkt.id == ADD_PAINTING {
                // id, uuid, then the painting's kind (a varint) before the position
                let mut r = Reader::new(&pkt.payload);
                r.varint().map_err(e)?;
                r.bytes(16).map_err(e)?;
                r.varint().map_err(e)?;
                let start = r.position();
                repack_position(&mut pkt.payload[start..], 0, 0, position_to_old).map_err(e)?;
            } else {
                repack_position(&mut pkt.payload, varints, offset, position_to_old).map_err(e)?;
            }
        }
        let p = &pkt.payload[..];
        let payload = match pkt.id {
            LIGHT_UPDATE => {
                self.light = Some(light_update(p).map_err(e)?);
                return Ok(());
            }
            LEVEL_CHUNK => {
                let at = {
                    let mut r = Reader::new(p);
                    (r.i32().map_err(e)?, r.i32().map_err(e)?)
                };
                let light = self.light.take().filter(|(c, _)| *c == at).map(|(_, l)| l);
                level_chunk(p, light.as_ref(), self.sky).map_err(e)?
            }
            SET_CHUNK_CACHE_CENTER | SET_CHUNK_CACHE_RADIUS => return Ok(()),
            CHUNK_BLOCKS_UPDATE => chunk_blocks_update(p).map_err(e)?,
            BLOCK_UPDATE => block_update(p).map_err(e)?,
            BLOCK_EVENT => block_event(p).map_err(e)?,
            BLOCK_ENTITY_DATA => match block_entity_data(p) {
                Some(payload) => payload,
                None => return Ok(()),
            },
            LEVEL_EVENT => level_event(p).map_err(e)?,
            LEVEL_PARTICLES => level_particles(p).map_err(e)?,
            MAP_ITEM_DATA => map_item_data(p).map_err(e)?,
            CHANGE_DIFFICULTY => {
                self.difficulty = p.first().copied().unwrap_or(2);
                vec![self.difficulty]
            }
            LOGIN => {
                let (payload, me, dimension) = login(p, self.difficulty).map_err(e)?;
                self.kinds.clear();
                self.places.clear();
                self.kinds.insert(me, Kind::Living);
                self.sky = dimension == 0;
                payload
            }
            RESPAWN => {
                let (payload, dimension) = respawn(p, self.difficulty).map_err(e)?;
                self.kinds.retain(|_, k| *k == Kind::Living);
                self.places.clear();
                self.sky = dimension == 0;
                payload
            }
            ADD_ENTITY => match add_entity(p).map_err(e)? {
                Some((entity, ty, at, payload)) => {
                    self.kinds.insert(entity, kind_of(ty, false));
                    self.places.insert(entity, at);
                    payload
                }
                None => return Ok(()),
            },
            ADD_MOB | ADD_PLAYER => {
                let (entity, ty, at, payload) = add_mob(p, pkt.id == ADD_PLAYER).map_err(e)?;
                self.kinds.insert(entity, if pkt.id == ADD_PLAYER { Kind::Living } else { kind_of(ty, true) });
                self.places.insert(entity, at);
                payload
            }
            MOVE_ENTITY_POS | MOVE_ENTITY_POS_ROT => {
                self.moved(p, false);
                std::mem::take(&mut pkt.payload)
            }
            TELEPORT_ENTITY => {
                self.moved(p, true);
                std::mem::take(&mut pkt.payload)
            }
            REMOVE_ENTITIES => {
                let mut r = Reader::new(p);
                for entity in r.list(|r| r.varint()).map_err(e)? {
                    self.kinds.remove(&entity);
                    self.places.remove(&entity);
                }
                std::mem::take(&mut pkt.payload)
            }
            SET_ENTITY_DATA => {
                let entity = Reader::new(p).varint().map_err(e)?;
                let kind = self.kinds.get(&entity).copied().unwrap_or(Kind::Thing);
                let mut extra = Vec::new();
                let payload = entity_data(p, kind, &mut extra).map_err(e)?;
                out.push(Packet::new(id, payload));
                out.append(&mut extra);
                return Ok(());
            }
            SET_EQUIPPED_ITEM => set_equipped_item(p).map_err(e)?,
            CONTAINER_SET_CONTENT => container_set_content(p).map_err(e)?,
            CONTAINER_SET_SLOT => container_set_slot(p).map_err(e)?,
            COOLDOWN => cooldown(p).map_err(e)?,
            UPDATE_ADVANCEMENTS => update_advancements(p, item_id).map_err(e)?,
            UPDATE_RECIPES => super::memo::cached(11413, p, || update_recipes(p)).map_err(e)?,
            UPDATE_TAGS => update_tags(p).map_err(e)?,
            AWARD_STATS => award_stats(p).map_err(e)?,
            COMMANDS => commands(p).map_err(e)?,
            SOUND => match sound(p).map_err(e)? {
                Some(payload) => payload,
                None => return Ok(()),
            },
            SOUND_ENTITY => {
                let entity = {
                    let mut r = Reader::new(p);
                    r.varint().map_err(e)?;
                    r.varint().map_err(e)?;
                    r.varint().map_err(e)?
                };
                let Some(at) = self.places.get(&entity).copied() else { return Ok(()) };
                if let Some(payload) = sound_entity(p, at).map_err(e)? {
                    out.push(Packet::new(OLD_SOUND, payload));
                }
                return Ok(());
            }
            OPEN_SCREEN => match open_screen(p).map_err(e)? {
                Some(payload) => {
                    out.push(Packet::new(OLD_OPEN_WINDOW, payload));
                    return Ok(());
                }
                None => return Ok(()),
            },
            HORSE_SCREEN_OPEN => {
                out.push(Packet::new(OLD_OPEN_WINDOW, horse_screen(p).map_err(e)?));
                return Ok(());
            }
            MERCHANT_OFFERS => {
                out.push(Packet::new(OLD_CUSTOM_PAYLOAD, trader_list(p).map_err(e)?));
                return Ok(());
            }
            OPEN_BOOK => {
                out.push(Packet::new(OLD_CUSTOM_PAYLOAD, open_book(p)));
                return Ok(());
            }
            _ => std::mem::take(&mut pkt.payload),
        };
        if id < 0 {
            return Ok(());
        }
        out.push(Packet::new(id, payload));
        Ok(())
    }

    fn play_serverbound(&mut self, pkt: &mut Packet, out: &mut Vec<Packet>) -> TResult {
        let pid = pkt.id;
        let e = |e: DecodeError| format!("serverbound 0x{pid:02x}: {e}");
        let id = *SERVERBOUND.get(pkt.id as usize).ok_or_else(|| format!("serverbound packet 0x{:02x} 1.13.2 does not have", pkt.id))?;
        // positions the other way round from clientbound
        match pkt.id {
            OLD_QUERY_BLOCK_NBT | OLD_PLAYER_DIGGING => repack_position(&mut pkt.payload, 1, 0, position_to_new).map_err(e)?,
            OLD_UPDATE_COMMAND_BLOCK | OLD_UPDATE_STRUCTURE_BLOCK | OLD_UPDATE_SIGN | OLD_USE_ITEM_ON => {
                repack_position(&mut pkt.payload, 0, 0, position_to_new).map_err(e)?
            }
            _ => {}
        }
        let p = &pkt.payload[..];
        let payload = match pkt.id {
            OLD_USE_ITEM_ON => use_item_on(p).map_err(e)?,
            OLD_CONTAINER_CLICK => container_click(p).map_err(e)?,
            OLD_EDIT_BOOK => item_first(p, 0).map_err(e)?,
            OLD_SET_CREATIVE_MODE_SLOT => item_first(p, 2).map_err(e)?,
            _ => std::mem::take(&mut pkt.payload),
        };
        out.push(Packet::new(id, payload));
        Ok(())
    }
}

impl Translator for V1_14To1_13_2 {
    fn from(&self) -> Version {
        Version { protocol: 477 }
    }
    fn to(&self) -> Version {
        Version { protocol: 404 }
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

pub mod minor;

#[cfg(test)]
mod tests;
