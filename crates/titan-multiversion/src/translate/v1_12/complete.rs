//! Tab completion for 1.12.2, answered here.
//!
//! 1.12.2 asks the server what fits the word being typed; 1.13 sends the client the whole
//! command tree instead and completes on its own, and the server need not answer requests at
//! all. So this step keeps the tree (and who is online) and answers 1.12.2 itself: command
//! names and the fixed words after them, and players' names where a command takes a player or
//! in chat.

use crate::proto::buf::{Reader, Result};
use std::collections::HashMap;

struct Node {
    children: Vec<u32>,
    redirect: Option<u32>,
    /// A literal's word; empty for the root and arguments.
    name: String,
    argument: bool,
    /// An argument that takes a player.
    players: bool,
}

#[derive(Default)]
pub struct Completer {
    nodes: Vec<Node>,
    root: u32,
    online: HashMap<u128, String>,
}

fn number_range(r: &mut Reader, size: usize) -> Result<()> {
    let present = r.u8()?;
    r.bytes(size * usize::from(present & 1) + size * usize::from((present >> 1) & 1))?;
    Ok(())
}

impl Completer {
    /// Keeps 1.13's command tree.
    pub fn commands(&mut self, p: &[u8]) -> Result<()> {
        let mut r = Reader::new(p);
        let n = r.varint()?;
        let mut nodes = Vec::with_capacity(n.clamp(0, 4096) as usize);
        for _ in 0..n.max(0) {
            let flags = r.u8()?;
            let children = r.list(|r| r.varint().map(|c| c as u32))?;
            let redirect = if flags & 0x08 != 0 { Some(r.varint()? as u32) } else { None };
            let kind = flags & 0x03;
            let name = if kind == 1 || kind == 2 { r.string()?.to_string() } else { String::new() };
            let mut players = false;
            if kind == 2 {
                let parser = r.string()?;
                match parser {
                    "brigadier:float" | "brigadier:integer" => number_range(&mut r, 4)?,
                    "brigadier:double" | "brigadier:long" => number_range(&mut r, 8)?,
                    "brigadier:string" => {
                        r.varint()?;
                    }
                    "minecraft:entity" | "minecraft:score_holder" => {
                        r.u8()?;
                        players = true;
                    }
                    "minecraft:game_profile" => players = true,
                    _ => {}
                }
            }
            if flags & 0x10 != 0 {
                r.string()?;
            }
            nodes.push(Node { children, redirect, name: if kind == 1 { name } else { String::new() }, argument: kind == 2, players });
        }
        self.root = r.varint()? as u32;
        self.nodes = nodes;
        Ok(())
    }

    /// Follows the tab list's additions and removals (1.13's PLAYER_LIST_ITEM).
    pub fn player_list(&mut self, p: &[u8]) -> Result<()> {
        let mut r = Reader::new(p);
        let action = r.varint()?;
        if action != 0 && action != 4 {
            return Ok(());
        }
        let n = r.varint()?;
        for _ in 0..n.max(0) {
            let id = r.uuid()?;
            if action == 4 {
                self.online.remove(&id);
                continue;
            }
            let name = r.string()?.to_string();
            for _ in 0..r.varint()?.max(0) {
                r.string()?;
                r.string()?;
                if r.bool()? {
                    r.string()?;
                }
            }
            r.varint()?;
            r.varint()?;
            if r.bool()? {
                r.string()?;
            }
            self.online.insert(id, name);
        }
        Ok(())
    }

    fn node(&self, i: u32) -> Option<&Node> {
        self.nodes.get(i as usize)
    }

    fn names(&self, start: &str) -> Vec<String> {
        let start = start.to_lowercase();
        let mut names: Vec<String> = self.online.values().filter(|n| n.to_lowercase().starts_with(&start)).cloned().collect();
        names.sort();
        names
    }

    /// What fits the last word of `typed`, as 1.12.2 shows it (a command name with its slash).
    pub fn complete(&self, typed: &str) -> Vec<String> {
        let Some(command) = typed.strip_prefix('/') else {
            return self.names(typed.rsplit(' ').next().unwrap_or(""));
        };
        let words: Vec<&str> = command.split(' ').collect();
        let (last, done) = words.split_last().map_or(("", &[][..]), |(l, d)| (*l, d));
        let mut at = self.root;
        for word in done {
            let Some(node) = self.node(at) else { return Vec::new() };
            let children = match (node.children.is_empty(), node.redirect) {
                (true, Some(r)) => self.node(r).map_or(&[][..], |n| &n.children[..]),
                _ => &node.children[..],
            };
            let literal = children.iter().copied().find(|c| self.node(*c).is_some_and(|n| !n.argument && n.name == *word));
            match literal.or_else(|| children.iter().copied().find(|c| self.node(*c).is_some_and(|n| n.argument))) {
                Some(next) => at = next,
                None => return Vec::new(),
            }
        }
        let Some(node) = self.node(at) else { return Vec::new() };
        let children = match (node.children.is_empty(), node.redirect) {
            (true, Some(r)) => self.node(r).map_or(&[][..], |n| &n.children[..]),
            _ => &node.children[..],
        };
        let mut out = Vec::new();
        for c in children {
            let Some(child) = self.node(*c) else { continue };
            if child.argument {
                if child.players {
                    out.extend(self.names(last));
                }
            } else if child.name.starts_with(last) {
                out.push(if done.is_empty() { format!("/{}", child.name) } else { child.name.clone() });
            }
        }
        out.sort();
        out.dedup();
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::proto::buf::Writer;

    #[test]
    fn commands_and_players_are_completed() {
        // root → "help", "give" → player argument
        let mut w = Writer::new();
        w.varint(4);
        w.u8(0).varint(2).varint(1).varint(2);
        w.u8(1 | 0x04).varint(0).string("help");
        w.u8(1).varint(1).varint(3).string("give");
        w.u8(2 | 0x04).varint(0).string("targets").string("minecraft:entity").u8(0);
        w.varint(0);
        let mut c = Completer::default();
        c.commands(&w.buf).unwrap();
        let mut list = Writer::new();
        list.varint(0).varint(1).uuid(7).string("Steve").varint(0).varint(0).varint(0).bool(false);
        c.player_list(&list.buf).unwrap();
        assert_eq!(c.complete("/he"), vec!["/help"]);
        assert_eq!(c.complete("/"), vec!["/give", "/help"]);
        assert_eq!(c.complete("/give St"), vec!["Steve"]);
        assert_eq!(c.complete("hi st"), vec!["Steve"]);
    }

    #[test]
    fn a_long_argument_does_not_desynchronise_the_command_tree() {
        let mut w = Writer::new();
        w.varint(4);
        w.u8(0).varint(2).varint(1).varint(2);
        w.u8(1 | 0x04).varint(1).varint(3).string("ban");
        w.u8(1).varint(0).string("help");
        w.u8(2).varint(0).string("time").string("brigadier:long").u8(3).i64(1).i64(10);
        w.varint(0);
        let mut c = Completer::default();
        c.commands(&w.buf).unwrap();
        assert_eq!(c.complete("/he"), vec!["/help"]);
        assert_eq!(c.complete("/ban 5"), Vec::<String>::new());
    }
}
