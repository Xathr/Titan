//! 1.16.4 / 1.16.5 (protocol 754) ↔ 1.16.3 (753) ↔ 1.16.2 (751).
//!
//! Three releases of the same game. The one difference on the wire: when a book is edited,
//! 1.16.4 names the inventory slot it is in, and the two older ones the hand that holds it.

use super::{Packet, State, TResult, Translator};
use crate::proto::buf::{Reader, Writer};
use crate::proto::nbt;
use crate::proto::version::Version;

// Serverbound play packets (the same numbers in all three).
const EDIT_BOOK: i32 = 12;
const SET_CARRIED_ITEM: i32 = 37;
/// The inventory slot of the off hand.
const OFF_HAND: i32 = 40;

/// EDIT_BOOK with the hand turned into the slot it holds.
fn edit_book(p: &[u8], held: i32) -> Option<Vec<u8>> {
    let mut r = Reader::new(p);
    let mut w = Writer::with_capacity(p.len());
    r.copy_to(&mut w, |r| {
        if r.bool()? {
            r.varint()?;
            r.i8()?;
            nbt::skip_named_optional(r)?;
        }
        r.bool()?; // signing
        Ok(())
    })
    .ok()?;
    let hand = r.varint().ok()?;
    w.varint(if hand == 1 { OFF_HAND } else { held });
    Some(w.into_inner())
}

/// 1.16.4 → 1.16.3.
#[derive(Default)]
pub struct V1_16_4To1_16_3 {
    /// The hotbar slot the player holds (0 to 8).
    held: i32,
}

impl V1_16_4To1_16_3 {
    pub fn new() -> Self {
        Self::default()
    }
}

impl Translator for V1_16_4To1_16_3 {
    fn from(&self) -> Version {
        Version { protocol: 754 }
    }
    fn to(&self) -> Version {
        Version { protocol: 753 }
    }
    fn clientbound(&mut self, _: State, pkt: &mut Packet, out: &mut Vec<Packet>) -> TResult {
        out.push(Packet::new(pkt.id, std::mem::take(&mut pkt.payload)));
        Ok(())
    }
    fn serverbound(&mut self, state: State, pkt: &mut Packet, out: &mut Vec<Packet>) -> TResult {
        if state == State::Play {
            match pkt.id {
                SET_CARRIED_ITEM => {
                    if let [high, low] = pkt.payload[..] {
                        self.held = i32::from(i16::from_be_bytes([high, low])).clamp(0, 8);
                    }
                }
                EDIT_BOOK => {
                    let payload = edit_book(&pkt.payload, self.held).ok_or_else(|| "serverbound 0x0c: a book cut short".to_string())?;
                    out.push(Packet::new(pkt.id, payload));
                    return Ok(());
                }
                _ => {}
            }
        }
        out.push(Packet::new(pkt.id, std::mem::take(&mut pkt.payload)));
        Ok(())
    }
}

/// 1.16.3 → 1.16.2: nothing differs but the number.
#[derive(Default)]
pub struct V1_16_3To1_16_2;

impl V1_16_3To1_16_2 {
    pub fn new() -> Self {
        Self
    }
}

impl Translator for V1_16_3To1_16_2 {
    fn from(&self) -> Version {
        Version { protocol: 753 }
    }
    fn to(&self) -> Version {
        Version { protocol: 751 }
    }
    fn clientbound(&mut self, _: State, pkt: &mut Packet, out: &mut Vec<Packet>) -> TResult {
        out.push(Packet::new(pkt.id, std::mem::take(&mut pkt.payload)));
        Ok(())
    }
    fn serverbound(&mut self, _: State, pkt: &mut Packet, out: &mut Vec<Packet>) -> TResult {
        out.push(Packet::new(pkt.id, std::mem::take(&mut pkt.payload)));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_book_edit_names_the_slot_the_hand_holds() {
        let mut step = V1_16_4To1_16_3::new();
        let send = |step: &mut V1_16_4To1_16_3, id: i32, payload: Vec<u8>| {
            let mut out = Vec::new();
            step.serverbound(State::Play, &mut Packet::new(id, payload), &mut out).unwrap();
            out.remove(0).payload
        };
        // no book, not signing, main hand: slot 0 until the player picks another
        assert_eq!(send(&mut step, EDIT_BOOK, vec![0, 0, 0]), [0, 0, 0]);
        send(&mut step, SET_CARRIED_ITEM, vec![0, 6]);
        assert_eq!(send(&mut step, EDIT_BOOK, vec![0, 1, 0]), [0, 1, 6]);
        assert_eq!(send(&mut step, EDIT_BOOK, vec![0, 1, 1]), [0, 1, 40]);
        // a book item with no data in front
        assert_eq!(send(&mut step, EDIT_BOOK, vec![1, 9, 1, 0, 0, 0]), [1, 9, 1, 0, 0, 6]);
        assert!(step.serverbound(State::Play, &mut Packet::new(EDIT_BOOK, vec![1]), &mut Vec::new()).is_err());
    }
}
