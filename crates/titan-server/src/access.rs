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
const BANNED_HEAD: &str = "# Players who may not join. One name per line, with why after it.\n# In front of that may stand by whom and until when: \"Name [by Amy] [until 2027-01-31T12:00:00Z] reason\".\n# \"ban <name>\" and \"pardon <name>\" change this file for you.\n";
const BANNED_IPS_HEAD: &str = "# Addresses nobody may join from. One address per line.\n# \"ban-ip <address or player>\" and \"pardon-ip <address>\" change this file for you.\n";
const OPS_HEAD: &str = "# Operators: players who may use every command. One name per line.\n# A number after a name is that operator's level (1 to 4), if not the server's usual one:\n# 2 may use the game's commands, 3 may also kick, ban and make operators, 4 may also stop the server.\n# The word \"bypass\" after that lets them in when the server is full.\n# \"op <name>\" and \"deop <name>\" in the console change this file for you.\n";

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
        if let Some(ban) = self.banned.get(&key).map(|l| Ban::read(l)).filter(|b| !b.over()) {
            return Some(ban.said());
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

/// Whether the server has any operators at all.
pub fn any_ops() -> bool {
    with(|a| !a.ops.is_empty()).unwrap_or(false)
}

/// An operator's level, 1 to 4; 0 for anyone else.
pub fn op_level(name: &str) -> u8 {
    operator(name).map_or(0, |o| o.1)
}

/// Why nobody may join from this address, if that is so.
pub fn refusal_from(ip: std::net::IpAddr) -> Option<String> {
    with(|a| a.banned_ips.get(&ip.to_string()).map(|line| Ban::read(line)).filter(|b| !b.over()).map(|b| b.said())).flatten()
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
    // (Whoever goes off a list is told of as they stood on it.)
    let mut line = name.to_owned();
    let changed = change(|access| {
        let names = list_of(access, list);
        let key = name.to_lowercase();
        // (One who is on it already keeps their line as it is.)
        let changed = if on { !names.contains_key(&key) && names.insert(key, name.to_owned()).is_none() } else { names.remove(&key).map(|was| line = was).is_some() };
        if changed {
            let (path, head) = list.file();
            write(path, head, names)?;
        }
        Ok(changed)
    })
    .unwrap_or(Err("the lists are not loaded".to_owned()));
    if changed == Ok(true) {
        crate::manage::listed(list, &line, on);
    }
    changed
}

/// An operator by name: as they spell it, their level, and whether they come in when the server is full.
type Operator = (String, u8, bool);

pub fn read_operator(line: &str) -> Operator {
    let mut words = line.split_whitespace();
    let name = words.next().unwrap_or_default().to_owned();
    let (mut level, mut bypass) = (usual_op_level(), false);
    for word in words {
        match word.parse::<u8>() {
            Ok(n) => level = n.clamp(1, 4),
            Err(_) => bypass |= word.eq_ignore_ascii_case("bypass"),
        }
    }
    (name, level, bypass)
}

pub fn operator(name: &str) -> Option<Operator> {
    with(|a| a.ops.get(&name.to_lowercase()).map(|line| read_operator(line))).flatten()
}

pub fn operators_now() -> Vec<Operator> {
    with(|a| a.ops.values().map(|line| read_operator(line)).collect()).unwrap_or_default()
}

/// Makes somebody an operator of a level, or changes what they are as one; what is not given
/// stays, or is as usual. Whether that changed anything.
pub fn set_operator(name: &str, level: Option<u8>, bypass: Option<bool>) -> Result<bool, String> {
    let now = operator(name);
    let level = level.map(|l| l.clamp(1, 4)).unwrap_or_else(usual_op_level);
    let bypass = bypass.or(now.as_ref().map(|o| o.2)).unwrap_or(false);
    if now.as_ref().is_some_and(|o| (o.1, o.2) == (level, bypass)) {
        return Ok(false);
    }
    let spelt = now.map_or_else(|| name.to_owned(), |o| o.0);
    let mut line = spelt.clone();
    if level != usual_op_level() {
        line.push_str(&format!(" {level}"));
    }
    if bypass {
        line.push_str(" bypass");
    }
    change(|access| {
        access.ops.insert(name.to_lowercase(), line);
        write(OPS, OPS_HEAD, &access.ops)
    })
    .unwrap_or(Err("the lists are not loaded".to_owned()))?;
    crate::manage::listed(List::Ops, &spelt, true);
    Ok(true)
}

/// One line of the lists of bans: who (or which address), by whom, until when (in seconds
/// since 1970) and why, as far as it says.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Ban {
    pub who: String,
    pub by: Option<String>,
    pub until: Option<i64>,
    pub reason: Option<String>,
}

impl Ban {
    fn read(line: &str) -> Self {
        let (who, rest) = line.trim().split_once(char::is_whitespace).unwrap_or((line.trim(), ""));
        let (mut ban, mut rest) = (Self { who: who.to_owned(), ..Self::default() }, rest.trim());
        while let Some((said, after)) = rest.strip_prefix('[').and_then(|r| r.split_once(']')) {
            match said.split_once(' ') {
                Some(("by", name)) if ban.by.is_none() => ban.by = Some(name.to_owned()),
                Some(("until", time)) if ban.until.is_none() && read_time(time).is_some() => ban.until = read_time(time),
                _ => break,
            }
            rest = after.trim_start();
        }
        ban.reason = Some(rest.to_owned()).filter(|r| !r.is_empty());
        ban
    }

    fn line(&self) -> String {
        let mut line = self.who.clone();
        if let Some(by) = &self.by {
            line.push_str(&format!(" [by {by}]"));
        }
        if let Some(until) = self.until {
            line.push_str(&format!(" [until {}]", written_time(until)));
        }
        if let Some(reason) = &self.reason {
            line.push_str(&format!(" {reason}"));
        }
        line
    }

    /// The same with nothing in it that its line could not hold.
    pub fn tidy(self) -> Self {
        let flat = |t: String| t.split(char::is_control).collect::<Vec<_>>().join(" ").trim().to_owned();
        Self { by: self.by.map(|b| flat(b.replace(']', ")"))), reason: self.reason.map(flat).filter(|r| !r.is_empty()), ..self }
    }

    fn over(&self) -> bool {
        self.until.is_some_and(|until| until <= now())
    }

    /// What somebody banned is told.
    pub fn said(&self) -> String {
        let mut said = self.reason.clone().unwrap_or_else(|| crate::lang::tr("banned"));
        if let Some(until) = self.until {
            said.push_str(&format!("\nYour ban will be removed on {}", written_time(until).replace('T', " at ").replace('Z', " UTC")));
        }
        said
    }
}

fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

/// A time as `2027-01-31T12:00:00Z`.
pub fn written_time(secs: i64) -> String {
    let ((y, m, d), rest) = (crate::logging::civil_from_days(secs.div_euclid(86_400)), secs.rem_euclid(86_400));
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z", rest / 3600, rest / 60 % 60, rest % 60)
}

/// The same read, with parts of a second (left out) and `+02:00` in place of the `Z` too.
pub fn read_time(text: &str) -> Option<i64> {
    let (date, time) = text.trim().split_once('T')?;
    let part = |t: &str| t.bytes().all(|b| b.is_ascii_digit()).then(|| t.parse::<i64>().ok()).flatten();
    let mut parts = date.split('-').map(part);
    let (y, m, d) = (parts.next()??, parts.next()??, parts.next()??);
    if parts.next().is_some() || !(1970..=9999).contains(&y) || !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    let (time, ahead) = if let Some(t) = time.strip_suffix('Z') { (t, 0) } else {
        let at = time.rfind(['+', '-'])?;
        let (h, min) = time[at + 1..].split_once(':')?;
        (&time[..at], (part(h)? * 60 + part(min)?) * if time[at..].starts_with('-') { -60 } else { 60 })
    };
    let mut parts = time.split('.').next()?.split(':').map(part);
    let (hour, min, sec) = (parts.next()??, parts.next()??, parts.next().unwrap_or(Some(0))?);
    if hour > 23 || min > 59 || sec > 59 {
        return None;
    }
    // (The day's number, the year taken to begin in March.)
    let (y, m) = if m <= 2 { (y - 1, m + 9) } else { (y, m - 3) };
    let days = y * 365 + y / 4 - y / 100 + y / 400 + (153 * m + 2) / 5 + d - 1 - 719_468;
    (crate::logging::civil_from_days(days).2 == d as u32).then_some(days * 86_400 + hour * 3600 + min * 60 + sec - ahead)
}

/// The bans on a list that still hold.
pub fn bans(list: List) -> Vec<Ban> {
    change(|access| list_of(access, list).values().map(|l| Ban::read(l)).filter(|b| !b.over()).collect()).unwrap_or_default()
}

/// The ban of a player or an address, if there is one.
pub fn ban_of(list: List, name: &str) -> Option<Ban> {
    change(|access| list_of(access, list).get(&name.to_lowercase()).map(|l| Ban::read(l))).flatten()
}

/// Bans a name or an address, with why (kept after it in the file, and told to them when they
/// try to join) and by whom. Not one who is banned already.
pub fn ban(list: List, name: &str, reason: &str, by: &str) -> Result<bool, String> {
    if ban_of(list, name).is_some_and(|b| !b.over()) {
        return Ok(false);
    }
    ban_with(list, &Ban { who: name.to_owned(), by: Some(by.to_owned()), until: None, reason: Some(reason.to_owned()) }.tidy()).map(|()| true)
}

/// Bans as this says, in place of what was there.
pub fn ban_with(list: List, ban: &Ban) -> Result<(), String> {
    change(|access| {
        let names = list_of(access, list);
        names.insert(ban.who.to_lowercase(), ban.line());
        let (path, head) = list.file();
        write(path, head, names)
    })
    .unwrap_or(Err("the lists are not loaded".to_owned()))?;
    crate::manage::listed(list, &ban.who, true);
    Ok(())
}

/// The names on a list: with why, for bans, and as written, for operators.
pub fn names_on(list: List) -> Vec<String> {
    if matches!(list, List::Banned | List::BannedIps) {
        return bans(list).into_iter().map(|b| Ban { by: None, until: None, ..b }.line()).collect();
    }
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
    fn a_ban_says_by_whom_and_until_when() {
        let line = "Griefer [by Amy] [until 2027-01-31T12:00:00Z] [sic] broke it";
        let ban = Ban::read(line);
        assert_eq!((ban.by.as_deref(), ban.until, ban.reason.as_deref()), (Some("Amy"), Some(1_801_396_800), Some("[sic] broke it")));
        assert_eq!(ban.line(), line);
        assert!(ban.said().ends_with("removed on 2027-01-31 at 12:00:00 UTC"));
        assert_eq!(read_time("2027-01-31T14:30:00.123+02:30"), Some(1_801_396_800));
        assert_eq!((read_time("2027-02-30T00:00:00Z"), read_time("soon"), read_time("2028-02-29T00:00:00Z").map(written_time).as_deref()), (None, None, Some("2028-02-29T00:00:00Z")));
        let a = Access::parse(false, "", "Old [until 2001-01-01T00:00:00Z] long ago\nNew [until 2999-01-01T00:00:00Z]");
        assert!(a.refusal("old").is_none() && a.refusal("new").is_some());
        let sly = Ban { who: "A".into(), by: Some("x] y\nB".into()), until: None, reason: Some("one\ntwo".into()) }.tidy();
        assert_eq!(sly.line(), "A [by x) y B] one two");
        assert_eq!(read_operator("Amy 2 bypass"), ("Amy".to_owned(), 2, true));
    }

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
