//! Whole packets through the 1.13 → 1.12.2 step.

use super::*;

fn clientbound(step: &mut V1_13To1_12_2, id: i32, payload: Vec<u8>) -> Vec<Packet> {
    let mut out = Vec::new();
    step.clientbound(State::Play, &mut Packet::new(id, payload), &mut out).unwrap();
    out
}

fn serverbound(step: &mut V1_13To1_12_2, id: i32, payload: Vec<u8>) -> Vec<Packet> {
    let mut out = Vec::new();
    step.serverbound(State::Play, &mut Packet::new(id, payload), &mut out).unwrap();
    out
}

#[test]
fn packets_1_12_lacks_are_left_out_and_the_rest_renumbered() {
    let mut step = V1_13To1_12_2::new();
    assert!(clientbound(&mut step, 17, vec![0, 0]).is_empty()); // the command tree
    assert!(clientbound(&mut step, 85, vec![0, 0, 0]).is_empty()); // tags
    let out = clientbound(&mut step, 14, vec![2, b'{', b'}', 0]); // chat
    assert_eq!(out[0].id, 15);
    let out = clientbound(&mut step, 40, vec![1, 0, 0, 0, 0, 0, 0, 1]); // a move
    assert_eq!(out[0].id, 38);
}

#[test]
fn a_block_change_is_renumbered_and_a_bed_gets_its_colour() {
    let mut step = V1_13To1_12_2::new();
    let mut w = Writer::new();
    w.i64(0).varint(974); // a red bed's head, facing north
    let out = clientbound(&mut step, BLOCK_CHANGE, w.into_inner());
    assert_eq!(out.len(), 2);
    let mut r = Reader::new(&out[0].payload);
    r.i64().unwrap();
    assert_eq!(r.varint().unwrap() >> 4, 26);
    assert_eq!(out[1].id, 9);
    let mut r = Reader::new(&out[1].payload);
    r.i64().unwrap();
    assert_eq!(r.u8().unwrap(), 11);
    let tag = nbt::read_named_optional(&mut r).unwrap().unwrap();
    assert_eq!(tag.get("color"), Some(&nbt::Tag::Int(14)));
}

#[test]
fn commands_are_completed_here() {
    let mut step = V1_13To1_12_2::new();
    let mut w = Writer::new();
    w.varint(2).u8(0).varint(1).varint(1).u8(1 | 0x04).varint(0).string("help").varint(0);
    assert!(clientbound(&mut step, COMMANDS, w.into_inner()).is_empty());
    let mut w = Writer::new();
    w.string("/he").bool(false).bool(false);
    assert!(serverbound(&mut step, 1, w.into_inner()).is_empty());
    let answers = step.take_answers();
    assert_eq!(answers[0].id, 14);
    let mut r = Reader::new(&answers[0].payload);
    assert_eq!(r.varint().unwrap(), 1);
    assert_eq!(r.string().unwrap(), "/help");
}

#[test]
fn book_writing_and_trades_go_over_plugin_channels() {
    let mut step = V1_13To1_12_2::new();
    let mut w = Writer::new();
    w.string("MC|TrSel").i32(2);
    let out = serverbound(&mut step, 9, w.into_inner());
    assert_eq!((out[0].id, out[0].payload.clone()), (SELECT_TRADE, vec![2]));
    let mut w = Writer::new();
    w.string("MC|Brand").string("vanilla");
    let out = serverbound(&mut step, 9, w.into_inner());
    let mut r = Reader::new(&out[0].payload);
    assert_eq!((out[0].id, r.string().unwrap()), (10, "minecraft:brand"));
    let mut w = Writer::new();
    w.string("minecraft:book_open").varint(0);
    let out = clientbound(&mut step, CUSTOM_PAYLOAD, w.into_inner());
    let mut r = Reader::new(&out[0].payload);
    assert_eq!((out[0].id, r.string().unwrap()), (OLD_CUSTOM_PAYLOAD, "MC|BOpen"));
}

#[test]
fn teams_and_objectives_have_plain_text() {
    let mut step = V1_13To1_12_2::new();
    let mut w = Writer::new();
    w.string("red").u8(0).string(r#"{"text":"Red"}"#).u8(3).string("always").string("always").varint(12).string(r#"{"text":"[R] ","color":"red"}"#).string(r#"{"text":""}"#).varint(1).string("Steve");
    let out = clientbound(&mut step, TEAMS, w.into_inner());
    let mut r = Reader::new(&out[0].payload);
    assert_eq!(r.string().unwrap(), "red");
    assert_eq!(r.u8().unwrap(), 0);
    assert_eq!((r.string().unwrap(), r.string().unwrap(), r.string().unwrap()), ("Red", "§c[R] ", ""));
    assert_eq!((r.u8().unwrap(), r.string().unwrap(), r.string().unwrap(), r.i8().unwrap()), (3, "always", "always", 12));
    assert_eq!((r.varint().unwrap(), r.string().unwrap()), (1, "Steve"));
}

#[test]
fn custom_statistics_are_named() {
    let mut step = V1_13To1_12_2::new();
    let mut w = Writer::new();
    w.varint(2).varint(8).varint(5).varint(120).varint(8).varint(3).varint(1);
    let out = clientbound(&mut step, STATISTICS, w.into_inner());
    let mut r = Reader::new(&out[0].payload);
    assert_eq!(r.varint().unwrap(), 1);
    assert_eq!((r.string().unwrap(), r.varint().unwrap()), ("stat.walkOneCm", 120));
}

#[test]
fn keep_alives_are_varints_for_1_12_1() {
    let mut step = V1_12_2To1_12_1;
    let mut out = Vec::new();
    step.clientbound(State::Play, &mut Packet::new(KEEP_ALIVE_CB, 300i64.to_be_bytes().to_vec()), &mut out).unwrap();
    assert_eq!(out[0].payload, vec![0xac, 0x02]);
    let mut back = Vec::new();
    step.serverbound(State::Play, &mut Packet::new(KEEP_ALIVE_SB, vec![0xac, 0x02]), &mut back).unwrap();
    assert_eq!(back[0].payload, 300i64.to_be_bytes().to_vec());
}

#[test]
fn ids_move_for_1_12() {
    let mut step = V1_12_1To1_12;
    let mut out = Vec::new();
    step.clientbound(State::Play, &mut Packet::new(43, vec![1]), &mut out).unwrap();
    assert!(out.is_empty());
    step.clientbound(State::Play, &mut Packet::new(44, vec![1]), &mut out).unwrap();
    step.clientbound(State::Play, &mut Packet::new(31, vec![1]), &mut out).unwrap();
    assert_eq!(out.iter().map(|p| p.id).collect::<Vec<_>>(), vec![43, 31]);
    let mut back = Vec::new();
    for id in [0, 1, 2, 12, 18, 19, 32] {
        step.serverbound(State::Play, &mut Packet::new(id, vec![]), &mut back).unwrap();
    }
    // 18 steers a boat in 1.12 (17 in 1.12.1); 19 is the abilities in both
    assert_eq!(back.iter().map(|p| p.id).collect::<Vec<_>>(), vec![0, 1, 11, 17, 19, 32]);
}
