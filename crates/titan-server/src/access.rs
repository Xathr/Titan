//! Who may join and who may run every command: `whitelist.txt` (when the
//! whitelist is on), `banned.txt` and `ops.txt`.
//!
//! Each is plain text, one player name per line, case does not matter, and
//! lines starting with `#` are notes. They are read when the server starts
//! and by `reload`; the commands that change them (`op`, `ban`, `whitelist
//! add` and so on) write them back straight away.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{OnceLock, RwLock};

const WHITELIST: &str = "whitelist.txt";
const BANNED: &str = "banned.txt";
const OPS: &str = "ops.txt";

const WHITELIST_HEAD: &str = "# Players allowed to join while the whitelist is on (`whitelist = true` in titan.toml,\n# or \"whitelist on\" in the console). One name per line.\n# \"whitelist add <name>\" and \"whitelist remove <name>\" change this file for you.\n";
const BANNED_HEAD: &str = "# Players who may not join. One name per line.\n# \"ban <name>\" and \"pardon <name>\" change this file for you.\n";
const OPS_HEAD: &str = "# Operators: players who may use every command. One name per line.\n# \"op <name>\" and \"deop <name>\" in the console change this file for you.\n";

/// A list of names, by lower-case name, each kept as it was written.
type Names = BTreeMap<String, String>;

#[derive(Debug, Default)]
pub struct Access {
    whitelist_on: bool,
    allowed: Names,
    banned: Names,
    ops: Names,
}

static ACTIVE: OnceLock<RwLock<Access>> = OnceLock::new();

fn names(text: &str) -> Names {
    text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')).map(|n| (n.to_lowercase(), n.to_owned())).collect()
}

fn read_or_create(path: &Path, header: &str) -> Result<String, String> {
    if !path.exists() {
        std::fs::write(path, header).map_err(|e| format!("could not write {}: {e}", path.display()))?;
    }
    std::fs::read_to_string(path).map_err(|e| format!("could not read {}: {e}", path.display()))
}

fn write(path: &str, header: &str, list: &Names) -> Result<(), String> {
    let mut text = header.to_owned();
    for name in list.values() {
        text.push_str(name);
        text.push('\n');
    }
    std::fs::write(path, text).map_err(|e| format!("could not write {path}: {e}"))
}

impl Access {
    pub fn parse(whitelist_on: bool, allowed: &str, banned: &str) -> Self {
        Self { whitelist_on, allowed: names(allowed), banned: names(banned), ops: Names::new() }
    }

    /// `None` when the player may join, otherwise the reason they may not.
    pub fn refusal(&self, name: &str) -> Option<String> {
        let key = name.to_lowercase();
        if self.banned.contains_key(&key) {
            return Some(crate::lang::tr("banned"));
        }
        if self.whitelist_on && !self.allowed.contains_key(&key) && !self.ops.contains_key(&key) {
            return Some(crate::lang::tr("not_whitelisted"));
        }
        None
    }
}

fn read_all(whitelist_on: bool) -> Result<Access, String> {
    let allowed = read_or_create(Path::new(WHITELIST), WHITELIST_HEAD)?;
    let banned = read_or_create(Path::new(BANNED), BANNED_HEAD)?;
    let ops = read_or_create(Path::new(OPS), OPS_HEAD)?;
    let mut access = Access::parse(whitelist_on, &allowed, &banned);
    access.ops = names(&ops);
    Ok(access)
}

/// Reads (and on first run creates) the lists next to `titan.toml`.
pub fn load(whitelist_on: bool) -> Result<(), String> {
    let access = read_all(whitelist_on)?;
    let (ops, banned, allowed) = (access.ops.len(), access.banned.len(), access.allowed.len());
    match ACTIVE.get() {
        Some(active) => *active.write().unwrap_or_else(|e| e.into_inner()) = access,
        None => {
            let _ = ACTIVE.set(RwLock::new(access));
        }
    }
    tracing::info!("§7Loaded {ops} operator{}, {banned} ban{}, {allowed} whitelisted player{}", plural(ops), plural(banned), plural(allowed));
    Ok(())
}

fn plural(n: usize) -> &'static str {
    if n == 1 { "" } else { "s" }
}

/// Reads the three files again, keeping whether the whitelist is on.
pub fn reload() -> Result<(), String> {
    load(whitelist_on())
}

fn with<T>(f: impl FnOnce(&Access) -> T) -> Option<T> {
    ACTIVE.get().map(|a| f(&a.read().unwrap_or_else(|e| e.into_inner())))
}

fn change<T>(f: impl FnOnce(&mut Access) -> T) -> Option<T> {
    ACTIVE.get().map(|a| f(&mut a.write().unwrap_or_else(|e| e.into_inner())))
}

pub fn refusal(name: &str) -> Option<String> {
    with(|a| a.refusal(name)).flatten()
}

pub fn is_op(name: &str) -> bool {
    with(|a| a.ops.contains_key(&name.to_lowercase())).unwrap_or(false)
}

pub fn whitelist_on() -> bool {
    with(|a| a.whitelist_on).unwrap_or(false)
}

pub fn is_whitelisted(name: &str) -> bool {
    with(|a| a.allowed.contains_key(&name.to_lowercase()) || a.ops.contains_key(&name.to_lowercase())).unwrap_or(true)
}

/// Which list a change is to.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum List {
    Ops,
    Banned,
    Whitelist,
}

impl List {
    fn file(self) -> (&'static str, &'static str) {
        match self {
            Self::Ops => (OPS, OPS_HEAD),
            Self::Banned => (BANNED, BANNED_HEAD),
            Self::Whitelist => (WHITELIST, WHITELIST_HEAD),
        }
    }
}

fn list_of(access: &mut Access, list: List) -> &mut Names {
    match list {
        List::Ops => &mut access.ops,
        List::Banned => &mut access.banned,
        List::Whitelist => &mut access.allowed,
    }
}

/// Adds a name to a list (or takes it off) and saves the file. `Ok(false)` when it was already so.
pub fn set(list: List, name: &str, on: bool) -> Result<bool, String> {
    change(|access| {
        let names = list_of(access, list);
        let key = name.to_lowercase();
        let changed = if on { names.insert(key, name.to_owned()).is_none() } else { names.remove(&key).is_some() };
        if changed {
            let (path, head) = list.file();
            write(path, head, names)?;
        }
        Ok(changed)
    })
    .unwrap_or(Err("the lists are not loaded".to_owned()))
}

/// The names on a list, as written.
pub fn names_on(list: List) -> Vec<String> {
    change(|access| list_of(access, list).values().cloned().collect()).unwrap_or_default()
}

/// Turns the whitelist on or off until the server stops.
pub fn set_whitelist(on: bool) {
    change(|access| access.whitelist_on = on);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bans_and_whitelist_ignore_case_and_notes() {
        let a = Access::parse(true, "# friends\nAmy\n\nzed", "Griefer");
        assert!(a.refusal("AMY").is_none() && a.refusal("Zed").is_none());
        assert!(a.refusal("Bob").is_some());
        assert!(a.refusal("griefer").is_some());
        let open = Access::parse(false, "", "x");
        assert!(open.refusal("Anyone").is_none() && open.refusal("X").is_some());
    }

    #[test]
    fn operators_get_past_the_whitelist() {
        let mut a = Access::parse(true, "", "");
        a.ops = names("# ops\nBoss");
        assert!(a.refusal("boss").is_none() && a.refusal("Other").is_some());
        assert_eq!(a.ops.get("boss").map(String::as_str), Some("Boss"));
    }
}
