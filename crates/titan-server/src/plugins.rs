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
    Teleport { player: String, to: (f64, f64, f64) },
    GameMode { player: String, mode: i32 },
    Give { player: String, item: String, count: i32 },
    Hotbar { player: String, text: String },
    /// Call the plugin's `on_timer(id)` after `delay` ticks, then every `period` ticks if that is above 0.
    Schedule { id: i32, delay: i32, period: i32 },
    Cancel { id: i32 },
}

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
}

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

/// Writes bytes into a plugin's memory if they fit in `capacity`; returns how many it needs.
fn give_back(caller: &mut Caller<'_, Host>, out: i32, capacity: i32, bytes: &[u8]) -> i32 {
    let needed = bytes.len() as i32;
    if needed <= capacity {
        if let Some(memory) = caller.get_export("memory").and_then(Extern::into_memory) {
            let _ = memory.write(caller, out.max(0) as usize, bytes);
        }
    }
    needed
}

/// A command a plugin added.
#[derive(Debug, Clone)]
pub struct PluginCommand {
    pub name: String,
    pub help: String,
    pub op_only: bool,
    pub plugin: String,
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
        give_back(&mut c, out, 24, &bytes);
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
    linker
}

impl Plugin {
    fn load(engine: &Engine, linker: &Linker<Host>, path: &Path) -> Result<Self, String> {
        let bytes = std::fs::read(path).map_err(|e| format!("could not read it: {e}"))?;
        let mut plugin = Self::from_bytes(engine, linker, &plugin_name(path), &bytes)?;
        let file = path.with_extension("data");
        let host = plugin.store.data_mut();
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
        let mut store = Store::new(engine, Host::default());
        let _ = store.set_fuel(FUEL_PER_CALL);
        let instance = linker.instantiate(&mut store, &module).and_then(|pre| pre.start(&mut store)).map_err(|e| format!("it could not start: {e}"))?;
        let memory = instance.get_memory(&store, "memory");
        Ok(Self { name: name.to_owned(), store, instance, memory, commands: Vec::new() })
    }

    /// Copies text into the plugin's memory (through its `titan_alloc`) and gives where it is.
    fn put_text(&mut self, text: &str) -> Option<(i32, i32)> {
        let alloc = self.instance.get_typed_func::<i32, i32>(&self.store, "titan_alloc").ok()?;
        let len = text.len() as i32;
        let ptr = alloc.call(&mut self.store, len).ok()?;
        self.memory?.write(&mut self.store, ptr as usize, text.as_bytes()).ok()?;
        Some((ptr, len))
    }

    /// Calls an exported function, if the plugin has it, with text and number arguments.
    /// Returns what it returned (0 when it returns nothing), or `None` if it is missing or failed.
    fn call(&mut self, export: &str, texts: &[&str], numbers: &[i32], online: &[String]) -> Option<i32> {
        let func = self.instance.get_func(&self.store, export)?;
        self.store.data_mut().online = online.to_vec();
        let _ = self.store.set_fuel(FUEL_PER_CALL);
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
}

impl Plugins {
    /// No plugins.
    pub fn none() -> Self {
        Self { engine: Engine::new(&Config::default()), dir: None, loaded: Mutex::new(Vec::new()), exported: Mutex::new(HashSet::new()), timers: Mutex::new(Vec::new()), now: std::sync::atomic::AtomicI64::new(0), shared: OnceLock::new() }
    }

    /// Loads every `.wasm` file in `dir` (making the folder if it is not there).
    pub fn load(dir: &Path) -> Self {
        let mut config = Config::default();
        config.consume_fuel(true);
        let plugins = Self { engine: Engine::new(&config), dir: Some(dir.to_owned()), loaded: Mutex::new(Vec::new()), exported: Mutex::new(HashSet::new()), timers: Mutex::new(Vec::new()), now: std::sync::atomic::AtomicI64::new(0), shared: OnceLock::new() };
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
        for path in files {
            match Plugin::load(&self.engine, &linker, &path) {
                Ok(plugin) => loaded.push(plugin),
                Err(err) => warn!("could not load plugin {}: {err}", path.display()),
            }
        }
        *self.exported.lock().unwrap_or_else(|e| e.into_inner()) = loaded.iter().flat_map(Plugin::exports).collect();
        self.timers.lock().unwrap_or_else(|e| e.into_inner()).clear();
        *self.loaded.lock().unwrap_or_else(|e| e.into_inner()) = loaded;
    }

    /// Whether any plugin has an event.
    pub fn wants(&self, export: &str) -> bool {
        self.exported.lock().unwrap_or_else(|e| e.into_inner()).contains(export)
    }

    /// Starts the plugins (their `on_load`), carrying out what they ask for.
    pub fn start(&self, shared: &std::sync::Arc<Shared>) {
        let _ = self.shared.set(std::sync::Arc::downgrade(shared));
        self.start_loaded(shared);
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
        self.reload_files();
        self.start_loaded(shared);
    }

    pub fn names(&self) -> Vec<String> {
        self.loaded.lock().unwrap_or_else(|e| e.into_inner()).iter().map(|p| p.name.clone()).collect()
    }

    /// The commands the plugins added.
    pub fn commands(&self) -> Vec<PluginCommand> {
        self.loaded.lock().unwrap_or_else(|e| e.into_inner()).iter().flat_map(|p| p.commands.clone()).collect()
    }

    /// Calls every plugin that has `export`; true if any returned non-zero (asked to cancel).
    fn each(&self, shared: &Shared, export: &str, texts: &[&str], numbers: &[i32]) -> bool {
        self.each_in(shared, None, export, texts, numbers)
    }

    /// Like [`each`](Self::each), for one plugin only when `only` names it.
    fn each_in(&self, shared: &Shared, only: Option<&str>, export: &str, texts: &[&str], numbers: &[i32]) -> bool {
        if DEPTH.get() >= 4 || !self.wants(export) {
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
                cancelled |= plugin.call(export, texts, numbers, &online).is_some_and(|r| r != 0);
                actions.extend(self.take_actions(plugin, now));
            }
        }
        DEPTH.set(DEPTH.get() + 1);
        for (plugin, action) in actions {
            apply(shared, &plugin, action);
        }
        DEPTH.set(DEPTH.get() - 1);
        cancelled
    }

    pub fn on_join(&self, shared: &Shared, player: &str) {
        self.each(shared, "on_join", &[player], &[]);
    }

    pub fn on_leave(&self, shared: &Shared, player: &str) {
        self.each(shared, "on_leave", &[player], &[]);
    }

    /// True if a plugin stopped the message.
    pub fn on_chat(&self, shared: &Shared, player: &str, message: &str) -> bool {
        self.each(shared, "on_chat", &[player, message], &[])
    }

    /// True if a plugin stopped the block breaking.
    pub fn on_block_break(&self, shared: &Shared, player: &str, pos: (i32, i32, i32)) -> bool {
        self.each(shared, "on_block_break", &[player], &[pos.0, pos.1, pos.2])
    }

    /// True if a plugin stopped the block being placed.
    pub fn on_block_place(&self, shared: &Shared, player: &str, pos: (i32, i32, i32), block: &str) -> bool {
        self.each(shared, "on_block_place", &[player, block], &[pos.0, pos.1, pos.2])
    }

    pub fn on_death(&self, shared: &Shared, player: &str) {
        self.each(shared, "on_death", &[player], &[]);
    }

    pub fn on_respawn(&self, shared: &Shared, player: &str) {
        self.each(shared, "on_respawn", &[player], &[]);
    }

    /// True if a plugin stopped the right-click on a block (a door, a chest, a lever...).
    pub fn on_interact(&self, shared: &Shared, player: &str, pos: (i32, i32, i32), block: &str) -> bool {
        self.each(shared, "on_interact", &[player, block], &[pos.0, pos.1, pos.2])
    }

    /// True if a plugin stopped a command before it ran (any command, typed by anyone).
    pub fn on_command_any(&self, shared: &Shared, player: &str, line: &str) -> bool {
        self.each(shared, "on_command_any", &[player, line], &[])
    }

    /// A player has stepped into another block.
    pub fn on_move(&self, shared: &Shared, player: &str, pos: (i32, i32, i32)) {
        self.each(shared, "on_move", &[player], &[pos.0, pos.1, pos.2]);
    }

    pub fn on_server_stop(&self, shared: &Shared) {
        self.each(shared, "on_server_stop", &[], &[]);
    }

    /// What a plugin asked for in its last call: commands and timers are noted
    /// here, the rest returned to be carried out.
    fn take_actions(&self, plugin: &mut Plugin, now: i64) -> Vec<(String, Action)> {
        let mut out = Vec::new();
        for action in std::mem::take(&mut plugin.store.data_mut().actions) {
            match action {
                Action::Register { name, help, op_only } => {
                    if !plugin.commands.iter().any(|c| c.name == name) {
                        plugin.commands.push(PluginCommand { name, help, op_only, plugin: plugin.name.clone() });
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

    /// Every tick: notes the time and sets off the timers that are due.
    pub fn tick(&self, shared: &Shared, now: i64) {
        self.now.store(now, std::sync::atomic::Ordering::Relaxed);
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

    /// Once a second, while players are online.
    pub fn on_second(&self, shared: &Shared) {
        self.each(shared, "on_second", &[], &[]);
    }

    /// Runs a command a plugin added; `None` if no plugin has it.
    pub fn command(&self, shared: &Shared, player: &str, line: &str, op: bool) -> Option<Vec<String>> {
        let name = line.split_whitespace().next()?.to_ascii_lowercase();
        let command = self.commands().into_iter().find(|c| c.name == name)?;
        if command.op_only && !op {
            return Some(vec![format!("! You may not use /{name}. Ask an operator.")]);
        }
        let online = shared.players.names();
        let mut actions = Vec::new();
        {
            let mut loaded = self.loaded.lock().unwrap_or_else(|e| e.into_inner());
            let plugin = loaded.iter_mut().find(|p| p.name == command.plugin)?;
            plugin.store.data_mut().shared = self.shared.get().cloned().unwrap_or_default();
            plugin.call("on_command", &[player, line], &[], &online);
            actions.extend(self.take_actions(plugin, self.now.load(std::sync::atomic::Ordering::Relaxed)));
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
fn apply(shared: &Shared, plugin: &str, action: Action) {
    use titan_protocol::packets::play::SystemChat;
    match action {
        Action::Log(text) => info!("[{plugin}] {text}"),
        Action::Broadcast(text) => {
            info!("[{plugin}] {text}");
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
                let _ = shared.edit_block(pos, id);
            }
            Err(err) => warn!("plugin {plugin} asked for a block that does not exist ({state}): {err}"),
        },
        Action::Teleport { player, to } => {
            shared.players.teleport(&player, to);
        }
        Action::GameMode { player, mode } => {
            shared.players.set_game_mode(&player, mode);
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
        Action::Register { .. } | Action::Schedule { .. } | Action::Cancel { .. } => {}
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
        let mut plugin = Plugin::load(&engine, &linker, &path).unwrap();
        plugin.call("on_load", &[], &[], &[]);
        plugin.call("on_second", &[], &[], &[]);
        assert_eq!(plugin.store.data_mut().actions.drain(..).collect::<Vec<_>>(), vec![Action::Log("10 64 -3".into())]);
        // Saved to disk, and there when the plugin is loaded again.
        let again = Plugin::load(&engine, &linker, &path).unwrap();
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
}
