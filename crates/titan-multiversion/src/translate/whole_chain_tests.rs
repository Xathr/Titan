//! Sends the server's own packets through every version's whole chain of translators. Each step
//! reads what the one before it wrote, so a field left behind anywhere shows as an error.

use super::{Chain, Packet, State};
use crate::proto::buf::Writer;
use crate::proto::version::{Version, BACKEND, KNOWN};

const ADD_ENTITY: i32 = 0x01;
const MERCHANT_OFFERS: i32 = 0x36;
const SET_ENTITY_DATA: i32 = 0x66;
const CLOUD: i32 = 3;
const COW: i32 = 30;

fn older() -> impl Iterator<Item = (&'static str, Version)> {
    KNOWN.iter().filter(|v| v.protocol != BACKEND.protocol).map(|v| (v.name, Version { protocol: v.protocol }))
}

fn added(id: i32, kind: i32) -> Packet {
    let mut w = Writer::new();
    w.varint(id);
    w.raw(&[7; 16]);
    w.varint(kind);
    for at in [1.5f64, 64.0, -3.5] {
        w.raw(&at.to_be_bytes());
    }
    w.raw(&[0; 5]); // standing still, turned nowhere, no data
    Packet::new(ADD_ENTITY, w.into_inner())
}

/// Every particle that carries something, as 26.4 writes it.
fn particles() -> Vec<(i32, Vec<u8>)> {
    let float = |f: f32| f.to_be_bytes().to_vec();
    let int = |i: i32| i.to_be_bytes().to_vec();
    let color = int(0xFF11_2233_u32 as i32);
    vec![
        (0, vec![]),
        (1, vec![1]),
        (2, vec![1]),
        (7, int(3)),
        (8, [int(3), float(1.0)].concat()),
        (10, int(3)),
        (15, float(1.0)),
        (21, [color.clone(), float(1.0)].concat()),
        (22, [color.clone(), color.clone(), float(1.0)].concat()),
        (23, [color.clone(), float(1.0)].concat()),
        (28, color.clone()),
        (37, vec![1]),
        (47, color.clone()),
        (49, float(0.5)),
        (53, color.clone()),
        (57, [color.clone(), float(1.0)].concat()),
        (58, vec![0x92, 0x08, 1, 0, 0]),
        (59, [vec![0], vec![0; 8], vec![20]].concat()),
        (60, [vec![0; 24], color, vec![20]].concat()),
        (83, float(1.0)),
        (84, float(1.0)),
        (115, vec![5]),
        (121, vec![1]),
        (125, vec![1]),
        (127, vec![]),
    ]
}

#[test]
fn clouds_and_effects_keep_their_particles_in_every_version() {
    let mut wrong = Vec::new();
    for (name, client) in older() {
        for (particle, data) in particles() {
            let mut chain = Chain::for_client(client).unwrap();
            chain.clientbound(State::Play, added(9, CLOUD)).unwrap();
            chain.clientbound(State::Play, added(10, COW)).unwrap();
            // A cloud's radius, whether it waits, and its particle.
            let mut w = Writer::new();
            w.varint(9).u8(8).varint(3).raw(&2.5f32.to_be_bytes());
            w.u8(9).varint(8).bool(true);
            w.u8(10).varint(16).varint(particle).raw(&data).u8(0xFF);
            let cloud = w.into_inner();
            // A creature's health, the particles of two effects, and arrows in it.
            let mut w = Writer::new();
            w.varint(10).u8(9).varint(3).raw(&5.0f32.to_be_bytes());
            w.u8(10).varint(17).varint(2);
            for _ in 0..2 {
                w.varint(particle).raw(&data);
            }
            w.u8(12).varint(1).varint(4).u8(0xFF);
            for (what, sent) in [("cloud", cloud), ("cow", w.into_inner())] {
                match chain.clientbound(State::Play, Packet::new(SET_ENTITY_DATA, sent)) {
                    Err(e) => wrong.push(format!("{name}: {what} with particle {particle}: {e}")),
                    Ok(out) => {
                        // A potion's colour gets there as a number of its own up to 1.20.3.
                        let shown = |bytes: &[u8]| out.iter().any(|p| p.payload.windows(bytes.len()).any(|w| w == bytes));
                        if particle == 28 && !shown(&[0x11, 0x22, 0x33]) && !shown(&[0xB3, 0xC4, 0x44]) {
                            wrong.push(format!("{name}: {what} without its colour"));
                        }
                    }
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn trades_keep_both_prices_in_every_version() {
    let mut wrong = Vec::new();
    let named = |w: &mut Writer| {
        w.varint(6).raw(&[8, 0, 3]).raw(b"abc");
    };
    for (name, client) in older() {
        let mut w = Writer::new();
        w.varint(3).varint(2);
        // 5 emeralds and dyed boots with a name for bread; then a potion for bread.
        w.varint(1036).varint(5).varint(0);
        w.varint(1).varint(1090).varint(0).varint(0);
        w.bool(true).varint(1094).varint(1).varint(2);
        named(&mut w);
        w.varint(48).raw(&[0, 0x11, 0x22, 0x33]);
        w.bool(false).raw(&[0, 0, 0, 1, 0, 0, 0, 12, 0, 0, 0, 2, 0, 0, 0, 0]).raw(&0.05f32.to_be_bytes()).raw(&[0; 4]);
        w.varint(1295).varint(1).varint(1).varint(54).bool(true).varint(5).bool(false).varint(0).bool(false);
        w.varint(1).varint(1090).varint(0).varint(0);
        w.bool(false);
        w.bool(false).raw(&[0, 0, 0, 1, 0, 0, 0, 12, 0, 0, 0, 2, 0, 0, 0, 0]).raw(&0.05f32.to_be_bytes()).raw(&[0; 4]);
        w.varint(2).varint(10).bool(true).bool(true);
        let mut chain = Chain::for_client(client).unwrap();
        match chain.clientbound(State::Play, Packet::new(MERCHANT_OFFERS, w.into_inner())) {
            Err(e) => wrong.push(format!("{name}: {e}")),
            Ok(out) => {
                let shown = |bytes: &[u8]| out.iter().any(|p| p.payload.windows(bytes.len()).any(|w| w == bytes));
                // The second price's name and colour, and the potion (by number or by name).
                if !shown(b"abc") || !shown(&[0x11, 0x22, 0x33]) || !(shown(b"long_night_vision") || shown(&[1, 5, 0, 0])) {
                    wrong.push(format!("{name}: a price lost something"));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// Up to 1.12.2 the screens of command and structure blocks answer over plugin channels.
#[test]
fn old_screens_of_command_and_structure_blocks_reach_the_server() {
    let place = |w: &mut Writer| {
        w.i32(-5).i32(70).i32(9);
    };
    // Where the server finds that block: x, z and y in 26, 26 and 12 bits.
    let at = ((-5i64 & 0x3FF_FFFF) << 38 | 9 << 12 | 70).to_be_bytes();
    for (name, client) in older().filter(|(_, v)| v.protocol <= 340) {
        let payload = match client.protocol {
            47 => 0x17,
            335 => 0x0A,
            _ => 0x09,
        };
        let mut chain = Chain::for_client(client).unwrap();
        let mut send = |w: Writer| {
            let out = chain.serverbound(State::Play, Packet::new(payload, w.into_inner())).unwrap_or_else(|e| panic!("{name}: {e}"));
            assert_eq!(out.len(), 1, "{name}");
            (out[0].id, out[0].payload.clone())
        };
        let mut w = Writer::new();
        w.string("MC|AdvCmd").u8(1).i32(300).string("say hi").bool(true);
        let mut want = Writer::new();
        want.varint(300).string("say hi").bool(true);
        assert_eq!(send(w), (0x38, want.into_inner()), "{name}");
        if client.protocol == 47 {
            let mut w = Writer::new();
            w.string("MC|AdvCmd").u8(0);
            place(&mut w);
            w.string("say hi").bool(true);
            let mut want = Writer::new();
            want.raw(&at).string("say hi").varint(2).u8(1);
            assert_eq!(send(w), (0x37, want.into_inner()), "{name}");
            continue;
        }
        let mut w = Writer::new();
        w.string("MC|AutoCmd");
        place(&mut w);
        w.string("say hi").bool(true).string("AUTO").bool(false).bool(true);
        let mut want = Writer::new();
        want.raw(&at).string("say hi").varint(1).u8(0b101);
        assert_eq!(send(w), (0x37, want.into_inner()), "{name}");
        let mut w = Writer::new();
        w.string("MC|Struct");
        place(&mut w);
        w.u8(2).string("SAVE").string("hut");
        for n in [0, 1, 0, 5, 6, 7] {
            w.i32(n);
        }
        w.string("LEFT_RIGHT").string("CLOCKWISE_180").string("").bool(true);
        let old = client.protocol < 210;
        if !old {
            w.bool(true).bool(false).f32(0.5).varlong(77);
        }
        let mut want = Writer::new();
        want.raw(&at).varint(1).varint(0).string("hut").raw(&[0, 1, 0, 5, 6, 7]).varint(1).varint(2).string("");
        if old {
            want.f32(1.0).varlong(0).u8(0b101);
        } else {
            want.f32(0.5).varlong(77).u8(0b011);
        }
        assert_eq!(send(w), (0x3C, want.into_inner()), "{name}");
    }
}
