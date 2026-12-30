//! Plugins for the proxy: `.wasm` files in the `plugins` folder beside its
//! settings, run in the same small sandboxed interpreter as Titan's own
//! plugins, and written with the same `titan-plugin` library.
//!
//! A plugin reaches the proxy only through the functions it imports from the
//! `titan` module. Those it shares with the server (log, tell, kick, timers,
//! storage, its settings file and so on) have the same names and meaning, so a
//! plugin that only uses them runs on either; the proxy adds its own (sending a
//! player to a server, which server they are on, the servers there are). Every
//! call into a plugin has a budget of work, so one that loops forever is
//! stopped, not the proxy. What it asks for is carried out once it returns.
//! See `docs/PLUGINS.md`.

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock, Weak};

use wasmi::{Caller, Config, Engine, Extern, Instance, Linker, Memory, Module, Store, Val};

use crate::state::{Control, Proxy};
use crate::{info, warn};

mod data;

/// How much work one call into a plugin may do before it is stopped.
const FUEL_PER_CALL: u64 = 20_000_000;
/// The most bytes of text a plugin may hand the proxy at once.
const MAX_TEXT: u32 = 64 * 1024;

/// Something a plugin asked the proxy to do.
#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    Log(String),
    Broadcast(String),
    Message { player: String, text: String },
    Command(String),
    Kick { player: String, reason: String },
    Send { player: String, server: String },
    /// Send every online player to a server (or group).
    SendAll { server: String },
    /// Send a plugin message on `channel` to the server the player is on.
    PluginMessage { player: String, channel: String, data: Vec<u8> },
    /// Something put before a player: a title, a sound, words above the hotbar.
    Show { player: String, what: Control },
    Register { name: String, help: String, op_only: bool },
    /// A command for those with a permission (none: for everybody), with other names it goes by.
    RegisterWith { name: String, help: String, node: String, aliases: Vec<String> },
    /// Call the plugin's `on_timer(id)` after `delay` ticks (twentieths of a second), then every `period` if above 0.
    Schedule { id: i32, delay: i32, period: i32 },
    Cancel { id: i32 },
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
}

struct Timer {
    plugin: String,
    id: i32,
    due: i64,
    period: i64,
}

/// What a plugin's calls see while it runs.
#[derive(Default)]
struct Host {
    name: String,
    /// The databases, if the owner lets it use them, and where SQLite's files are kept.
    sql: Option<std::sync::Arc<titan_plugins::sql::Hub>>,
    sql_folder: PathBuf,
    warned_sql: bool,
    /// What it answered, where it was asked something.
    answer: Option<String>,
    actions: Vec<Action>,
    proxy: Weak<Proxy>,
    storage: BTreeMap<String, String>,
    storage_file: Option<PathBuf>,
    storage_changed: bool,
}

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

/// Reads bytes a plugin points at in its memory.
fn read_bytes(caller: &Caller<'_, Host>, ptr: i32, len: i32) -> Option<Vec<u8>> {
    read_upto(caller, ptr, len, MAX_TEXT)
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

/// Reads text a plugin points at in its memory.
fn read_text(caller: &Caller<'_, Host>, ptr: i32, len: i32) -> Option<String> {
    String::from_utf8(read_bytes(caller, ptr, len)?).ok()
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

fn proxy_of(caller: &Caller<'_, Host>) -> Option<std::sync::Arc<Proxy>> {
    caller.data().proxy.upgrade()
}

fn linker(engine: &Engine) -> Linker<Host> {
    let mut linker = Linker::new(engine);
    let act = |c: &mut Caller<'_, Host>, action: Action| c.data_mut().actions.push(action);
    // --- The calls shared with Titan's plugins ---
    let _ = linker.func_wrap("titan", "log", move |mut c: Caller<'_, Host>, p: i32, l: i32| {
        if let Some(text) = read_text(&c, p, l) {
            act(&mut c, Action::Log(text));
        }
    });
    let _ = linker.func_wrap("titan", "broadcast", move |mut c: Caller<'_, Host>, p: i32, l: i32| {
        if let Some(text) = read_text(&c, p, l) {
            act(&mut c, Action::Broadcast(text));
        }
    });
    let _ = linker.func_wrap("titan", "send_message", move |mut c: Caller<'_, Host>, np: i32, nl: i32, tp: i32, tl: i32| {
        if let (Some(player), Some(text)) = (read_text(&c, np, nl), read_text(&c, tp, tl)) {
            act(&mut c, Action::Message { player, text });
        }
    });
    let _ = linker.func_wrap("titan", "run_command", move |mut c: Caller<'_, Host>, p: i32, l: i32| {
        if let Some(line) = read_text(&c, p, l) {
            act(&mut c, Action::Command(line));
        }
    });
    let _ = linker.func_wrap("titan", "kick", move |mut c: Caller<'_, Host>, np: i32, nl: i32, rp: i32, rl: i32| {
        if let (Some(player), Some(reason)) = (read_text(&c, np, nl), read_text(&c, rp, rl)) {
            act(&mut c, Action::Kick { player, reason });
        }
    });
    let _ = linker.func_wrap("titan", "register_command", move |mut c: Caller<'_, Host>, np: i32, nl: i32, hp: i32, hl: i32, op_only: i32| {
        if let (Some(name), Some(help)) = (read_text(&c, np, nl), read_text(&c, hp, hl)) {
            act(&mut c, Action::Register { name: name.trim_start_matches('/').to_ascii_lowercase(), help, op_only: op_only != 0 });
        }
    });
    let _ = linker.func_wrap("titan", "player_count", |c: Caller<'_, Host>| -> i32 { proxy_of(&c).map_or(0, |p| p.online() as i32) });
    let _ = linker.func_wrap("titan", "online_players", |mut c: Caller<'_, Host>, out: i32, capacity: i32| -> i32 {
        let names = proxy_of(&c).map(|p| p.everyone().iter().map(|pl| pl.identity.name.clone()).collect::<Vec<_>>().join("\n")).unwrap_or_default();
        give_back(&mut c, out, capacity, names.as_bytes())
    });
    let _ = linker.func_wrap("titan", "is_op", |c: Caller<'_, Host>, np: i32, nl: i32| -> i32 {
        let (Some(proxy), Some(name)) = (proxy_of(&c), read_text(&c, np, nl)) else { return 0 };
        let uuid = proxy.find(&name).map(|p| p.identity.uuid).unwrap_or_default();
        proxy.config().is_admin(&name, uuid).into()
    });
    let _ = linker.func_wrap("titan", "get_player_uuid", |mut c: Caller<'_, Host>, np: i32, nl: i32, out: i32, capacity: i32| -> i32 {
        let found = read_text(&c, np, nl).and_then(|name| proxy_of(&c)?.find(&name)).map(|p| p.identity.uuid.to_string());
        match found {
            Some(uuid) => give_back(&mut c, out, capacity, uuid.as_bytes()),
            None => -1,
        }
    });
    let _ = linker.func_wrap("titan", "storage_get", |mut c: Caller<'_, Host>, kp: i32, kl: i32, out: i32, capacity: i32| -> i32 {
        let value = read_text(&c, kp, kl).and_then(|k| c.data().storage.get(&k).cloned());
        match value {
            Some(v) => give_back(&mut c, out, capacity, v.as_bytes()),
            None => -1,
        }
    });
    let _ = linker.func_wrap("titan", "storage_set", |mut c: Caller<'_, Host>, kp: i32, kl: i32, vp: i32, vl: i32| {
        if let (Some(k), Some(v)) = (read_text(&c, kp, kl), read_text(&c, vp, vl)) {
            let host = c.data_mut();
            if host.storage.len() < 10_000 || host.storage.contains_key(&k) {
                host.storage.insert(k, v);
                host.storage_changed = true;
            }
        }
    });
    let _ = linker.func_wrap("titan", "storage_remove", |mut c: Caller<'_, Host>, kp: i32, kl: i32| {
        if let Some(k) = read_text(&c, kp, kl) {
            let host = c.data_mut();
            host.storage_changed |= host.storage.remove(&k).is_some();
        }
    });
    let _ = linker.func_wrap("titan", "schedule", move |mut c: Caller<'_, Host>, id: i32, delay: i32, period: i32| act(&mut c, Action::Schedule { id, delay: delay.max(1), period: period.max(0) }));
    let _ = linker.func_wrap("titan", "cancel_timer", move |mut c: Caller<'_, Host>, id: i32| act(&mut c, Action::Cancel { id }));
    let _ = linker.func_wrap("titan", "now_millis", |_: Caller<'_, Host>| -> i64 { std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64) });
    let _ = linker.func_wrap("titan", "random", |_: Caller<'_, Host>| -> i64 {
        static SEED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0x9E37_79B9_7F4A_7C15);
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos() as u64);
        let mut x = SEED.fetch_add(0x9E37_79B9_7F4A_7C15, std::sync::atomic::Ordering::Relaxed) ^ nanos;
        x ^= x >> 30;
        x = x.wrapping_mul(0xBF58_476D_1CE4_E5B9);
        x ^= x >> 27;
        x = x.wrapping_mul(0x94D0_49BB_1331_11EB);
        (x ^ (x >> 31)) as i64
    });
    // The plugin's own settings file, `plugins/<name>.toml`.
    let _ = linker.func_wrap("titan", "read_config", |mut c: Caller<'_, Host>, out: i32, capacity: i32| -> i32 {
        let Some(path) = c.data().storage_file.as_ref().map(|f| f.with_extension("toml")) else { return -1 };
        match std::fs::read_to_string(path) {
            Ok(text) => give_back(&mut c, out, capacity, text.as_bytes()),
            Err(_) => -1,
        }
    });
    let _ = linker.func_wrap("titan", "write_default_config", |c: Caller<'_, Host>, p: i32, l: i32| {
        let Some(path) = c.data().storage_file.as_ref().map(|f| f.with_extension("toml")) else { return };
        if let (false, Some(text)) = (path.exists(), read_text(&c, p, l)) {
            let _ = std::fs::write(path, text);
        }
    });
    // --- The proxy's own calls ---
    // Sends a player to a server (or group) by its name in the settings.
    let _ = linker.func_wrap("titan", "send_to_server", move |mut c: Caller<'_, Host>, np: i32, nl: i32, sp: i32, sl: i32| {
        if let (Some(player), Some(server)) = (read_text(&c, np, nl), read_text(&c, sp, sl)) {
            act(&mut c, Action::Send { player, server });
        }
    });
    // The server a player is on ("" while between servers); -1 if they are not online.
    let _ = linker.func_wrap("titan", "get_player_server", |mut c: Caller<'_, Host>, np: i32, nl: i32, out: i32, capacity: i32| -> i32 {
        let found = read_text(&c, np, nl).and_then(|name| proxy_of(&c)?.find(&name)).map(|p| p.server());
        match found {
            Some(server) => give_back(&mut c, out, capacity, server.as_bytes()),
            None => -1,
        }
    });
    // Sends a plugin message on `channel` to the server the player is on (Velocity's
    // `PluginManager` and `RegisteredServer.sendPluginMessage`).
    let _ = linker.func_wrap("titan", "plugin_message", move |mut c: Caller<'_, Host>, np: i32, nl: i32, cp: i32, cl: i32, dp: i32, dl: i32| {
        if let (Some(player), Some(channel), Some(data)) = (read_text(&c, np, nl), (cl <= 32767).then(|| read_text(&c, cp, cl)).flatten(), read_bytes(&c, dp, dl)) {
            act(&mut c, Action::PluginMessage { player, channel, data });
        }
    });
    // The servers in the settings, one name a line.
    let _ = linker.func_wrap("titan", "server_names", |mut c: Caller<'_, Host>, out: i32, capacity: i32| -> i32 {
        let names = proxy_of(&c).map(|p| p.config().servers.keys().cloned().collect::<Vec<_>>().join("\n")).unwrap_or_default();
        give_back(&mut c, out, capacity, names.as_bytes())
    });
    // How many players are on a server; -1 if it is not answering (or not a server).
    let _ = linker.func_wrap("titan", "server_player_count", |c: Caller<'_, Host>, sp: i32, sl: i32| -> i32 {
        let (Some(proxy), Some(server)) = (proxy_of(&c), read_text(&c, sp, sl)) else { return -1 };
        if !proxy.config().servers.contains_key(&server) || proxy.is_down(&server) {
            return -1;
        }
        proxy.names_on(&server).len() as i32
    });
    // The server list JSON a named server last answered with (Velocity's
    // `RegisteredServer.ping()`); -1 if it is unknown, down or has not answered.
    let _ = linker.func_wrap("titan", "server_ping", |mut c: Caller<'_, Host>, sp: i32, sl: i32, out: i32, capacity: i32| -> i32 {
        let json = read_text(&c, sp, sl).and_then(|server| proxy_of(&c).and_then(|p| crate::backend::cached_ping(&p, &server)));
        match json {
            Some(json) => give_back(&mut c, out, capacity, json.as_bytes()),
            None => -1,
        }
    });
    // Whether a player of that name is online (Velocity's `ProxyServer.getPlayer`).
    let _ = linker.func_wrap("titan", "is_online", |c: Caller<'_, Host>, np: i32, nl: i32| -> i32 {
        i32::from(read_text(&c, np, nl).is_some_and(|name| proxy_of(&c).is_some_and(|p| p.find(&name).is_some())))
    });
    // The names of the players on a named server, one a line; -1 if it is unknown
    // or down (Velocity's `RegisteredServer.getPlayersConnected`).
    let _ = linker.func_wrap("titan", "server_players", |mut c: Caller<'_, Host>, sp: i32, sl: i32, out: i32, capacity: i32| -> i32 {
        let names = read_text(&c, sp, sl).and_then(|server| {
            let proxy = proxy_of(&c)?;
            (proxy.config().servers.contains_key(&server) && !proxy.is_down(&server)).then(|| proxy.names_on(&server).join("\n"))
        });
        match names {
            Some(names) => give_back(&mut c, out, capacity, names.as_bytes()),
            None => -1,
        }
    });
    // Sends every online player to a server or group (Velocity's
    // `ProxyServer.getAllPlayers` with a connection request for each).
    let _ = linker.func_wrap("titan", "send_to_all", move |mut c: Caller<'_, Host>, sp: i32, sl: i32| {
        if let Some(server) = read_text(&c, sp, sl) {
            act(&mut c, Action::SendAll { server });
        }
    });
    data::add_data_calls(&mut linker);
    linker
}

struct Plugin {
    name: String,
    store: Store<Host>,
    instance: Instance,
    memory: Option<Memory>,
    commands: Vec<PluginCommand>,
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

    fn from_bytes(engine: &Engine, linker: &Linker<Host>, name: &str, bytes: &[u8]) -> Result<Self, String> {
        let module = Module::new(engine, bytes).map_err(|e| format!("it is not a WebAssembly module: {e}"))?;
        let mut store = Store::new(engine, Host { name: name.to_owned(), ..Host::default() });
        let _ = store.set_fuel(FUEL_PER_CALL);
        let instance = linker.instantiate(&mut store, &module).and_then(|pre| pre.start(&mut store)).map_err(|e| format!("it could not start (it may use a call only Titan's server has): {e}"))?;
        let memory = instance.get_memory(&store, "memory");
        Ok(Self { name: name.to_owned(), store, instance, memory, commands: Vec::new() })
    }

    fn exports(&self) -> Vec<String> {
        self.instance.exports(&self.store).map(|e| e.name().to_owned()).collect()
    }

    fn put_bytes(&mut self, bytes: &[u8]) -> Option<(i32, i32)> {
        let alloc = self.instance.get_typed_func::<i32, i32>(&self.store, "titan_alloc").ok()?;
        let len = bytes.len() as i32;
        let ptr = alloc.call(&mut self.store, len).ok()?;
        self.memory?.write(&mut self.store, ptr as usize, bytes).ok()?;
        Some((ptr, len))
    }

    /// Calls an exported function, if the plugin has it, with text or byte and number arguments.
    /// Returns what it returned (0 when it returns nothing), or `None` if missing or failed.
    fn call(&mut self, export: &str, texts: &[&[u8]], numbers: &[i32]) -> Option<i32> {
        let func = self.instance.get_func(&self.store, export)?;
        // (What it is handed takes work to read: more of it, more leave.)
        let _ = self.store.set_fuel(FUEL_PER_CALL + 64 * texts.iter().map(|t| t.len() as u64).sum::<u64>());
        let mut args = Vec::new();
        let mut handed = Vec::new();
        for text in texts {
            let Some((ptr, len)) = self.put_bytes(text) else {
                warn!("plugin {} has {export} but no titan_alloc to take text with", self.name);
                return None;
            };
            handed.push((ptr, len));
            args.extend([Val::I32(ptr), Val::I32(len)]);
        }
        args.extend(numbers.iter().map(|n| Val::I32(*n)));
        let mut results = vec![Val::I32(0); func.ty(&self.store).results().len()];
        let outcome = func.call(&mut self.store, &args, &mut results);
        if let Ok(free) = self.instance.get_typed_func::<(i32, i32), ()>(&self.store, "titan_free") {
            for (ptr, len) in handed {
                let _ = self.store.set_fuel(FUEL_PER_CALL);
                let _ = free.call(&mut self.store, (ptr, len));
            }
        }
        let host = self.store.data_mut();
        if std::mem::take(&mut host.storage_changed) {
            if let Some(file) = &host.storage_file {
                write_storage(file, &host.storage);
            }
        }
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
    /// How deep plugin calls are nested (a plugin's command can run another).
    static DEPTH: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// The plugins loaded, and the folder they came from.
pub struct Plugins {
    engine: Engine,
    dir: Option<PathBuf>,
    loaded: Mutex<Vec<Plugin>>,
    exported: Mutex<HashSet<String>>,
    timers: Mutex<Vec<Timer>>,
    now: std::sync::atomic::AtomicI64,
    proxy: OnceLock<Weak<Proxy>>,
    /// Their databases.
    sql: std::sync::Arc<titan_plugins::sql::Hub>,
    /// Logins the plugins are being asked about, and which plugins are.
    logins: std::sync::Arc<titan_plugins::logins::Logins>,
    at_the_door: Mutex<Vec<String>>,
    /// What each player may do, as a plugin that manages permissions has it.
    pub permissions: std::sync::Arc<titan_plugins::permissions::Permissions>,
}

impl Plugins {
    /// Loads every `.wasm` file in `dir` (making the folder if it is not there); none for `None`.
    pub fn load(dir: Option<PathBuf>, settings: &crate::config::Config) -> Self {
        let mut config = Config::default();
        config.consume_fuel(true);
        let plugins = Self { engine: Engine::new(&config), dir, loaded: Mutex::new(Vec::new()), exported: Mutex::new(HashSet::new()), timers: Mutex::new(Vec::new()), now: std::sync::atomic::AtomicI64::new(0), proxy: OnceLock::new(), sql: titan_plugins::sql::Hub::new(), logins: std::sync::Arc::default(), at_the_door: Mutex::default(), permissions: std::sync::Arc::default() };
        plugins.reload_files(settings);
        plugins
    }

    fn reload_files(&self, settings: &crate::config::Config) {
        let Some(dir) = &self.dir else { return };
        if !dir.exists() {
            let _ = std::fs::create_dir_all(dir);
        }
        let mut files: Vec<PathBuf> = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "wasm")).collect();
        files.sort();
        self.sql.close_all();
        self.logins.clear();
        self.permissions.clear();
        // (A folder given without the whole way to it is beside the settings.)
        let sql_folder = if settings.plugin_sql_folder.is_empty() { dir.clone() } else { dir.parent().unwrap_or(dir).join(&settings.plugin_sql_folder) };
        let linker = linker(&self.engine);
        let mut loaded = Vec::new();
        for path in files {
            match Plugin::load(&self.engine, &linker, &path) {
                Ok(mut plugin) => {
                    let allowed = settings.plugin_sql.iter().any(|n| n == "*" || n.eq_ignore_ascii_case(&plugin.name));
                    let host = plugin.store.data_mut();
                    host.sql = allowed.then(|| self.sql.clone());
                    host.sql_folder.clone_from(&sql_folder);
                    loaded.push(plugin);
                }
                Err(err) => warn!("could not load plugin {}: {err}", path.display()),
            }
        }
        *self.exported.lock().unwrap_or_else(|e| e.into_inner()) = loaded.iter().flat_map(Plugin::exports).collect();
        *self.at_the_door.lock().unwrap_or_else(|e| e.into_inner()) = loaded.iter().filter(|p| p.exports().iter().any(|e| e == "on_login")).map(|p| p.name.clone()).collect();
        self.timers.lock().unwrap_or_else(|e| e.into_inner()).clear();
        *self.loaded.lock().unwrap_or_else(|e| e.into_inner()) = loaded;
    }

    /// Starts the plugins (their `on_load`).
    pub fn start(&self, proxy: &std::sync::Arc<Proxy>) {
        let _ = self.proxy.set(std::sync::Arc::downgrade(proxy));
        self.start_loaded(proxy);
        // Velocity plugins (.jar), where the settings turn them on.
        if let Some(dir) = &self.dir {
            crate::java::start(proxy, dir);
        }
    }

    fn start_loaded(&self, proxy: &Proxy) {
        if self.loaded.lock().unwrap_or_else(|e| e.into_inner()).is_empty() {
            return;
        }
        self.each(proxy, None, "on_load", &[], &[]);
        for plugin in self.loaded.lock().unwrap_or_else(|e| e.into_inner()).iter() {
            let commands: Vec<String> = plugin.commands.iter().map(|c| format!("/{}", c.name)).collect();
            if commands.is_empty() {
                info!("§7Plugin §f{}§7 loaded", plugin.name);
            } else {
                info!("§7Plugin §f{}§7 loaded, adding {}", plugin.name, commands.join(", "));
            }
        }
    }

    /// Reads the folder again and starts what is there (`plugins reload`).
    pub fn reload(&self, proxy: &Proxy) {
        self.reload_files(&proxy.config());
        self.start_loaded(proxy);
        // (Their commands may be others now, and who may use what.)
        proxy.refresh_commands(None);
    }

    pub fn names(&self) -> Vec<String> {
        self.loaded.lock().unwrap_or_else(|e| e.into_inner()).iter().map(|p| p.name.clone()).collect()
    }

    /// The commands the plugins added.
    pub fn commands(&self) -> Vec<PluginCommand> {
        let mut all: Vec<PluginCommand> = self.loaded.lock().unwrap_or_else(|e| e.into_inner()).iter().flat_map(|p| p.commands.clone()).collect();
        // (Those Velocity plugins added: who may use each is the plugin's own to say.)
        all.extend(crate::java::commands().into_iter().map(|(name, plugin)| PluginCommand { name, help: String::new(), op_only: false, node: None, stands_for: None, plugin }));
        all
    }

    fn wants(&self, export: &str) -> bool {
        self.exported.lock().unwrap_or_else(|e| e.into_inner()).contains(export)
    }

    /// Calls every plugin with `export` (or the one named); true if any returned non-zero.
    fn each(&self, proxy: &Proxy, only: Option<&str>, export: &str, texts: &[&str], numbers: &[i32]) -> bool {
        self.each_bytes(proxy, only, export, texts, &[], numbers)
    }

    /// As [`each`](Self::each), with extra binary arguments (plugin message data).
    fn each_bytes(&self, proxy: &Proxy, only: Option<&str>, export: &str, texts: &[&str], bytes: &[&[u8]], numbers: &[i32]) -> bool {
        if DEPTH.get() >= 4 || !self.wants(export) {
            return false;
        }
        let weak = self.proxy.get().cloned().unwrap_or_default();
        let mut args: Vec<&[u8]> = texts.iter().map(|s| s.as_bytes()).collect();
        args.extend_from_slice(bytes);
        let mut cancelled = false;
        let mut actions = Vec::new();
        {
            let mut loaded = self.loaded.lock().unwrap_or_else(|e| e.into_inner());
            let now = self.now.load(std::sync::atomic::Ordering::Relaxed);
            for plugin in loaded.iter_mut().filter(|p| only.is_none_or(|name| p.name == name)) {
                plugin.store.data_mut().proxy = weak.clone();
                cancelled |= plugin.call(export, &args, numbers).is_some_and(|r| r != 0);
                actions.extend(self.take_actions(plugin, now));
            }
        }
        DEPTH.set(DEPTH.get() + 1);
        for (plugin, action) in actions {
            apply(proxy, &plugin, action);
        }
        DEPTH.set(DEPTH.get() - 1);
        cancelled
    }

    fn take_actions(&self, plugin: &mut Plugin, now: i64) -> Vec<(String, Action)> {
        let mut out = Vec::new();
        for action in std::mem::take(&mut plugin.store.data_mut().actions) {
            match action {
                Action::Register { name, help, op_only } => {
                    if !plugin.commands.iter().any(|c| c.name == name) {
                        plugin.commands.push(PluginCommand { name, help, op_only, node: None, stands_for: None, plugin: plugin.name.clone() });
                    }
                }
                Action::RegisterWith { name, help, node, aliases } => {
                    let own = name.clone();
                    for name in std::iter::once(name).chain(aliases) {
                        if !plugin.commands.iter().any(|c| c.name == name) {
                            let stands_for = (name != own).then(|| own.clone());
                            plugin.commands.push(PluginCommand { name, help: help.clone(), op_only: false, node: Some(node.clone()), stands_for, plugin: plugin.name.clone() });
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

    /// Whether any plugin has timers, counts seconds or waits for a database, which [`tick`](Self::tick) is for.
    pub fn keeps_time(&self) -> bool {
        self.wants("on_timer") || self.wants("on_second") || self.wants("on_sql")
    }

    /// Twenty times a second: databases' answers are handed over, the timers that are due go
    /// off, and once a second `on_second`.
    pub fn tick(&self, proxy: &Proxy) {
        self.deliver_answers(proxy);
        let now = self.now.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
        let due: Vec<(String, i32)> = {
            let mut timers = self.timers.lock().unwrap_or_else(|e| e.into_inner());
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
            self.each(proxy, Some(&plugin), "on_timer", &[], &[id]);
        }
        if now % 20 == 0 {
            self.each(proxy, None, "on_second", &[], &[]);
        }
    }

    pub fn on_join(&self, proxy: &Proxy, player: &str) {
        self.each(proxy, None, "on_join", &[player], &[]);
        // (A Velocity plugin may turn them away.)
        if let Some(reason) = crate::java::joined(proxy, player) {
            if let Some(found) = proxy.find(player) {
                found.ask(Control::Kick(reason));
            }
        }
    }

    pub fn on_leave(&self, proxy: &Proxy, player: &str) {
        self.each(proxy, None, "on_leave", &[player], &[]);
    }

    /// A player is now on `to`, having been on `from` ("" when they had just joined).
    pub fn on_switch(&self, proxy: &Proxy, player: &str, from: &str, to: &str) {
        self.each(proxy, None, "on_switch", &[player, from, to], &[]);
        crate::java::switched(proxy, player, from, to);
    }

    /// A plugin message on `channel` came from the server the player is on. True
    /// if a plugin saw it and does not want it passed on to the game.
    pub fn plugin_message(&self, proxy: &Proxy, player: &str, channel: &str, data: &[u8]) -> bool {
        self.each_bytes(proxy, None, "on_plugin_message", &[player, channel], &[data], &[])
    }

    pub fn on_stop(&self, proxy: &Proxy) {
        self.each(proxy, None, "on_server_stop", &[], &[]);
        crate::java::stop();
    }

    /// A command a player typed, seen by every plugin with `on_command_any`;
    /// then, if a plugin added it, run by that plugin. True if it was taken
    /// (stopped by a plugin, or a plugin's own) and goes no further.
    pub fn command(&self, proxy: &Proxy, who: uuid::Uuid, player: &str, line: &str, admin: bool, tell: &mut dyn FnMut(String)) -> bool {
        if self.each(proxy, None, "on_command_any", &[player, line], &[]) {
            return true;
        }
        // A Velocity plugin's command is run by the plugin (which hears of every command first, and may stop it).
        if crate::java::command(proxy, player, line) {
            return true;
        }
        let Some((command, line)) = self.own_command(line) else { return false };
        if !self.may_use(&command, who, admin) {
            tell(format!("§cYou may not use /{}.", command.name));
            return true;
        }
        self.each(proxy, Some(&command.plugin), "on_command", &[player, &line], &[]);
        true
    }
}

/// Carries out what a plugin asked for.
fn apply(proxy: &Proxy, plugin: &str, action: Action) {
    match action {
        Action::Log(text) => info!("[{plugin}] {text}"),
        Action::Broadcast(text) => {
            info!("[{plugin}] {text}");
            for player in proxy.everyone() {
                player.ask(Control::Chat(text.clone()));
            }
        }
        Action::Message { player, text } => {
            if player.eq_ignore_ascii_case("Server") || player.eq_ignore_ascii_case("Console") {
                info!("[{plugin}] {text}");
            } else if let Some(player) = proxy.find(&player) {
                player.ask(Control::Chat(text));
            }
        }
        Action::Command(line) => {
            crate::console_command(proxy, &line);
        }
        Action::Kick { player, reason } => {
            if let Some(player) = proxy.find(&player) {
                player.ask(Control::Kick(reason));
            }
        }
        Action::Send { player, server } => match (proxy.find(&player), proxy.config().place_named(&server)) {
            (Some(player), Some(server)) => {
                player.ask(Control::Connect(server.clone()));
            }
            (_, None) => warn!("plugin {plugin} asked to send {player} to {server}, which is not a server"),
            _ => {}
        },
        Action::SendAll { server } => match proxy.config().place_named(&server) {
            Some(server) => {
                for player in proxy.everyone() {
                    player.ask(Control::Connect(server.clone()));
                }
            }
            None => warn!("plugin {plugin} asked to send everyone to {server}, which is not a server"),
        },
        Action::PluginMessage { player, channel, data } => {
            if let Some(player) = proxy.find(&player) {
                player.ask(Control::ToServer(channel, data));
            }
        }
        Action::Show { player, what } => {
            if let Some(player) = proxy.find(&player) {
                player.ask(what);
            }
        }
        Action::Register { .. } | Action::RegisterWith { .. } | Action::Schedule { .. } | Action::Cancel { .. } => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A proxy plugin: adds /lobbyme (which sends you to the lobby), greets those who
    /// join, and logs the server each player moves to.
    const PLUGIN: &str = r#"
        (module
          (import "titan" "register_command" (func $register (param i32 i32 i32 i32 i32)))
          (import "titan" "send_message" (func $tell (param i32 i32 i32 i32)))
          (import "titan" "send_to_server" (func $send (param i32 i32 i32 i32)))
          (import "titan" "log" (func $log (param i32 i32)))
          (memory (export "memory") 1)
          (global $next (mut i32) (i32.const 1024))
          (data (i32.const 0) "lobbyme")
          (data (i32.const 16) "go to the lobby")
          (data (i32.const 32) "Welcome to the network")
          (data (i32.const 64) "lobby")
          (func (export "titan_alloc") (param i32) (result i32) (local $p i32)
            (local.set $p (global.get $next))
            (global.set $next (i32.add (global.get $next) (local.get 0)))
            (local.get $p))
          (func (export "on_load") (call $register (i32.const 0) (i32.const 7) (i32.const 16) (i32.const 15) (i32.const 0)))
          (func (export "on_join") (param i32 i32) (call $tell (local.get 0) (local.get 1) (i32.const 32) (i32.const 22)))
          (func (export "on_command") (param i32 i32 i32 i32) (call $send (local.get 0) (local.get 1) (i32.const 64) (i32.const 5)))
          (func (export "on_switch") (param i32 i32 i32 i32 i32 i32) (call $log (local.get 4) (local.get 5))))
    "#;

    fn plugin(wat: &str) -> Result<Plugin, String> {
        let mut config = Config::default();
        config.consume_fuel(true);
        let engine = Engine::new(&config);
        Plugin::from_bytes(&engine, &linker(&engine), "test", &wat::parse_str(wat).unwrap())
    }

    #[test]
    fn a_proxy_plugin_registers_greets_sends_and_hears_of_switches() {
        let mut p = plugin(PLUGIN).unwrap();
        p.call("on_load", &[], &[]);
        assert_eq!(p.store.data_mut().actions.drain(..).collect::<Vec<_>>(), vec![Action::Register { name: "lobbyme".into(), help: "go to the lobby".into(), op_only: false }]);
        p.call("on_join", &[b"Amy"], &[]);
        assert_eq!(p.store.data_mut().actions.drain(..).collect::<Vec<_>>(), vec![Action::Message { player: "Amy".into(), text: "Welcome to the network".into() }]);
        p.call("on_command", &[b"Amy", b"lobbyme"], &[]);
        assert_eq!(p.store.data_mut().actions.drain(..).collect::<Vec<_>>(), vec![Action::Send { player: "Amy".into(), server: "lobby".into() }]);
        p.call("on_switch", &[b"Amy", b"lobby", b"survival"], &[]);
        assert_eq!(p.store.data_mut().actions.drain(..).collect::<Vec<_>>(), vec![Action::Log("survival".into())]);
    }

    #[test]
    fn a_plugin_can_read_stop_and_send_plugin_messages_with_binary_data() {
        let wat = r#"
            (module
              (import "titan" "plugin_message" (func $send (param i32 i32 i32 i32 i32 i32)))
              (memory (export "memory") 1)
              (global $next (mut i32) (i32.const 1024))
              (data (i32.const 0) "Amy")
              (data (i32.const 8) "example:channel")
              (func (export "titan_alloc") (param i32) (result i32) (local $p i32)
                (local.set $p (global.get $next))
                (global.set $next (i32.add (global.get $next) (local.get 0)))
                (local.get $p))
              (func (export "on_plugin_message") (param i32 i32 i32 i32 i32 i32) (result i32)
                (call $send (i32.const 0) (i32.const 3) (i32.const 8) (i32.const 15) (local.get 4) (local.get 5))
                (i32.const 1)))
        "#;
        let mut p = plugin(wat).unwrap();
        let input: &[&[u8]] = &[b"Amy", b"example:channel", &[0, 1, 255]];
        assert_eq!(p.call("on_plugin_message", input, &[]), Some(1));
        assert_eq!(p.store.data_mut().actions.drain(..).collect::<Vec<_>>(), vec![Action::PluginMessage { player: "Amy".into(), channel: "example:channel".into(), data: vec![0, 1, 255] }]);
    }

    #[test]
    fn a_proxy_plugin_can_read_the_last_ping_of_a_registered_server() {
        let wat = r#"
            (module
              (import "titan" "server_ping" (func $ping (param i32 i32 i32 i32) (result i32)))
              (memory (export "memory") 1)
              (data (i32.const 0) "lobby")
              (func (export "get") (param i32 i32) (result i32)
                (call $ping (i32.const 0) (i32.const 5) (local.get 0) (local.get 1))))
        "#;
        let mut config = crate::config::Config::default();
        config.servers.insert("lobby".into(), "127.0.0.1:25566".into());
        let proxy = std::sync::Arc::new(Proxy::new(config, std::path::PathBuf::new()));
        proxy.server_pings.lock().unwrap().insert("127.0.0.1:25566".into(), "{\"online\":3}".into());
        let mut p = plugin(wat).unwrap();
        p.store.data_mut().proxy = std::sync::Arc::downgrade(&proxy);
        let len = p.call("get", &[], &[1024, 256]).unwrap();
        let mut buf = vec![0; len as usize];
        p.memory.unwrap().read(&mut p.store, 1024, &mut buf).unwrap();
        assert_eq!(buf, br#"{"online":3}"#.to_vec());
        proxy.set_down("lobby", true);
        assert_eq!(p.call("get", &[], &[1024, 256]), Some(-1));
    }

    fn online_player(proxy: &Proxy, name: &str, server: &str) -> tokio::sync::mpsc::UnboundedReceiver<Control> {
        let (send, recv) = tokio::sync::mpsc::unbounded_channel();
        let player = std::sync::Arc::new(crate::state::Player::new(
            std::sync::Arc::new(crate::state::Identity {
                uuid: uuid::Uuid::from_u128(name.bytes().fold(1, |id, b| id << 8 | u128::from(b))),
                name: name.into(),
                properties: Vec::new(),
                addr: "127.0.0.1:12345".parse().unwrap(),
                protocol: crate::ids::NEWEST,
                host: "lobby".into(),
                translated_from: None,
            }),
            send,
        ));
        player.set_server(server);
        proxy.join(player);
        recv
    }

    #[test]
    fn a_proxy_plugin_can_see_who_is_online_and_on_a_named_server() {
        let wat = r#"
            (module
              (import "titan" "is_online" (func $online (param i32 i32) (result i32)))
              (import "titan" "server_players" (func $players (param i32 i32 i32 i32) (result i32)))
              (memory (export "memory") 1)
              (data (i32.const 0) "Amy")
              (data (i32.const 16) "lobby")
              (data (i32.const 32) "Nobody")
              (func (export "online") (result i32)
                (call $online (i32.const 0) (i32.const 3)))
              (func (export "absent") (result i32)
                (call $online (i32.const 32) (i32.const 6)))
              (func (export "players") (param i32 i32) (result i32)
                (call $players (i32.const 16) (i32.const 5) (local.get 0) (local.get 1))))
        "#;
        let mut config = crate::config::Config::default();
        config.servers.insert("lobby".into(), "127.0.0.1:25566".into());
        let proxy = std::sync::Arc::new(Proxy::new(config, std::path::PathBuf::new()));
        let _amy = online_player(&proxy, "Amy", "lobby");
        let _ben = online_player(&proxy, "Ben", "lobby");
        let _sam = online_player(&proxy, "Sam", "survival");
        let mut p = plugin(wat).unwrap();
        p.store.data_mut().proxy = std::sync::Arc::downgrade(&proxy);
        assert_eq!(p.call("online", &[], &[]), Some(1));
        assert_eq!(p.call("absent", &[], &[]), Some(0));
        let len = p.call("players", &[], &[1024, 256]).unwrap();
        let mut buf = vec![0; len as usize];
        p.memory.unwrap().read(&mut p.store, 1024, &mut buf).unwrap();
        assert_eq!(buf, b"Amy\nBen".to_vec());
        proxy.set_down("lobby", true);
        assert_eq!(p.call("players", &[], &[1024, 256]), Some(-1));
    }

    #[test]
    fn a_proxy_plugin_can_send_every_player_to_a_server() {
        let wat = r#"
            (module
              (import "titan" "send_to_all" (func $send_all (param i32 i32)))
              (memory (export "memory") 1)
              (data (i32.const 0) "lobby")
              (func (export "move_everyone")
                (call $send_all (i32.const 0) (i32.const 5))))
        "#;
        let mut config = crate::config::Config::default();
        config.servers.insert("lobby".into(), "127.0.0.1:25566".into());
        let proxy = std::sync::Arc::new(Proxy::new(config, std::path::PathBuf::new()));
        let mut amy = online_player(&proxy, "Amy", "survival");
        let mut ben = online_player(&proxy, "Ben", "lobby");
        let mut p = plugin(wat).unwrap();
        assert_eq!(p.call("move_everyone", &[], &[]), Some(0));
        let actions: Vec<_> = p.store.data_mut().actions.drain(..).collect();
        assert_eq!(actions, vec![Action::SendAll { server: "lobby".into() }]);
        for action in actions {
            apply(&proxy, "test", action);
        }
        assert!(matches!(amy.try_recv().unwrap(), Control::Connect(name) if name == "lobby"));
        assert!(matches!(ben.try_recv().unwrap(), Control::Connect(name) if name == "lobby"));
    }

    #[test]
    fn a_plugin_for_the_server_only_is_not_loaded_and_says_why() {
        let server_only = r#"(module (import "titan" "set_block" (func (param i32 i32 i32 i32 i32))) (memory (export "memory") 1))"#;
        let err = plugin(server_only).err().expect("not loaded");
        assert!(err.contains("only Titan's server has"), "{err}");
    }

    #[test]
    fn the_proxy_loads_its_plugins_folder_and_their_commands_take_over() {
        let dir = std::env::temp_dir().join(format!("titan-proxy-plugins-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("plugins")).unwrap();
        std::fs::write(dir.join("plugins").join("lobby.wasm"), wat::parse_str(PLUGIN).unwrap()).unwrap();
        let proxy = std::sync::Arc::new(Proxy::new(crate::config::Config::default(), dir.join("titan-proxy.toml")));
        proxy.plugins.start(&proxy);
        assert_eq!(proxy.plugins.names(), vec!["lobby".to_owned()]);
        assert_eq!(proxy.plugins.commands().iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), vec!["lobbyme"]);
        let mut said = Vec::new();
        assert!(proxy.plugins.command(&proxy, uuid::Uuid::nil(), "Amy", "lobbyme", false, &mut |t| said.push(t)), "the plugin's command is taken");
        assert!(!proxy.plugins.command(&proxy, uuid::Uuid::nil(), "Amy", "server lobby", false, &mut |t| said.push(t)), "others go on as before");
        let _ = std::fs::remove_dir_all(dir);
    }
}
