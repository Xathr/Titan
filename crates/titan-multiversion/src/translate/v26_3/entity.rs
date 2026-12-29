//! Entities 26.4 → 26.3: spawning, entity data, movement, login and respawn.
//!
//! What 26.4 changed: two new entities (frostbite, shown as a zombie, and the ice ball, as a
//! snowball); zombies have one more value (how far a frostbite conversion is); a stepped
//! movement can say to start at once, and a position sync carries the head's turn.

use std::collections::HashMap;

use super::data_26_3 as d;
use super::items::Items;
use super::misc::Misc;
use crate::proto::buf::{DecodeError, Reader, Result, Writer};

fn err(msg: &str) -> DecodeError {
    DecodeError::Other(msg.to_string())
}

/// Entity data value types (the same in 26.3 and 26.4).
pub(super) mod ty {
    pub const BYTE: i32 = 0;
    pub const VARINT: i32 = 1;
    pub const VARLONG: i32 = 2;
    pub const FLOAT: i32 = 3;
    pub const STRING: i32 = 4;
    pub const COMPONENT: i32 = 5;
    pub const OPT_COMPONENT: i32 = 6;
    pub const ITEM: i32 = 7;
    pub const BOOL: i32 = 8;
    pub const ROTATIONS: i32 = 9;
    pub const POSITION: i32 = 10;
    pub const OPT_POSITION: i32 = 11;
    pub const DIRECTION: i32 = 12;
    pub const OPT_UUID: i32 = 13;
    pub const BLOCK_STATE: i32 = 14;
    pub const OPT_BLOCK_STATE: i32 = 15;
    pub const PARTICLE: i32 = 16;
    pub const PARTICLES: i32 = 17;
    pub const VILLAGER_DATA: i32 = 18;
    pub const OPT_VARINT: i32 = 19;
    pub const OPT_GLOBAL_POSITION: i32 = 33;
    pub const PAINTING_VARIANT: i32 = 34;
    pub const VECTOR3F: i32 = 39;
    pub const QUATERNION: i32 = 40;
    pub const RESOLVABLE_PROFILE: i32 = 41;
    pub const DYE_COLOR: i32 = 43;
}

/// Zombies, and the mobs built on them, whose values 26.4 numbers one further from 19 on.
const ZOMBIE_FAMILY: [&str; 6] = ["zombie", "husk", "drowned", "zombie_villager", "zombified_piglin", "frostbite"];
/// The value 26.4 put there.
const FROSTBITE_CONVERSION: u8 = 19;

#[derive(Default)]
pub struct Entities {
    /// entity id → 26.4 entity type id
    types: HashMap<i32, i32>,
}

impl Entities {
    pub fn clear(&mut self) {
        self.types.clear();
    }

    /// ADD_ENTITY: the type renumbered, a falling block's block too.
    pub fn add_entity(&mut self, items: &Items, payload: &[u8]) -> Result<Vec<u8>> {
        let mut r = Reader::new(payload);
        let mut w = Writer::with_capacity(payload.len());
        let entity_id = r.varint()?;
        w.varint(entity_id);
        w.uuid(r.uuid()?);
        let ty = r.varint()?;
        self.types.insert(entity_id, ty);
        w.varint(items.entity(ty));
        let position_at = w.buf.len();
        let position = r.bytes(24)?; // x y z
        w.raw(position);
        Self::copy_movement(&mut r, &mut w)?;
        w.raw(r.bytes(3)?); // pitch yaw head
        let data = r.varint()?;
        if d::NEW_ENTITY_NAMES.get(ty as usize).is_some_and(|n| *n == "painting")
            && let Some(anchor) = painting_anchor(position, data)
        {
            w.buf[position_at..position_at + 24].copy_from_slice(&anchor);
            items.note_repair(position, anchor.to_vec(), false);
        }
        let falling_block = d::NEW_ENTITY_NAMES.iter().position(|n| *n == "falling_block").map_or(-1, |p| p as i32);
        w.varint(if ty == falling_block { items.block_state(data) } else { data });
        w.raw(r.remaining());
        Ok(w.into_inner())
    }

    /// Low-precision vector (1.21.9+): one 0 byte for zero, else 2 + 4 bytes plus an optional
    /// varint scale tail when bit 2 of the first byte is set.
    pub fn copy_movement(r: &mut Reader, w: &mut Writer) -> Result<()> {
        let first = r.u8()?;
        w.u8(first);
        if first == 0 {
            return Ok(());
        }
        w.raw(r.bytes(5)?);
        if first & 0b100 != 0 {
            w.varint(r.varint()?);
        }
        Ok(())
    }

    pub fn remove_entities(&mut self, payload: &[u8]) -> Result<()> {
        let mut r = Reader::new(payload);
        for id in r.list(|r| r.varint())? {
            self.types.remove(&id);
        }
        Ok(())
    }

    fn is_zombie(&self, entity_id: i32) -> bool {
        let Some(ty) = self.types.get(&entity_id) else { return false };
        d::NEW_ENTITY_NAMES.get(*ty as usize).is_some_and(|n| ZOMBIE_FAMILY.contains(n))
    }

    /// SET_ENTITY_DATA: ids inside values renumbered; a zombie's frostbite value left out and
    /// the ones after it moved back.
    pub fn set_entity_data(&self, items: &Items, misc: &Misc, payload: &[u8]) -> Result<Vec<u8>> {
        let mut r = Reader::new(payload);
        let mut w = Writer::with_capacity(payload.len());
        let entity_id = r.varint()?;
        w.varint(entity_id);
        let zombie = self.is_zombie(entity_id);
        loop {
            let index = r.u8()?;
            if index == 0xff {
                w.u8(0xff);
                break;
            }
            let t = r.varint()?;
            let mut value = Writer::new();
            Self::entity_data_value(items, misc, t, &mut r, &mut value)?;
            if zombie && index == FROSTBITE_CONVERSION {
                continue;
            }
            w.u8(if zombie && index > FROSTBITE_CONVERSION { index - 1 } else { index });
            w.varint(t);
            w.raw(&value.buf);
        }
        Ok(w.into_inner())
    }

    fn entity_data_value(items: &Items, misc: &Misc, t: i32, r: &mut Reader, w: &mut Writer) -> Result<()> {
        match t {
            ty::BYTE => {
                w.u8(r.u8()?);
            }
            ty::VARINT | ty::DIRECTION | ty::OPT_VARINT | 20..=32 | 35..=38 | 42 | ty::DYE_COLOR => {
                w.varint(r.varint()?);
            }
            ty::VARLONG => {
                w.varlong(r.varlong()?);
            }
            ty::FLOAT => {
                w.raw(r.bytes(4)?);
            }
            ty::STRING => {
                w.string(r.string()?);
            }
            ty::COMPONENT => Items::copy_nbt(r, w)?,
            ty::OPT_COMPONENT => Items::copy_opt_nbt(r, w)?,
            ty::ITEM => items.item_stack(r, w)?,
            ty::BOOL => {
                w.bool(r.bool()?);
            }
            ty::ROTATIONS | ty::VECTOR3F => {
                w.raw(r.bytes(12)?);
            }
            ty::QUATERNION => {
                w.raw(r.bytes(16)?);
            }
            ty::POSITION => {
                w.i64(r.i64()?);
            }
            ty::OPT_POSITION => {
                if Items::copy_bool(r, w)? {
                    w.i64(r.i64()?);
                }
            }
            ty::OPT_UUID => {
                if Items::copy_bool(r, w)? {
                    w.uuid(r.uuid()?);
                }
            }
            ty::BLOCK_STATE => {
                w.varint(items.block_state(r.varint()?));
            }
            ty::OPT_BLOCK_STATE => {
                let v = r.varint()?;
                w.varint(if v == 0 { 0 } else { items.block_state(v) });
            }
            ty::PARTICLE => misc.particle(items, r, w)?,
            ty::PARTICLES => {
                let n = Items::copy_varint(r, w)?;
                for _ in 0..n.max(0) {
                    misc.particle(items, r, w)?;
                }
            }
            ty::VILLAGER_DATA => {
                for _ in 0..3 {
                    w.varint(r.varint()?);
                }
            }
            ty::OPT_GLOBAL_POSITION => {
                if Items::copy_bool(r, w)? {
                    w.string(r.string()?);
                    w.i64(r.i64()?);
                }
            }
            ty::PAINTING_VARIANT => {
                // a registry entry (its id plus one), or 0 and the painting written out
                if Items::copy_varint(r, w)? == 0 {
                    Items::copy_varint(r, w)?; // width
                    Items::copy_varint(r, w)?; // height
                    Items::copy_string(r, w)?; // asset
                    Items::copy_opt_nbt(r, w)?; // title
                    Items::copy_opt_nbt(r, w)?; // author
                }
            }
            ty::RESOLVABLE_PROFILE => {
                if Items::copy_bool(r, w)? {
                    w.uuid(r.uuid()?);
                    w.string(r.string()?);
                } else {
                    Items::copy_opt_string(r, w)?;
                    if Items::copy_bool(r, w)? {
                        w.uuid(r.uuid()?);
                    }
                }
                let n = Items::copy_varint(r, w)?;
                for _ in 0..n.max(0) {
                    Items::copy_string(r, w)?;
                    Items::copy_string(r, w)?;
                    Items::copy_opt_string(r, w)?;
                }
                for _ in 0..3 {
                    Items::copy_opt_string(r, w)?;
                }
                if Items::copy_bool(r, w)? {
                    w.bool(r.bool()?);
                }
            }
            other => return Err(err(&format!("unknown entity data type {other}"))),
        }
        Ok(())
    }

    /// MOVE_ENTITY_POS / MOVE_ENTITY_POS_ROT: a stepped movement in 26.4 may say to start at
    /// once (a flag right after the steps' count); 26.3 always does.
    pub fn move_entity(payload: &[u8]) -> Result<Vec<u8>> {
        let mut r = Reader::new(payload);
        let mut w = Writer::with_capacity(payload.len());
        w.varint(r.varint()?);
        let props = r.varint()?;
        w.varint(props);
        if (props as u32) >> 1 != 0 {
            r.bool()?;
        }
        w.raw(r.remaining());
        Ok(w.into_inner())
    }

    /// ENTITY_POSITION_SYNC: without the stepped path's start flag and the head's turn, which
    /// goes out as its own packet (returned second).
    pub fn entity_position_sync(payload: &[u8]) -> Result<(Vec<u8>, Vec<u8>)> {
        let mut r = Reader::new(payload);
        let mut w = Writer::with_capacity(payload.len());
        let id = r.varint()?;
        w.varint(id);
        let path_type = r.varint()?;
        w.varint(path_type);
        if path_type == 1 {
            let steps = r.varint()?;
            w.varint(steps);
            if steps < 0 || steps as usize > r.len() {
                return Err(err("more steps than the packet holds"));
            }
            for _ in 0..steps {
                w.raw(r.bytes(24)?); // x y z
                w.varint(r.varint()?); // ticks
            }
            r.bool()?; // start at once
        } else {
            w.raw(r.bytes(24)?); // x y z
        }
        w.raw(r.bytes(8)?); // yaw, pitch
        let head = r.f32()?;
        w.bool(r.bool()?); // on ground
        w.raw(r.remaining());
        let mut rotate = Writer::new();
        rotate.varint(id).u8((head * 256.0 / 360.0).floor() as i32 as u8);
        Ok((w.into_inner(), rotate.into_inner()))
    }

    /// The spawn details LOGIN and RESPAWN share: 26.3 has the world's seed (hashed) after its
    /// name, and whether it is a debug world after the game modes.
    fn spawn_info(r: &mut Reader, w: &mut Writer) -> Result<()> {
        w.varint(r.varint()?); // dimension type
        w.string(r.string()?); // dimension name
        w.i64(0); // seed
        w.varint(r.varint()?); // game mode
        w.varint(r.varint()?); // previous game mode (optional)
        w.bool(false); // debug world
        w.raw(r.remaining()); // flat, death location, portal cooldown, sea level, ...
        Ok(())
    }

    pub fn login(payload: &[u8]) -> Result<Vec<u8>> {
        let mut r = Reader::new(payload);
        let mut w = Writer::with_capacity(payload.len() + 9);
        w.i32(r.i32()?);
        w.bool(r.bool()?);
        let n = r.varint()?;
        w.varint(n);
        for _ in 0..n.max(0) {
            w.string(r.string()?);
        }
        for _ in 0..3 {
            w.varint(r.varint()?); // max players, view distance, simulation distance
        }
        w.raw(r.bytes(3)?); // reduced debug, respawn screen, limited crafting
        Self::spawn_info(&mut r, &mut w)?;
        Ok(w.into_inner())
    }

    pub fn respawn(payload: &[u8]) -> Result<Vec<u8>> {
        let mut r = Reader::new(payload);
        let mut w = Writer::with_capacity(payload.len() + 9);
        Self::spawn_info(&mut r, &mut w)?;
        Ok(w.into_inner())
    }

    pub fn set_equipment(items: &Items, payload: &[u8]) -> Result<Vec<u8>> {
        let mut r = Reader::new(payload);
        let mut w = Writer::with_capacity(payload.len());
        w.varint(r.varint()?);
        loop {
            let slot = r.i8()?;
            w.i8(slot);
            items.item_stack(&mut r, &mut w)?;
            if slot >= 0 {
                break;
            }
        }
        Ok(w.into_inner())
    }
}

/// The position a painting's spawn packet should carry, from the one Pumpkin (0.2.2) sends.
///
/// Vanilla sends the block a painting hangs on; the client takes the block from that position
/// (rounding down) and works out the picture's centre itself from its size. Pumpkin sends the
/// centre. For a painting an even number of blocks wide or tall the centre lies exactly on a
/// block edge, so rounding down can pick the next block along, and the client then draws the
/// painting one block out of place, over its neighbours. `facing` is the spawn data: 2 north,
/// 3 south, 4 west, 5 east. `None` for anything else, which is left alone.
fn painting_anchor(position: &[u8], facing: i32) -> Option<[u8; 24]> {
    let mut r = Reader::new(position);
    let (x, y, z) = (r.f64().ok()?, r.f64().ok()?, r.f64().ok()?);
    if !(x.is_finite() && y.is_finite() && z.is_finite()) {
        return None;
    }
    let on_edge = |v: f64| (v - v.round()).abs() < 1e-4;
    // Along the wall the centre of an even size sits half a block towards the painting's left
    // (counter-clockwise of its facing). When that is the positive direction the edge it lands on
    // belongs to the next block, so step back one; the same goes for an even height, upwards.
    let along = |v: f64, left_is_positive: bool| if on_edge(v) { v.round() - if left_is_positive { 1.0 } else { 0.0 } } else { v.floor() };
    let up = along(y, true);
    let (ax, az) = match facing {
        2 => (along(x, false), z.floor()), // north: left is west
        3 => (along(x, true), z.floor()),  // south: left is east
        4 => (x.floor(), along(z, true)),  // west: left is south
        5 => (x.floor(), along(z, false)), // east: left is north
        _ => return None,
    };
    let mut out = [0u8; 24];
    out[..8].copy_from_slice(&ax.to_be_bytes());
    out[8..16].copy_from_slice(&up.to_be_bytes());
    out[16..].copy_from_slice(&az.to_be_bytes());
    Some(out)
}



#[cfg(test)]
mod tests {
    use super::*;
    use super::super::items::Dir;

    fn entity_type(name: &str) -> i32 {
        d::NEW_ENTITY_NAMES.iter().position(|n| *n == name).unwrap() as i32
    }

    fn pumpkin_centre(anchor: (i32, i32, i32), facing: i32, width: u32, height: u32) -> [u8; 24] {
        let (dx, dz) = match facing { 2 => (0.0, -1.0), 3 => (0.0, 1.0), 4 => (-1.0, 0.0), _ => (1.0, 0.0) };
        let (lx, lz) = match facing { 2 => (-1.0, 0.0), 3 => (1.0, 0.0), 4 => (0.0, 1.0), _ => (0.0, -1.0) };
        let w = if width % 2 == 0 { 0.5 } else { 0.0 };
        let h = if height % 2 == 0 { 0.5 } else { 0.0 };
        let x = f64::from(anchor.0) + 0.5 - dx * 0.46875 + w * lx;
        let y = f64::from(anchor.1) + 0.5 + h;
        let z = f64::from(anchor.2) + 0.5 - dz * 0.46875 + w * lz;
        let mut out = [0u8; 24];
        out[..8].copy_from_slice(&x.to_be_bytes());
        out[8..16].copy_from_slice(&y.to_be_bytes());
        out[16..].copy_from_slice(&z.to_be_bytes());
        out
    }

    #[test]
    fn a_painting_spawns_on_the_block_it_hangs_on() {
        for anchor in [(10, 64, -7), (-3, -12, 0), (0, 0, 0)] {
            for facing in 2..=5 {
                for (width, height) in [(1, 1), (2, 1), (1, 2), (2, 2), (4, 2), (4, 3), (4, 4), (3, 3)] {
                    let got = painting_anchor(&pumpkin_centre(anchor, facing, width, height), facing).unwrap();
                    let mut r = Reader::new(&got);
                    let got = (r.f64().unwrap(), r.f64().unwrap(), r.f64().unwrap());
                    assert_eq!(got, (f64::from(anchor.0), f64::from(anchor.1), f64::from(anchor.2)), "anchor {anchor:?} facing {facing} size {width}x{height}");
                }
            }
        }
        // not a wall direction, or not a number: left alone
        assert!(painting_anchor(&pumpkin_centre((1, 2, 3), 3, 1, 1), 0).is_none());
        let mut nan = pumpkin_centre((1, 2, 3), 3, 1, 1);
        nan[..8].copy_from_slice(&f64::NAN.to_be_bytes());
        assert!(painting_anchor(&nan, 3).is_none());
    }

    #[test]
    fn a_stepped_move_loses_its_start_flag() {
        // entity 9, on ground, two steps, start at once, then the steps
        let mut w = Writer::new();
        w.varint(9).varint(2 << 1 | 1).bool(true).raw(&[1, 2, 3, 4, 5, 6, 7, 8]);
        let mut want = Writer::new();
        want.varint(9).varint(2 << 1 | 1).raw(&[1, 2, 3, 4, 5, 6, 7, 8]);
        assert_eq!(Entities::move_entity(&w.buf).unwrap(), want.buf);
        // a single delta has no flag
        let mut w = Writer::new();
        w.varint(9).varint(0).raw(&[0, 1, 0, 2, 0, 3]);
        assert_eq!(Entities::move_entity(&w.buf).unwrap(), w.buf);
    }

    #[test]
    fn a_position_sync_sends_the_head_turn_on_its_own() {
        let mut w = Writer::new();
        w.varint(7).varint(1).varint(1).f64(1.0).f64(2.0).f64(3.0).varint(4).bool(true);
        w.f32(90.0).f32(10.0).f32(180.0).bool(true);
        let (sync, head) = Entities::entity_position_sync(&w.buf).unwrap();
        let mut want = Writer::new();
        want.varint(7).varint(1).varint(1).f64(1.0).f64(2.0).f64(3.0).varint(4).f32(90.0).f32(10.0).bool(true);
        assert_eq!(sync, want.buf);
        assert_eq!(head, [7, 128]);
        // a straight path
        let mut w = Writer::new();
        w.varint(7).varint(0).f64(1.0).f64(2.0).f64(3.0).f32(0.0).f32(0.0).f32(90.0).bool(false);
        let (sync, head) = Entities::entity_position_sync(&w.buf).unwrap();
        assert_eq!(sync.len(), 1 + 1 + 24 + 8 + 1);
        assert_eq!(head, [7, 64]);
    }

    #[test]
    fn a_position_sync_keeps_trailing_fields() {
        let mut w = Writer::new();
        w.varint(7).varint(0).f64(1.0).f64(2.0).f64(3.0).f32(0.0).f32(0.0).f32(90.0).bool(false);
        w.raw(&[0xaa, 0xbb]);
        let (sync, _) = Entities::entity_position_sync(&w.buf).unwrap();
        assert!(sync.ends_with(&[false as u8, 0xaa, 0xbb]));
    }

    #[test]
    fn login_and_respawn_get_back_the_seed_and_debug_flag() {
        let mut spawn = Writer::new();
        spawn.varint(0).string("minecraft:overworld").varint(1).varint(0).bool(true).raw(&[9, 9]);
        let mut want = Writer::new();
        want.varint(0).string("minecraft:overworld").i64(0).varint(1).varint(0).bool(false).bool(true).raw(&[9, 9]);
        assert_eq!(Entities::respawn(&spawn.buf).unwrap(), want.buf);
        let mut login = Writer::new();
        login.i32(42).bool(false).varint(1).string("minecraft:overworld").varint(20).varint(10).varint(8).raw(&[0, 1, 0]).raw(&spawn.buf);
        let out = Entities::login(&login.buf).unwrap();
        assert!(out.ends_with(&want.buf));
        assert_eq!(out.len(), login.buf.len() + 9);
    }

    #[test]
    fn a_zombie_loses_its_frostbite_value() {
        let items = Items::new(Dir::ToClient);
        let misc = Misc::new();
        let mut e = Entities::default();
        let mut spawn = Writer::new();
        spawn.varint(5).uuid(1).varint(entity_type("husk")).raw(&[0; 24]).u8(0).raw(&[0, 0, 0]).varint(0);
        e.add_entity(&items, &spawn.buf).unwrap();
        // 16 baby, 19 frostbite conversion, 20 (a later value)
        let mut w = Writer::new();
        w.varint(5).u8(16).varint(ty::BOOL).bool(true).u8(19).varint(ty::VARINT).varint(3).u8(20).varint(ty::BOOL).bool(true).u8(0xff);
        let mut want = Writer::new();
        want.varint(5).u8(16).varint(ty::BOOL).bool(true).u8(19).varint(ty::BOOL).bool(true).u8(0xff);
        assert_eq!(e.set_entity_data(&items, &misc, &w.buf).unwrap(), want.buf);
        // anything else keeps its values
        let mut w2 = Writer::new();
        w2.varint(6).u8(19).varint(ty::VARINT).varint(3).u8(0xff);
        assert_eq!(e.set_entity_data(&items, &misc, &w2.buf).unwrap(), w2.buf);
    }

    #[test]
    fn a_frostbite_spawns_as_a_zombie() {
        let items = Items::new(Dir::ToClient);
        let mut e = Entities::default();
        let mut spawn = Writer::new();
        spawn.varint(5).uuid(1).varint(entity_type("frostbite")).raw(&[0; 24]).u8(0).raw(&[0, 0, 0]).varint(0);
        let out = e.add_entity(&items, &spawn.buf).unwrap();
        let mut r = Reader::new(&out);
        r.varint().unwrap();
        r.uuid().unwrap();
        let zombie = d::OLD_ENTITY_NAMES.iter().position(|n| *n == "zombie").unwrap() as i32;
        assert_eq!(r.varint().unwrap(), zombie);
        assert!(e.is_zombie(5));
    }

    #[test]
    fn painting_variants_are_read_as_written() {
        let items = Items::new(Dir::ToClient);
        let misc = Misc::new();
        let e = Entities::default();
        // a registry painting (id 3, sent as 4), then one written out
        let mut w = Writer::new();
        w.varint(1).u8(8).varint(ty::PAINTING_VARIANT).varint(4);
        w.u8(9).varint(ty::PAINTING_VARIANT).varint(0).varint(2).varint(1).string("a:b").bool(false).bool(false).u8(0xff);
        assert_eq!(e.set_entity_data(&items, &misc, &w.buf).unwrap(), w.buf);
    }
}
