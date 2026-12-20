//! Entity data between 1.9 and 1.8.
//!
//! 1.8 writes each value with its kind and place packed into one byte (kind << 5 | place) and
//! has its own kinds (a byte, a short, an int, a float, a string, an item, a position, three
//! angles); most of a creature's values sit in other places than in 1.9, from 16 on for its own.
//! A living thing's "using an item" is one of the entity's flags in 1.8 and its own value in 1.9,
//! so this keeps each entity's last flags to put the two together.

use super::items;
use super::super::legacy::Entry;
use crate::proto::buf::{Reader, Writer};

// 1.8's kinds of value.
const BYTE: u8 = 0;
const SHORT: u8 = 1;
const INT: u8 = 2;
const FLOAT: u8 = 3;
const STRING: u8 = 4;
const ITEM: u8 = 5;
const ROTATIONS: u8 = 7;

// 1.9's mobs (spawned with SPAWN_MOB).
const CREEPER: u8 = 50;
const SKELETON: u8 = 51;
const SPIDER: u8 = 52;
const ZOMBIE: u8 = 54;
const SLIME: u8 = 55;
const GHAST: u8 = 56;
const PIG_ZOMBIE: u8 = 57;
const ENDERMAN: u8 = 58;
const CAVE_SPIDER: u8 = 59;
const BLAZE: u8 = 61;
const MAGMA_CUBE: u8 = 62;
const WITHER: u8 = 64;
const BAT: u8 = 65;
const WITCH: u8 = 66;
const GUARDIAN: u8 = 68;
pub const SHULKER: u8 = 69;
const PIG: u8 = 90;
const SHEEP: u8 = 91;
const COW: u8 = 92;
const CHICKEN: u8 = 93;
const WOLF: u8 = 95;
const MOOSHROOM: u8 = 96;
const OCELOT: u8 = 98;
const IRON_GOLEM: u8 = 99;
const HORSE: u8 = 100;
const RABBIT: u8 = 101;
const VILLAGER: u8 = 120;
// Objects.
const OBJECT_BOAT: u8 = 1;
const OBJECT_ITEM: u8 = 2;
const OBJECT_MINECART: u8 = 10;
const OBJECT_ARROW: u8 = 60;
const OBJECT_WITHER_SKULL: u8 = 66;
const OBJECT_ITEM_FRAME: u8 = 71;
const OBJECT_FIREWORK: u8 = 76;
const OBJECT_ARMOR_STAND: u8 = 78;
const OBJECT_SPECTRAL_ARROW: u8 = 91;
const MINECART_FURNACE: i32 = 2;
const MINECART_COMMAND: i32 = 6;

/// What an entity is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Kind {
    Mob(u8),
    /// An object, and its data (a minecart's kind).
    Object(u8, i32),
    Player,
}

impl Kind {
    fn living(self) -> bool {
        matches!(self, Kind::Mob(_) | Kind::Player | Kind::Object(OBJECT_ARMOR_STAND, _))
    }
}

/// One 1.8 value: its kind, place and bytes.
#[derive(Debug, Clone, PartialEq)]
pub struct Value {
    pub ty: u8,
    pub index: u8,
    pub bytes: Vec<u8>,
}

fn byte(index: u8, v: i32) -> Value {
    Value { ty: BYTE, index, bytes: vec![v as u8] }
}

fn int(index: u8, v: i32) -> Value {
    Value { ty: INT, index, bytes: v.to_be_bytes().to_vec() }
}

fn number(e: &Entry) -> i32 {
    match e.ty {
        0 | 6 => i32::from(e.value.first().copied().unwrap_or(0) as i8),
        _ => e.as_varint(),
    }
}

/// An entity's last flags and item use, to give 1.8 both in one value.
#[derive(Default, Clone, Copy)]
pub struct Flags {
    flags: u8,
    using: bool,
}

/// The values of one 1.9 entity as 1.8 places them.
pub fn convert(kind: Kind, entries: &[Entry], flags: &mut Flags, block: fn(u32) -> u32) -> Vec<Value> {
    let mut out = Vec::with_capacity(entries.len());
    let mut flags_changed = false;
    for e in entries {
        let n = number(e);
        let v = match (e.index, kind.living()) {
            (0, _) => {
                flags.flags = e.value.first().copied().unwrap_or(0);
                flags_changed = true;
                None
            }
            (1, _) => Some(Value { ty: SHORT, index: 1, bytes: (n as i16).to_be_bytes().to_vec() }),
            (2, _) => Some(Value { ty: STRING, index: 2, bytes: e.value.clone() }),
            (3, _) | (4, _) => Some(byte(e.index, n)),
            (5, true) => {
                flags.using = n & 1 != 0;
                flags_changed = true;
                None
            }
            (6, true) => Some(Value { ty: FLOAT, index: 6, bytes: e.value.clone() }),
            (7, true) => Some(int(7, n)),
            (8, true) | (9, true) => Some(byte(e.index, n)),
            (i, _) => own(kind, i, e, n, block),
        };
        out.extend(v);
    }
    if flags_changed {
        let mut f = flags.flags & 0x2f; // no glowing or flying with wings in 1.8
        if flags.using && kind.living() {
            f |= 0x10;
        }
        out.push(byte(0, i32::from(f)));
    }
    out
}

/// The values an entity type has of its own.
fn own(kind: Kind, index: u8, e: &Entry, n: i32, block: fn(u32) -> u32) -> Option<Value> {
    let float = |at: u8| Some(Value { ty: FLOAT, index: at, bytes: e.value.clone() });
    let owner = |at: u8| {
        let mut r = Reader::new(&e.value);
        let id = if r.bool().ok()? { crate::proto::buf::uuid_to_string(r.uuid().ok()?) } else { String::new() };
        let mut w = Writer::new();
        w.string(&id);
        Some(Value { ty: STRING, index: at, bytes: w.into_inner() })
    };
    let item = |at: u8| {
        let mut w = Writer::new();
        items::item_down(&mut Reader::new(&e.value), &mut w).ok()?;
        Some(Value { ty: ITEM, index: at, bytes: w.into_inner() })
    };
    // 1.8 keeps a baby as a byte: -1 for a baby, 0 grown
    let age = || byte(12, if n != 0 { -1 } else { 0 });
    match kind {
        Kind::Player => match index {
            10 => float(17),
            11 => Some(int(18, n)),
            12 => Some(byte(10, n)),
            _ => None,
        },
        Kind::Mob(ty) => match (ty, index) {
            (_, 10) => Some(byte(15, n & 1)),
            (ZOMBIE | PIG_ZOMBIE, 11) => Some(byte(12, n)),
            (ZOMBIE | PIG_ZOMBIE, 12) => Some(byte(13, i32::from(n > 0))),
            (ZOMBIE | PIG_ZOMBIE, 13) => Some(byte(14, n)),
            (SKELETON, 11) => Some(byte(13, n)),
            (CREEPER, 11) => Some(byte(16, n)),
            (CREEPER, 12) => Some(byte(17, n)),
            (CREEPER, 13) => Some(byte(18, n)),
            (SPIDER | CAVE_SPIDER | SLIME | MAGMA_CUBE | GHAST | BLAZE | BAT | IRON_GOLEM, 11) => Some(byte(16, n)),
            (ENDERMAN, 11) => {
                let state = (n as u32 & 0xfff) << 4 | ((n as u32 >> 12) & 15);
                let old = block(state);
                Some(Value { ty: SHORT, index: 16, bytes: (((old >> 4) | ((old & 15) << 12)) as i16).to_be_bytes().to_vec() })
            }
            (ENDERMAN, 12) => Some(byte(18, n)),
            (WITHER, 11..=14) => Some(int(index + 6, n)),
            (WITCH, 11) => Some(byte(21, n)),
            (GUARDIAN, 11) => Some(int(16, n)),
            (GUARDIAN, 12) => Some(int(17, n)),
            (PIG | SHEEP | COW | CHICKEN | WOLF | MOOSHROOM | OCELOT | HORSE | RABBIT | VILLAGER, 11) => Some(age()),
            (PIG | SHEEP, 12) => Some(byte(16, n)),
            (WOLF | OCELOT, 12) => Some(byte(16, n)),
            (WOLF | OCELOT, 13) => owner(17),
            (WOLF, 14) => float(18),
            (WOLF, 15) => Some(byte(19, n)),
            (WOLF, 16) => Some(byte(20, n)),
            (OCELOT, 14) => Some(byte(18, n)),
            (HORSE, 12) => Some(int(16, n)),
            (HORSE, 13) => Some(byte(19, n)),
            (HORSE, 14) => Some(int(20, n)),
            (HORSE, 15) => owner(21),
            (HORSE, 16) => Some(int(22, n)),
            (RABBIT, 12) => Some(byte(18, n)),
            (VILLAGER, 12) => Some(int(16, n)),
            _ => None,
        },
        Kind::Object(ty, data) => match (ty, index) {
            (OBJECT_ITEM, 5) => item(10),
            (OBJECT_ITEM_FRAME | OBJECT_FIREWORK, 5) => item(8),
            (OBJECT_ITEM_FRAME, 6) => Some(byte(9, n)),
            (OBJECT_WITHER_SKULL, 5) => Some(byte(10, n)),
            (OBJECT_ARROW | OBJECT_SPECTRAL_ARROW, 5) => Some(byte(16, n)),
            (OBJECT_BOAT | OBJECT_MINECART, 5) => Some(int(17, n)),
            (OBJECT_BOAT | OBJECT_MINECART, 6) => Some(int(18, n)),
            (OBJECT_BOAT | OBJECT_MINECART, 7) => float(19),
            (OBJECT_MINECART, 8) => {
                let state = (n as u32 & 0xfff) << 4 | ((n as u32 >> 12) & 15);
                let old = block(state);
                Some(int(20, ((old >> 4) | ((old & 15) << 12)) as i32))
            }
            (OBJECT_MINECART, 9) => Some(int(21, n)),
            (OBJECT_MINECART, 10) => Some(byte(22, n)),
            (OBJECT_MINECART, 11) if data == MINECART_FURNACE => Some(byte(16, n)),
            (OBJECT_MINECART, 11) if data == MINECART_COMMAND => Some(Value { ty: STRING, index: 23, bytes: e.value.clone() }),
            (OBJECT_MINECART, 12) if data == MINECART_COMMAND => Some(Value { ty: STRING, index: 24, bytes: e.value.clone() }),
            (OBJECT_ARMOR_STAND, 10) => Some(byte(10, n)),
            (OBJECT_ARMOR_STAND, 11..=16) => Some(Value { ty: ROTATIONS, index, bytes: e.value.clone() }),
            _ => None,
        },
    }
}

pub fn write(w: &mut Writer, values: &[Value]) {
    for v in values {
        w.u8(v.ty << 5 | (v.index & 31)).raw(&v.bytes);
    }
    w.u8(0x7f);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn same(v: u32) -> u32 {
        v
    }

    #[test]
    fn a_baby_zombie_villager_and_its_flags() {
        let entries = vec![
            Entry { index: 0, ty: 0, value: vec![0x02] },
            Entry { index: 5, ty: 0, value: vec![1] },
            Entry { index: 6, ty: 2, value: 20f32.to_be_bytes().to_vec() },
            Entry { index: 11, ty: 6, value: vec![1] },
            Entry::varint(12, 3),
            Entry { index: 14, ty: 6, value: vec![1] },
        ];
        let mut flags = Flags::default();
        let out = convert(Kind::Mob(ZOMBIE), &entries, &mut flags, same);
        assert_eq!(out, vec![
            Value { ty: FLOAT, index: 6, bytes: 20f32.to_be_bytes().to_vec() },
            byte(12, 1),
            byte(13, 1),
            byte(0, 0x12),
        ]);
        let mut w = Writer::new();
        write(&mut w, &out[..1]);
        assert_eq!(w.buf[0], FLOAT << 5 | 6);
        assert_eq!(*w.buf.last().unwrap(), 0x7f);
    }

    #[test]
    fn a_horse_keeps_its_values() {
        let entries = vec![Entry::varint(13, 3), Entry::varint(14, 513), Entry { index: 11, ty: 6, value: vec![1] }];
        let out = convert(Kind::Mob(HORSE), &entries, &mut Flags::default(), same);
        assert_eq!(out, vec![byte(19, 3), int(20, 513), byte(12, -1)]);
    }
}
