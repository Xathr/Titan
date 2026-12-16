//! WebAssembly plugins: `.wasm` files in the `plugins` folder, run in a
//! small sandboxed interpreter. A plugin can only reach the server through
//! the functions it imports from the `titan` module, and every call into it
//! has a budget of work, so a plugin that loops forever is stopped, not the
//! server. The calls and their meaning are described in `docs/PLUGINS.md`.
//!
//! What a plugin asks for (a message, a block change, a kick) is collected
//! while it runs and carried out once it has returned, so a plugin never
//! runs inside another plugin's call or in the middle of the server's work.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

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
}

/// What a plugin's host functions see while it runs.
#[derive(Default)]
struct Host {
    actions: Vec<Action>,
    /// The players online when the call began, by name.
    online: Vec<String>,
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
        let needed = text.len() as i32;
        if needed <= capacity {
            if let Some(memory) = c.get_export("memory").and_then(Extern::into_memory) {
                let _ = memory.write(&mut c, out.max(0) as usize, text.as_bytes());
            }
        }
        needed
    });
    linker
}

impl Plugin {
    fn load(engine: &Engine, linker: &Linker<Host>, path: &Path) -> Result<Self, String> {
        let bytes = std::fs::read(path).map_err(|e| format!("could not read it: {e}"))?;
        Self::from_bytes(engine, linker, &plugin_name(path), &bytes)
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
        Self { engine: Engine::new(&Config::default()), dir: None, loaded: Mutex::new(Vec::new()) }
    }

    /// Loads every `.wasm` file in `dir` (making the folder if it is not there).
    pub fn load(dir: &Path) -> Self {
        let mut config = Config::default();
        config.consume_fuel(true);
        let plugins = Self { engine: Engine::new(&config), dir: Some(dir.to_owned()), loaded: Mutex::new(Vec::new()) };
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
        *self.loaded.lock().unwrap_or_else(|e| e.into_inner()) = loaded;
    }

    /// Starts the plugins (their `on_load`), carrying out what they ask for.
    pub fn start(&self, shared: &Shared) {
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
        self.start(shared);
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
        if DEPTH.get() >= 4 {
            return false;
        }
        let online = shared.players.names();
        let mut cancelled = false;
        let mut actions = Vec::new();
        {
            let mut loaded = self.loaded.lock().unwrap_or_else(|e| e.into_inner());
            if loaded.is_empty() {
                return false;
            }
            for plugin in loaded.iter_mut() {
                cancelled |= plugin.call(export, texts, numbers, &online).is_some_and(|r| r != 0);
                let asked = std::mem::take(&mut plugin.store.data_mut().actions);
                for action in asked {
                    match action {
                        Action::Register { name, help, op_only } => {
                            if !plugin.commands.iter().any(|c| c.name == name) {
                                plugin.commands.push(PluginCommand { name, help, op_only, plugin: plugin.name.clone() });
                            }
                        }
                        other => actions.push((plugin.name.clone(), other)),
                    }
                }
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
            plugin.call("on_command", &[player, line], &[], &online);
            actions.extend(std::mem::take(&mut plugin.store.data_mut().actions).into_iter().map(|a| (plugin.name.clone(), a)));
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
            shared.players.broadcast(crate::players::frame(&SystemChat::styled(text)));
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
        Action::Register { .. } => {}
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

    #[test]
    fn a_plugin_that_loops_forever_is_stopped() {
        let mut plugin = loaded();
        let started = std::time::Instant::now();
        assert_eq!(plugin.call("on_second", &[], &[], &[]), None);
        assert!(started.elapsed().as_secs() < 5, "stopped by its budget");
    }
}
