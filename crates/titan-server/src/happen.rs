//! What happens in the world, told to plugins of both kinds: Titan's own (`on_event`) and Java's
//! (which get the API's own events, made in `More.java`). Each thing has a name and, in order, the
//! names of what is said about it. Nothing is worked out for what no plugin listens for.
//!
//! Plugins may ask the server anything while they are told of something, so [`tell`] must never be
//! called with a lock held (the creatures', above all). What happens under one is told of with
//! [`later`], at the start of the next tick, when it can no longer be stopped.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, Weak};

use crate::state::Shared;

/// What plugins would have come of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Answer {
    /// Let it be.
    Yes,
    /// It is not to happen.
    No,
    /// It is to be this instead.
    Instead(String),
}

impl Answer {
    pub fn no(&self) -> bool {
        *self == Self::No
    }

    /// The number it is to be: `usual` if nobody minds, none if it is not to happen.
    pub fn number<T: std::str::FromStr>(&self, usual: T) -> Option<T> {
        match self {
            Self::Yes => Some(usual),
            Self::No => None,
            Self::Instead(n) => Some(n.trim().parse().unwrap_or(usual)),
        }
    }
}

macro_rules! things {
    ($($(#[$doc:meta])* $id:ident $name:literal ($($field:literal)*),)*) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        #[repr(u8)]
        pub enum Of { $($(#[$doc])* $id,)* }

        /// The name of each, and of what is said about it.
        const TABLE: &[(Of, &str, &[&str])] = &[$((Of::$id, $name, &[$($field),*]),)*];
    };
}

include!("happen/table.rs");

/// The things told of in the older way, by one bit each (`java.rs`, `java/heard.rs`): the name
/// they go by there, the one plugins know, the bit, and what is said in order. What comes after
/// a line break is the last of them.
const OLDER: &[(&str, &str, u64, &[&str])] = &[
    ("held", "held_slot", 1 << 25, &["player", "from", "to"]),
    ("sneak", "sneak", 1 << 26, &["player", "on"]),
    ("sprint", "sprint", 1 << 27, &["player", "on"]),
    ("mode", "game_mode", 1 << 28, &["player", "mode"]),
    ("eat", "consume", 1 << 29, &["player", "off_hand", "\n", "item"]),
    ("food", "food", 1 << 30, &["player", "level"]),
    ("console", "console", 1 << 31, &["\n", "command"]),
    ("ping", "ping", 1 << 32, &["ip", "port", "online", "max", "protocol"]),
    ("sky", "weather", 1 << 33, &["thunder", "on"]),
    ("born", "spawn", 1 << 34, &["entity", "reason"]),
    ("swap", "swap_hands", 1 << 35, &["player"]),
    ("kick", "kick", 1 << 36, &["player", "\n", "reason"]),
    ("to_bed", "bed_enter", 1 << 37, &["player", "x", "y", "z"]),
    ("got_up", "bed_leave", 1 << 37, &["player", "x", "y", "z"]),
    ("launch", "projectile_launch", 1 << 38, &["entity"]),
    ("land", "projectile_hit", 1 << 39, &["dimension", "entity", "kind", "x", "y", "z", "by", "victim", "block_x", "block_y", "block_z"]),
    ("decay", "leaves_decay", 1 << 40, &["dimension", "x", "y", "z"]),
    ("grow", "block_grow", 1 << 41, &["dimension", "x", "y", "z", "block", "from_x", "from_y", "from_z"]),
    ("spread", "block_spread", 1 << 41, &["dimension", "x", "y", "z", "block", "from_x", "from_y", "from_z"]),
    ("fade", "block_fade", 1 << 41, &["dimension", "x", "y", "z", "block", "from_x", "from_y", "from_z"]),
    ("form", "block_form", 1 << 42, &["dimension", "x", "y", "z", "block"]),
    ("chunks_in", "chunks_load", 1 << 43, &["*chunks"]),
    ("chunks_out", "chunks_unload", 1 << 43, &["*chunks"]),
    ("piston_out", "piston_extend", 1 << 20, &["dimension", "x", "y", "z", "face", "*blocks"]),
    ("piston_in", "piston_retract", 1 << 20, &["dimension", "x", "y", "z", "face", "*blocks"]),
    ("flow", "fluid_flow", 1 << 21, &["dimension", "from_x", "from_y", "from_z", "x", "y", "z"]),
    ("change", "entity_change_block", 1 << 22, &["dimension", "entity", "kind", "entity_x", "entity_y", "entity_z", "by", "x", "y", "z", "block"]),
    ("sign", "sign", 1 << 23, &["player", "x", "y", "z", "front", "\n", "lines"]),
    ("pickup", "pickup", 1 << 24, &["player", "entity", "item", "count", "x", "y", "z", "arrow"]),
    ("trod", "trample", 8, &["player", "x", "y", "z"]),
    ("touch", "entity_touch", 65536, &["player", "entity", "kind", "x", "y", "z", "attack", "off_hand"]),
    ("pour", "bucket", 131072, &["player", "what", "x", "y", "z", "face", "item", "off_hand"]),
    ("explode", "explosion", 262144, &["dimension", "kind", "x", "y", "z", "power", "*blocks"]),
    ("fire", "ignite", 524288, &["dimension", "cause", "x", "y", "z", "from_x", "from_y", "from_z", "player"]),
    ("hit", "block_hit", 1 << 44, &["player", "x", "y", "z"]),
];

const WORDS: usize = 4;
type Set = [AtomicU64; WORDS];
/// What Java's plugins listen for, and Titan's own.
static JAVA: Set = [const { AtomicU64::new(0) }; WORDS];
static OWN: Set = [const { AtomicU64::new(0) }; WORDS];
/// Which of the older ones Titan's own plugins do.
static OWN_OLDER: AtomicU64 = AtomicU64::new(0);
static HOST: Mutex<Weak<Shared>> = Mutex::new(Weak::new());
static WAITING: Mutex<Vec<(Of, String)>> = Mutex::new(Vec::new());
static ANY_WAITING: AtomicBool = AtomicBool::new(false);

fn has(set: &Set, of: Of) -> bool {
    set[of as usize / 64].load(Ordering::Relaxed) >> (of as usize % 64) & 1 != 0
}

/// Whether some plugin listens for it.
pub fn wanted(of: Of) -> bool {
    has(&JAVA, of) || has(&OWN, of)
}

/// Whether one of Titan's own plugins listens for any of these older things.
pub fn own_older(bits: u64) -> bool {
    OWN_OLDER.load(Ordering::Relaxed) & bits != 0
}

fn put<'a>(set: &Set, names: impl Iterator<Item = &'a str>) {
    let mut words = [0u64; WORDS];
    for (i, _) in names.filter_map(|n| TABLE.iter().enumerate().find(|(_, t)| t.1 == n)) {
        words[i / 64] |= 1 << (i % 64);
    }
    for (to, word) in set.iter().zip(words) {
        to.store(word, Ordering::Relaxed);
    }
}

/// Java's plugins listen for these, and no others.
pub fn java_hears(names: &str) {
    put(&JAVA, names.split(' '));
}

/// Titan's own do for these.
pub fn own_hears(shared: Weak<Shared>, names: &[String]) {
    put(&OWN, names.iter().map(String::as_str));
    OWN_OLDER.store(OLDER.iter().filter(|o| names.iter().any(|n| n == o.1)).fold(0, |all, o| all | o.2), Ordering::Relaxed);
    *HOST.lock().unwrap_or_else(|e| e.into_inner()) = shared;
}

/// Whether there is anything of this name to listen for.
pub fn known(name: &str) -> bool {
    TABLE.iter().any(|t| t.1 == name) || OLDER.iter().any(|o| o.1 == name)
}

/// What is said of something, for [`tell`]: each part as it writes itself.
#[macro_export]
macro_rules! about {
    ($($part:expr),* $(,)?) => {{
        let mut out = String::new();
        $(
            if !out.is_empty() { out.push('\t'); }
            let from = out.len();
            { use std::fmt::Write; let _ = write!(out, "{}", $part); }
            // (Something empty still has its place, and a tab would make two of it.)
            if out.len() == from { out.push('-'); } else if out[from..].contains('\t') { let clean = out[from..].replace('\t', " "); out.truncate(from); out.push_str(&clean); }
        )*
        out
    }};
}

fn own(name: &str, lines: impl FnOnce(&Shared) -> String) -> Answer {
    let Some(shared) = HOST.lock().unwrap_or_else(|e| e.into_inner()).upgrade() else { return Answer::Yes };
    let lines = lines(&shared);
    shared.plugins.on_event(&shared, name, &lines)
}

/// A value as the server's own plugins are given it: a player by name, not by id.
fn plain<'a>(shared: Option<&Shared>, value: &'a str) -> std::borrow::Cow<'a, str> {
    let name = || shared?.players.name_of_uuid(uuid::Uuid::parse_str(value).ok()?);
    match (value.len() == 36).then(name).flatten() {
        Some(name) => name.into(),
        None if value.contains(['\\', '\n']) => value.replace('\\', "\\\\").replace('\n', "\\n").into(),
        None => value.into(),
    }
}

/// "name value" a line, for a plugin to read.
fn lines<'a>(shared: Option<&Shared>, fields: &[&str], values: impl Iterator<Item = &'a str>) -> String {
    fields.iter().zip(values).map(|(f, v)| format!("{f} {}\n", plain(shared, v))).collect()
}

/// Tells plugins of something about to happen, Titan's own first: whether it is to.
pub fn tell(of: Of, about: impl FnOnce() -> String) -> Answer {
    if !wanted(of) {
        return Answer::Yes;
    }
    let (_, name, fields) = TABLE[of as usize];
    let about = about();
    let mut answer = Answer::Yes;
    if has(&OWN, of) {
        answer = own(name, |s| lines(Some(s), fields, about.split('\t')));
        if answer.no() {
            return answer;
        }
    }
    if has(&JAVA, of) {
        match crate::java::ask_of(&format!("+{name}"), &about).as_str() {
            "" => {}
            "no" => return Answer::No,
            other => return Answer::Instead(other.strip_prefix('=').unwrap_or(other).to_owned()),
        }
    }
    answer
}

/// The same for what is told of in the older way: "", "no", or "=" and what it is to be.
pub fn tell_older(what: &str, about: &str) -> String {
    let Some((_, name, _, fields)) = OLDER.iter().find(|o| o.0 == what) else { return String::new() };
    match own(name, |shared| older_lines(shared, fields, about)) {
        Answer::Yes => String::new(),
        Answer::No => "no".to_owned(),
        Answer::Instead(to) => format!("={to}"),
    }
}

fn older_lines(shared: &Shared, fields: &[&str], about: &str) -> String {
    let (first, after) = about.split_once('\n').unwrap_or((about, ""));
    let mut out = String::new();
    let mut words = first.split(' ');
    let mut rest = fields.iter();
    while let Some(field) = rest.next() {
        if *field == "\n" {
            out += &lines(None, &[rest.next().copied().unwrap_or("text")], std::iter::once(after));
        } else if let Some(field) = field.strip_prefix('*') {
            out += &format!("{field} {}\n", words.by_ref().collect::<Vec<_>>().join(" "));
        } else if let Some(word) = words.next() {
            out += &format!("{field} {}\n", if word.is_empty() { "-".into() } else { plain(Some(shared), word) });
        }
    }
    out
}

/// Tells of something that has happened, at the next tick: for where a lock is held, or no
/// answer could be waited for.
pub fn later(of: Of, about: impl FnOnce() -> String) {
    if wanted(of) {
        let mut waiting = WAITING.lock().unwrap_or_else(|e| e.into_inner());
        // (More than this in a tick is a machine run wild; the server is not to fill up with it.)
        if waiting.len() < 20_000 {
            waiting.push((of, about()));
        }
        ANY_WAITING.store(true, Ordering::Relaxed);
    }
}

/// Every tick: what was put off is told.
pub fn tick(shared: &Shared) {
    if ANY_WAITING.swap(false, Ordering::Relaxed) {
        let all = std::mem::take(&mut *WAITING.lock().unwrap_or_else(|e| e.into_inner()));
        for (of, about) in all {
            let id = matches!(of, Of::ItemSpawn | Of::VehicleMade).then(|| about.split('\t').next().unwrap_or("").to_owned());
            let hunted = (of == Of::Target).then(|| about.clone());
            // (What has only just come can still be sent away.)
            if !tell(of, || about).no() {
                continue;
            }
            let Some(shared) = shared.arc() else { continue };
            if let Some(id) = id {
                crate::java::asked_by_own(&shared, "gone", &id, "");
            } else if let Some((id, who)) = hunted.as_deref().and_then(|h| h.split_once('\t')) {
                if let (Ok(id), Ok(who)) = (id.parse(), uuid::Uuid::parse_str(who)) {
                    shared.dimensions().iter().for_each(|d| d.mobs.leave_be(id, who));
                }
            }
        }
    }
    tell(Of::Tick, String::new);
}

/// Every name there is and what is said with it, for the console's `plugins events`.
pub fn list() -> impl Iterator<Item = (&'static str, String)> {
    let new = TABLE.iter().map(|t| (t.1, t.2.join(", ")));
    new.chain(OLDER.iter().map(|o| (o.1, o.3.iter().filter(|f| **f != "\n").map(|f| f.trim_start_matches('*')).collect::<Vec<_>>().join(", "))))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_thing_has_its_own_name_and_place() {
        let mut names: Vec<_> = list().map(|l| l.0).collect();
        let all = names.len();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), all);
        assert!(TABLE.len() <= WORDS * 64);
        assert!(TABLE.iter().enumerate().all(|(i, t)| t.0 as usize == i));
    }

    /// The guide for plugin writers names every one, with what is said of it in the same order.
    #[test]
    fn the_guide_tells_of_everything() {
        let guide = include_str!("../../../docs/PLUGINS.md");
        for (name, about) in list() {
            let line = format!("| `{name}` | {} |", about.replace(',', ""));
            assert!(guide.contains(&line), "docs/PLUGINS.md has no line that starts {line}");
        }
    }

    #[test]
    fn what_is_said_keeps_its_places() {
        assert_eq!(about!["Amy", 3, "", "a\tb"], "Amy\t3\t-\ta b");
        assert_eq!(lines(None, &["player", "said"], "Amy\ttwo\nlines".split('\t')), "player Amy\nsaid two\\nlines\n");
    }
}
