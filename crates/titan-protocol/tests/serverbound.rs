//! Packets as the game's own client encoder writes them (26.4), decoded by
//! Titan. The fixture lines are `name hex`, the hex starting with the packet id.

use titan_protocol::packet::{Decode, Packet};
use titan_protocol::packets::play::*;
use titan_protocol::reader::Reader;

fn body(name: &str, id: i32) -> Vec<u8> {
    let line = include_str!("serverbound_fixtures.txt").lines().find(|l| l.split(' ').next() == Some(name)).unwrap_or_else(|| panic!("no fixture {name}"));
    let hex = line.split(' ').nth(1).unwrap();
    let bytes: Vec<u8> = (0..hex.len() / 2).map(|i| u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).unwrap()).collect();
    assert_eq!(i32::from(bytes[0]), id, "{name}: packet id");
    bytes[1..].to_vec()
}

fn decode<T: Decode + Packet>(name: &str) -> T {
    let bytes = body(name, T::ID);
    let mut r = Reader::new(&bytes);
    T::decode(&mut r).unwrap_or_else(|e| panic!("{name}: {e}"))
}

#[test]
fn movement() {
    let mv = PlayerMove::decode(serverbound::MOVE_PLAYER_POS, &body("MovePos", serverbound::MOVE_PLAYER_POS)).unwrap();
    assert_eq!((mv.position, mv.rotation, mv.on_ground), (Some((1.5, 70.0, -2.5)), None, true));
    let mv = PlayerMove::decode(serverbound::MOVE_PLAYER_POS_ROT, &body("MovePosRot", serverbound::MOVE_PLAYER_POS_ROT)).unwrap();
    assert_eq!((mv.position, mv.rotation, mv.on_ground), (Some((1.5, 70.0, -2.5)), Some((90.0, 10.0)), false));
    let mv = PlayerMove::decode(serverbound::MOVE_PLAYER_ROT, &body("MoveRot", serverbound::MOVE_PLAYER_ROT)).unwrap();
    assert_eq!((mv.position, mv.rotation, mv.on_ground), (None, Some((90.0, 10.0)), true));
    let mv = PlayerMove::decode(serverbound::MOVE_PLAYER_STATUS_ONLY, &body("MoveStatus", serverbound::MOVE_PLAYER_STATUS_ONLY)).unwrap();
    assert_eq!((mv.position, mv.rotation, mv.on_ground), (None, None, true));
}

#[test]
fn digging_and_using() {
    let a: PlayerAction = decode("PlayerActionStart");
    assert_eq!((a.action, a.pos, a.face, a.sequence), (BlockAction::StartDestroy, (1, 70, -2), 1, 9));
    let a: PlayerAction = decode("PlayerActionStop");
    assert_eq!((a.action, a.pos, a.face, a.sequence), (BlockAction::StopDestroy, (1, 70, -2), 2, 10));
    let a: PlayerAction = decode("PlayerActionRelease");
    assert_eq!(a.action, BlockAction::Other(RELEASE_USE_ITEM));
    let u: UseItemOn = decode("UseItemOn");
    assert_eq!((u.off_hand, u.pos, u.face, u.cursor, u.inside, u.sequence), (false, (1, 70, -2), 5, [0.25, 0.5, 0.25], false, 12));
    let u: UseItemOn = decode("UseItemOnOff");
    assert_eq!((u.off_hand, u.face, u.cursor, u.inside, u.sequence), (true, 1, [0.25, 1.0, 0.25], true, 13));
    let u: UseItem = decode("UseItem");
    assert_eq!((u.off_hand, u.sequence, u.yaw, u.pitch), (false, 14, 90.0, 10.0));
}

#[test]
fn the_rest() {
    assert_eq!(decode::<KeepAliveResponse>("KeepAlive").id, 12345);
    assert_eq!(decode::<SetCarriedItem>("SetCarriedItem").slot, 4);
    assert!(decode::<PlayerInput>("PlayerInputSneak").sneaking());
    let input = decode::<PlayerInput>("PlayerInputSprintFwd");
    assert!(!input.sneaking() && input.flags == PlayerInput::FORWARD | PlayerInput::SPRINT);
    let _: Punch = decode("Punch");
    let s: UpdateSign = decode("SignUpdate");
    assert_eq!((s.pos, s.front, s.lines), ((1, 70, -2), false, ["a".to_owned(), "bb".to_owned(), String::new(), "dddd".to_owned()]));
    assert_eq!(decode::<ChatCommand>("ChatCommand").command, "gamemode creative");
    assert_eq!(decode::<ContainerCloseRequest>("ContainerClose").window, 3);
    assert_eq!(decode::<ClientCommand>("ClientCommand").action, 0);
    assert_eq!(decode::<Attack>("Attack").entity_id, 300);
    let c: ChatMessage = decode("ChatMessage");
    assert_eq!((c.message.as_str(), c.timestamp_millis, c.salt, c.signed), ("hello", 1000, 5, false));
    assert!(decode::<ClientAbilities>("Abilities").flying);
    let bytes = body("CreativeSlotEmpty", SetCreativeModeSlot::ID);
    let slot = SetCreativeModeSlot::decode(&mut Reader::new(&bytes)).unwrap();
    assert_eq!((slot.slot, slot.item), (36, None));
}
