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
const RUNS: u8 = 0b100;

/// A word that can be typed, with the nodes that may follow it.
fn literal(out: &mut Vec<u8>, name: &str, children: std::ops::Range<i32>) {
    out.push(LITERAL | RUNS);
    put_varint(out, children.len() as i32);
    children.for_each(|child| put_varint(out, child));
    out.write_string(name);
}

/// The body of a command tree packet with the proxy's commands added.
/// `None` if the tree is not laid out the way the game and the usual servers
/// write it (root first), in which case it is passed on as it came: the
/// commands still work, they just are not suggested.
pub fn with_proxy_commands(body: &[u8], config: &Config) -> Option<Vec<u8>> {
    if !config.server_command && !config.hub_command {
        return None;
    }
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
    if config.server_command {
        let names = config.servers.keys().filter(|name| !name.contains(' '));
        let first = next + 1;
        let last = first + names.clone().count() as i32;
        top.push(next);
        literal(&mut added, "server", first..last);
        names.for_each(|name| literal(&mut added, name, 0..0));
        next = last;
    }
    if config.hub_command {
        for name in ["hub", "lobby"] {
            top.push(next);
            literal(&mut added, name, 0..0);
            next += 1;
        }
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
        let tree = with_proxy_commands(&small_tree(), &config).unwrap();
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
        config.server_command = false;
        let tree = with_proxy_commands(&small_tree(), &config).unwrap();
        assert_eq!(tree[..6], [4, 0, 3, 1, 2, 3]);
        config.hub_command = false;
        assert_eq!(with_proxy_commands(&small_tree(), &config), None);
    }

    #[test]
    fn a_tree_laid_out_another_way_is_left_alone() {
        let config = Config::default();
        // The root is said to be node 1.
        let mut other = small_tree();
        *other.last_mut().unwrap() = 1;
        assert_eq!(with_proxy_commands(&other, &config), None);
        // The first node is not a root.
        let mut other = small_tree();
        other[1] = LITERAL;
        assert_eq!(with_proxy_commands(&other, &config), None);
        assert_eq!(with_proxy_commands(&[], &config), None);
        assert_eq!(with_proxy_commands(&[1, 0, 5, 1], &config), None, "cut short");
    }
}
