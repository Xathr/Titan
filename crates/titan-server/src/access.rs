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
const BANNED_IPS: &str = "banned-ips.txt";

const WHITELIST_HEAD: &str = "# Players allowed to join while the whitelist is on (`whitelist = true` in titan.toml,\n# or \"whitelist on\" in the console). One name per line.\n# \"whitelist add <name>\" and \"whitelist remove <name>\" change this file for you.\n";
const BANNED_HEAD: &str = "# Players who may not join. One name per line.\n# \"ban <name>\" and \"pardon <name>\" change this file for you.\n";
const BANNED_IPS_HEAD: &str = "# Addresses nobody may join from. One address per line.\n# \"ban-ip <address or player>\" and \"pardon-ip <address>\" change this file for you.\n";
const OPS_HEAD: &str = "# Operators: players who may use every command. One name per line.\n# A number after a name is that operator's level (1 to 4), if not the server's usual one:\n# 2 may use the game's commands, 3 may also kick, ban and make operators, 4 may also stop the server.\n# \"op <name>\" and \"deop <name>\" in the console change this file for you.\n";

/// A list of names, by lower-case name, each kept as it was written.
type Names = BTreeMap<String, String>;

#[derive(Debug, Default)]
pub struct Access {
    whitelist_on: bool,
    allowed: Names,
    banned: Names,
    banned_ips: Names,
    /// By name: the line as written, which may end in a level.
    ops: Names,
}

/// The level of an operator whose line in `ops.txt` gives none.
static OP_LEVEL: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(4);

/// Sets the level of operators whose line gives none (`op_permission_level`).
pub fn set_op_level(level: u8) {
    OP_LEVEL.store(level.clamp(1, 4), std::sync::atomic::Ordering::Relaxed);
}

/// The level of operators whose line gives none.
pub fn usual_op_level() -> u8 {
    OP_LEVEL.load(std::sync::atomic::Ordering::Relaxed)
}

/// Operators by name, from lines of a name and perhaps a level.
fn operators(text: &str) -> Names {
    text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')).filter_map(|l| Some((l.split_whitespace().next()?.to_lowercase(), l.to_owned()))).collect()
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
        Self { whitelist_on, allowed: names(allowed), banned: operators(banned), banned_ips: Names::new(), ops: Names::new() }
    }

    /// `None` when the player may join, otherwise the reason they may not.
    pub fn refusal(&self, name: &str) -> Option<String> {
        let key = name.to_lowercase();
        if let Some(line) = self.banned.get(&key) {
            return Some(reason_on(line));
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
    access.ops = operators(&ops);
    access.banned_ips = operators(&read_or_create(Path::new(BANNED_IPS), BANNED_IPS_HEAD)?);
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

/// An operator's level, 1 to 4; 0 for anyone else.
/// Whether the server has any operators at all.
pub fn any_ops() -> bool {
    with(|a| !a.ops.is_empty()).unwrap_or(false)
}

pub fn op_level(name: &str) -> u8 {
    let usual = OP_LEVEL.load(std::sync::atomic::Ordering::Relaxed);
    with(|a| a.ops.get(&name.to_lowercase()).map(|line| line.split_whitespace().nth(1).and_then(|l| l.parse::<u8>().ok()).map_or(usual, |l| l.clamp(1, 4)))).flatten().unwrap_or(0)
}

/// Why nobody may join from this address, if that is so.
pub fn refusal_from(ip: std::net::IpAddr) -> Option<String> {
    with(|a| a.banned_ips.get(&ip.to_string()).map(|line| reason_on(line))).flatten()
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
    BannedIps,
    Whitelist,
}

impl List {
    fn file(self) -> (&'static str, &'static str) {
        match self {
            Self::Ops => (OPS, OPS_HEAD),
            Self::Banned => (BANNED, BANNED_HEAD),
            Self::BannedIps => (BANNED_IPS, BANNED_IPS_HEAD),
            Self::Whitelist => (WHITELIST, WHITELIST_HEAD),
        }
    }
}

fn list_of(access: &mut Access, list: List) -> &mut Names {
    match list {
        List::Ops => &mut access.ops,
        List::Banned => &mut access.banned,
        List::BannedIps => &mut access.banned_ips,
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

/// The reason written after a banned name or address, or the usual words where there is none.
fn reason_on(line: &str) -> String {
    match line.split_once(char::is_whitespace).map(|(_, reason)| reason.trim()) {
        Some(reason) if !reason.is_empty() => reason.to_owned(),
        _ => crate::lang::tr("banned"),
    }
}

/// Bans a name or an address, with why (kept after it in the file, and told to them when they try to join).
pub fn ban(list: List, name: &str, reason: &str) -> Result<bool, String> {
    change(|access| {
        let names = list_of(access, list);
        let line = if reason.is_empty() { name.to_owned() } else { format!("{name} {reason}") };
        let changed = names.insert(name.to_lowercase(), line).is_none();
        let (path, head) = list.file();
        write(path, head, names)?;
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
    fn a_ban_keeps_its_reason() {
        let a = Access::parse(false, "", "Griefer broke the spawn\nQuiet");
        assert_eq!(a.refusal("griefer").as_deref(), Some("broke the spawn"));
        assert_eq!(a.refusal("Quiet"), Some(crate::lang::tr("banned")));
        assert_eq!(a.refusal("Amy"), None);
    }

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

#[cfg(test)]
mod level_tests {
    use super::*;

    #[test]
    fn operators_have_levels_and_addresses_can_be_banned() {
        let ops = operators("# the staff\nAnn\nBob 2\ncarl 9\n");
        assert_eq!(ops.keys().collect::<Vec<_>>(), ["ann", "bob", "carl"]);
        let level = |name: &str| ops.get(name).map(|line| line.split_whitespace().nth(1).and_then(|l| l.parse::<u8>().ok()).map_or(4, |l| l.clamp(1, 4)));
        assert_eq!((level("ann"), level("bob"), level("carl"), level("dan")), (Some(4), Some(2), Some(4), None));
        // What each level may do.
        assert_eq!((crate::commands::needs("give"), crate::commands::needs("ban-ip"), crate::commands::needs("stop")), (2, 3, 4));
        let access = Access { banned_ips: names("10.0.0.7\n"), ..Access::default() };
        assert!(access.banned_ips.contains_key("10.0.0.7") && !access.banned_ips.contains_key("10.0.0.8"));
    }
}
