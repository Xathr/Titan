use super::*;

fn clientbound(step: &mut V1_14To1_13_2, id: i32, payload: Vec<u8>) -> Vec<Packet> {
    let mut out = Vec::new();
    step.clientbound(State::Play, &mut Packet::new(id, payload), &mut out).unwrap();
    out
}

#[test]
fn the_login_gets_the_difficulty_back() {
    let mut step = V1_14To1_13_2::new();
    clientbound(&mut step, CHANGE_DIFFICULTY, vec![3, 1]);
    let mut w = Writer::new();
    w.i32(7).u8(1).i32(-1).u8(20).string("default").varint(10).bool(true);
    let out = clientbound(&mut step, LOGIN, w.into_inner());
    let mut expected = Writer::new();
    expected.i32(7).u8(1).i32(-1).u8(3).u8(20).string("default").bool(true);
    assert_eq!((out[0].id, out[0].payload.clone()), (37, expected.buf));
    assert!(!step.sky, "the Nether has no sky light");
    assert!(clientbound(&mut step, SET_CHUNK_CACHE_CENTER, vec![0, 0]).is_empty());
}

#[test]
fn a_chunk_carries_the_light_that_came_before_it() {
    let mut step = V1_14To1_13_2::new();
    let mut light = Writer::new();
    // section 0 (bit 1): sky light given; block light empty
    light.varint(2).varint(3).varint(0b10).varint(0).varint(0).varint(0b10).byte_array(&[0x77; 2048]);
    assert!(clientbound(&mut step, LIGHT_UPDATE, light.into_inner()).is_empty());
    let mut chunk = Writer::new();
    chunk.i32(2).i32(3).bool(true).varint(1);
    crate::proto::nbt::write_named(&mut chunk, &crate::proto::nbt::Tag::compound());
    let mut data = Writer::new();
    data.i16(1).u8(4).varint(1).varint(1).long_array(&[0; 256]);
    for _ in 0..256 {
        data.i32(168);
    }
    chunk.byte_array(&data.buf).varint(0);
    let out = clientbound(&mut step, LEVEL_CHUNK, chunk.into_inner());
    let mut r = Reader::new(&out[0].payload);
    r.bytes(9).unwrap();
    assert_eq!(r.varint().unwrap(), 1);
    let data = r.byte_array().unwrap();
    // bits, palette of one, 256 longs, then block light (none) and sky light (given)
    let at = 1 + 1 + 1 + 2 + 256 * 8;
    assert_eq!(&data[..3], &[4, 1, block_state(1) as u8]);
    assert!(data[at..at + 2048].iter().all(|b| *b == 0));
    assert!(data[at + 2048..at + 4096].iter().all(|b| *b == 0x77));
    assert_eq!(i32::from_be_bytes(data[at + 4096..at + 4100].try_into().unwrap()), 21, "a bamboo jungle is a jungle");
    assert_eq!(data.len(), at + 4096 + 1024);
}

#[test]
fn objects_are_numbered_as_1_13_2_numbers_them() {
    let spawn = |ty: i32, data: i32| {
        let mut w = Writer::new();
        w.varint(9).uuid(1).varint(ty).f64(1.0).f64(2.0).f64(3.0).u8(0).u8(0).i32(data).i16(0).i16(0).i16(0);
        clientbound(&mut V1_14To1_13_2::new(), ADD_ENTITY, w.into_inner())
    };
    let object = |out: &[Packet]| (out[0].payload[17], i32::from_be_bytes(out[0].payload[17 + 1 + 24 + 2..17 + 1 + 24 + 6].try_into().unwrap()));
    assert_eq!(object(&spawn(ITEM, 1)), (2, 1));
    assert_eq!(object(&spawn(MINECART + 1, 0)), (10, 1), "a chest minecart");
    assert_eq!(object(&spawn(ARMOR_STAND, 0)).0, 78);
}

#[test]
fn screens_trades_and_books() {
    let mut step = V1_14To1_13_2::new();
    let mut w = Writer::new();
    w.varint(3).varint(2).string(r#"{"text":"Chest"}"#);
    let out = clientbound(&mut step, OPEN_SCREEN, w.into_inner());
    let mut expected = Writer::new();
    expected.u8(3).string("minecraft:chest").string(r#"{"text":"Chest"}"#).u8(27);
    assert_eq!((out[0].id, out[0].payload.clone()), (OLD_OPEN_WINDOW, expected.buf));
    let mut w = Writer::new();
    w.varint(1).varint(16).string("{}");
    assert!(clientbound(&mut step, OPEN_SCREEN, w.into_inner()).is_empty(), "a lectern");
    let mut w = Writer::new();
    w.varint(4).u8(1).bool(false).bool(false).bool(false).bool(true).i32(2).i32(12).i32(5).i32(0).f32(0.05).varint(1).varint(0).bool(true);
    let out = clientbound(&mut step, MERCHANT_OFFERS, w.into_inner());
    let mut expected = Writer::new();
    expected.string("minecraft:trader_list").i32(4).u8(1).bool(false).bool(false).bool(false).bool(true).i32(2).i32(12);
    assert_eq!((out[0].id, out[0].payload.clone()), (OLD_CUSTOM_PAYLOAD, expected.buf));
    let out = clientbound(&mut step, OPEN_BOOK, vec![1]);
    let mut expected = Writer::new();
    expected.string("minecraft:book_open").u8(1);
    assert_eq!(out[0].payload, expected.buf);
}

#[test]
fn recipes_name_their_id_first() {
    let mut w = Writer::new();
    w.varint(2).string("minecraft:stonecutting").string("a").string("").varint(0).bool(false);
    w.string("minecraft:crafting_shapeless").string("minecraft:b").string("").varint(0).bool(false);
    let out = clientbound(&mut V1_14To1_13_2::new(), UPDATE_RECIPES, w.into_inner());
    let mut expected = Writer::new();
    expected.varint(1).string("minecraft:b").string("crafting_shapeless").string("").varint(0).bool(false);
    assert_eq!(out[0].payload, expected.buf);
}

#[test]
fn a_sleeping_player_uses_a_bed_and_sounds_come_from_where_entities_are() {
    let mut step = V1_14To1_13_2::new();
    let mut w = Writer::new();
    w.varint(5).uuid(1).f64(10.0).f64(64.0).f64(-2.0).u8(0).u8(0).u8(0xff);
    clientbound(&mut step, 5, w.into_inner());
    let mut w = Writer::new();
    w.varint(5).u8(12).varint(10).bool(true).i64(99).u8(0xff);
    let out = clientbound(&mut step, SET_ENTITY_DATA, w.into_inner());
    assert_eq!(out[0].payload, vec![5, 0xff], "where it sleeps is not entity data in 1.13.2");
    let mut bed = Writer::new();
    bed.varint(5).i64(position_to_old(99)); // y 99, packed the 1.13.2 way
    assert_eq!((out[1].id, out[1].payload.clone()), (OLD_USE_BED, bed.buf));
    let mut w = Writer::new();
    w.varint(1).varint(0).varint(5).f32(1.0).f32(1.0);
    let out = clientbound(&mut step, SOUND_ENTITY, w.into_inner());
    let mut r = Reader::new(&out[0].payload);
    r.varint().unwrap();
    r.varint().unwrap();
    assert_eq!((out[0].id, r.i32().unwrap(), r.i32().unwrap(), r.i32().unwrap()), (OLD_SOUND, 80, 512, -16));
}

#[test]
fn using_an_item_on_a_block_puts_the_hand_first() {
    let mut w = Writer::new();
    w.i64(77).varint(1).varint(0).f32(0.5).f32(0.5).f32(0.5);
    let mut out = Vec::new();
    V1_14To1_13_2::new().serverbound(State::Play, &mut Packet::new(OLD_USE_ITEM_ON, w.into_inner()), &mut out).unwrap();
    let mut expected = Writer::new();
    expected.varint(0).i64(position_to_new(77)).varint(1).f32(0.5).f32(0.5).f32(0.5).bool(false);
    assert_eq!((out[0].id, out[0].payload.clone()), (44, expected.buf));
}

#[test]
fn block_positions_are_packed_the_1_13_way() {
    let new = (104i64 << 38) | (3 << 12) | 72;
    let old = (104i64 << 38) | (72 << 26) | 3;
    assert_eq!(position_to_old(new), old);
    assert_eq!(position_to_new(old), new);
    let below = ((-5i64 & 0x3ff_ffff) << 38) | ((-7i64 & 0x3ff_ffff) << 12) | (-2i64 & 0xfff);
    assert_eq!(position_to_new(position_to_old(below)), below);
    let mut step = V1_14To1_13_2::new();
    let mut w = Writer::new();
    w.i64(new).varint(1);
    let mut out = Vec::new();
    step.clientbound(State::Play, &mut Packet::new(BLOCK_UPDATE, w.into_inner()), &mut out).unwrap();
    assert_eq!(Reader::new(&out[0].payload).i64().unwrap(), old);
    let mut w = Writer::new();
    w.varint(0).i64(old).u8(1);
    let mut back = Vec::new();
    step.serverbound(State::Play, &mut Packet::new(OLD_PLAYER_DIGGING, w.into_inner()), &mut back).unwrap();
    let mut r = Reader::new(&back[0].payload);
    r.varint().unwrap();
    assert_eq!(r.i64().unwrap(), new);
}

#[test]
fn lore_is_plain_text_for_1_13_and_back() {
    use crate::proto::nbt::Tag;
    let lore = |line: &str| {
        let display = Tag::Compound(vec![("Lore".into(), Tag::List(vec![Tag::String(line.into())]))]);
        Tag::Compound(vec![("display".into(), display)])
    };
    let line_of = |payload: &[u8], skip: usize| {
        let mut r = Reader::new(payload);
        r.bytes(skip).unwrap();
        assert!(r.bool().unwrap());
        r.varint().unwrap();
        r.i8().unwrap();
        let tag = crate::proto::nbt::read_named_optional(&mut r).unwrap().unwrap();
        tag.get("display").unwrap().get("Lore").unwrap().as_list().unwrap()[0].as_str().unwrap().to_owned()
    };
    // The server's JSON line, shown as 1.13 shows lore: plain text with its colour.
    let mut w = Writer::new();
    w.i8(0).i16(36).bool(true).varint(1).i8(1);
    crate::proto::nbt::write_named(&mut w, &lore(r#"{"text":"Sharp","color":"red"}"#));
    let out = clientbound(&mut V1_14To1_13_2::new(), CONTAINER_SET_SLOT, w.into_inner());
    assert_eq!(line_of(&out[0].payload, 3), "§cSharp");
    // A 1.13 player's line in creative mode comes back as JSON.
    let mut w = Writer::new();
    w.i16(36).bool(true).varint(1).i8(1);
    crate::proto::nbt::write_named(&mut w, &lore("§cSharp"));
    let mut out = Vec::new();
    V1_14To1_13_2::new().serverbound(State::Play, &mut Packet::new(OLD_SET_CREATIVE_MODE_SLOT, w.into_inner()), &mut out).unwrap();
    let back = line_of(&out[0].payload, 2);
    assert_eq!(super::super::v1_12::legacy_text(&back), "§cSharp", "{back}");
}
