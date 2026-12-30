//! WebAssembly plugins: `.wasm` files in the `plugins` folder, run in a
//! small sandboxed interpreter. A plugin can only reach the server through
//! the functions it imports from the `titan` module, and every call into it
//! has a budget of work, so a plugin that loops forever is stopped, not the
//! server. The calls and their meaning are described in `docs/PLUGINS.md`.
//!
//! What a plugin asks for (a message, a block change, a kick) is collected
//! while it runs and carried out once it has returned, so a plugin never
//! runs inside another plugin's call or in the middle of the server's work.

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock, Weak};

use tracing::{info, warn};
use wasmi::{Caller, Config, Engine, Extern, Instance, Linker, Memory, Module, Store, Val};

use crate::state::Shared;

mod data;
#[cfg(test)]
#[path = "plugins/tests.rs"]
mod data_tests;

/// How much work one call into a plugin may do before it is stopped.
const FUEL_PER_CALL: u64 = 20_000_000;
/// The most bytes of text a plugin may hand the server at once.
const MAX_TEXT: u32 = 64 * 1024;

/// Something a plugin asked the server to do.
#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    Log(String),
    Broadcast(String),
    Message { player: String, text: String },
    Command(String),
    Kick { player: String, reason: String },
    SetBlock { pos: (i32, i32, i32), state: String },
    Register { name: String, help: String, op_only: bool },
    /// A command for those with a permission (none: for everybody), with other names it goes by.
    RegisterWith { name: String, help: String, node: String, aliases: Vec<String> },
    /// What a player may do was changed: their game is told which commands they have now.
    Permissions { uuid: uuid::Uuid },
    Teleport { player: String, to: (f64, f64, f64) },
    GameMode { player: String, mode: i32 },
    Give { player: String, item: String, count: i32 },
    Hotbar { player: String, text: String },
    /// Call the plugin's `on_timer(id)` after `delay` ticks, then every `period` ticks if that is above 0.
    Schedule { id: i32, delay: i32, period: i32 },
    Cancel { id: i32 },
    /// A sound for one player, where they stand.
    Sound { player: String, sound: String, volume: f32, pitch: f32 },
    /// A title (and subtitle) across a player's screen, with its fade in, stay and fade out in ticks.
    Title { player: String, title: String, subtitle: String, times: (i32, i32, i32) },
    /// Particles at a spot, for everyone near.
    Particle { name: String, pos: (f64, f64, f64), count: i32 },
    /// A creature made under an id already handed to the plugin, and one taken away.
    Spawn { name: String, pos: (f64, f64, f64), id: i32 },
    Despawn { id: i32 },
    /// One of a player's inventory slots set (by player-inventory number), or emptied with no item.
    SetSlot { player: String, index: i32, item: String, count: i32 },
    /// A boss bar of the plugin's: its title, how full (0 to 1), colour, style and who sees it; or taken away.
    BossBar { id: String, title: String, progress: f32, color: i32, style: i32, players: Vec<String> },
    BossBarGone { id: String },
    /// A player sent to a dimension (0, 1 or 2) and a spot.
    Travel { player: String, dim: u8, to: (f64, f64, f64) },
}

/// What the commands of Java plugins are listed under.
const JAVA: &str = "java";

/// A plugin's timer waiting to go off.
struct Timer {
    plugin: String,
    id: i32,
    due: i64,
    period: i64,
}

/// What a plugin's host functions see while it runs.
#[derive(Default)]
struct Host {
    actions: Vec<Action>,
    /// The players online when the call began, by name.
    online: Vec<String>,
    /// The server, for the calls that read from it while the plugin runs.
    shared: Weak<Shared>,
    /// What the plugin keeps between restarts, and where.
    storage: BTreeMap<String, String>,
    storage_file: Option<PathBuf>,
    storage_changed: bool,
    /// The plugin's name, and the network if the server's owner lets it use it.
    name: String,
    net: Option<std::sync::Arc<crate::plugin_net::Net>>,
    /// Whether it has been told off once already for reaching for a network it may not use.
    warned_net: bool,
    /// The databases, if the server's owner lets it use them, and where SQLite's files are kept.
    sql: Option<std::sync::Arc<titan_plugins::sql::Hub>>,
    sql_folder: PathBuf,
    warned_sql: bool,
    /// What it listens for by name (see `happen.rs`), and whether that changed.
    hears: Vec<String>,
    hears_changed: bool,
    /// What it would have come of the thing it is being told of.
    answer: Option<String>,
    /// What came of the last thing it asked, until it takes it.
    told: String,
}

/// Returned by the network calls to a plugin not allowed to use the network.
const NOT_ALLOWED: i32 = -2;

/// The file a plugin's storage is kept in: one `key<TAB>value` a line, with
/// tabs, line breaks and backslashes written as `\t`, `\n` and `\\`.
fn read_storage(path: &Path) -> BTreeMap<String, String> {
    let unescape = |s: &str| {
        let mut out = String::with_capacity(s.len());
        let mut chars = s.chars();
        while let Some(c) = chars.next() {
            if c == '\\' {
                match chars.next() {
                    Some('t') => out.push('\t'),
                    Some('n') => out.push('\n'),
                    Some(other) => out.push(other),
                    None => {}
                }
            } else {
                out.push(c);
            }
        }
        out
    };
    std::fs::read_to_string(path).unwrap_or_default().lines().filter_map(|line| line.split_once('\t')).map(|(k, v)| (unescape(k), unescape(v))).collect()
}

fn write_storage(path: &Path, storage: &BTreeMap<String, String>) {
    let escape = |s: &str| s.replace('\\', "\\\\").replace('\t', "\\t").replace('\n', "\\n");
    let text: String = storage.iter().map(|(k, v)| format!("{}\t{}\n", escape(k), escape(v))).collect();
    let temp = path.with_extension("data.tmp");
    if std::fs::write(&temp, text).and_then(|()| std::fs::rename(&temp, path)).is_err() {
        warn!("could not save {}", path.display());
    }
}

/// Writes bytes into a plugin's memory at `out`; false if the pointer is bad or out of range.
fn write_at(caller: &mut Caller<'_, Host>, out: i32, bytes: &[u8]) -> bool {
    let Ok(at) = usize::try_from(out) else { return false };
    let Some(memory) = caller.get_export("memory").and_then(Extern::into_memory) else { return false };
    memory.write(caller, at, bytes).is_ok()
}

/// Writes bytes into a plugin's memory if they fit in `capacity`; returns how many it needs.
fn give_back(caller: &mut Caller<'_, Host>, out: i32, capacity: i32, bytes: &[u8]) -> i32 {
    let needed = bytes.len() as i32;
    if needed <= capacity {
        let _ = write_at(caller, out, bytes);
    }
    needed
}

/// A command a plugin added.
#[derive(Debug, Clone)]
pub struct PluginCommand {
    pub name: String,
    pub help: String,
    pub op_only: bool,
    /// The permission it takes, for one added with `register_command_with` (empty: none).
    pub node: Option<String>,
    /// The command this is another name for.
    pub stands_for: Option<String>,
    pub plugin: String,
    /// The plugin's name as it is shown (`/help <plugin>` lists its commands).
    pub owner: String,
}

struct Plugin {
    name: String,
    store: Store<Host>,
    instance: Instance,
    memory: Option<Memory>,
    commands: Vec<PluginCommand>,
}

/// The plugins loaded, and the folder they came from.
pub struct Plugins {
    engine: Engine,
    dir: Option<PathBuf>,
    loaded: Mutex<Vec<Plugin>>,
    /// Every event some plugin has, so events none has cost nothing.
    exported: Mutex<HashSet<String>>,
    /// Timers plugins have set, and the tick it is now (by the server's count).
    timers: Mutex<Vec<Timer>>,
    now: std::sync::atomic::AtomicI64,
    shared: OnceLock<Weak<Shared>>,
    /// The network for plugins, and the plugins allowed to use it (`*` for all).
    net: std::sync::Arc<crate::plugin_net::Net>,
    network: Vec<String>,
    /// Their databases, the plugins allowed them, and where SQLite's files are kept.
    pub sql: std::sync::Arc<titan_plugins::sql::Hub>,
    sql_for: Vec<String>,
    sql_folder: PathBuf,
    /// Logins the plugins are being asked about, and which plugins are.
    pub logins: std::sync::Arc<titan_plugins::logins::Logins>,
    at_the_door: Mutex<Vec<String>>,
    /// What each player may do, as a plugin that manages permissions has it.
    pub permissions: std::sync::Arc<titan_plugins::permissions::Permissions>,
}

/// Reads bytes a plugin points at in its memory (up to what one send may carry).
fn read_bytes(caller: &Caller<'_, Host>, ptr: i32, len: i32) -> Option<Vec<u8>> {
    read_upto(caller, ptr, len, crate::plugin_net::MOST_AT_ONCE as u32)
}

fn read_upto(caller: &Caller<'_, Host>, ptr: i32, len: i32, most: u32) -> Option<Vec<u8>> {
    let memory = caller.get_export("memory").and_then(Extern::into_memory)?;
    let (ptr, len) = (u32::try_from(ptr).ok()?, u32::try_from(len).ok()?);
    if len > most {
        return None;
    }
    let mut bytes = vec![0; len as usize];
    memory.read(caller, ptr as usize, &mut bytes).ok()?;
    Some(bytes)
}

/// The network, if this plugin may use it; otherwise it is told once in the console how to allow it.
fn network(caller: &mut Caller<'_, Host>) -> Option<std::sync::Arc<crate::plugin_net::Net>> {
    let host = caller.data_mut();
    if host.net.is_none() && !host.warned_net {
        host.warned_net = true;
        warn!("plugin {} tried to use the network, which it is not allowed to; to allow it, add \"{}\" to plugin_network in titan.toml", host.name, host.name);
    }
    host.net.clone()
}

/// Reads text a plugin points at in its memory.
fn read_text(caller: &Caller<'_, Host>, ptr: i32, len: i32) -> Option<String> {
    let memory = caller.get_export("memory").and_then(Extern::into_memory)?;
    let (ptr, len) = (u32::try_from(ptr).ok()?, u32::try_from(len).ok()?);
    if len > MAX_TEXT {
        return None;
    }
    let mut bytes = vec![0; len as usize];
    memory.read(caller, ptr as usize, &mut bytes).ok()?;
    String::from_utf8(bytes).ok()
}

fn linker(engine: &Engine) -> Linker<Host> {
    let mut linker = Linker::<Host>::new(engine);
    let push = |caller: &mut Caller<'_, Host>, action: Option<Action>| {
        if let Some(action) = action {
            caller.data_mut().actions.push(action);
        }
    };
    let _ = linker.func_wrap("titan", "log", move |mut c: Caller<'_, Host>, p: i32, l: i32| {
        let a = read_text(&c, p, l).map(Action::Log);
        push(&mut c, a);
    });
    let _ = linker.func_wrap("titan", "broadcast", move |mut c: Caller<'_, Host>, p: i32, l: i32| {
        let a = read_text(&c, p, l).map(Action::Broadcast);
        push(&mut c, a);
    });
    let _ = linker.func_wrap("titan", "send_message", move |mut c: Caller<'_, Host>, np: i32, nl: i32, tp: i32, tl: i32| {
        let a = read_text(&c, np, nl).zip(read_text(&c, tp, tl)).map(|(player, text)| Action::Message { player, text });
        push(&mut c, a);
    });
    let _ = linker.func_wrap("titan", "run_command", move |mut c: Caller<'_, Host>, p: i32, l: i32| {
        let a = read_text(&c, p, l).map(Action::Command);
        push(&mut c, a);
    });
    let _ = linker.func_wrap("titan", "kick", move |mut c: Caller<'_, Host>, np: i32, nl: i32, rp: i32, rl: i32| {
        let a = read_text(&c, np, nl).zip(read_text(&c, rp, rl)).map(|(player, reason)| Action::Kick { player, reason });
        push(&mut c, a);
    });
    let _ = linker.func_wrap("titan", "set_block", move |mut c: Caller<'_, Host>, x: i32, y: i32, z: i32, p: i32, l: i32| {
        let a = read_text(&c, p, l).map(|state| Action::SetBlock { pos: (x, y, z), state });
        push(&mut c, a);
    });
    let _ = linker.func_wrap("titan", "register_command", move |mut c: Caller<'_, Host>, np: i32, nl: i32, hp: i32, hl: i32, op_only: i32| {
        let a = read_text(&c, np, nl).zip(read_text(&c, hp, hl)).map(|(name, help)| Action::Register { name: name.trim_start_matches('/').to_ascii_lowercase(), help, op_only: op_only != 0 });
        push(&mut c, a);
    });
    let _ = linker.func_wrap("titan", "listen", |mut c: Caller<'_, Host>, p: i32, l: i32| -> i32 {
        let Some(name) = read_text(&c, p, l) else { return 0 };
        if !crate::happen::known(&name) {
            warn!("plugin {} listens for \"{name}\", which there is nothing of", c.data().name);
            return 0;
        }
        let host = c.data_mut();
        if !host.hears.contains(&name) {
            host.hears.push(name);
            host.hears_changed = true;
        }
        1
    });
    let _ = linker.func_wrap("titan", "answer", |mut c: Caller<'_, Host>, p: i32, l: i32| {
        let answer = read_text(&c, p, l);
        c.data_mut().answer = answer;
    });
    // Asks something of the server, or has it do something, at once; the length of the answer
    // (which `take_answer` then writes out), or -1 where there is none.
    let _ = linker.func_wrap("titan", "ask", |mut c: Caller<'_, Host>, wp: i32, wl: i32, ap: i32, al: i32, bp: i32, bl: i32| -> i32 {
        let (Some(what), Some(a), Some(b)) = (read_text(&c, wp, wl), read_text(&c, ap, al), read_text(&c, bp, bl)) else { return -1 };
        let answer = c.data().shared.upgrade().and_then(|s| crate::java::asked_by_own(&s, &what, &a, &b));
        let length = answer.as_ref().map_or(-1, |a| a.len() as i32);
        c.data_mut().told = answer.unwrap_or_default();
        length
    });
    let _ = linker.func_wrap("titan", "take_answer", |mut c: Caller<'_, Host>, out: i32, capacity: i32| -> i32 {
        let told = std::mem::take(&mut c.data_mut().told);
        give_back(&mut c, out, capacity, told.as_bytes())
    });
    let _ = linker.func_wrap("titan", "player_count", |c: Caller<'_, Host>| -> i32 { c.data().online.len() as i32 });
    // The names of the players online, one per line, written into the plugin's
    // memory if they fit; the length they need is returned either way.
    let _ = linker.func_wrap("titan", "online_players", |mut c: Caller<'_, Host>, out: i32, capacity: i32| -> i32 {
        let text = c.data().online.join("\n");
        give_back(&mut c, out, capacity, text.as_bytes())
    });
    let _ = linker.func_wrap("titan", "teleport", move |mut c: Caller<'_, Host>, np: i32, nl: i32, x: f64, y: f64, z: f64| {
        let a = read_text(&c, np, nl).map(|player| Action::Teleport { player, to: (x, y, z) });
        push(&mut c, a);
    });
    let _ = linker.func_wrap("titan", "set_game_mode", move |mut c: Caller<'_, Host>, np: i32, nl: i32, mode: i32| {
        let a = read_text(&c, np, nl).filter(|_| (0..=3).contains(&mode)).map(|player| Action::GameMode { player, mode });
        push(&mut c, a);
    });
    let _ = linker.func_wrap("titan", "give_item", move |mut c: Caller<'_, Host>, np: i32, nl: i32, ip: i32, il: i32, count: i32| {
        let a = read_text(&c, np, nl).zip(read_text(&c, ip, il)).map(|(player, item)| Action::Give { player, item, count });
        push(&mut c, a);
    });
    let _ = linker.func_wrap("titan", "send_action_bar", move |mut c: Caller<'_, Host>, np: i32, nl: i32, tp: i32, tl: i32| {
        let a = read_text(&c, np, nl).zip(read_text(&c, tp, tl)).map(|(player, text)| Action::Hotbar { player, text });
        push(&mut c, a);
    });
    // Where a player stands: three little-endian f64s (x, y, z) written at `out`; 1 if they are online.
    let _ = linker.func_wrap("titan", "get_player_position", |mut c: Caller<'_, Host>, np: i32, nl: i32, out: i32| -> i32 {
        let Some(name) = read_text(&c, np, nl) else { return 0 };
        let Some(shared) = c.data().shared.upgrade() else { return 0 };
        let Some((_, (x, y, z))) = shared.players.position_of(&name) else { return 0 };
        let bytes: Vec<u8> = [x, y, z].iter().flat_map(|v| v.to_le_bytes()).collect();
        if !write_at(&mut c, out, &bytes) {
            return 0;
        }
        1
    });
    // A block, written out in full (`oak_stairs[facing=east,...]`); returns the length it needs, or -1 outside the world.
    let _ = linker.func_wrap("titan", "get_block", |mut c: Caller<'_, Host>, x: i32, y: i32, z: i32, out: i32, capacity: i32| -> i32 {
        let Some(shared) = c.data().shared.upgrade() else { return -1 };
        let Some(state) = shared.world.block_at(x, y, z) else { return -1 };
        let text = shared.world.blocks().describe(state);
        give_back(&mut c, out, capacity, text.as_bytes())
    });
    let _ = linker.func_wrap("titan", "is_op", |c: Caller<'_, Host>, np: i32, nl: i32| -> i32 { read_text(&c, np, nl).is_some_and(|n| crate::access::is_op(&n)).into() });
    let _ = linker.func_wrap("titan", "world_time", |c: Caller<'_, Host>| -> i64 { c.data().shared.upgrade().map_or(0, |s| s.day_time()) });
    // Storage kept between restarts, one set for each plugin.
    let _ = linker.func_wrap("titan", "storage_get", |mut c: Caller<'_, Host>, kp: i32, kl: i32, out: i32, capacity: i32| -> i32 {
        let Some(key) = read_text(&c, kp, kl) else { return -1 };
        let Some(value) = c.data().storage.get(&key).cloned() else { return -1 };
        give_back(&mut c, out, capacity, value.as_bytes())
    });
    let _ = linker.func_wrap("titan", "storage_set", |mut c: Caller<'_, Host>, kp: i32, kl: i32, vp: i32, vl: i32| {
        if let Some((key, value)) = read_text(&c, kp, kl).zip(read_text(&c, vp, vl)) {
            let host = c.data_mut();
            if host.storage.len() < 100_000 || host.storage.contains_key(&key) {
                host.storage.insert(key, value);
                host.storage_changed = true;
            }
        }
    });
    let _ = linker.func_wrap("titan", "schedule", move |mut c: Caller<'_, Host>, id: i32, delay: i32, period: i32| {
        push(&mut c, Some(Action::Schedule { id, delay: delay.max(1), period: period.max(0) }));
    });
    let _ = linker.func_wrap("titan", "cancel_timer", move |mut c: Caller<'_, Host>, id: i32| {
        push(&mut c, Some(Action::Cancel { id }));
    });
    let _ = linker.func_wrap("titan", "storage_remove", |mut c: Caller<'_, Host>, kp: i32, kl: i32| {
        if let Some(key) = read_text(&c, kp, kl) {
            let host = c.data_mut();
            host.storage_changed |= host.storage.remove(&key).is_some();
        }
    });
    add_player_calls(&mut linker);
    add_world_calls(&mut linker);
    add_effect_calls(&mut linker);
    add_network_calls(&mut linker);
    data::add_data_calls(&mut linker);
    linker
}

/// What a plugin may ask about a player: where they are, which way they
/// look, their game mode, health and food, and who they are.
fn add_player_calls(linker: &mut Linker<Host>) {
    let view = |c: &Caller<'_, Host>, np: i32, nl: i32| -> Option<crate::players::PluginView> {
        let name = read_text(c, np, nl)?;
        c.data().shared.upgrade()?.players.plugin_view(&name)
    };
    let _ = linker.func_wrap("titan", "get_player_dimension", move |mut c: Caller<'_, Host>, np: i32, nl: i32, out: i32, capacity: i32| -> i32 {
        let Some(v) = view(&c, np, nl) else { return -1 };
        let name = crate::playerdata::dimension_name(v.dim).trim_start_matches("minecraft:");
        give_back(&mut c, out, capacity, name.as_bytes())
    });
    let _ = linker.func_wrap("titan", "get_player_uuid", move |mut c: Caller<'_, Host>, np: i32, nl: i32, out: i32, capacity: i32| -> i32 {
        let Some(v) = view(&c, np, nl) else { return -1 };
        give_back(&mut c, out, capacity, v.uuid.to_string().as_bytes())
    });
    // Two little-endian f32s at `out`: the yaw and the pitch.
    let _ = linker.func_wrap("titan", "get_player_rotation", move |mut c: Caller<'_, Host>, np: i32, nl: i32, out: i32| -> i32 {
        let Some(v) = view(&c, np, nl) else { return 0 };
        let bytes: Vec<u8> = [v.yaw, v.pitch].iter().flat_map(|n| n.to_le_bytes()).collect();
        if !write_at(&mut c, out, &bytes) {
            return 0;
        }
        1
    });
    let _ = linker.func_wrap("titan", "get_game_mode", move |c: Caller<'_, Host>, np: i32, nl: i32| -> i32 { view(&c, np, nl).map_or(-1, |v| v.game_mode) });
    let _ = linker.func_wrap("titan", "get_player_health", move |c: Caller<'_, Host>, np: i32, nl: i32| -> f32 { view(&c, np, nl).map_or(-1.0, |v| v.health) });
    let _ = linker.func_wrap("titan", "get_player_food", move |c: Caller<'_, Host>, np: i32, nl: i32| -> i32 { view(&c, np, nl).map_or(-1, |v| v.food) });
    let _ = linker.func_wrap("titan", "now_millis", |_: Caller<'_, Host>| -> i64 { std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64) });
    let _ = linker.func_wrap("titan", "random", |_: Caller<'_, Host>| -> i64 {
        static STATE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let seed = STATE.fetch_add(0x9E37_79B9_7F4A_7C15, std::sync::atomic::Ordering::Relaxed) ^ std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos() as u64);
        let mut x = seed;
        x ^= x >> 30;
        x = x.wrapping_mul(0xBF58_476D_1CE4_E5B9);
        x ^= x >> 27;
        x = x.wrapping_mul(0x94D0_49BB_1331_11EB);
        (x ^ (x >> 31)) as i64
    });
    // The plugin's own settings file, `plugins/<name>.toml`, as text (for the plugin to read as it likes).
    let _ = linker.func_wrap("titan", "read_config", |mut c: Caller<'_, Host>, out: i32, capacity: i32| -> i32 {
        let Some(path) = c.data().storage_file.as_ref().map(|f| f.with_extension("toml")) else { return -1 };
        match std::fs::read_to_string(path) {
            Ok(text) => give_back(&mut c, out, capacity, text.as_bytes()),
            Err(_) => -1,
        }
    });
    // Writes the settings file, but only if there is none yet (so the owner's changes are kept).
    let _ = linker.func_wrap("titan", "write_default_config", |c: Caller<'_, Host>, p: i32, l: i32| {
        let Some(path) = c.data().storage_file.as_ref().map(|f| f.with_extension("toml")) else { return };
        if let (false, Some(text)) = (path.exists(), read_text(&c, p, l)) {
            let _ = std::fs::write(path, text);
        }
    });
}

/// Creatures, inventories, boss bars and travel between dimensions.
fn add_world_calls(linker: &mut Linker<Host>) {
    // A creature by the game's name; returns the id it will have (it is made once the plugin returns), or -1.
    let _ = linker.func_wrap("titan", "spawn_entity", |mut c: Caller<'_, Host>, np: i32, nl: i32, x: f64, y: f64, z: f64| -> i32 {
        let Some(name) = read_text(&c, np, nl).map(|n| n.trim_start_matches("minecraft:").to_owned()) else { return -1 };
        let Some(shared) = c.data().shared.upgrade() else { return -1 };
        if crate::mobs::entity_type_of(&name).is_none() {
            return -1;
        }
        let id = shared.next_entity_id();
        c.data_mut().actions.push(Action::Spawn { name, pos: (x, y, z), id });
        id
    });
    let _ = linker.func_wrap("titan", "remove_entity", |mut c: Caller<'_, Host>, id: i32| {
        c.data_mut().actions.push(Action::Despawn { id });
    });
    // The creatures within `reach` of a spot, one a line: `id kind x y z`.
    let _ = linker.func_wrap("titan", "nearby_entities", |mut c: Caller<'_, Host>, x: f64, y: f64, z: f64, reach: f64, out: i32, capacity: i32| -> i32 {
        let Some(shared) = c.data().shared.upgrade() else { return 0 };
        let text: String = shared.mobs.nearby((x, y, z), reach.clamp(0.0, 256.0)).iter().map(|(id, kind, p)| format!("{id} {kind} {:.2} {:.2} {:.2}\n", p.0, p.1, p.2)).collect();
        give_back(&mut c, out, capacity, text.as_bytes())
    });
    // What a player carries, one slot a line: `number item count` (0 to 8 the hotbar, 9 to 35 the rest, 36 to 39 feet to head, 40 the other hand).
    let _ = linker.func_wrap("titan", "get_inventory", |mut c: Caller<'_, Host>, np: i32, nl: i32, out: i32, capacity: i32| -> i32 {
        let Some(name) = read_text(&c, np, nl) else { return -1 };
        let Some(shared) = c.data().shared.upgrade() else { return -1 };
        let Some((uuid, _)) = shared.players.uuid_of(&name) else { return -1 };
        let mut text = String::new();
        for index in 0..=40 {
            let Some(raw) = crate::players::window_key(index).and_then(|key| shared.players.slot_of(uuid, key)) else { continue };
            if let Some(item) = crate::container::item_of(&raw).and_then(crate::drops::item_name) {
                text.push_str(&format!("{index} {item} {}\n", crate::drops::count_of(&raw)));
            }
        }
        give_back(&mut c, out, capacity, text.as_bytes())
    });
    let _ = linker.func_wrap("titan", "set_inventory_slot", |mut c: Caller<'_, Host>, np: i32, nl: i32, index: i32, ip: i32, il: i32, count: i32| {
        if let (Some(player), Some(item)) = (read_text(&c, np, nl), read_text(&c, ip, il)) {
            c.data_mut().actions.push(Action::SetSlot { player, index, item, count });
        }
    });
    let _ = linker.func_wrap("titan", "bossbar_set", |mut c: Caller<'_, Host>, ip: i32, il: i32, tp: i32, tl: i32, progress: f32, color: i32, style: i32, pp: i32, pl: i32| {
        if let (Some(id), Some(title), Some(players)) = (read_text(&c, ip, il), read_text(&c, tp, tl), read_text(&c, pp, pl)) {
            let players = players.split([',', '\n', ' ']).filter(|n| !n.is_empty()).map(str::to_owned).collect();
            c.data_mut().actions.push(Action::BossBar { id, title, progress, color, style, players });
        }
    });
    let _ = linker.func_wrap("titan", "bossbar_remove", |mut c: Caller<'_, Host>, ip: i32, il: i32| {
        if let Some(id) = read_text(&c, ip, il) {
            c.data_mut().actions.push(Action::BossBarGone { id });
        }
    });
    // Scores: set one (the objective must exist; make it with `scoreboard objectives add` through run_command), or read one.
    let _ = linker.func_wrap("titan", "scoreboard_set", |c: Caller<'_, Host>, op: i32, ol: i32, hp: i32, hl: i32, score: i32| -> i32 {
        let (Some(objective), Some(holder)) = (read_text(&c, op, ol), read_text(&c, hp, hl)) else { return 0 };
        let Some(shared) = c.data().shared.upgrade() else { return 0 };
        shared.scoreboard.update(&shared.players, &holder, &objective, |_| score).is_ok().into()
    });
    let _ = linker.func_wrap("titan", "scoreboard_get", |c: Caller<'_, Host>, op: i32, ol: i32, hp: i32, hl: i32| -> i32 {
        let (Some(objective), Some(holder)) = (read_text(&c, op, ol), read_text(&c, hp, hl)) else { return i32::MIN };
        c.data().shared.upgrade().and_then(|s| s.scoreboard.get(&holder, &objective)).unwrap_or(i32::MIN)
    });
    let _ = linker.func_wrap("titan", "teleport_dimension", |mut c: Caller<'_, Host>, np: i32, nl: i32, dp: i32, dl: i32, x: f64, y: f64, z: f64| -> i32 {
        let (Some(player), Some(dim)) = (read_text(&c, np, nl), read_text(&c, dp, dl)) else { return 0 };
        let dim = match dim.trim_start_matches("minecraft:") {
            "nether" => 1,
            "end" => 2,
            name => match crate::land::number_of(name) {
                Some(dim) => dim,
                None => return 0,
            },
        };
        c.data_mut().actions.push(Action::Travel { player, dim, to: (x, y, z) });
        1
    });
}

/// Sounds, titles and particles.
fn add_effect_calls(linker: &mut Linker<Host>) {
    let _ = linker.func_wrap("titan", "play_sound", |mut c: Caller<'_, Host>, np: i32, nl: i32, sp: i32, sl: i32, volume: f32, pitch: f32| {
        if let Some((player, sound)) = read_text(&c, np, nl).zip(read_text(&c, sp, sl)) {
            c.data_mut().actions.push(Action::Sound { player, sound, volume, pitch });
        }
    });
    let _ = linker.func_wrap("titan", "show_title", |mut c: Caller<'_, Host>, np: i32, nl: i32, tp: i32, tl: i32, sp: i32, sl: i32, fade_in: i32, stay: i32, fade_out: i32| {
        if let (Some(player), Some(title), Some(subtitle)) = (read_text(&c, np, nl), read_text(&c, tp, tl), read_text(&c, sp, sl)) {
            c.data_mut().actions.push(Action::Title { player, title, subtitle, times: (fade_in.max(0), stay.max(0), fade_out.max(0)) });
        }
    });
    let _ = linker.func_wrap("titan", "spawn_particle", |mut c: Caller<'_, Host>, np: i32, nl: i32, x: f64, y: f64, z: f64, count: i32| {
        if let Some(name) = read_text(&c, np, nl) {
            c.data_mut().actions.push(Action::Particle { name, pos: (x, y, z), count: count.clamp(1, 1000) });
        }
    });
}

/// TCP, UDP and HTTP, for plugins the owner allows (`plugin_network`).
/// Each returns `NOT_ALLOWED` (-2) to any other plugin.
fn add_network_calls(linker: &mut Linker<Host>) {
    let port = |p: i32| u16::try_from(p).ok();
    let _ = linker.func_wrap("titan", "tcp_connect", move |mut c: Caller<'_, Host>, hp: i32, hl: i32, p: i32| -> i32 {
        let Some(net) = network(&mut c) else { return NOT_ALLOWED };
        let (Some(host), Some(p)) = (read_text(&c, hp, hl), port(p)) else { return -1 };
        net.connect(&c.data().name, &host, p)
    });
    let _ = linker.func_wrap("titan", "tcp_listen", move |mut c: Caller<'_, Host>, p: i32| -> i32 {
        let Some(net) = network(&mut c) else { return NOT_ALLOWED };
        let Some(p) = port(p) else { return -1 };
        let name = c.data().name.clone();
        net.listen(&name, p).unwrap_or_else(|err| {
            warn!("plugin {name} could not listen on port {p}: {err}");
            -1
        })
    });
    let _ = linker.func_wrap("titan", "udp_bind", move |mut c: Caller<'_, Host>, p: i32| -> i32 {
        let Some(net) = network(&mut c) else { return NOT_ALLOWED };
        let Some(p) = port(p) else { return -1 };
        let name = c.data().name.clone();
        net.bind_udp(&name, p).unwrap_or_else(|err| {
            warn!("plugin {name} could not use UDP port {p}: {err}");
            -1
        })
    });
    let _ = linker.func_wrap("titan", "socket_send", |mut c: Caller<'_, Host>, handle: i32, dp: i32, dl: i32| -> i32 {
        let Some(net) = network(&mut c) else { return NOT_ALLOWED };
        let Some(bytes) = read_bytes(&c, dp, dl) else { return 0 };
        net.send(&c.data().name, handle, bytes).into()
    });
    let _ = linker.func_wrap("titan", "udp_send", |mut c: Caller<'_, Host>, handle: i32, ap: i32, al: i32, dp: i32, dl: i32| -> i32 {
        let Some(net) = network(&mut c) else { return NOT_ALLOWED };
        let (Some(to), Some(bytes)) = (read_text(&c, ap, al), read_bytes(&c, dp, dl)) else { return 0 };
        net.send_to(&c.data().name, handle, &to, &bytes).into()
    });
    let _ = linker.func_wrap("titan", "socket_close", |mut c: Caller<'_, Host>, handle: i32| {
        if let Some(net) = network(&mut c) {
            net.close(&c.data().name, handle);
        }
    });
    let _ = linker.func_wrap("titan", "http_request", |mut c: Caller<'_, Host>, mp: i32, ml: i32, up: i32, ul: i32, hp: i32, hl: i32, bp: i32, bl: i32| -> i32 {
        let Some(net) = network(&mut c) else { return NOT_ALLOWED };
        let (Some(method), Some(url), Some(headers), Some(body)) = (read_text(&c, mp, ml), read_text(&c, up, ul), read_text(&c, hp, hl), read_bytes(&c, bp, bl)) else { return -1 };
        net.http(&c.data().name, &method, &url, &headers, body)
    });
}

impl Plugin {
    fn load(engine: &Engine, linker: &Linker<Host>, path: &Path, net: Option<std::sync::Arc<crate::plugin_net::Net>>) -> Result<Self, String> {
        let bytes = std::fs::read(path).map_err(|e| format!("could not read it: {e}"))?;
        let mut plugin = Self::from_bytes(engine, linker, &plugin_name(path), &bytes)?;
        let file = path.with_extension("data");
        let host = plugin.store.data_mut();
        host.net = net;
        host.storage = read_storage(&file);
        host.storage_file = Some(file);
        Ok(plugin)
    }

    /// Writes the plugin's storage if it changed.
    fn save_storage(&mut self) {
        let host = self.store.data_mut();
        if host.storage_changed {
            host.storage_changed = false;
            if let Some(file) = &host.storage_file {
                write_storage(file, &host.storage);
            }
        }
    }

    /// The names of the events the plugin has.
    fn exports(&self) -> Vec<String> {
        self.instance.exports(&self.store).map(|e| e.name().to_owned()).collect()
    }

    fn from_bytes(engine: &Engine, linker: &Linker<Host>, name: &str, bytes: &[u8]) -> Result<Self, String> {
        let module = Module::new(engine, bytes).map_err(|e| format!("it is not a WebAssembly module: {e}"))?;
        let mut store = Store::new(engine, Host { name: name.to_owned(), ..Host::default() });
        let _ = store.set_fuel(FUEL_PER_CALL);
        let instance = linker.instantiate(&mut store, &module).and_then(|pre| pre.start(&mut store)).map_err(|e| format!("it could not start: {e}"))?;
        let memory = instance.get_memory(&store, "memory");
        Ok(Self { name: name.to_owned(), store, instance, memory, commands: Vec::new() })
    }

    /// Copies text into the plugin's memory (through its `titan_alloc`) and gives where it is.
    fn put_text(&mut self, text: &[u8]) -> Option<(i32, i32)> {
        let alloc = self.instance.get_typed_func::<i32, i32>(&self.store, "titan_alloc").ok()?;
        let len = text.len() as i32;
        let ptr = alloc.call(&mut self.store, len).ok()?;
        self.memory?.write(&mut self.store, ptr as usize, text).ok()?;
        Some((ptr, len))
    }

    /// Calls an exported function, if the plugin has it, with text and number arguments.
    /// Returns what it returned (0 when it returns nothing), or `None` if it is missing or failed.
    #[cfg(test)]
    fn call(&mut self, export: &str, texts: &[&str], numbers: &[i32], online: &[String]) -> Option<i32> {
        let raw: Vec<&[u8]> = texts.iter().map(|t| t.as_bytes()).collect();
        self.call_raw(export, &raw, numbers, online)
    }

    /// As [`call`](Self::call), with the "text" arguments as any bytes (what came over the network).
    fn call_raw(&mut self, export: &str, texts: &[&[u8]], numbers: &[i32], online: &[String]) -> Option<i32> {
        let func = self.instance.get_func(&self.store, export)?;
        self.store.data_mut().online = online.to_vec();
        // (What it is handed takes work to read: more of it, more leave.)
        let _ = self.store.set_fuel(FUEL_PER_CALL + 64 * texts.iter().map(|t| t.len() as u64).sum::<u64>());
        let mut args = Vec::new();
        let mut handed = Vec::new();
        for text in texts {
            let Some((ptr, len)) = self.put_text(text) else {
                warn!("plugin {} has {export} but no titan_alloc to take text with", self.name);
                return None;
            };
            handed.push((ptr, len));
            args.extend([Val::I32(ptr), Val::I32(len)]);
        }
        args.extend(numbers.iter().map(|n| Val::I32(*n)));
        let mut results = vec![Val::I32(0); func.ty(&self.store).results().len()];
        let outcome = func.call(&mut self.store, &args, &mut results);
        // The plugin's own memory for the text is handed back, if it can take it.
        if let Ok(free) = self.instance.get_typed_func::<(i32, i32), ()>(&self.store, "titan_free") {
            for (ptr, len) in handed {
                let _ = self.store.set_fuel(FUEL_PER_CALL);
                let _ = free.call(&mut self.store, (ptr, len));
            }
        }
        self.save_storage();
        match outcome {
            Ok(()) => Some(results.first().and_then(Val::i32).unwrap_or(0)),
            Err(err) => {
                warn!("plugin {} failed in {export}: {err}", self.name);
                None
            }
        }
    }
}

fn plugin_name(path: &Path) -> String {
    path.file_stem().map_or_else(|| "plugin".to_owned(), |s| s.to_string_lossy().into_owned())
}

thread_local! {
    /// How deep plugin calls are nested (a plugin's command can run another command).
    static DEPTH: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
    /// Whether a plugin is running on this thread: what comes of what it asks is not told to
    /// plugins again (they are held while one runs).
    static RUNNING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

impl Plugins {
    /// No plugins.
    pub fn none() -> Self {
        Self::on(Engine::new(&Config::default()), None)
    }

    fn on(engine: Engine, dir: Option<PathBuf>) -> Self {
        Self {
            engine,
            dir,
            loaded: Mutex::default(),
            exported: Mutex::default(),
            timers: Mutex::default(),
            now: std::sync::atomic::AtomicI64::new(0),
            shared: OnceLock::new(),
            net: crate::plugin_net::Net::new(),
            network: Vec::new(),
            sql: titan_plugins::sql::Hub::new(),
            sql_for: Vec::new(),
            sql_folder: PathBuf::new(),
            logins: std::sync::Arc::default(),
            at_the_door: Mutex::default(),
            permissions: std::sync::Arc::default(),
        }
    }

    /// Loads every `.wasm` file in `dir` (making the folder if it is not there). The settings
    /// say which may use the network and databases (by name, or all with `*`).
    pub fn load(dir: &Path, settings: &crate::config::Config) -> Self {
        let mut config = Config::default();
        config.consume_fuel(true);
        let mut plugins = Self::on(Engine::new(&config), Some(dir.to_owned()));
        plugins.network.clone_from(&settings.plugin_network);
        plugins.sql_for.clone_from(&settings.plugin_sql);
        plugins.sql_folder = if settings.plugin_sql_folder.is_empty() { dir.to_owned() } else { PathBuf::from(&settings.plugin_sql_folder) };
        plugins.reload_files();
        plugins
    }

    fn reload_files(&self) {
        let Some(dir) = &self.dir else { return };
        if !dir.exists() {
            let _ = std::fs::create_dir_all(dir);
        }
        let mut files: Vec<PathBuf> = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "wasm")).collect();
        files.sort();
        let linker = linker(&self.engine);
        let mut loaded = Vec::new();
        // Whatever the plugins had open is closed: they start again from nothing.
        self.net.close_all();
        self.sql.close_all();
        self.logins.clear();
        self.permissions.clear();
        for path in files {
            let name = plugin_name(&path);
            let allowed = self.network.iter().any(|n| n == "*" || n.eq_ignore_ascii_case(&name));
            match Plugin::load(&self.engine, &linker, &path, allowed.then(|| self.net.clone())) {
                Ok(mut plugin) => {
                    let host = plugin.store.data_mut();
                    host.sql = self.sql_for.iter().any(|n| n == "*" || n.eq_ignore_ascii_case(&name)).then(|| self.sql.clone());
                    host.sql_folder.clone_from(&self.sql_folder);
                    loaded.push(plugin);
                }
                Err(err) => warn!("could not load plugin {}: {err}", path.display()),
            }
        }
        *self.exported.lock().unwrap_or_else(|e| e.into_inner()) = loaded.iter().flat_map(Plugin::exports).collect();
        *self.at_the_door.lock().unwrap_or_else(|e| e.into_inner()) = loaded.iter().filter(|p| p.exports().iter().any(|e| e == "on_login")).map(|p| p.name.clone()).collect();
        self.timers.lock().unwrap_or_else(|e| e.into_inner()).clear();
        *self.loaded.lock().unwrap_or_else(|e| e.into_inner()) = loaded;
        crate::happen::own_hears(Weak::new(), &[]);
    }

    /// Whether any plugin has an event.
    pub fn wants(&self, export: &str) -> bool {
        // (Java plugins are told of moving too; whether any listens is theirs to know.)
        self.exported.lock().unwrap_or_else(|e| e.into_inner()).contains(export) || crate::java::kind_of(export).is_some_and(crate::java::listens)
    }

    /// Starts the plugins (their `on_load`), carrying out what they ask for.
    pub fn start(&self, shared: &std::sync::Arc<Shared>) {
        let _ = self.shared.set(std::sync::Arc::downgrade(shared));
        self.start_loaded(shared);
        if let Some(dir) = &self.dir {
            crate::java::start(shared, dir);
        }
    }

    fn start_loaded(&self, shared: &Shared) {
        let count = self.loaded.lock().unwrap_or_else(|e| e.into_inner()).len();
        if count == 0 {
            return;
        }
        self.each(shared, "on_load", &[], &[]);
        for plugin in self.loaded.lock().unwrap_or_else(|e| e.into_inner()).iter() {
            let commands: Vec<String> = plugin.commands.iter().map(|c| format!("/{}", c.name)).collect();
            if commands.is_empty() {
                info!("§7Plugin §f{}§7 loaded", plugin.name);
            } else {
                info!("§7Plugin §f{}§7 loaded, adding {}", plugin.name, commands.join(", "));
            }
        }
    }

    /// Reads the folder again and starts what is there.
    pub fn reload(&self, shared: &Shared) {
        // (Not at the asking of a plugin, which would be taken away while it runs.)
        if RUNNING.get() {
            return;
        }
        self.reload_files();
        self.start_loaded(shared);
        // (Their commands may be others now, and who may use what.)
        for name in shared.players.names() {
            crate::commands::send_permissions(shared, &name);
        }
    }

    pub fn names(&self) -> Vec<String> {
        if RUNNING.get() {
            return Vec::new();
        }
        self.loaded.lock().unwrap_or_else(|e| e.into_inner()).iter().map(|p| p.name.clone()).collect()
    }

    /// Whether any plugin may use the network (so the server keeps listening for it while empty).
    pub fn networked(&self) -> bool {
        !self.network.is_empty() && !RUNNING.get() && !self.loaded.lock().unwrap_or_else(|e| e.into_inner()).is_empty()
    }

    /// The commands the plugins added.
    pub fn commands(&self) -> Vec<PluginCommand> {
        // (While one runs they are held, and theirs are not to be had.)
        let mut all: Vec<PluginCommand> = if RUNNING.get() { Vec::new() } else { self.loaded.lock().unwrap_or_else(|e| e.into_inner()).iter().flat_map(|p| p.commands.clone()).collect() };
        // Those of Java plugins, which decide for themselves who may use them.
        all.extend(crate::java::commands().into_iter().map(|(name, help, owner)| PluginCommand { name, help, op_only: false, node: None, stands_for: None, plugin: JAVA.to_owned(), owner }));
        all
    }

    /// Calls every plugin that has `export`; true if any returned non-zero (asked to cancel).
    fn each(&self, shared: &Shared, export: &str, texts: &[&str], numbers: &[i32]) -> bool {
        self.each_in(shared, None, export, texts, numbers)
    }

    /// Like [`each`](Self::each), for one plugin only when `only` names it.
    fn each_in(&self, shared: &Shared, only: Option<&str>, export: &str, texts: &[&str], numbers: &[i32]) -> bool {
        let raw: Vec<&[u8]> = texts.iter().map(|t| t.as_bytes()).collect();
        self.each_raw(shared, only, export, &raw, numbers)
    }

    fn each_raw(&self, shared: &Shared, only: Option<&str>, export: &str, texts: &[&[u8]], numbers: &[i32]) -> bool {
        if RUNNING.get() || DEPTH.get() >= 4 || !self.wants(export) {
            return false;
        }
        let online = shared.players.names();
        let weak = self.shared.get().cloned().unwrap_or_default();
        let mut cancelled = false;
        let mut actions = Vec::new();
        {
            let mut loaded = self.loaded.lock().unwrap_or_else(|e| e.into_inner());
            if loaded.is_empty() {
                return false;
            }
            let now = self.now.load(std::sync::atomic::Ordering::Relaxed);
            for plugin in loaded.iter_mut().filter(|p| only.is_none_or(|name| p.name == name)) {
                plugin.store.data_mut().shared = weak.clone();
                RUNNING.set(true);
                cancelled |= plugin.call_raw(export, texts, numbers, &online).is_some_and(|r| r != 0);
                RUNNING.set(false);
                actions.extend(self.take_actions(plugin, now));
            }
            self.note(&mut loaded);
        }
        DEPTH.set(DEPTH.get() + 1);
        for (plugin, action) in actions {
            apply(shared, &plugin, action);
        }
        DEPTH.set(DEPTH.get() - 1);
        cancelled
    }

    /// Takes in what the plugins have come to listen for, if that changed.
    fn note(&self, loaded: &mut [Plugin]) {
        let mut changed = false;
        for plugin in loaded.iter_mut() {
            changed |= std::mem::take(&mut plugin.store.data_mut().hears_changed);
        }
        if changed {
            let names: Vec<String> = loaded.iter().flat_map(|p| p.store.data().hears.clone()).collect();
            crate::happen::own_hears(self.shared.get().cloned().unwrap_or_default(), &names);
        }
    }

    /// Something happened that plugins listen for by name (`happen.rs`): what they would have come of it.
    pub fn on_event(&self, shared: &Shared, name: &str, about: &str) -> crate::happen::Answer {
        use crate::happen::Answer;
        if RUNNING.get() || DEPTH.get() >= 4 {
            return Answer::Yes;
        }
        let online = shared.players.names();
        let mut answer = Answer::Yes;
        let mut actions = Vec::new();
        {
            let mut loaded = self.loaded.lock().unwrap_or_else(|e| e.into_inner());
            let now = self.now.load(std::sync::atomic::Ordering::Relaxed);
            for plugin in loaded.iter_mut().filter(|p| p.store.data().hears.iter().any(|h| h == name)) {
                let host = plugin.store.data_mut();
                host.shared = self.shared.get().cloned().unwrap_or_default();
                host.answer = None;
                RUNNING.set(true);
                let stopped = plugin.call_raw("on_event", &[name.as_bytes(), about.as_bytes()], &[], &online).is_some_and(|r| r != 0);
                RUNNING.set(false);
                if stopped {
                    answer = Answer::No;
                } else if let Some(to) = plugin.store.data_mut().answer.take().filter(|_| !answer.no()) {
                    answer = Answer::Instead(to);
                }
                actions.extend(self.take_actions(plugin, now));
            }
            self.note(&mut loaded);
        }
        DEPTH.set(DEPTH.get() + 1);
        for (plugin, action) in actions {
            apply(shared, &plugin, action);
        }
        DEPTH.set(DEPTH.get() - 1);
        answer
    }

    pub fn on_join(&self, shared: &Shared, player: &str) {
        self.each(shared, "on_join", &[player], &[]);
        crate::java::joined(shared, player);
        if crate::happen::wanted(crate::happen::Of::CommandsShown) {
            crate::commands::send_permissions(shared, player);
        }
    }

    pub fn on_leave(&self, shared: &Shared, player: &str) {
        self.each(shared, "on_leave", &[player], &[]);
        crate::java::left(player);
    }

    /// True if a plugin stopped the message.
    pub fn on_chat(&self, shared: &Shared, player: &str, message: &str) -> bool {
        self.each(shared, "on_chat", &[player, message], &[])
    }

    /// True if a plugin stopped the block breaking.
    pub fn on_block_break(&self, shared: &Shared, player: &str, pos: (i32, i32, i32)) -> bool {
        self.each(shared, "on_block_break", &[player], &[pos.0, pos.1, pos.2]) || crate::java::block_broken(player, pos)
    }

    /// True if a plugin stopped the block being placed.
    pub fn on_block_place(&self, shared: &Shared, player: &str, pos: (i32, i32, i32), block: &str) -> bool {
        self.each(shared, "on_block_place", &[player, block], &[pos.0, pos.1, pos.2]) || crate::java::block_placed(player, pos, block)
    }

    pub fn on_death(&self, shared: &Shared, player: &str) {
        self.each(shared, "on_death", &[player], &[]);
        crate::java::told(player, "died");
    }

    pub fn on_respawn(&self, shared: &Shared, player: &str) {
        self.each(shared, "on_respawn", &[player], &[]);
        crate::java::told(player, "respawned");
    }

    /// A right-click on a block (a door, a chest, a lever...): whether a plugin stopped it, and
    /// whether one would have the block used but not what is in the hand. (Titan's own plugins
    /// are told of the main hand only.)
    pub fn on_interact(&self, shared: &Shared, player: &str, pos: (i32, i32, i32), block: &str, off_hand: bool) -> (bool, bool) {
        if !off_hand && self.each(shared, "on_interact", &[player, block], &[pos.0, pos.1, pos.2]) {
            return (true, true);
        }
        crate::java::interacted(player, pos, off_hand)
    }

    /// True if a plugin stopped a command before it ran (any command, typed by anyone).
    pub fn on_command_any(&self, shared: &Shared, player: &str, line: &str) -> bool {
        self.each(shared, "on_command_any", &[player, line], &[]) || crate::java::command(player, line)
    }

    /// A player has stepped into another block.
    pub fn on_move(&self, shared: &Shared, player: &str, pos: (i32, i32, i32)) {
        self.each(shared, "on_move", &[player], &[pos.0, pos.1, pos.2]);
        crate::java::moved(player, pos);
    }

    pub fn on_server_stop(&self, shared: &Shared) {
        self.each(shared, "on_server_stop", &[], &[]);
        crate::java::stop();
    }

    /// Waits a moment for what the plugins asked of their databases last.
    pub fn finish(&self) {
        if !self.sql.finish(std::time::Duration::from_secs(3)) {
            warn!("Some of what plugins asked of their databases was not done in time");
        }
        self.net.close_all();
    }

    /// True if a plugin stopped a player being hurt: `amount` is in points (half hearts), `cause` the game's damage type.
    pub fn on_damage(&self, shared: &Shared, player: &str, cause: &str, amount: f32) -> bool {
        self.each(shared, "on_damage", &[player, cause], &[(amount * 10.0).round() as i32]) || crate::java::told_of(crate::java::DAMAGE, "damage", player, cause, "", f64::from(amount))
    }

    /// True if a plugin stopped one player hitting another.
    pub fn on_attack(&self, shared: &Shared, attacker: &str, victim: &str) -> bool {
        self.each(shared, "on_attack", &[attacker, victim], &[]) || crate::java::told_of(crate::java::ATTACK, "attack", attacker, victim, "", 0.0)
    }

    /// A player killed a creature (by the game's name for it, for example `zombie`).
    pub fn on_kill(&self, shared: &Shared, player: &str, creature: &str) {
        self.each(shared, "on_kill", &[player, creature], &[]);
        crate::java::told_of(crate::java::KILL, "kill", player, creature, "", 0.0);
    }

    /// True if a plugin stopped a player using the item in their hand (right-clicking with it in the air).
    pub fn on_item_use(&self, shared: &Shared, player: &str, item: &str) -> bool {
        self.each(shared, "on_item_use", &[player, item], &[]) || crate::java::told_of(crate::java::USE, "use", player, item, "", 0.0)
    }

    /// True if a plugin stopped a player dropping items (Q).
    pub fn on_drop(&self, shared: &Shared, player: &str, item: &str, count: i32) -> bool {
        self.each(shared, "on_drop", &[player, item], &[count]) || crate::java::told_of(crate::java::DROP, "drop", player, item, "", f64::from(count))
    }

    /// A player went to another dimension (`overworld`, `the_nether`, `the_end`).
    pub fn on_world_change(&self, shared: &Shared, player: &str, dimension: &str) {
        self.each(shared, "on_world_change", &[player, dimension], &[]);
        crate::java::told_of(crate::java::WORLD, "world", player, dimension, "", 0.0);
    }

    /// A player completed an advancement (for example `story/mine_stone`).
    pub fn on_advancement(&self, shared: &Shared, player: &str, advancement: &str) {
        self.each(shared, "on_advancement", &[player, advancement], &[]);
        crate::java::told_of(crate::java::ADVANCE, "advance", player, advancement, "", 0.0);
    }

    /// A plugin message from a client: the channel and its bytes, as the
    /// game's server would pass them to a plugin listening on that channel.
    pub fn on_plugin_message(&self, shared: &Shared, player: &str, channel: &str, data: &[u8]) {
        // The channel is one string; the bytes go as the raw payload.
        let mut texts = vec![player.as_bytes(), channel.as_bytes()];
        texts.push(data);
        self.each_raw(shared, None, "on_plugin_message", &texts, &[]);
    }

    /// Hands the plugins what the network brought since the last call: once a
    /// tick, and every twentieth of a second while the server is empty (so a
    /// plugin listening for connections hears them with nobody online).
    pub fn deliver_network(&self, shared: &Shared) {
        use crate::plugin_net::NetEvent;
        // A fair share a tick, so a busy connection cannot slow the game.
        self.deliver_answers(shared);
        for event in self.net.take_events(512) {
            let plugin = event.plugin().to_owned();
            let only = Some(plugin.as_str());
            match &event {
                NetEvent::Open { handle, .. } => self.each_raw(shared, only, "on_socket_open", &[], &[*handle]),
                NetEvent::Data { handle, bytes, .. } => self.each_raw(shared, only, "on_socket_data", &[bytes], &[*handle]),
                NetEvent::Close { handle, reason, .. } => self.each_raw(shared, only, "on_socket_close", &[reason.as_bytes()], &[*handle]),
                NetEvent::Accept { listener, handle, peer, .. } => self.each_raw(shared, only, "on_socket_accept", &[peer.as_bytes()], &[*listener, *handle]),
                NetEvent::Datagram { handle, peer, bytes, .. } => self.each_raw(shared, only, "on_udp", &[peer.as_bytes(), bytes], &[*handle]),
                NetEvent::Http { id, status, body, .. } => self.each_raw(shared, only, "on_http", &[body], &[*id, *status]),
            };
        }
    }

    /// What a plugin asked for in its last call: commands and timers are noted
    /// here, the rest returned to be carried out.
    fn take_actions(&self, plugin: &mut Plugin, now: i64) -> Vec<(String, Action)> {
        let mut out = Vec::new();
        for action in std::mem::take(&mut plugin.store.data_mut().actions) {
            match action {
                Action::Register { name, help, op_only } => {
                    if !plugin.commands.iter().any(|c| c.name == name) {
                        plugin.commands.push(PluginCommand { name, help, op_only, node: None, stands_for: None, plugin: plugin.name.clone(), owner: plugin.name.clone() });
                    }
                }
                Action::RegisterWith { name, help, node, aliases } => {
                    let own = name.clone();
                    for name in std::iter::once(name).chain(aliases) {
                        if !plugin.commands.iter().any(|c| c.name == name) {
                            let stands_for = (name != own).then(|| own.clone());
                            plugin.commands.push(PluginCommand { name, help: help.clone(), op_only: false, node: Some(node.clone()), stands_for, plugin: plugin.name.clone(), owner: plugin.name.clone() });
                        }
                    }
                }
                Action::Schedule { id, delay, period } => {
                    let mut timers = self.timers.lock().unwrap_or_else(|e| e.into_inner());
                    timers.retain(|t| !(t.plugin == plugin.name && t.id == id));
                    if timers.len() < 10_000 {
                        timers.push(Timer { plugin: plugin.name.clone(), id, due: now + i64::from(delay), period: i64::from(period) });
                    }
                }
                Action::Cancel { id } => self.timers.lock().unwrap_or_else(|e| e.into_inner()).retain(|t| !(t.plugin == plugin.name && t.id == id)),
                other => out.push((plugin.name.clone(), other)),
            }
        }
        out
    }

    /// Every tick: sets off the timers that are due. (They go by a count of their own, as they
    /// run on while the world does not.)
    pub fn tick(&self, shared: &Shared) {
        crate::java::tick();
        crate::happen::tick(shared);
        self.set_off(shared, self.now.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1);
    }

    fn set_off(&self, shared: &Shared, now: i64) {
        let due: Vec<(String, i32)> = {
            let mut timers = self.timers.lock().unwrap_or_else(|e| e.into_inner());
            if timers.is_empty() {
                return;
            }
            let mut due = Vec::new();
            timers.retain_mut(|t| {
                if t.due > now {
                    return true;
                }
                due.push((t.plugin.clone(), t.id));
                t.due = now + t.period;
                t.period > 0
            });
            due
        };
        for (plugin, id) in due {
            self.each_in(shared, Some(&plugin), "on_timer", &[], &[id]);
        }
    }

    /// A twentieth of a second went by with nobody online and the world standing still: timers
    /// and databases go on.
    pub fn idle(&self, shared: &Shared) {
        self.set_off(shared, self.now.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1);
        self.deliver_network(shared);
    }

    /// Once a second, while players are online.
    pub fn on_second(&self, shared: &Shared) {
        self.each(shared, "on_second", &[], &[]);
    }

    /// Runs a command a plugin added; `None` if no plugin has it.
    pub fn command(&self, shared: &Shared, player: &str, line: &str, op: bool) -> Option<Vec<String>> {
        let name = line.split_whitespace().next()?.to_ascii_lowercase();
        let Some((command, line)) = (if RUNNING.get() { None } else { self.own_command(line) }) else {
            // (A player's was taken before it got here; this is the console's.)
            crate::java::commands().iter().find(|c| c.0 == name)?;
            return crate::java::command(player, line).then(Vec::new);
        };
        if !self.may_use(shared, &command, player, op) {
            return Some(vec![format!("! You may not use /{name}. Ask an operator.")]);
        }
        let online = shared.players.names();
        let mut actions = Vec::new();
        {
            let mut loaded = self.loaded.lock().unwrap_or_else(|e| e.into_inner());
            let plugin = loaded.iter_mut().find(|p| p.name == command.plugin)?;
            plugin.store.data_mut().shared = self.shared.get().cloned().unwrap_or_default();
            RUNNING.set(true);
            plugin.call_raw("on_command", &[player.as_bytes(), line.as_bytes()], &[], &online);
            RUNNING.set(false);
            actions.extend(self.take_actions(plugin, self.now.load(std::sync::atomic::Ordering::Relaxed)));
            self.note(&mut loaded);
        }
        if DEPTH.get() < 4 {
            DEPTH.set(DEPTH.get() + 1);
            for (plugin, action) in actions {
                apply(shared, &plugin, action);
            }
            DEPTH.set(DEPTH.get() - 1);
        }
        Some(Vec::new())
    }
}

/// Carries out what a plugin asked for.
pub(crate) fn apply(shared: &Shared, plugin: &str, action: Action) {
    use titan_protocol::packets::play::SystemChat;
    match action {
        Action::Log(text) => info!("[{plugin}] {text}"),
        Action::Permissions { uuid } => {
            if let Some(name) = shared.players.name_of_uuid(uuid) {
                crate::commands::send_permissions(shared, &name);
            }
        }
        Action::Broadcast(text) => {
            // (What a Java plugin says to everybody is logged as said, as on Paper.)
            if plugin == JAVA {
                info!("{text}");
            } else {
                info!("[{plugin}] {text}");
            }
            shared.players.broadcast_everywhere(crate::players::frame(&SystemChat::styled(text)));
        }
        Action::Message { player, text } => {
            if player.eq_ignore_ascii_case(crate::commands::CONSOLE) {
                info!("[{plugin}] {text}");
            } else if let Some((entity_id, _)) = shared.players.entity_of(&player) {
                shared.players.send_to(entity_id, crate::players::frame(&SystemChat::styled(text)));
            }
        }
        Action::Command(line) => crate::server::run_console_command(shared, &line),
        Action::Kick { player, reason } => {
            shared.players.kick(&player, &reason);
        }
        Action::SetBlock { pos, state } => match shared.world.blocks().parse_state(state.trim_start_matches("minecraft:")) {
            Ok(id) => {
                // What a block of another kind held goes with it; a chest turned round keeps it.
                let blocks = shared.world.blocks();
                if shared.world.block_at(pos.0, pos.1, pos.2).is_some_and(|was| blocks.name_of(was) != blocks.name_of(id)) {
                    shared.world.entities().remove(pos);
                }
                if shared.edit_block(pos, id).is_ok() {
                    crate::building::furnish(shared, pos, id);
                }
            }
            Err(err) => warn!("plugin {plugin} asked for a block that does not exist ({state}): {err}"),
        },
        Action::Teleport { player, to } => {
            shared.players.teleport(&player, to);
        }
        Action::GameMode { player, mode } => {
            if !crate::java::heard::mode(shared, &player, mode) {
                shared.players.set_game_mode(&player, mode);
            }
        }
        Action::Give { player, item, count } => {
            let name = item.trim_start_matches("minecraft:");
            match (crate::drops::item_named(name), shared.players.uuid_of(&player)) {
                (Some(id), Some((uuid, _))) => {
                    let (mut left, size) = (count.clamp(0, 2304) as u32, crate::iteminfo::max_stack(id));
                    while left > 0 {
                        let n = left.min(size);
                        if !shared.players.give(uuid, &crate::drops::stack_of(id, n)) {
                            break;
                        }
                        left -= n;
                    }
                }
                (None, _) => warn!("plugin {plugin} asked to give {item}, which is not an item"),
                _ => {}
            }
        }
        Action::Hotbar { player, text } => {
            if let Some((entity_id, _)) = shared.players.entity_of(&player) {
                shared.players.send_to(entity_id, crate::players::frame(&SystemChat { text, color: None, overlay: true }));
            }
        }
        Action::Sound { player, sound, volume, pitch } => {
            let sound_id = crate::sounds::id(sound.trim_start_matches("minecraft:"));
            match (sound_id, shared.players.entity_of(&player), shared.players.position_of(&player)) {
                (Some(sound), Some((entity_id, _)), Some((_, pos))) => {
                    let packet = titan_protocol::packets::play::Sound { sound, source: titan_protocol::packets::play::sound_source::MASTER, pos, volume: volume.clamp(0.0, 10.0), pitch: pitch.clamp(0.5, 2.0) };
                    shared.players.send_to(entity_id, crate::players::frame(&packet));
                }
                (None, ..) => warn!("plugin {plugin} asked for a sound that does not exist ({sound})"),
                _ => {}
            }
        }
        Action::Title { player, title, subtitle, times } => {
            use titan_protocol::packets::play::{SetSubtitleText, SetTitleText, SetTitlesAnimation};
            if let Some((entity_id, _)) = shared.players.entity_of(&player) {
                shared.players.send_to(entity_id, crate::players::frame(&SetTitlesAnimation { fade_in: times.0, stay: times.1, fade_out: times.2 }));
                if !subtitle.is_empty() {
                    shared.players.send_to(entity_id, crate::players::frame(&SetSubtitleText { text: subtitle }));
                }
                shared.players.send_to(entity_id, crate::players::frame(&SetTitleText { text: title }));
            }
        }
        Action::Particle { name, pos, count } => {
            if crate::particles::id(&name).is_some() {
                crate::particles::show(shared, &name, pos, (0.3, 0.3, 0.3), 0.0, count);
            } else {
                warn!("plugin {plugin} asked for particles that do not exist ({name})");
            }
        }
        Action::Spawn { name, pos, id } => {
            shared.mobs.summon_as(shared, &name, pos, id);
        }
        Action::Despawn { id } => {
            shared.mobs.despawn(shared, id);
        }
        Action::SetSlot { player, index, item, count } => {
            let Some((uuid, _)) = shared.players.uuid_of(&player) else { return };
            let Some(key) = crate::players::window_key(index) else {
                warn!("plugin {plugin} asked for inventory slot {index}, which does not exist (0 to 40)");
                return;
            };
            let name = item.trim_start_matches("minecraft:");
            let stack = if name.is_empty() || count <= 0 {
                vec![0]
            } else {
                match crate::drops::item_named(name) {
                    Some(id) => crate::drops::stack_of(id, count.clamp(1, 99) as u32),
                    None => {
                        warn!("plugin {plugin} asked for {item}, which is not an item");
                        return;
                    }
                }
            };
            shared.players.set_slot(uuid, key, stack);
        }
        Action::BossBar { id, title, progress, color, style, players } => {
            shared.bossbars.put(&shared.players, &format!("{plugin}:{id}"), |bar| {
                bar.name = title;
                bar.max = 1000;
                bar.value = (progress.clamp(0.0, 1.0) * 1000.0).round() as i32;
                bar.color = color.clamp(0, 6);
                bar.style = style.clamp(0, 4);
                bar.players = players;
                bar.visible = true;
            });
        }
        Action::BossBarGone { id } => shared.bossbars.take_away(&shared.players, &format!("{plugin}:{id}")),
        Action::Travel { player, dim, to } => {
            if let Some((uuid, _)) = shared.players.uuid_of(&player) {
                shared.players.send_to_dimension(uuid, dim, to);
            }
        }
        Action::RegisterWith { .. } | Action::Register { .. } | Action::Schedule { .. } | Action::Cancel { .. } => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A plugin written by hand in the text form of WebAssembly: it adds a
    /// command, greets players, stops chat with a word in it and loops forever when asked.
    const PLUGIN: &str = r#"
        (module
          (import "titan" "log" (func $log (param i32 i32)))
          (import "titan" "register_command" (func $register (param i32 i32 i32 i32 i32)))
          (import "titan" "send_message" (func $send (param i32 i32 i32 i32)))
          (memory (export "memory") 1)
          (data (i32.const 0) "hello")
          (data (i32.const 16) "say hello")
          (data (i32.const 32) "Welcome!")
          (global $next (mut i32) (i32.const 1024))
          (func (export "titan_alloc") (param $len i32) (result i32)
            (local $at i32)
            (local.set $at (global.get $next))
            (global.set $next (i32.add (global.get $next) (local.get $len)))
            (local.get $at))
          (func (export "on_load")
            (call $register (i32.const 0) (i32.const 5) (i32.const 16) (i32.const 9) (i32.const 0)))
          (func (export "on_join") (param $p i32) (param $l i32)
            (call $send (local.get $p) (local.get $l) (i32.const 32) (i32.const 8)))
          ;; Stops any message that starts with "x".
          (func (export "on_chat") (param i32 i32) (param $m i32) (param $ml i32) (result i32)
            (i32.eq (i32.load8_u (local.get $m)) (i32.const 120)))
          (func (export "on_second") (loop $forever (br $forever))))
    "#;

    fn loaded() -> Plugin {
        let mut config = Config::default();
        config.consume_fuel(true);
        let engine = Engine::new(&config);
        let linker = linker(&engine);
        Plugin::from_bytes(&engine, &linker, "test", &wat::parse_str(PLUGIN).unwrap()).unwrap()
    }

    #[test]
    fn a_plugin_registers_commands_greets_and_can_cancel() {
        let mut plugin = loaded();
        assert_eq!(plugin.call("on_load", &[], &[], &[]), Some(0));
        assert_eq!(plugin.store.data_mut().actions.drain(..).collect::<Vec<_>>(), vec![Action::Register { name: "hello".into(), help: "say hello".into(), op_only: false }]);
        plugin.call("on_join", &["Amy"], &[], &[]);
        assert_eq!(plugin.store.data_mut().actions.drain(..).collect::<Vec<_>>(), vec![Action::Message { player: "Amy".into(), text: "Welcome!".into() }]);
        assert_eq!(plugin.call("on_chat", &["Amy", "xyz"], &[], &[]), Some(1), "stopped");
        assert_eq!(plugin.call("on_chat", &["Amy", "hi"], &[], &[]), Some(0), "let through");
        assert_eq!(plugin.call("on_missing", &[], &[], &[]), None);
    }

    /// The example plugin, built with the Rust plugin library, if it has been built
    /// (`cargo build --release --target wasm32-unknown-unknown` in `plugin-example`).
    #[test]
    fn the_example_plugin_built_with_the_library_works() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../plugin-example/target/wasm32-unknown-unknown/release/titan_plugin_example.wasm");
        let Ok(bytes) = std::fs::read(path) else { return };
        let mut config = Config::default();
        config.consume_fuel(true);
        let engine = Engine::new(&config);
        let mut plugin = Plugin::from_bytes(&engine, &linker(&engine), "example", &bytes).unwrap();
        plugin.call("on_load", &[], &[], &[]);
        let loaded: Vec<_> = plugin.store.data_mut().actions.drain(..).collect();
        assert!(loaded.contains(&Action::Register { name: "hello".into(), help: "say hello, and see who is online".into(), op_only: false }), "{loaded:?}");
        plugin.call("on_join", &["Amy"], &[], &[]);
        assert_eq!(plugin.store.data_mut().actions.drain(..).collect::<Vec<_>>(), vec![Action::Message { player: "Amy".into(), text: "§6Welcome, Amy! §7Type /hello to try the example plugin.".into() }]);
        assert_eq!(plugin.call("on_chat", &["Amy", "no GRIEFING"], &[], &[]), Some(1));
        assert_eq!(plugin.call("on_chat", &["Amy", "hi"], &[], &[]), Some(0));
        assert_eq!(plugin.call("on_block_break", &["Amy"], &[1, -61, 2], &[]), Some(1));
        assert_eq!(plugin.call("on_block_break", &["Amy"], &[1, 70, 2], &[]), Some(0));
    }

    /// Keeps a value, reads it back into memory and logs what it read.
    const KEEPER: &str = r#"
        (module
          (import "titan" "log" (func $log (param i32 i32)))
          (import "titan" "storage_set" (func $set (param i32 i32 i32 i32)))
          (import "titan" "storage_get" (func $get (param i32 i32 i32 i32) (result i32)))
          (memory (export "memory") 1)
          (data (i32.const 0) "home")
          (data (i32.const 8) "10 64 -3")
          (func (export "on_load") (call $set (i32.const 0) (i32.const 4) (i32.const 8) (i32.const 8)))
          (func (export "on_second")
            (call $log (i32.const 100) (call $get (i32.const 0) (i32.const 4) (i32.const 100) (i32.const 50)))))
    "#;

    #[test]
    fn a_plugin_keeps_and_reads_back_storage() {
        let dir = std::env::temp_dir().join(format!("titan-plugin-keep-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("keeper.wasm");
        std::fs::write(&path, wat::parse_str(KEEPER).unwrap()).unwrap();
        let mut config = Config::default();
        config.consume_fuel(true);
        let engine = Engine::new(&config);
        let linker = linker(&engine);
        let mut plugin = Plugin::load(&engine, &linker, &path, None).unwrap();
        plugin.call("on_load", &[], &[], &[]);
        plugin.call("on_second", &[], &[], &[]);
        assert_eq!(plugin.store.data_mut().actions.drain(..).collect::<Vec<_>>(), vec![Action::Log("10 64 -3".into())]);
        // Saved to disk, and there when the plugin is loaded again.
        let again = Plugin::load(&engine, &linker, &path, None).unwrap();
        assert_eq!(again.store.data().storage.get("home").map(String::as_str), Some("10 64 -3"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn timers_are_set_repeat_and_can_be_cancelled() {
        const TIMER: &str = r#"
            (module
              (import "titan" "schedule" (func $schedule (param i32 i32 i32)))
              (import "titan" "cancel_timer" (func $cancel (param i32)))
              (func (export "on_load")
                (call $schedule (i32.const 7) (i32.const 40) (i32.const 20))
                (call $schedule (i32.const 8) (i32.const 5) (i32.const 0)))
              (func (export "on_second") (call $cancel (i32.const 7))))
        "#;
        let plugins = Plugins::none();
        let mut config = Config::default();
        config.consume_fuel(true);
        let engine = Engine::new(&config);
        let linker = linker(&engine);
        let mut plugin = Plugin::from_bytes(&engine, &linker, "timer", &wat::parse_str(TIMER).unwrap()).unwrap();
        plugin.call("on_load", &[], &[], &[]);
        assert!(plugins.take_actions(&mut plugin, 100).is_empty());
        let timers = |p: &Plugins| p.timers.lock().unwrap().iter().map(|t| (t.id, t.due, t.period)).collect::<Vec<_>>();
        assert_eq!(timers(&plugins), vec![(7, 140, 20), (8, 105, 0)]);
        plugin.call("on_second", &[], &[], &[]);
        plugins.take_actions(&mut plugin, 120);
        assert_eq!(timers(&plugins), vec![(8, 105, 0)], "cancelled");
    }

    /// Connects where it is told, and keeps what comes back (and logs it).
    const NETWORKED: &str = r#"
        (module
          (import "titan" "tcp_connect" (func $connect (param i32 i32 i32) (result i32)))
          (import "titan" "socket_send" (func $send (param i32 i32 i32) (result i32)))
          (import "titan" "log" (func $log (param i32 i32)))
          (import "titan" "get_player_food" (func $food (param i32 i32) (result i32)))
          (memory (export "memory") 1)
          (data (i32.const 0) "127.0.0.1")
          (data (i32.const 16) "ping")
          (global $next (mut i32) (i32.const 1024))
          (func (export "titan_alloc") (param $len i32) (result i32)
            (local $at i32)
            (local.set $at (global.get $next))
            (global.set $next (i32.add (global.get $next) (local.get $len)))
            (local.get $at))
          (func (export "try_net") (param $port i32) (result i32)
            (call $connect (i32.const 0) (i32.const 9) (local.get $port)))
          (func (export "on_socket_open") (param $h i32)
            (drop (call $send (local.get $h) (i32.const 16) (i32.const 4))))
          (func (export "on_socket_data") (param $p i32) (param $l i32) (param $h i32)
            (call $log (local.get $p) (local.get $l)))
          (func (export "food_of_nobody") (result i32)
            (call $food (i32.const 16) (i32.const 4))))
    "#;

    #[test]
    fn the_network_is_only_for_plugins_allowed_it_and_its_events_arrive() {
        let mut config = Config::default();
        config.consume_fuel(true);
        let engine = Engine::new(&config);
        let linker = linker(&engine);
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = i32::from(server.local_addr().unwrap().port());
        // Not allowed: refused, and the owner is told how to allow it.
        let mut refused = Plugin::from_bytes(&engine, &linker, "nosy", &wat::parse_str(NETWORKED).unwrap()).unwrap();
        assert_eq!(refused.call("try_net", &[], &[port], &[]), Some(NOT_ALLOWED));
        assert!(refused.store.data().warned_net);
        assert_eq!(refused.call("food_of_nobody", &[], &[], &[]), Some(-1), "nobody is online with that name");
        // Allowed: it connects, sends when the connection is made, and hears the answer.
        let plugins = Plugins::none();
        let mut allowed = Plugin::from_bytes(&engine, &linker, "bridge", &wat::parse_str(NETWORKED).unwrap()).unwrap();
        allowed.store.data_mut().net = Some(plugins.net.clone());
        let handle = allowed.call("try_net", &[], &[port], &[]).unwrap();
        assert!(handle > 0);
        let (mut peer, _) = server.accept().unwrap();
        *plugins.exported.lock().unwrap() = allowed.exports().into_iter().collect();
        plugins.loaded.lock().unwrap().push(allowed);
        let shared = crate::state::Shared::new(crate::config::Config { world_dir: PathBuf::new(), world_type: "flat".to_owned(), online_mode: false, plugins: false, ..Default::default() }, Default::default()).unwrap();
        let mut got = [0u8; 4];
        // The open comes on a tick; the plugin's "ping" follows.
        for _ in 0..100 {
            plugins.deliver_network(&shared);
            peer.set_read_timeout(Some(std::time::Duration::from_millis(20))).unwrap();
            if std::io::Read::read_exact(&mut peer, &mut got).is_ok() {
                break;
            }
        }
        assert_eq!(&got, b"ping");
        std::io::Write::write_all(&mut peer, b"pong").unwrap();
        let mut logged = false;
        for _ in 0..100 {
            std::thread::sleep(std::time::Duration::from_millis(10));
            let events = plugins.net.take_events(10);
            for e in &events {
                if let crate::plugin_net::NetEvent::Data { bytes, .. } = e {
                    let mut loaded = plugins.loaded.lock().unwrap();
                    loaded[0].call_raw("on_socket_data", &[bytes], &[handle], &[]);
                    logged = loaded[0].store.data_mut().actions.drain(..).any(|a| a == Action::Log("pong".into()));
                }
            }
            if logged {
                break;
            }
        }
        assert!(logged, "the plugin heard the answer");
        plugins.net.close_all();
    }

    /// Makes a pig, reads Amy's inventory, puts a bar up for her and sends her to the nether.
    const WORLDLY: &str = r#"
        (module
          (import "titan" "spawn_entity" (func $spawn (param i32 i32 f64 f64 f64) (result i32)))
          (import "titan" "get_inventory" (func $inv (param i32 i32 i32 i32) (result i32)))
          (import "titan" "set_inventory_slot" (func $set (param i32 i32 i32 i32 i32 i32)))
          (import "titan" "bossbar_set" (func $bar (param i32 i32 i32 i32 f32 i32 i32 i32 i32)))
          (import "titan" "teleport_dimension" (func $travel (param i32 i32 i32 i32 f64 f64 f64) (result i32)))
          (import "titan" "log" (func $log (param i32 i32)))
          (memory (export "memory") 1)
          (data (i32.const 0) "pig")
          (data (i32.const 8) "Amy")
          (data (i32.const 16) "diamond")
          (data (i32.const 32) "hud")
          (data (i32.const 40) "Score")
          (data (i32.const 48) "the_nether")
          (func (export "make_pig") (result i32)
            (call $spawn (i32.const 0) (i32.const 3) (f64.const 5.5) (f64.const -60) (f64.const 5.5)))
          (func (export "show_inventory") (result i32)
            (local $n i32)
            (call $set (i32.const 8) (i32.const 3) (i32.const 4) (i32.const 16) (i32.const 7) (i32.const 3))
            (local.set $n (call $inv (i32.const 8) (i32.const 3) (i32.const 512) (i32.const 256)))
            (call $log (i32.const 512) (local.get $n))
            (local.get $n))
          (func (export "show_bar")
            (call $bar (i32.const 32) (i32.const 3) (i32.const 40) (i32.const 5) (f32.const 0.5) (i32.const 3) (i32.const 0) (i32.const 8) (i32.const 3)))
          (func (export "go") (result i32)
            (call $travel (i32.const 8) (i32.const 3) (i32.const 48) (i32.const 10) (f64.const 1) (f64.const 70) (f64.const 2))))
    "#;

    #[test]
    fn plugins_make_creatures_read_inventories_show_bars_and_send_players_on() {
        let shared = std::sync::Arc::new(crate::state::Shared::new(crate::config::Config { world_dir: PathBuf::new(), world_type: "flat".to_owned(), online_mode: false, plugins: false, spawn_monsters: false, spawn_animals: false, ..Default::default() }, Default::default()).unwrap());
        let slot = shared.players.reserve(uuid::Uuid::from_u128(1), "Amy", 99).unwrap();
        let _ = slot.announce();
        let mut config = Config::default();
        config.consume_fuel(true);
        let engine = Engine::new(&config);
        let mut plugin = Plugin::from_bytes(&engine, &linker(&engine), "game", &wat::parse_str(WORLDLY).unwrap()).unwrap();
        plugin.store.data_mut().shared = std::sync::Arc::downgrade(&shared);
        let mut run = |export: &str| {
            let out = plugin.call(export, &[], &[], &[]);
            for action in plugin.store.data_mut().actions.drain(..).collect::<Vec<_>>() {
                apply(&shared, "game", action);
            }
            out
        };
        let pig = run("make_pig").unwrap();
        assert!(pig > 0 && shared.mobs.nearby((5.5, -60.0, 5.5), 1.0).iter().any(|m| m.0 == pig && m.1 == "pig"));
        // The slot is set once the call is over, so the second look sees it.
        run("show_inventory");
        assert!(run("show_inventory").unwrap() > 0);
        assert_eq!(slot.inventory().map(|inv| crate::drops::count_of(&inv[40])), Some(3), "three diamonds in hotbar slot 4");
        run("show_bar");
        let bar = shared.bossbars.get("game:hud").unwrap();
        assert_eq!((bar.name.as_str(), bar.value, bar.color, bar.players.clone()), ("Score", 500, 3, vec!["Amy".to_owned()]));
        assert_eq!(run("go"), Some(1));
        assert_eq!(slot.take_travel(), Some((1, (1.0, 70.0, 2.0))));
        std::mem::forget(slot);
    }

    #[test]
    fn storage_keeps_awkward_text() {
        let dir = std::env::temp_dir().join(format!("titan-plugin-store-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("p.data");
        let mut map = BTreeMap::new();
        map.insert("home\tAmy".to_owned(), "1 2 3\nback\\slash".to_owned());
        map.insert("plain".to_owned(), String::new());
        write_storage(&file, &map);
        assert_eq!(read_storage(&file), map);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_plugin_that_loops_forever_is_stopped() {
        let mut plugin = loaded();
        let started = std::time::Instant::now();
        assert_eq!(plugin.call("on_second", &[], &[], &[]), None);
        assert!(started.elapsed().as_secs() < 5, "stopped by its budget");
    }

    /// Reads a player's position and rotation into a pointer the plugin chooses.
    const POINTERS: &str = r#"
        (module
          (import "titan" "get_player_position" (func $pos (param i32 i32 i32) (result i32)))
          (import "titan" "get_player_rotation" (func $rot (param i32 i32 i32) (result i32)))
          (memory (export "memory") 1)
          (data (i32.const 0) "Amy")
          (func (export "position") (param $out i32) (result i32)
            (call $pos (i32.const 0) (i32.const 3) (local.get $out)))
          (func (export "rotation") (param $out i32) (result i32)
            (call $rot (i32.const 0) (i32.const 3) (local.get $out)))
          (func (export "head") (result i32)
            (i32.load8_u (i32.const 0))))
    "#;

    #[test]
    fn bad_output_pointers_fail_without_clobbering_memory() {
        let shared = std::sync::Arc::new(crate::state::Shared::new(crate::config::Config { world_dir: PathBuf::new(), world_type: "flat".to_owned(), online_mode: false, plugins: false, spawn_monsters: false, spawn_animals: false, ..Default::default() }, Default::default()).unwrap());
        let slot = shared.players.reserve(uuid::Uuid::from_u128(2), "Amy", 99).unwrap();
        let _ = slot.announce();
        let mut config = Config::default();
        config.consume_fuel(true);
        let engine = Engine::new(&config);
        let mut plugin = Plugin::from_bytes(&engine, &linker(&engine), "pointers", &wat::parse_str(POINTERS).unwrap()).unwrap();
        plugin.store.data_mut().shared = std::sync::Arc::downgrade(&shared);
        assert_eq!(plugin.call("position", &[], &[512], &[]), Some(1));
        assert_eq!(plugin.call("rotation", &[], &[1024], &[]), Some(1));
        assert_eq!(plugin.call("position", &[], &[-1], &[]), Some(0));
        assert_eq!(plugin.call("rotation", &[], &[-1], &[]), Some(0));
        assert_eq!(plugin.call("head", &[], &[], &[]), Some(i32::from(b'A')), "a bad pointer must not write at address 0");
        std::mem::forget(slot);
    }
}
