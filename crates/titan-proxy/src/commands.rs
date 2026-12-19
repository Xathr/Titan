//! Making the proxy's own commands complete in the game as a server's do.
//!
//! A server tells a player's game which commands there are as a tree: the
//! game uses it to suggest and complete what is typed, and marks anything
//! not in it as unknown. The proxy adds its own commands to the tree as it
//! goes past, with each server's name as a word after `/server`, so the game
//! completes them by itself with nothing more to ask.

use titan_protocol::WriteExt;

use crate::config::Config;
use crate::wire::{put_varint, varint_whole};

const LITERAL: u8 = 0b001;
const ARGUMENT: u8 = 0b010;
const RUNS: u8 = 0b100;
/// `brigadier:string` in the game's list of argument kinds, the same in every version taken.
const STRING: i32 = 5;
/// The two ways a string argument is read that are used here.
const ONE_WORD: i32 = 0;
const REST_OF_LINE: i32 = 2;

/// A word that can be typed, with the nodes that may follow it.
fn literal(out: &mut Vec<u8>, name: &str, children: std::ops::Range<i32>) {
    out.push(LITERAL | RUNS);
    put_varint(out, children.len() as i32);
    children.for_each(|child| put_varint(out, child));
    out.write_string(name);
}

/// Something typed freely (a player's name, a message), with the nodes that may follow it.
fn argument(out: &mut Vec<u8>, name: &str, how: i32, runs: bool, children: std::ops::Range<i32>) {
    out.push(ARGUMENT | if runs { RUNS } else { 0 });
    put_varint(out, children.len() as i32);
    children.for_each(|child| put_varint(out, child));
    out.write_string(name);
    put_varint(out, STRING);
    put_varint(out, how);
}

/// The body of a command tree packet with the proxy's commands added.
/// `admin` adds the commands only admins may use.
/// `None` if the tree is not laid out the way the game and the usual servers
/// write it (root first), in which case it is passed on as it came: the
/// commands still work, they just are not suggested.
pub fn with_proxy_commands(body: &[u8], config: &Config, admin: bool) -> Option<Vec<u8>> {

    let (count, mut at) = varint_whole(body).ok()?;
    // The first node must be the root, and the packet must end by saying so.
    if body.get(at)? & 0b11 != 0 || *body.last()? != 0 || count < 1 {
        return None;
    }
    let flags = body[at];
    at += 1;
    let (children, used) = varint_whole(body.get(at..)?).ok()?;
    at += used;
    let children_start = at;
    for _ in 0..children {
        at += varint_whole(body.get(at..)?).ok()?.1;
    }
    let (old_children, rest) = (&body[children_start..at], &body[at..body.len() - 1]);

    // The new nodes go after all the others, so no existing number changes.
    let mut added = Vec::new();
    let mut top = Vec::new();
    let mut next = count;
    if config.command_on("server") {
        let names = config.servers.keys().chain(config.groups.keys()).filter(|name| !name.contains(' ') && config.may_choose(name, admin));
        let first = next + 1;
        let last = first + names.clone().count() as i32;
        top.push(next);
        literal(&mut added, "server", first..last);
        names.for_each(|name| literal(&mut added, name, 0..0));
        next = last;
    }
    for name in ["hub", "lobby", "glist"] {
        if config.command_on(name) && (admin || name != "glist") {
            top.push(next);
            literal(&mut added, name, 0..0);
            next += 1;
        }
    }
    // A word that must be followed by one thing typed freely: /find <player>, /alert <message>.
    for (name, what, how) in [("find", "player", ONE_WORD), ("alert", "message", REST_OF_LINE)] {
        if admin && config.command_on(name) {
            top.push(next);
            added.push(LITERAL);
            added.push(1);
            put_varint(&mut added, next + 1);
            added.write_string(name);
            argument(&mut added, what, how, true, 0..0);
            next += 2;
        }
    }
    if admin && config.command_on("send") {
        // /send <player|all> <server>
        top.push(next);
        added.push(LITERAL);
        added.push(1);
        put_varint(&mut added, next + 1);
        added.write_string("send");
        let names = config.servers.keys().chain(config.groups.keys()).filter(|name| !name.contains(' '));
        let first = next + 2;
        let last = first + names.clone().count() as i32;
        argument(&mut added, "player", ONE_WORD, false, first..last);
        names.for_each(|name| literal(&mut added, name, 0..0));
        next = last;
    }
    if top.is_empty() {
        return None;
    }

    let mut out = Vec::with_capacity(body.len() + added.len() + 16);
    put_varint(&mut out, next);
    out.push(flags);
    put_varint(&mut out, children + top.len() as i32);
    out.extend_from_slice(old_children);
    top.iter().for_each(|&index| put_varint(&mut out, index));
    out.extend_from_slice(rest);
    out.extend_from_slice(&added);
    out.push(0);
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A tree as a server sends it: the root, then `/help`.
    pub fn small_tree() -> Vec<u8> {
        let mut tree = vec![2, 0, 1, 1];
        literal(&mut tree, "help", 0..0);
        tree.push(0);
        tree
    }

    #[test]
    fn the_proxys_commands_join_the_servers_tree() {
        let mut config = Config::default();
        config.servers.insert("survival".to_owned(), "h:1".to_owned());
        let tree = with_proxy_commands(&small_tree(), &config, false).unwrap();
        let mut expected = vec![7, 0, 4, 1, 2, 5, 6];
        literal(&mut expected, "help", 0..0);
        literal(&mut expected, "server", 3..5);
        literal(&mut expected, "lobby", 0..0);
        literal(&mut expected, "survival", 0..0);
        literal(&mut expected, "hub", 0..0);
        literal(&mut expected, "lobby", 0..0);
        expected.push(0);
        assert_eq!(tree, expected);

        // Only what is switched on is added.
        // A server kept for admins is not offered to anyone else.
        config.restricted_servers = vec!["survival".to_owned()];
        let tree = with_proxy_commands(&small_tree(), &config, false).unwrap();
        assert_eq!(tree[0], 6);
        assert!(!String::from_utf8_lossy(&tree).contains("survival"));

        // Only what is switched on is added.
        config.server_command = false;
        let tree = with_proxy_commands(&small_tree(), &config, false).unwrap();
        assert_eq!(tree[..6], [4, 0, 3, 1, 2, 3]);
        config.hub_command = false;
        assert_eq!(with_proxy_commands(&small_tree(), &config, false), None);

        // Commands switched off one by one are left out too.
        config.hub_command = true;
        config.disabled_commands = vec!["hub".to_owned()];
        let tree = with_proxy_commands(&small_tree(), &config, false).unwrap();
        assert_eq!(tree[..5], [3, 0, 2, 1, 2], "only /lobby is added");
        config.hub_command = false;
        config.disabled_commands.clear();

        // Admins get their own commands as well: four of them, nine nodes with two servers.
        let tree = with_proxy_commands(&small_tree(), &config, true).unwrap();
        assert_eq!(tree[..8], [11, 0, 5, 1, 2, 3, 5, 7]);
        let mut send = vec![LITERAL, 1, 8];
        send.write_string("send");
        argument(&mut send, "player", ONE_WORD, false, 9..11);
        assert!(tree.windows(send.len()).any(|w| w == send), "/send <player> <server>");
        let mut alert = Vec::new();
        argument(&mut alert, "message", REST_OF_LINE, true, 0..0);
        assert!(tree.windows(alert.len()).any(|w| w == alert), "/alert takes the rest of the line");
    }

    #[test]
    fn a_tree_laid_out_another_way_is_left_alone() {
        let config = Config::default();
        // The root is said to be node 1.
        let mut other = small_tree();
        *other.last_mut().unwrap() = 1;
        assert_eq!(with_proxy_commands(&other, &config, false), None);
        // The first node is not a root.
        let mut other = small_tree();
        other[1] = LITERAL;
        assert_eq!(with_proxy_commands(&other, &config, false), None);
        assert_eq!(with_proxy_commands(&[], &config, false), None);
        assert_eq!(with_proxy_commands(&[1, 0, 5, 1], &config, false), None, "cut short");
    }
}
