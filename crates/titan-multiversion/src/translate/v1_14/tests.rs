use super::*;

fn clientbound(step: &mut V1_15To1_14_4, id: i32, payload: Vec<u8>) -> Vec<Packet> {
    let mut out = Vec::new();
    step.clientbound(State::Play, &mut Packet::new(id, payload), &mut out).unwrap();
    out
}

#[test]
fn the_block_broken_acknowledgement_moves_to_the_end() {
    let mut step = V1_15To1_14_4::new();
    let mut w = Writer::new();
    w.i64(0).varint(1).varint(0).bool(true);
    assert_eq!(clientbound(&mut step, BLOCK_BREAK_ACK, w.into_inner())[0].id, OLD_BLOCK_BREAK_ACK);
    assert_eq!(clientbound(&mut step, 7, vec![0])[0].id, 7);
    assert_eq!(clientbound(&mut step, 9, vec![0])[0].id, 8);
}

#[test]
fn login_and_respawn_lose_the_seed() {
    let mut step = V1_15To1_14_4::new();
    let mut w = Writer::new();
    w.i32(3).u8(1).i32(-1).i64(99).u8(20).string("default").varint(8).bool(false).bool(true);
    let out = clientbound(&mut step, LOGIN, w.into_inner());
    let mut expected = Writer::new();
    expected.i32(3).u8(1).i32(-1).u8(20).string("default").varint(8).bool(false);
    assert_eq!((out[0].id, out[0].payload.clone()), (LOGIN - 1, expected.buf));
    let mut w = Writer::new();
    w.i32(1).i64(99).u8(0).string("flat");
    let mut expected = Writer::new();
    expected.i32(1).u8(0).string("flat");
    assert_eq!(clientbound(&mut step, RESPAWN, w.into_inner())[0].payload, expected.buf);
}

#[test]
fn a_chunk_gets_a_biome_for_each_column_after_its_sections() {
    let mut w = Writer::new();
    w.i32(0).i32(0).bool(true).varint(0);
    crate::proto::nbt::write_named(&mut w, &crate::proto::nbt::Tag::compound());
    for i in 0..1024 {
        w.i32(i);
    }
    w.byte_array(&[]).varint(0);
    let out = clientbound(&mut V1_15To1_14_4::new(), LEVEL_CHUNK, w.into_inner());
    let mut r = Reader::new(&out[0].payload);
    r.bytes(8 + 1).unwrap();
    r.varint().unwrap();
    crate::proto::nbt::skip_named_optional(&mut r).unwrap();
    let data = r.byte_array().unwrap();
    assert_eq!(data.len(), 256 * 4);
    let mut d = Reader::new(data);
    let biomes: Vec<i32> = (0..256).map(|_| d.i32().unwrap()).collect();
    // column (x 5, z 9) is in the cell (1, 2) of the layer at 64
    assert_eq!(biomes[9 * 16 + 5], (16 << 4 | 2 << 2 | 1) as i32);
}

#[test]
fn mobs_spawn_with_empty_data_and_living_data_moves_down() {
    let mut step = V1_15To1_14_4::new();
    let mut w = Writer::new();
    w.varint(4).uuid(1).varint(WOLF).f64(0.0).f64(0.0).f64(0.0).u8(0).u8(0).u8(0).i16(0).i16(0).i16(0);
    let out = clientbound(&mut step, ADD_MOB, w.into_inner());
    assert_eq!(out[0].payload.last(), Some(&0xff));
    // stingers (12) dropped, the mob flags (14) at 13, a wolf's collar (19) stays, its health copied to 17
    let mut w = Writer::new();
    w.varint(4).u8(12).varint(1).varint(0).u8(14).varint(0).u8(1).u8(19).varint(1).varint(3).u8(8).varint(2).f32(8.0).u8(0xff);
    let out = clientbound(&mut step, SET_ENTITY_DATA, w.into_inner());
    let mut expected = Writer::new();
    expected.varint(4).u8(13).varint(0).u8(1).u8(19).varint(1).varint(3).u8(8).varint(2).f32(8.0).u8(17).varint(2).f32(8.0).u8(0xff);
    assert_eq!(out[0].payload, expected.buf);
    // an item (not alive) keeps its indexes
    let mut w = Writer::new();
    w.varint(5).uuid(2).varint(35).f64(0.0).f64(0.0).f64(0.0).u8(0).u8(0).i32(1).i16(0).i16(0).i16(0);
    clientbound(&mut step, ADD_ENTITY, w.into_inner());
    let out = clientbound(&mut step, SET_ENTITY_DATA, vec![5, 12, 0, 0, 0xff]);
    assert_eq!(out[0].payload, vec![5, 12, 0, 0, 0xff]);
}

#[test]
fn particles_are_placed_with_floats() {
    let mut w = Writer::new();
    w.i32(0).bool(false).f64(1.5).f64(2.5).f64(3.5).f32(0.0).f32(0.0).f32(0.0).f32(0.0).i32(1);
    let out = clientbound(&mut V1_15To1_14_4::new(), LEVEL_PARTICLES, w.into_inner());
    let mut expected = Writer::new();
    expected.i32(0).bool(false).f32(1.5).f32(2.5).f32(3.5).f32(0.0).f32(0.0).f32(0.0).f32(0.0).i32(1);
    assert_eq!(out[0].payload, expected.buf);
}

#[test]
fn villager_offers_lose_demand_then_restocking() {
    let mut w = Writer::new();
    w.varint(1).u8(1).bool(false).bool(false).bool(false).bool(false).i32(0).i32(12).i32(2).i32(0).f32(0.05).i32(7).varint(1).varint(0).bool(true).bool(true);
    let mut out = Vec::new();
    V1_14_4To1_14_3.clientbound(State::Play, &mut Packet::new(MERCHANT_OFFERS_1_14_4, w.into_inner()), &mut out).unwrap();
    let mut expected = Writer::new();
    expected.varint(1).u8(1).bool(false).bool(false).bool(false).bool(false).i32(0).i32(12).i32(2).i32(0).f32(0.05).varint(1).varint(0).bool(true).bool(true);
    assert_eq!(out[0].payload, expected.buf);
    let mut out2 = Vec::new();
    V1_14_3To1_14_2.clientbound(State::Play, &mut out[0], &mut out2).unwrap();
    expected.buf.pop();
    assert_eq!(out2[0].payload, expected.buf);
    // the acknowledgement 1.14.3 does not have
    let mut none = Vec::new();
    V1_14_4To1_14_3.clientbound(State::Play, &mut Packet::new(OLD_BLOCK_BREAK_ACK, vec![0; 12]), &mut none).unwrap();
    assert!(none.is_empty());
}
