//! What it takes to move a game older than 1.20.2 between servers.
//!
//! Those games have no configuration phase to go back to. Instead, once the
//! proxy has logged the player in to the new server, it lets the new server's
//! join packet through to the game, which makes the game drop its world (and
//! the scoreboard that belongs to it) and take the new server's entity id for
//! the player. A respawn right after it makes sure the game really starts the
//! world afresh: before 1.16 it ignores a respawn into the dimension it is
//! already in, so the join packet names another dimension and the respawn the
//! real one.
//!
//! What the game keeps across a join packet (the player list, boss bars and
//! titles) the proxy takes away itself. For the player list that means
//! remembering who each server added.

use titan_protocol::{Reader, WriteExt};
use uuid::Uuid;

use crate::ids::Ids;

type Result<T> = std::result::Result<T, ()>;

fn at(body: &[u8], r: &Reader) -> usize {
    body.len() - r.remaining()
}

fn string(r: &mut Reader) -> Result<String> {
    r.read_string(32767).map_err(drop)
}

fn varint(r: &mut Reader) -> Result<i32> {
    r.read_varint().map_err(drop)
}

fn bytes(r: &mut Reader, n: usize) -> Result<()> {
    r.read_bytes(n).map(drop).map_err(drop)
}

fn byte_array(r: &mut Reader) -> Result<()> {
    let n = varint(r)?;
    bytes(r, usize::try_from(n).map_err(drop)?)
}

/// Skips a named NBT tag (the root of NBT in these versions).
fn skip_nbt(r: &mut Reader) -> Result<()> {
    let kind = r.read_u8().map_err(drop)?;
    if kind == 0 {
        return Ok(());
    }
    let name = r.read_u16().map_err(drop)?;
    bytes(r, usize::from(name))?;
    skip_payload(r, kind, 0)
}

fn skip_payload(r: &mut Reader, kind: u8, depth: u32) -> Result<()> {
    if depth > 512 {
        return Err(());
    }
    let length = |r: &mut Reader| usize::try_from(r.read_i32().map_err(drop)?).map_err(drop);
    match kind {
        1 => bytes(r, 1),
        2 => bytes(r, 2),
        3 | 5 => bytes(r, 4),
        4 | 6 => bytes(r, 8),
        7 => {
            let n = length(r)?;
            bytes(r, n)
        }
        8 => {
            let n = r.read_u16().map_err(drop)?;
            bytes(r, usize::from(n))
        }
        9 => {
            let inner = r.read_u8().map_err(drop)?;
            for _ in 0..length(r)? {
                skip_payload(r, inner, depth + 1)?;
            }
            Ok(())
        }
        10 => loop {
            let inner = r.read_u8().map_err(drop)?;
            if inner == 0 {
                return Ok(());
            }
            let name = r.read_u16().map_err(drop)?;
            bytes(r, usize::from(name))?;
            skip_payload(r, inner, depth + 1)?;
        },
        11 => {
            let n = length(r)?;
            bytes(r, n.checked_mul(4).ok_or(())?)
        }
        12 => {
            let n = length(r)?;
            bytes(r, n.checked_mul(8).ok_or(())?)
        }
        _ => Err(()),
    }
}

/// The new server's join packet as the game should get it on a move, and
/// the respawn to send right after it. `None` if the packet cannot be read,
/// in which case it is passed on as it is.
pub fn switch(protocol: i32, join: &[u8]) -> Option<(Vec<u8>, Vec<u8>)> {
    if protocol < 735 { before_1_16(protocol, join) } else { from_1_16(protocol, join) }.ok()
}

fn before_1_16(protocol: i32, body: &[u8]) -> Result<(Vec<u8>, Vec<u8>)> {
    let mut r = Reader::new(body);
    r.read_i32().map_err(drop)?; // the player's entity id
    let game_mode = r.read_u8().map_err(drop)? & 0x07; // without the hardcore bit
    let wide = protocol >= 108; // the dimension is an int from 1.9.1, a byte before
    let dimension = if wide { r.read_i32().map_err(drop)? } else { i32::from(r.read_u8().map_err(drop)? as i8) };
    let difficulty = if protocol <= 404 { Some(r.read_u8().map_err(drop)?) } else { None };
    let seed = if protocol >= 573 { Some(r.read_i64().map_err(drop)?) } else { None };
    r.read_u8().map_err(drop)?; // most players
    let level_type = r.read_string(16).map_err(drop)?;

    // The join names another dimension, so the respawn into the real one is a change.
    let other: i32 = if dimension == 0 { -1 } else { 0 };
    let mut join = body.to_vec();
    if wide {
        join[5..9].copy_from_slice(&other.to_be_bytes());
    } else {
        join[5] = other as u8;
    }
    let mut respawn = Vec::with_capacity(32);
    respawn.write_i32(dimension);
    if let Some(difficulty) = difficulty {
        respawn.push(difficulty);
    }
    if let Some(seed) = seed {
        respawn.write_i64(seed);
    }
    respawn.push(game_mode);
    respawn.write_string(&level_type);
    Ok((join, respawn))
}

fn from_1_16(protocol: i32, body: &[u8]) -> Result<(Vec<u8>, Vec<u8>)> {
    let mut r = Reader::new(body);
    r.read_i32().map_err(drop)?; // the player's entity id
    let game_mode = if protocol >= 751 {
        r.read_bool().map_err(drop)?; // hardcore
        r.read_u8().map_err(drop)?
    } else {
        r.read_u8().map_err(drop)? & 0x07
    };
    let previous_game_mode = r.read_u8().map_err(drop)?;
    for _ in 0..varint(&mut r)? {
        string(&mut r)?; // the server's worlds
    }
    skip_nbt(&mut r)?; // its registries
    // 1.16.2 to 1.18.2 give the dimension type in full, then the world's name;
    // the others the dimension type's name and the world's name.
    let dimension_start = at(body, &r);
    if (751..759).contains(&protocol) {
        skip_nbt(&mut r)?;
    } else {
        string(&mut r)?;
    }
    string(&mut r)?;
    let dimension = &body[dimension_start..at(body, &r)];
    let seed = r.read_i64().map_err(drop)?;
    if protocol >= 751 {
        varint(&mut r)?; // most players
    } else {
        r.read_u8().map_err(drop)?;
    }
    varint(&mut r)?; // view distance
    if protocol >= 757 {
        varint(&mut r)?; // simulation distance
    }
    r.read_bool().map_err(drop)?; // reduced debug info
    r.read_bool().map_err(drop)?; // respawn screen
    let debug = r.read_bool().map_err(drop)?;
    let flat = r.read_bool().map_err(drop)?;
    let death_start = at(body, &r);
    if protocol >= 759 && r.read_bool().map_err(drop)? {
        string(&mut r)?;
        r.read_i64().map_err(drop)?;
    }
    let death = &body[death_start..at(body, &r)];
    let portal_cooldown = if protocol >= 763 { varint(&mut r)? } else { 0 };

    let mut respawn = Vec::with_capacity(dimension.len() + death.len() + 24);
    respawn.extend_from_slice(dimension);
    respawn.write_i64(seed);
    respawn.push(game_mode);
    respawn.push(previous_game_mode);
    respawn.write_bool(debug);
    respawn.write_bool(flat);
    // Keep nothing of the old player (a bool before 1.19.3, flags after).
    respawn.push(0);
    respawn.extend_from_slice(death);
    if protocol >= 763 {
        respawn.write_varint(portal_cooldown);
    }
    Ok((body.to_vec(), respawn))
}

/// Who a player list packet adds to the list and takes off it.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct ListChange {
    pub added: Vec<Uuid>,
    pub removed: Vec<Uuid>,
}

/// Reads a player list packet of a version before 1.20.2 (`id` says which
/// of the packets it is). Empty if it cannot be read.
pub fn list_change(ids: &Ids, protocol: i32, id: i32, body: &[u8]) -> ListChange {
    let read = if id == ids.c_player_info {
        old_list(protocol, body)
    } else if id == ids.c_player_info_update {
        list_update(body)
    } else {
        list_remove(body)
    };
    read.unwrap_or_default()
}

/// The one player list packet before 1.19.3: an action, then players.
fn old_list(protocol: i32, body: &[u8]) -> Result<ListChange> {
    let mut r = Reader::new(body);
    let action = varint(&mut r)?;
    let mut change = ListChange::default();
    for _ in 0..varint(&mut r)? {
        let uuid = r.read_uuid().map_err(drop)?;
        match action {
            0 => {
                string(&mut r)?; // name
                for _ in 0..varint(&mut r)? {
                    string(&mut r)?;
                    string(&mut r)?;
                    if r.read_bool().map_err(drop)? {
                        string(&mut r)?;
                    }
                }
                varint(&mut r)?; // game mode
                varint(&mut r)?; // ping
                if r.read_bool().map_err(drop)? {
                    string(&mut r)?; // name shown
                }
                if protocol >= 759 && r.read_bool().map_err(drop)? {
                    r.read_i64().map_err(drop)?; // chat key
                    byte_array(&mut r)?;
                    byte_array(&mut r)?;
                }
                change.added.push(uuid);
            }
            1 | 2 => {
                varint(&mut r)?;
            }
            3 => {
                if r.read_bool().map_err(drop)? {
                    string(&mut r)?;
                }
            }
            4 => change.removed.push(uuid),
            _ => return Err(()),
        }
    }
    Ok(change)
}

/// 1.19.3 to 1.20.1's update: the actions as bits, then each player with what
/// each action needs. Only players being added matter here.
fn list_update(body: &[u8]) -> Result<ListChange> {
    let mut r = Reader::new(body);
    let actions = r.read_u8().map_err(drop)?;
    let mut change = ListChange::default();
    if actions & 1 == 0 {
        return Ok(change);
    }
    for _ in 0..varint(&mut r)? {
        change.added.push(r.read_uuid().map_err(drop)?);
        string(&mut r)?; // name
        for _ in 0..varint(&mut r)? {
            string(&mut r)?;
            string(&mut r)?;
            if r.read_bool().map_err(drop)? {
                string(&mut r)?;
            }
        }
        if actions & 2 != 0 && r.read_bool().map_err(drop)? {
            r.read_uuid().map_err(drop)?; // chat session
            r.read_i64().map_err(drop)?;
            byte_array(&mut r)?;
            byte_array(&mut r)?;
        }
        if actions & 4 != 0 {
            varint(&mut r)?; // game mode
        }
        if actions & 8 != 0 {
            r.read_bool().map_err(drop)?; // listed
        }
        if actions & 16 != 0 {
            varint(&mut r)?; // ping
        }
        if actions & 32 != 0 && r.read_bool().map_err(drop)? {
            string(&mut r)?; // name shown
        }
    }
    Ok(change)
}

fn list_remove(body: &[u8]) -> Result<ListChange> {
    let mut r = Reader::new(body);
    let mut change = ListChange::default();
    for _ in 0..varint(&mut r)? {
        change.removed.push(r.read_uuid().map_err(drop)?);
    }
    Ok(change)
}

/// The packet that takes these players off the list: `(id, body)`.
pub fn list_clear(ids: &Ids, players: &[Uuid]) -> (i32, Vec<u8>) {
    let mut body = Vec::with_capacity(players.len() * 16 + 4);
    let id = if ids.c_player_info >= 0 {
        body.write_varint(4); // remove
        ids.c_player_info
    } else {
        ids.c_player_info_remove
    };
    body.write_varint(players.len() as i32);
    players.iter().for_each(|uuid| body.write_uuid(*uuid));
    (id, body)
}

/// The packet that takes a title off the screen: `(id, body)`.
pub fn title_reset(ids: &Ids, protocol: i32) -> (i32, Vec<u8>) {
    if ids.c_title >= 0 {
        // The reset action: 4 before 1.11, which added the action bar before it.
        (ids.c_title, vec![if protocol < 315 { 4 } else { 5 }])
    } else {
        (ids.c_clear_titles, vec![1])
    }
}

/// A chat line from the proxy, as the game's version reads it: in chat, not
/// above the hotbar. `component` is JSON text, as these versions take it.
pub fn chat(protocol: i32, component: &[u8]) -> Vec<u8> {
    let mut body = Vec::with_capacity(component.len() + 17);
    body.extend_from_slice(component);
    match protocol {
        ..735 => body.push(0), // position: chat
        735..759 => {
            body.push(1); // position: system
            body.write_uuid(Uuid::nil());
        }
        759 => body.write_varint(1), // the system chat type
        _ => body.push(0),           // not above the hotbar
    }
    body
}

/// Words above the hotbar, as the game's version reads them.
pub fn action_bar(protocol: i32, component: &[u8]) -> Vec<u8> {
    let mut body = component.to_vec();
    match protocol {
        ..735 => body.push(2),
        735..759 => {
            body.push(2);
            body.write_uuid(Uuid::nil());
        }
        759 => body.write_varint(2),
        _ => body.push(1),
    }
    body
}

/// A title's packets, in the order they are sent: its times, the smaller line, the title.
pub fn title(ids: &Ids, protocol: i32, title: &[u8], subtitle: Option<&[u8]>, times: [i32; 3]) -> Vec<(i32, Vec<u8>)> {
    let mut waits = Vec::with_capacity(12);
    times.iter().for_each(|&t| waits.write_i32(t));
    if ids.c_title >= 0 {
        // One packet with an action before it. (1.11 put the action bar in before the times.)
        let with = |action: u8, rest: &[u8]| (ids.c_title, [&[action], rest].concat());
        return std::iter::once(with(if protocol < 315 { 2 } else { 3 }, &waits)).chain(subtitle.map(|s| with(1, s))).chain([with(0, title)]).collect();
    }
    let id = title_id(ids, protocol);
    std::iter::once((id + 1, waits)).chain(subtitle.map(|s| (id - 2, s.to_vec()))).chain([(id, title.to_vec())]).collect()
}

/// The number of the title packet from 1.17, by those of its neighbours in the game's list
/// (which goes by name: subtitle, time, title, title times, two for sounds, then
/// `start_configuration` from 1.20.2, `stop_sound` and `system_chat` from 1.19).
fn title_id(ids: &Ids, protocol: i32) -> i32 {
    match protocol {
        ..757 => 89,
        757 | 758 => 90,
        759..764 => ids.c_system_chat - 5,
        _ => ids.c_start_configuration - 4,
    }
}

/// A plugin channel the game names its brand on.
pub fn is_brand(channel: &str) -> bool {
    channel == "minecraft:brand" || channel == "MC|Brand"
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids::for_protocol;

    #[test]
    fn titles_have_the_games_own_numbers() {
        // Known from the translations between versions, and 26.4.1's own list.
        for (protocol, known) in [(755, 89), (758, 90), (765, 99), (766, 101), (768, 108), (770, 107), (773, 112), (777, 116), (779, 117)] {
            let got = title(for_protocol(protocol).unwrap(), protocol, b"t", Some(b"s"), [1, 2, 3]);
            assert_eq!(got.iter().map(|p| p.0 - known).collect::<Vec<_>>(), [1, -2, 0], "{protocol}");
        }
        let old = title(for_protocol(340).unwrap(), 340, b"t", None, [1, 2, 3]);
        assert_eq!(old, vec![(72, vec![3, 0, 0, 0, 1, 0, 0, 0, 2, 0, 0, 0, 3]), (72, b"\0t".to_vec())]);
    }

    #[test]
    fn a_join_before_1_16_names_another_dimension_and_the_respawn_the_real_one() {
        // 1.8: entity, game mode (hardcore), dimension byte, difficulty, most players, level type, debug.
        let mut join = vec![0, 0, 0, 7, 0x09, 0, 2, 20];
        join.write_string("default");
        join.push(0);
        let (sent, respawn) = switch(47, &join).unwrap();
        assert_eq!(sent[6..], join[6..]);
        assert_eq!(sent[5] as i8, -1);
        let mut expected = Vec::new();
        expected.write_i32(0);
        expected.extend([2, 1]);
        expected.write_string("default");
        assert_eq!(respawn, expected);

        // 1.15.2: the dimension is an int, with no difficulty and a seed.
        let mut join = vec![0, 0, 0, 7, 0];
        join.write_i32(-1);
        join.write_i64(99);
        join.push(20);
        join.write_string("flat");
        join.write_varint(10);
        join.extend([0, 1]);
        let (sent, respawn) = switch(578, &join).unwrap();
        assert_eq!(i32::from_be_bytes(sent[5..9].try_into().unwrap()), 0);
        let mut expected = Vec::new();
        expected.write_i32(-1);
        expected.write_i64(99);
        expected.push(0);
        expected.write_string("flat");
        assert_eq!(respawn, expected);
    }

    fn nbt_compound(out: &mut Vec<u8>) {
        out.push(10);
        out.extend([0, 0]);
        out.push(8); // a string
        out.extend([0, 1, b'k']);
        out.extend([0, 2, b'h', b'i']);
        out.push(9); // a list of ints
        out.extend([0, 1, b'l', 3, 0, 0, 0, 2, 0, 0, 0, 1, 0, 0, 0, 2]);
        out.push(0);
    }

    #[test]
    fn a_join_from_1_16_is_kept_and_followed_by_a_matching_respawn() {
        // 1.18.2: the dimension type is NBT, then the world's name.
        let mut join = vec![0, 0, 0, 7, 0, 1, 255];
        join.write_varint(1);
        join.write_string("minecraft:overworld");
        nbt_compound(&mut join);
        let start = join.len();
        nbt_compound(&mut join);
        join.write_string("minecraft:the_nether");
        let dimension = join[start..].to_vec();
        join.write_i64(5);
        join.write_varint(20);
        join.write_varint(10);
        join.write_varint(8);
        join.extend([0, 1, 0, 1]);
        let (sent, respawn) = switch(758, &join).unwrap();
        assert_eq!(sent, join);
        let mut expected = dimension.clone();
        expected.write_i64(5);
        expected.extend([1, 255, 0, 1, 0]);
        assert_eq!(respawn, expected);

        // 1.20.1: names for both, then where the player died and the portal cooldown.
        let mut join = vec![0, 0, 0, 7, 1, 2, 255];
        join.write_varint(0);
        nbt_compound(&mut join);
        join.write_string("minecraft:the_end");
        join.write_string("minecraft:the_end");
        join.write_i64(5);
        join.write_varint(20);
        join.write_varint(10);
        join.write_varint(8);
        join.extend([0, 1, 0, 0, 1]);
        join.write_string("minecraft:overworld");
        join.write_i64(123);
        join.write_varint(4);
        let (_, respawn) = switch(763, &join).unwrap();
        let mut expected = Vec::new();
        expected.write_string("minecraft:the_end");
        expected.write_string("minecraft:the_end");
        expected.write_i64(5);
        expected.extend([2, 255, 0, 0, 0, 1]);
        expected.write_string("minecraft:overworld");
        expected.write_i64(123);
        expected.write_varint(4);
        assert_eq!(respawn, expected);

        assert!(switch(763, &[0, 0, 0]).is_none(), "something unreadable is left alone");
    }

    #[test]
    fn the_player_list_is_followed_in_both_of_its_forms() {
        let (a, b) = (Uuid::from_u128(1), Uuid::from_u128(2));
        let ids = for_protocol(340).unwrap();
        let mut add = Vec::new();
        add.write_varint(0);
        add.write_varint(2);
        for (uuid, name) in [(a, "Amy"), (b, "Bob")] {
            add.write_uuid(uuid);
            add.write_string(name);
            add.write_varint(1);
            add.write_string("textures");
            add.write_string("abc");
            add.write_bool(true);
            add.write_string("sig");
            add.write_varint(0);
            add.write_varint(50);
            add.write_bool(false);
        }
        assert_eq!(list_change(ids, 340, ids.c_player_info, &add).added, [a, b]);
        let (id, clear) = list_clear(ids, &[a]);
        assert_eq!(id, ids.c_player_info);
        assert_eq!(list_change(ids, 340, id, &clear).removed, [a]);

        let ids = for_protocol(763).unwrap();
        // Added, with a chat session, a game mode and no name shown.
        let mut update = vec![0b100111];
        update.write_varint(1);
        update.write_uuid(b);
        update.write_string("Bob");
        update.write_varint(0);
        update.write_bool(true);
        update.write_uuid(Uuid::from_u128(9));
        update.write_i64(0);
        update.write_varint(1);
        update.push(0);
        update.write_varint(1);
        update.push(0);
        update.write_varint(1);
        update.write_bool(false);
        assert_eq!(list_change(ids, 763, ids.c_player_info_update, &update).added, [b]);
        assert_eq!(list_change(ids, 763, ids.c_player_info_update, &[4, 1]).added, Vec::<Uuid>::new(), "no one added");
        let (id, clear) = list_clear(ids, &[a, b]);
        assert_eq!(id, ids.c_player_info_remove);
        assert_eq!(list_change(ids, 763, id, &clear).removed, [a, b]);
    }
}
