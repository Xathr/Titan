//! 26.4.1 → 26.4. A bug-fix release: every packet is the same, so packets
//! pass through untouched. Only the name of the game's built-in data pack
//! differs ("26.4.1" against "26.4"), and it is renamed both ways so a 26.4
//! client uses the registries it already has, which are the same.

use super::{Packet, State, TResult, Translator};
use crate::proto::buf::{Reader, Writer};
use crate::proto::version::Version;

/// Select Known Packs (configuration, clientbound) and its answer (serverbound).
const KNOWN_PACKS_REQUEST: i32 = 0x0F;
const KNOWN_PACKS_RESPONSE: i32 = 0x07;

#[derive(Default)]
pub struct V26_4_1To26_4;

impl V26_4_1To26_4 {
    pub fn new() -> Self {
        Self
    }
}

/// The packet's list of packs with the core pack's version `from` changed to `to`.
fn rename_core(payload: &[u8], from: &str, to: &str) -> Result<Vec<u8>, String> {
    let mut r = Reader::new(payload);
    let count = r.varint().map_err(|e| e.to_string())?;
    let mut w = Writer::new();
    w.varint(count);
    for _ in 0..count {
        let namespace = r.string().map_err(|e| e.to_string())?;
        let id = r.string().map_err(|e| e.to_string())?;
        let version = r.string().map_err(|e| e.to_string())?;
        let version = if namespace == "minecraft" && id == "core" && version == from { to } else { version };
        w.string(namespace);
        w.string(id);
        w.string(version);
    }
    w.raw(r.remaining());
    Ok(w.into_inner())
}

impl Translator for V26_4_1To26_4 {
    fn from(&self) -> Version {
        Version { protocol: 779 }
    }

    fn to(&self) -> Version {
        Version { protocol: 778 }
    }

    fn clientbound(&mut self, state: State, pkt: &mut Packet, out: &mut Vec<Packet>) -> TResult {
        if state == State::Configuration && pkt.id == KNOWN_PACKS_REQUEST {
            pkt.payload = rename_core(&pkt.payload, "26.4.1", "26.4")?;
        }
        out.push(std::mem::replace(pkt, Packet::new(0, Vec::new())));
        Ok(())
    }

    fn serverbound(&mut self, state: State, pkt: &mut Packet, out: &mut Vec<Packet>) -> TResult {
        if state == State::Configuration && pkt.id == KNOWN_PACKS_RESPONSE {
            pkt.payload = rename_core(&pkt.payload, "26.4", "26.4.1")?;
        }
        out.push(std::mem::replace(pkt, Packet::new(0, Vec::new())));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_core_pack_is_renamed_both_ways_and_the_rest_passes() {
        let mut w = Writer::new();
        w.varint(1);
        w.string("minecraft");
        w.string("core");
        w.string("26.4.1");
        let mut step = V26_4_1To26_4::new();
        let mut out = Vec::new();
        step.clientbound(State::Configuration, &mut Packet::new(KNOWN_PACKS_REQUEST, w.into_inner()), &mut out).unwrap();
        let mut r = Reader::new(&out[0].payload);
        assert_eq!(r.varint().unwrap(), 1);
        assert_eq!((r.string().unwrap(), r.string().unwrap(), r.string().unwrap()), ("minecraft", "core", "26.4"));
        let mut back = Vec::new();
        let answer = out.remove(0);
        step.serverbound(State::Configuration, &mut Packet::new(KNOWN_PACKS_RESPONSE, answer.payload), &mut back).unwrap();
        let mut r = Reader::new(&back[0].payload);
        r.varint().unwrap();
        assert_eq!((r.string().unwrap(), r.string().unwrap(), r.string().unwrap()), ("minecraft", "core", "26.4.1"));
        // Anything else is untouched.
        let mut other = Vec::new();
        step.clientbound(State::Play, &mut Packet::new(0x27, vec![1, 2, 3]), &mut other).unwrap();
        assert_eq!((other[0].id, other[0].payload.clone()), (0x27, vec![1, 2, 3]));
    }
}
