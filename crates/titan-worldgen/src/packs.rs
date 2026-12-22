//! What data packs change in the generator's data: tables laid over the game's own, and
//! structure templates. Set once, before any world is made.
//!
//! The game's data is known to be sound and packs' is not, so what is wrong in it is noted
//! (see [`fault`]) and something harmless put in its place.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::OnceLock;

use serde_json::Value;

/// What packs have, by the names of the tables in `worldgen.json`.
#[derive(Default)]
pub struct Overlay {
    pub tables: HashMap<String, HashMap<String, Value>>,
    /// Templates as `titan-datagen` writes them, by name (without `minecraft:`).
    pub templates: HashMap<String, String>,
}

static OVERLAY: OnceLock<Overlay> = OnceLock::new();

/// Lays packs over the game's data. Only the first call counts.
pub fn set(overlay: Overlay) {
    let _ = OVERLAY.set(overlay);
}

pub(crate) fn get() -> Option<&'static Overlay> {
    OVERLAY.get()
}

/// Whether packs have an entry of this name (with or without `minecraft:`) in a table.
pub(crate) fn has(table: &str, name: &str) -> bool {
    let Some(entries) = get().and_then(|o| o.tables.get(table)) else { return false };
    entries.contains_key(name) || entries.contains_key(&format!("minecraft:{name}"))
}

thread_local! {
    /// The first part of what is being read that is not known.
    static WHY: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}

/// Passes on what was read, remembering what could not be if it is the first.
pub(crate) fn known<T>(made: Option<T>, json: &Value) -> Option<T> {
    if made.is_none() && get().is_some() {
        WHY.with_borrow_mut(|why| {
            why.get_or_insert_with(|| short(json));
        });
    }
    made
}

/// What was remembered, as the end of a sentence; nothing is afterwards.
pub(crate) fn why() -> String {
    WHY.take().map_or_else(|| "it is not there".to_owned(), |w| format!("not known: {w}"))
}

thread_local! {
    static FAULTS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

/// Notes something wrong in the data.
pub(crate) fn fault(what: String) {
    FAULTS.with_borrow_mut(|f| {
        if f.len() < 20 && !f.contains(&what) {
            f.push(what);
        }
    });
}

/// What was wrong in the data this thread has read since it was last asked.
pub fn take_faults() -> Vec<String> {
    FAULTS.with_borrow_mut(std::mem::take)
}

/// A piece of data, cut short to be shown.
pub(crate) fn short(json: &Value) -> String {
    let text = json.to_string();
    if text.chars().count() > 100 { text.chars().take(100).collect::<String>() + "..." } else { text }
}

/// Text under a key, or nothing (noted).
pub(crate) fn text<'a>(json: &'a Value, key: &str) -> &'a str {
    json[key].as_str().unwrap_or_else(|| {
        fault(format!("no {key} in {}", short(json)));
        ""
    })
}

/// A number under a key, or 0 (noted).
pub(crate) fn number(json: &Value, key: &str) -> f64 {
    json[key].as_f64().unwrap_or_else(|| {
        fault(format!("no number {key} in {}", short(json)));
        0.0
    })
}

/// A whole number under a key, or 0 (noted).
pub(crate) fn whole(json: &Value, key: &str) -> i32 {
    number(json, key) as i32
}

/// A size of at least 1 under a key.
pub(crate) fn size(json: &Value, key: &str) -> i32 {
    let n = whole(json, key);
    if n < 1 {
        fault(format!("{key} must be at least 1 in {}", short(json)));
    }
    n.max(1)
}

/// A list under a key, or an empty one (noted).
pub(crate) fn list<'a>(json: &'a Value, key: &str) -> &'a [Value] {
    json[key].as_array().map_or_else(
        || {
            fault(format!("no list {key} in {}", short(json)));
            &[][..]
        },
        Vec::as_slice,
    )
}
