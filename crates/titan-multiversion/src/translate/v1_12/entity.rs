//! Entities between 1.13 and 1.12.2.
//!
//! 1.12.2 numbers creatures in its own old list (a zombie is 54) and its entity data has one
//! kind of value fewer: a name is plain text, where 1.13 has an optional text component, and
//! there is no particle value, so an area effect cloud keeps its particle in three numbers.
//! Zombies gained a "drowning" value in 1.13, which moved a zombie villager's data along; boats
//! gained their bubble values. The sea creatures, turtles and phantoms are new in 1.13 and are
//! shown as the nearest 1.12.2 has: fish and dolphins as squid, a drowned as a zombie, a turtle
//! as an ocelot and a phantom as a parrot; a trident flies as an arrow.

use super::super::data_1_12 as d;
use super::items::{item_down, legacy_text};
use super::world::block_state_id;
use super::super::v1_17_1::{nbt_copy, string_copy, varint_copy};
use crate::proto::buf::{DecodeError, Reader, Result, Writer};

// 1.13's entity types this step treats on their own.
const DOLPHIN: i32 = 12;
const COD: i32 = 8;
const DROWNED: i32 = 14;
const HUSK: i32 = 30;
const PUFFERFISH: i32 = 52;
const ZOMBIE_PIGMAN: i32 = 53;
const SALMON: i32 = 57;
const TROPICAL_FISH: i32 = 72;
const TURTLE: i32 = 73;
const ZOMBIE: i32 = 87;
const ZOMBIE_VILLAGER: i32 = 89;
const PHANTOM: i32 = 90;

// Objects (1.13 and 1.12.2 share the list).
pub const OBJECT_BOAT: u8 = 1;
pub const OBJECT_CLOUD: u8 = 3;
pub const OBJECT_MINECART: u8 = 10;
pub const OBJECT_ARROW: u8 = 60;
pub const OBJECT_FALLING_BLOCK: u8 = 70;
pub const OBJECT_ITEM_FRAME: u8 = 71;
pub const OBJECT_TRIDENT: u8 = 94;

// Particles that carry data, by 1.13's numbers.
pub const PARTICLE_BLOCK: i32 = 3;
pub const PARTICLE_DUST: i32 = 11;
pub const PARTICLE_FALLING_DUST: i32 = 20;
pub const PARTICLE_ITEM: i32 = 27;

/// What the data of an entity needs done to it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Plain,
    /// A zombie, husk, zombie pigman or drowned: no "drowning" (15).
    Zombie,
    /// Drowning (15) gone, the rest one place back.
    ZombieVillager,
    /// Shown as something else: values from this index on are its own.
    StandIn(u8),
    Boat,
    Cloud,
    Minecart,
    /// A trident as an arrow: no loyalty (7).
    Trident,
}

pub fn mob_kind(ty: i32) -> Kind {
    match ty {
        ZOMBIE | HUSK | ZOMBIE_PIGMAN | DROWNED => Kind::Zombie,
        ZOMBIE_VILLAGER => Kind::ZombieVillager,
        COD | SALMON | PUFFERFISH | TROPICAL_FISH | DOLPHIN | PHANTOM => Kind::StandIn(12),
        TURTLE => Kind::StandIn(13),
        _ => Kind::Plain,
    }
}

pub fn object_kind(ty: u8) -> Kind {
    match ty {
        OBJECT_BOAT => Kind::Boat,
        OBJECT_CLOUD => Kind::Cloud,
        OBJECT_MINECART => Kind::Minecart,
        OBJECT_TRIDENT => Kind::Trident,
        _ => Kind::Plain,
    }
}

pub fn mob_type(ty: i32) -> i32 {
    usize::try_from(ty).ok().and_then(|i| d::ENTITIES.get(i)).map_or(54, |v| i32::from(*v))
}

pub fn particle_id(id: i32) -> i32 {
    usize::try_from(id).ok().and_then(|i| d::PARTICLES.get(i)).map_or(0, |v| i32::from(*v))
}

fn err(msg: String) -> DecodeError {
    DecodeError::Other(msg)
}

/// A particle's data as 1.12.2's numbers (at most two).
pub fn particle_args(id: i32, r: &mut Reader) -> Result<(Vec<i32>, Option<[f32; 3]>)> {
    Ok(match id {
        PARTICLE_BLOCK | PARTICLE_FALLING_DUST => (vec![block_state_id(r.varint()?)], None),
        PARTICLE_DUST => {
            let colour = [r.f32()?, r.f32()?, r.f32()?];
            r.f32()?; // its size: 1.12.2's is fixed
            (Vec::new(), Some(colour))
        }
        PARTICLE_ITEM => {
            let mut w = Writer::new();
            item_down(r, &mut w)?;
            let mut item = Reader::new(&w.buf);
            let id = i32::from(item.i16()?);
            if id < 0 {
                (vec![0, 0], None)
            } else {
                item.i8()?;
                (vec![id, i32::from(item.i16()?)], None)
            }
        }
        _ => (Vec::new(), None),
    })
}

/// A list of entity values, ended by 0xff.
pub fn data_list(r: &mut Reader, w: &mut Writer, kind: Kind) -> Result<()> {
    loop {
        let index = r.u8()?;
        if index == 0xff {
            w.u8(0xff);
            return Ok(());
        }
        let ty = r.varint()?;
        let mut v = Writer::new();
        let old_ty = match ty {
            0 => {
                v.raw(r.bytes(1)?);
                0
            }
            1 => {
                let n = r.varint()?;
                v.varint(if index == 9 && kind == Kind::Minecart { block_state_id(n) } else { n });
                1
            }
            2 => {
                v.raw(r.bytes(4)?);
                2
            }
            3 | 4 => {
                string_copy(r, &mut v)?;
                ty
            }
            5 => {
                // a name: plain text in 1.12.2
                let text = if r.bool()? { legacy_text(r.string()?) } else { String::new() };
                if index != 2 {
                    continue;
                }
                v.string(&text);
                3
            }
            6 => {
                item_down(r, &mut v)?;
                5
            }
            7 => {
                v.raw(r.bytes(1)?);
                6
            }
            8 => {
                v.raw(r.bytes(12)?);
                7
            }
            9 => {
                v.raw(r.bytes(8)?);
                8
            }
            10 => {
                let present = r.bool()?;
                v.bool(present);
                if present {
                    v.raw(r.bytes(8)?);
                }
                9
            }
            11 => {
                varint_copy(r, &mut v)?;
                10
            }
            12 => {
                let present = r.bool()?;
                v.bool(present);
                if present {
                    v.raw(r.bytes(16)?);
                }
                11
            }
            13 => {
                let state = r.varint()?;
                v.varint(if state == 0 { 0 } else { block_state_id(state) });
                12
            }
            14 => {
                nbt_copy(r, &mut v)?;
                13
            }
            15 => {
                // an area effect cloud's particle: its number and up to two more
                let id = r.varint()?;
                let (args, _) = particle_args(id, r)?;
                if kind == Kind::Cloud && index == 9 {
                    w.u8(9).varint(1).varint(particle_id(id));
                    w.u8(10).varint(1).varint(args.first().copied().unwrap_or(0));
                    w.u8(11).varint(1).varint(args.get(1).copied().unwrap_or(0));
                }
                continue;
            }
            other => return Err(err(format!("entity value of type {other}"))),
        };
        let index = match (kind, index) {
            (Kind::Zombie, 15) | (Kind::ZombieVillager, 15) | (Kind::Trident, 7) => continue,
            (Kind::ZombieVillager, i) if i > 15 => i - 1,
            (Kind::StandIn(keep), i) if i >= keep => continue,
            (Kind::Boat, i) if i >= 10 => continue,
            (_, i) => i,
        };
        w.u8(index).varint(old_ty).raw(&v.buf);
    }
}

/// SPAWN_OBJECT: renumbers what the data of a falling block or an item frame holds, and sends a
/// trident as an arrow. Returns the entity and its object type.
pub fn spawn_object(p: &[u8]) -> Result<(i32, u8, Vec<u8>)> {
    let mut r = Reader::new(p);
    let mut w = Writer::with_capacity(p.len());
    let id = varint_copy(&mut r, &mut w)?;
    w.raw(r.bytes(16)?);
    let ty = r.u8()?;
    w.u8(if ty == OBJECT_TRIDENT { OBJECT_ARROW } else { ty }).raw(r.bytes(24 + 2)?);
    let data = r.i32()?;
    w.i32(match ty {
        OBJECT_FALLING_BLOCK => block_state_id(data),
        // 1.13 counts all six sides, 1.12.2 the four around (south, west, north, east)
        OBJECT_ITEM_FRAME => [0, 0, 2, 0, 1, 3].get(data as usize).copied().unwrap_or(0),
        _ => data,
    });
    w.raw(r.remaining());
    Ok((id, ty, w.into_inner()))
}

/// SPAWN_MOB: its type by 1.12.2's numbers. Returns the entity, its 1.13 type and the packet.
pub fn spawn_mob(p: &[u8]) -> Result<(i32, i32, Vec<u8>)> {
    let mut r = Reader::new(p);
    let mut w = Writer::with_capacity(p.len());
    let id = varint_copy(&mut r, &mut w)?;
    w.raw(r.bytes(16)?);
    let ty = r.varint()?;
    w.varint(mob_type(ty));
    w.raw(r.bytes(24 + 3 + 6)?);
    data_list(&mut r, &mut w, mob_kind(ty))?;
    Ok((id, ty, w.into_inner()))
}

pub fn spawn_player(p: &[u8]) -> Result<Vec<u8>> {
    let mut r = Reader::new(p);
    let mut w = Writer::with_capacity(p.len());
    varint_copy(&mut r, &mut w)?;
    w.raw(r.bytes(16 + 24 + 2)?);
    data_list(&mut r, &mut w, Kind::Plain)?;
    Ok(w.into_inner())
}

const PAINTINGS: [&str; 26] = [
    "Kebab", "Aztec", "Alban", "Aztec2", "Bomb", "Plant", "Wasteland", "Pool", "Courbet", "Sea", "Sunset", "Creebet", "Wanderer", "Graham", "Match", "Bust", "Stage", "Void", "SkullAndRoses", "Wither", "Fighters", "Pointer", "Pigscene", "BurningSkull", "Skeleton", "DonkeyKong",
];

/// SPAWN_PAINTING: the picture by name.
pub fn spawn_painting(p: &[u8]) -> Result<Vec<u8>> {
    let mut r = Reader::new(p);
    let mut w = Writer::with_capacity(p.len() + 8);
    varint_copy(&mut r, &mut w)?;
    w.raw(r.bytes(16)?);
    let motive = r.varint()?;
    w.string(PAINTINGS.get(motive as usize).copied().unwrap_or("Kebab"));
    w.raw(r.remaining());
    Ok(w.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_zombie_villagers_data_moves_back_and_its_name_is_plain_text() {
        let mut w = Writer::new();
        w.u8(2).varint(5).bool(true).string(r#"{"text":"Bob"}"#);
        w.u8(15).varint(7).bool(false);
        w.u8(16).varint(7).bool(true);
        w.u8(17).varint(1).varint(3);
        w.u8(0xff);
        let mut out = Writer::new();
        data_list(&mut Reader::new(&w.buf), &mut out, Kind::ZombieVillager).unwrap();
        let mut expected = Writer::new();
        expected.u8(2).varint(3).string("Bob");
        expected.u8(15).varint(6).bool(true);
        expected.u8(16).varint(1).varint(3);
        expected.u8(0xff);
        assert_eq!(out.buf, expected.buf);
    }

    #[test]
    fn creatures_are_numbered_the_old_way() {
        assert_eq!(mob_type(ZOMBIE), 54);
        assert_eq!(mob_type(ZOMBIE_VILLAGER), 27);
        assert_eq!(mob_type(DROWNED), 54);
        assert_eq!(mob_type(COD), 94);
    }
}
