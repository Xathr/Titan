//! Whole packets through the 1.9 → 1.8 step.

use super::*;

fn clientbound(step: &mut V1_9To1_8, id: i32, payload: Vec<u8>) -> Vec<Packet> {
    let mut out = Vec::new();
    step.clientbound(State::Play, &mut Packet::new(id, payload), &mut out).unwrap();
    out
}

#[test]
fn a_mob_is_spawned_in_32nds_and_moved_by_them() {
    let mut step = V1_9To1_8::new();
    let mut w = Writer::new();
    w.varint(9).uuid(1).u8(54).f64(10.5).f64(64.0).f64(-3.25).raw(&[0; 9]).u8(0xff);
    let out = clientbound(&mut step, SPAWN_MOB, w.into_inner());
    assert_eq!(out[0].id, 15);
    let mut r = Reader::new(&out[0].payload);
    assert_eq!((r.varint().unwrap(), r.u8().unwrap()), (9, 54));
    assert_eq!((r.i32().unwrap(), r.i32().unwrap(), r.i32().unwrap()), (336, 2048, -104));
    // half a block east: 16 32nds
    let mut w = Writer::new();
    w.varint(9).i16(2048).i16(0).i16(0).bool(true);
    let out = clientbound(&mut step, REL_MOVE, w.into_inner());
    assert_eq!((out[0].id, out[0].payload.clone()), (21, vec![9, 16, 0, 0, 1]));
    // and far: a teleport
    let mut w = Writer::new();
    w.varint(9).i16(32000).i16(0).i16(0).bool(true);
    let out = clientbound(&mut step, REL_MOVE, w.into_inner());
    assert_eq!(out[0].id, 24);
}

#[test]
fn teleports_are_confirmed_for_1_8() {
    let mut step = V1_9To1_8::new();
    let mut w = Writer::new();
    w.f64(0.0).f64(64.0).f64(0.0).f32(0.0).f32(0.0).u8(0).varint(7);
    let out = clientbound(&mut step, PLAYER_POS_LOOK, w.into_inner());
    assert_eq!((out[0].id, out[0].payload.len()), (8, 33));
    let replies = step.take_replies();
    assert_eq!((replies[0].1.id, replies[0].1.payload.clone()), (TELEPORT_CONFIRM, vec![7]));
}

#[test]
fn a_chunk_lists_its_blocks_then_its_light() {
    let mut w = Writer::new();
    w.i32(1).i32(2).bool(true).varint(1);
    let mut s = Writer::new();
    s.u8(4).varint(2).varint(0).varint(1 << 4);
    let mut longs = vec![0i64; 256];
    longs[0] = 1;
    s.long_array(&longs);
    s.raw(&[0x11; 2048]).raw(&[0xff; 2048]).raw(&[1; 256]);
    w.byte_array(&s.buf);
    let mut step = V1_9To1_8::new();
    let out = clientbound(&mut step, CHUNK_DATA, w.into_inner());
    assert_eq!(out[0].id, 33);
    let mut r = Reader::new(&out[0].payload);
    assert_eq!((r.i32().unwrap(), r.i32().unwrap(), r.bool().unwrap(), r.u16().unwrap()), (1, 2, true, 1));
    let data = r.byte_array().unwrap();
    assert_eq!(data.len(), 8192 + 2048 + 2048 + 256);
    assert_eq!(&data[..4], &[16, 0, 0, 0]);
    assert_eq!(data[8192], 0x11);
    // and an unloaded one is empty
    let mut w = Writer::new();
    w.i32(1).i32(2);
    let out = clientbound(&mut step, UNLOAD_CHUNK, w.into_inner());
    assert_eq!(out[0].payload, vec![0, 0, 0, 1, 0, 0, 0, 2, 1, 0, 0, 0]);
}

#[test]
fn placing_and_using_are_split_for_1_9() {
    let mut step = V1_9To1_8::new();
    let mut w = Writer::new();
    w.i64(-1).u8(255).i16(-1).raw(&[0, 0, 0]);
    let mut out = Vec::new();
    step.serverbound(State::Play, &mut Packet::new(SB_PLACEMENT, w.into_inner()), &mut out).unwrap();
    assert_eq!((out[0].id, out[0].payload.clone()), (USE_ITEM, vec![0]));
    let mut w = Writer::new();
    w.i64(5).u8(1).i16(1).i8(1).i16(0).u8(0).raw(&[8, 16, 8]);
    let mut out = Vec::new();
    step.serverbound(State::Play, &mut Packet::new(SB_PLACEMENT, w.into_inner()), &mut out).unwrap();
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].id, 28);
}

#[test]
fn a_click_on_a_block_reaches_the_server() {
    let mut chain = super::super::Chain::for_client(Version { protocol: 47 }).unwrap();
    let mut w = Writer::new();
    let p = (104i64 << 38) | (71 << 26) | 3;
    w.i64(p).u8(1).i16(35).i8(2).i16(14).u8(0).raw(&[8, 16, 8]);
    let out = chain.serverbound(State::Play, Packet::new(SB_PLACEMENT, w.into_inner())).unwrap();
    assert_eq!(out.len(), 1);
    // the hand, then the block clicked, packed the way the server reads it (x, z, y)
    let mut r = Reader::new(&out[0].payload);
    r.varint().unwrap();
    let at = r.i64().unwrap();
    assert_eq!((at >> 38, at << 26 >> 38, at << 52 >> 52), (104, 3, 71));
}
