use super::*;

fn clientbound(step: &mut V1_16To1_15, id: i32, payload: Vec<u8>) -> Vec<Packet> {
    let mut out = Vec::new();
    step.clientbound(State::Play, &mut Packet::new(id, payload), &mut out).unwrap();
    out
}

fn serverbound(step: &mut V1_16To1_15, id: i32, payload: Vec<u8>) -> Vec<Packet> {
    let mut out = Vec::new();
    step.serverbound(State::Play, &mut Packet::new(id, payload), &mut out).unwrap();
    out
}

/// The values packed end to end, read back the way 1.15's `BitStorage` reads them.
fn unpack_spanning(longs: &[i64], bits: u32, count: usize) -> Vec<u32> {
    let mask = (1u64 << bits) - 1;
    (0..count)
        .map(|i| {
            let at = i * bits as usize;
            let (word, offset) = (at / 64, (at % 64) as u32);
            let mut v = (longs[word] as u64) >> offset;
            if offset + bits > 64 {
                v |= (longs[word + 1] as u64) << (64 - offset);
            }
            (v & mask) as u32
        })
        .collect()
}

#[test]
fn values_are_packed_end_to_end_as_1_15_packs_them() {
    for bits in [4, 5, 9, 14] {
        let values: Vec<u32> = (0..4096u32).map(|i| (i * 7 + 3) & ((1 << bits) - 1)).collect();
        let packed = pack_spanning(values.iter().copied(), bits);
        assert_eq!(packed.len(), 4096 * bits as usize / 64, "{bits} bits");
        assert_eq!(unpack_spanning(&packed, bits, 4096), values, "{bits} bits");
    }
}

#[test]
fn the_versions_chain_down_to_1_15() {
    for protocol in [578, 575, 573] {
        assert!(crate::translate::is_supported(Version { protocol }), "{protocol}");
        assert!(crate::translate::Chain::for_client(Version { protocol }).is_some());
    }
    assert_eq!(Version { protocol: 578 }.name(), "1.15.2");
}

fn login_1_16(kind: &str, flat: bool) -> Vec<u8> {
    let mut w = Writer::new();
    w.i32(7).u8(1 | 8).u8(255).varint(1).string("minecraft:world");
    nbt::write_named(&mut w, &Tag::compound());
    w.string(kind).string("minecraft:world").i64(42).u8(20).varint(10).bool(false).bool(true).bool(false).bool(flat);
    w.into_inner()
}

#[test]
fn the_login_names_the_world_by_number() {
    let mut step = V1_16To1_15::new(578);
    for (kind, number, flat) in [("minecraft:overworld", 0, true), ("minecraft:the_nether", -1, false), ("minecraft:the_end", 1, false)] {
        let out = clientbound(&mut step, LOGIN, login_1_16(kind, flat));
        assert_eq!(out[0].id, 38, "one higher: 1.15 has the global entity packet at 2");
        let mut r = Reader::new(&out[0].payload);
        assert_eq!((r.i32().unwrap(), r.u8().unwrap(), r.i32().unwrap(), r.i64().unwrap(), r.u8().unwrap()), (7, 9, number, 42, 20));
        assert_eq!(r.string().unwrap(), if flat { "flat" } else { "default" });
        assert_eq!((r.varint().unwrap(), r.bool().unwrap(), r.bool().unwrap()), (10, false, true));
        assert!(r.remaining().is_empty());
    }
    // Respawn: the world by number, the seed, the game mode and the level type.
    let mut w = Writer::new();
    w.string("minecraft:the_nether").string("minecraft:the_nether").i64(5).u8(0).u8(255).bool(false).bool(false).bool(true);
    let out = clientbound(&mut step, RESPAWN, w.into_inner());
    let mut expected = Writer::new();
    expected.i32(-1).i64(5).u8(0).string("default");
    assert_eq!((out[0].id, out[0].payload.clone()), (59, expected.buf));
    // Into a world 1.15 has the same number for: by way of another.
    let mut w = Writer::new();
    w.string("minecraft:the_nether").string("mine:cellar").i64(5).u8(0).u8(255).bool(false).bool(false).bool(true);
    let out = clientbound(&mut step, RESPAWN, w.into_inner());
    let numbers: Vec<&[u8]> = out.iter().map(|p| &p.payload[..4]).collect();
    assert_eq!(numbers, [&0i32.to_be_bytes()[..], &(-1i32).to_be_bytes()[..]]);
}

#[test]
fn a_chunk_is_repacked_and_loses_the_light_flag() {
    let mut w = Writer::new();
    w.i32(1).i32(2).bool(true).bool(true).varint(1);
    let mut maps = Tag::compound();
    maps.insert("MOTION_BLOCKING", Tag::LongArray(super::super::v1_16_4::pack((0..256u32).map(|i| i % 300), 9)));
    nbt::write_named(&mut w, &maps);
    for i in 0..1024 {
        w.i32(if i == 0 { 171 } else { 1 });
    }
    // one section: five bits, a palette of air and a 1.16-only block (soul soil)
    let soul_soil = d::BLOCK_STATES.iter().position(|&s| s as i32 == lookup(&d::BLOCK_STATES, 0, 0)).unwrap_or(0);
    let mut section = Writer::new();
    section.i16(100).u8(5).varint(2).varint(0).varint(soul_soil as i32);
    section.long_array(&super::super::v1_16_4::pack((0..4096u32).map(|i| i % 2), 5));
    w.byte_array(&section.buf).varint(0);
    let mut step = V1_16To1_15::new(578);
    let out = clientbound(&mut step, LEVEL_CHUNK, w.into_inner());
    let mut r = Reader::new(&out[0].payload);
    assert_eq!((r.i32().unwrap(), r.i32().unwrap(), r.bool().unwrap(), r.varint().unwrap()), (1, 2, true, 1), "no light flag after \"full\"");
    let maps = nbt::read_named_optional(&mut r).unwrap().unwrap();
    let Some(Tag::LongArray(heights)) = maps.get("MOTION_BLOCKING") else { panic!("height map") };
    assert_eq!(heights.len(), 36, "256 nine-bit heights end to end");
    assert_eq!(unpack_spanning(heights, 9, 256), (0..256u32).map(|i| i % 300).collect::<Vec<_>>());
    assert_eq!(r.i32().unwrap(), NETHER_WASTES, "a crimson forest is the Nether");
    for _ in 1..1024 {
        r.i32().unwrap();
    }
    let sections = r.byte_array().unwrap();
    let mut s = Reader::new(sections);
    assert_eq!((s.i16().unwrap(), s.u8().unwrap(), s.varint().unwrap()), (100, 5, 2));
    s.varint().unwrap();
    s.varint().unwrap();
    let longs = s.long_array().unwrap();
    assert_eq!(longs.len(), 320, "4096 five-bit values end to end");
    assert_eq!(unpack_spanning(&longs, 5, 4096), (0..4096u32).map(|i| i % 2).collect::<Vec<_>>());
}

#[test]
fn lightning_is_a_global_entity() {
    let mut w = Writer::new();
    w.varint(9).uuid(1).varint(LIGHTNING_BOLT).f64(1.0).f64(2.0).f64(3.0).u8(0).u8(0).i32(0).i16(0).i16(0).i16(0);
    let out = clientbound(&mut V1_16To1_15::new(578), ADD_ENTITY, w.into_inner());
    let mut expected = Writer::new();
    expected.varint(9).u8(1).f64(1.0).f64(2.0).f64(3.0);
    assert_eq!((out[0].id, out[0].payload.clone()), (OLD_ADD_GLOBAL_ENTITY, expected.buf));
}

#[test]
fn entity_data_moves_where_1_15_has_it() {
    let mut step = V1_16To1_15::new(578);
    let spawn = |id: i32, kind: i32| {
        let mut w = Writer::new();
        w.varint(id).uuid(1).varint(kind).f64(0.0).f64(0.0).f64(0.0).u8(0).u8(0).i32(0).i16(0).i16(0).i16(0);
        w.into_inner()
    };
    clientbound(&mut step, ADD_ENTITY, spawn(1, ARROW));
    // an arrow's pierce level: 8 in 1.16, 9 in 1.15
    let mut w = Writer::new();
    w.varint(1).u8(8).varint(0).u8(3).u8(0xff);
    let out = clientbound(&mut step, SET_ENTITY_DATA, w.into_inner());
    assert_eq!(out[0].payload, vec![1, 9, 0, 3, 0xff]);
    // a wolf's anger is the "angry" flag
    let mut w = Writer::new();
    w.varint(2).uuid(2).varint(WOLF).f64(0.0).f64(0.0).f64(0.0).u8(0).u8(0).u8(0).i16(0).i16(0).i16(0);
    clientbound(&mut step, ADD_MOB, w.into_inner());
    let mut w = Writer::new();
    w.varint(2).u8(16).varint(0).u8(4).u8(20).varint(1).varint(400).u8(0xff);
    let out = clientbound(&mut step, SET_ENTITY_DATA, w.into_inner());
    assert_eq!(out[0].payload, vec![2, 16, 0, 4, 16, 0, 6, 0xff], "tame, then tame and angry");
    // a piglin shows as a zombie pigman, without what a zombie pigman does not have
    let mut w = Writer::new();
    w.varint(3).uuid(3).varint(PIGLIN).f64(0.0).f64(0.0).f64(0.0).u8(0).u8(0).u8(0).i16(0).i16(0).i16(0);
    let out = clientbound(&mut step, ADD_MOB, w.into_inner());
    assert_eq!(out[0].id, 3);
    let mut r = Reader::new(&out[0].payload);
    r.varint().unwrap();
    r.uuid().unwrap();
    assert_eq!(r.varint().unwrap(), 57, "zombie pigman");
    let mut w = Writer::new();
    w.varint(3).u8(15).varint(7).u8(1).u8(16).varint(7).u8(1).u8(0xff);
    let out = clientbound(&mut step, SET_ENTITY_DATA, w.into_inner());
    assert_eq!(out[0].payload, vec![3, 15, 7, 1, 0xff], "a baby, but not \"immune to zombification\"");
}

#[test]
fn equipment_comes_a_piece_at_a_time() {
    let mut w = Writer::new();
    w.varint(5).u8(0x80).bool(false).u8(5).bool(false);
    let out = clientbound(&mut V1_16To1_15::new(578), SET_EQUIPMENT, w.into_inner());
    assert_eq!(out.len(), 2);
    assert_eq!((out[0].id, out[0].payload.clone()), (71, vec![5, 0, 0]));
    assert_eq!((out[1].id, out[1].payload.clone()), (71, vec![5, 5, 0]));
}

#[test]
fn text_and_names_are_written_as_1_15_reads_them() {
    assert_eq!(nearest_colour("#ff5050"), "red");
    assert_eq!(nearest_colour("#1e1e1e"), "black");
    let json = r##"{"text":"hi","color":"#ffa000","hoverEvent":{"action":"show_text","contents":{"text":"x","color":"#00a0a0"}}}"##;
    let value: serde_json::Value = serde_json::from_str(&component(json)).unwrap();
    assert_eq!(value["color"], "gold");
    assert_eq!(value["hoverEvent"]["value"]["color"], "dark_aqua");
    assert!(value["hoverEvent"].get("contents").is_none());
    // CHAT has no sender
    let mut w = Writer::new();
    w.string(r#"{"text":"a"}"#).i8(0).uuid(9);
    let out = clientbound(&mut V1_16To1_15::new(578), CHAT, w.into_inner());
    let mut expected = Writer::new();
    expected.string(r#"{"text":"a"}"#).i8(0);
    assert_eq!(out[0].payload, expected.buf);
    // attributes
    let mut w = Writer::new();
    w.varint(1).i32(1).string("minecraft:generic.max_health").f64(20.0).varint(0);
    let out = clientbound(&mut V1_16To1_15::new(578), UPDATE_ATTRIBUTES, w.into_inner());
    let mut r = Reader::new(&out[0].payload);
    r.varint().unwrap();
    r.i32().unwrap();
    assert_eq!(r.string().unwrap(), "generic.maxHealth");
}

#[test]
fn the_smithing_table_is_an_anvil_and_later_menus_move_down() {
    let screen = |menu: i32| {
        let mut w = Writer::new();
        w.varint(1).varint(menu).string(r#"{"text":"t"}"#);
        let out = clientbound(&mut V1_16To1_15::new(578), OPEN_SCREEN, w.into_inner());
        let mut r = Reader::new(&out[0].payload);
        r.varint().unwrap();
        r.varint().unwrap()
    };
    assert_eq!((screen(20), screen(21), screen(23), screen(19)), (7, 20, 22, 19));
}

#[test]
fn what_the_client_sends() {
    let mut step = V1_16To1_15::new(578);
    // sneaking, then using an entity: 1.16 is told the player was sneaking
    assert_eq!(serverbound(&mut step, OLD_PLAYER_COMMAND, vec![1, 0, 0])[0].id, 28);
    let out = serverbound(&mut step, OLD_INTERACT, vec![4, 1]);
    assert_eq!((out[0].id, out[0].payload.clone()), (OLD_INTERACT, vec![4, 1, 1]));
    serverbound(&mut step, OLD_PLAYER_COMMAND, vec![1, 1, 0]);
    assert_eq!(serverbound(&mut step, OLD_INTERACT, vec![4, 1])[0].payload, vec![4, 1, 0]);
    // abilities: only whether it flies
    let mut w = Writer::new();
    w.u8(0x0f).f32(0.05).f32(0.1);
    let out = serverbound(&mut step, OLD_PLAYER_ABILITIES, w.into_inner());
    assert_eq!((out[0].id, out[0].payload.clone()), (26, vec![2]));
    // numbers from 15 on are one higher; before it they are the same
    assert_eq!(serverbound(&mut step, 15, vec![])[0].id, 16);
    assert_eq!(serverbound(&mut step, 14, vec![0, 0])[0].id, 14);
    assert!(serverbound(&mut step, OLD_SET_JIGSAW_BLOCK, vec![0; 8]).is_empty());
}
