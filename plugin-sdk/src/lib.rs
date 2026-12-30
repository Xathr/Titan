//! Write Titan plugins in plain Rust.
//!
//! Every server call is a safe function here, and every event is a macro that
//! exports it for you. A whole plugin:
//!
//! ```ignore
//! use titan_plugin::*;
//!
//! on_load!(|| {
//!     register_command("hello", "say hello", false);
//! });
//!
//! on_join!(|player| {
//!     tell(player, &format!("§6Welcome, {player}!"));
//! });
//!
//! on_command!(|player, line| {
//!     if line.starts_with("hello") {
//!         tell(player, "§aHello!");
//!     }
//! });
//!
//! // Events that can be stopped return true to stop them.
//! on_chat!(|_player, message| message.contains("griefing"));
//! ```
//!
//! Build with `cargo build --release --target wasm32-unknown-unknown` and copy
//! the `.wasm` file into the server's `plugins` folder. Only the events you
//! write are exported, so the server never calls a plugin for nothing.
//!
//! The same library writes plugins for Titan Proxy: see the [`proxy`] module
//! for the calls and events it has.
//!
//! See `docs/PLUGINS.md` in Titan for what each call and event does.

#![allow(clippy::missing_safety_doc)]

mod access;
mod sql;
mod sys;

pub use access::{has_permission, login_allow, login_deny, network_message, player_ip, register_command_with, set_permissions};
pub use sql::{SqlRows, SqlValue, sql_batch, sql_close, sql_open, sql_query};

#[doc(hidden)]
pub mod __private {
    pub use crate::access::give_completions;
    pub use crate::sql::read_answer;

    /// Text the server handed over, for as long as the event runs.
    ///
    /// # Safety
    /// `ptr` and `len` must be what the server passed to the event.
    pub unsafe fn text<'a>(ptr: *const u8, len: usize) -> &'a str {
        if len == 0 {
            return "";
        }
        unsafe { core::str::from_utf8(core::slice::from_raw_parts(ptr, len)).unwrap_or("") }
    }

    /// Bytes the server handed over, for as long as the event runs.
    ///
    /// # Safety
    /// `ptr` and `len` must be what the server passed to the event.
    pub unsafe fn bytes<'a>(ptr: *const u8, len: usize) -> &'a [u8] {
        if len == 0 {
            return &[];
        }
        unsafe { core::slice::from_raw_parts(ptr, len) }
    }
}

// --- Everything that happens, and everything there is -----------------------

/// Something that happened, as [`on_event!`] is given it.
pub struct Event<'a> {
    /// Its name, as it was listened for.
    pub name: &'a str,
    about: &'a str,
}

impl<'a> Event<'a> {
    #[doc(hidden)]
    pub fn new(name: &'a str, about: &'a str) -> Self {
        Self { name, about }
    }

    /// What is said about it under a name (`player`, `x`, `item`), or an empty text.
    pub fn get(&self, field: &str) -> String {
        self.about.lines().find_map(|l| l.strip_prefix(field)?.strip_prefix(' ')).map(unescape).unwrap_or_default()
    }

    /// The same as a number; 0 if it is none.
    pub fn number(&self, field: &str) -> f64 {
        self.get(field).parse().unwrap_or(0.0)
    }

    /// Whether it is "true".
    pub fn is(&self, field: &str) -> bool {
        self.get(field) == "true"
    }

    /// A block's place, from the fields `x`, `y` and `z`.
    pub fn block(&self) -> (i32, i32, i32) {
        (self.number("x").floor() as i32, self.number("y").floor() as i32, self.number("z").floor() as i32)
    }

    /// The names of all that is said about it.
    pub fn fields(&self) -> Vec<&'a str> {
        self.about.lines().filter_map(|l| l.split(' ').next()).collect()
    }
}

fn unescape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => match chars.next() {
                Some('n') => out.push('\n'),
                Some(other) => out.push(other),
                None => {}
            },
            c => out.push(c),
        }
    }
    out
}

/// Has the plugin told of something by name (in its [`on_event!`]). False if there is no such
/// thing; `ask("events", "", "")` lists them all.
pub fn listen(name: &str) -> bool {
    unsafe { sys::listen(name.as_ptr(), name.len()) != 0 }
}

/// Inside [`on_event!`], for what can come out otherwise: what it is to be instead (a number of
/// points, an item). It still happens: return false.
pub fn answer(text: &str) {
    unsafe { sys::answer(text.as_ptr(), text.len()) }
}

/// Asks something of the server, or has it do something, at once. See "Asking for anything" in
/// `docs/PLUGINS.md` for all there is. `None` where there is no answer.
pub fn ask(what: &str, a: &str, b: &str) -> Option<String> {
    let length = unsafe { sys::ask(what.as_ptr(), what.len(), a.as_ptr(), a.len(), b.as_ptr(), b.len()) };
    let length = usize::try_from(length).ok()?;
    let mut buffer = vec![0u8; length];
    unsafe { sys::take_answer(buffer.as_mut_ptr(), buffer.len()) };
    String::from_utf8(buffer).ok()
}

/// What came of a command run with [`command`].
pub struct Outcome {
    pub worked: bool,
    /// The number it gives (what `/execute store result` would keep).
    pub result: i32,
    /// What it said.
    pub said: String,
}

/// Runs a command as the server, at once, in a dimension (0 the overworld, 1 the nether, 2 the end).
pub fn command(dimension: u8, line: &str) -> Outcome {
    let told = ask("run", &dimension.to_string(), line.trim_start_matches('/')).unwrap_or_default();
    let (head, said) = told.split_once('\n').unwrap_or((&told, ""));
    let mut head = head.split(' ');
    Outcome { worked: head.next() == Some("1"), result: head.next().and_then(|n| n.parse().ok()).unwrap_or(0), said: said.to_owned() }
}

/// Anything in the world: a player, a creature, an item lying about.
#[derive(Debug, Clone, PartialEq)]
pub struct Being {
    pub id: i32,
    pub kind: String,
    /// 0 the overworld, 1 the nether, 2 the end.
    pub dimension: u8,
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub uuid: String,
    pub yaw: f32,
    pub pitch: f32,
}

impl Being {
    fn read(line: &str) -> Option<Self> {
        let w: Vec<&str> = line.split(' ').collect();
        let n = |i: usize| w.get(i)?.parse::<f64>().ok();
        Some(Self { id: w.first()?.parse().ok()?, kind: (*w.get(1)?).to_owned(), dimension: n(2)? as u8, x: n(3)?, y: n(4)?, z: n(5)?, uuid: (*w.get(6)?).to_owned(), yaw: n(7)? as f32, pitch: n(8)? as f32 })
    }

    /// Something of its data by path (`Health`, `Inventory[0]`), as `/data get entity` shows it.
    pub fn data(&self, path: &str) -> Option<String> {
        ask("look", &self.id.to_string(), path).filter(|t| !t.is_empty())
    }
}

/// One entity by its number, its UUID or, for a player, their name.
pub fn being(who: &str) -> Option<Being> {
    Being::read(&ask("being", who, "")?)
}

/// Everything a selector finds (`@e[type=cow,limit=3]`), in the overworld unless it says otherwise.
pub fn select(selector: &str) -> Vec<Being> {
    ask("select", selector, "").unwrap_or_default().lines().filter_map(Being::read).collect()
}

/// Something of a block's data by path, as `/data get block` shows it.
pub fn block_data(dimension: u8, x: i32, y: i32, z: i32, path: &str) -> Option<String> {
    ask("look_block", &format!("{dimension} {x} {y} {z}"), path).filter(|t| !t.is_empty())
}

/// What happens that has no macro of its own: only what [`listen`] was called for, by name.
/// Return true to stop it, where it can be stopped.
///
/// ```ignore
/// on_load!(|| { listen("fish"); });
/// on_event!(|event| event.name == "fish" && event.get("state") == "cast");
/// ```
#[macro_export]
macro_rules! on_event {
    ($handler:expr) => {
        #[unsafe(no_mangle)]
        pub extern "C" fn on_event(np: *const u8, nl: usize, ap: *const u8, al: usize) -> i32 {
            let handler: fn(&$crate::Event) -> bool = $handler;
            let event = $crate::Event::new(unsafe { $crate::__private::text(np, nl) }, unsafe { $crate::__private::text(ap, al) });
            i32::from(handler(&event))
        }
    };
}

// --- Memory the server writes text into -------------------------------------

/// The server asks for room here before handing text to an event.
#[unsafe(no_mangle)]
pub extern "C" fn titan_alloc(len: usize) -> *mut u8 {
    let mut buffer = Vec::<u8>::with_capacity(len.max(1));
    let ptr = buffer.as_mut_ptr();
    core::mem::forget(buffer);
    ptr
}

/// The server gives the room back once the event is over.
///
/// # Safety
/// Only for memory from `titan_alloc` with the same length.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn titan_free(ptr: *mut u8, len: usize) {
    unsafe { drop(Vec::from_raw_parts(ptr, 0, len.max(1))) }
}

/// Calls a server function that writes text into the plugin's memory, growing
/// the buffer once if the first try was too small. `None` when it returns -1.
fn read_out(first: usize, mut call: impl FnMut(*mut u8, usize) -> i32) -> Option<String> {
    let mut buffer = vec![0u8; first];
    let needed = call(buffer.as_mut_ptr(), buffer.len());
    if needed < 0 {
        return None;
    }
    let needed = needed as usize;
    if needed > buffer.len() {
        buffer = vec![0u8; needed];
        call(buffer.as_mut_ptr(), buffer.len());
    }
    buffer.truncate(needed);
    Some(String::from_utf8(buffer).unwrap_or_default())
}

// --- Talking ----------------------------------------------------------------

/// Writes a line to the console, as `[plugin] text`.
pub fn log(text: &str) {
    unsafe { sys::log(text.as_ptr(), text.len()) }
}

/// Sends a chat line to everyone (and the console).
pub fn broadcast(text: &str) {
    unsafe { sys::broadcast(text.as_ptr(), text.len()) }
}

/// Sends a chat line to one player (`Server` writes it to the console).
pub fn tell(player: &str, text: &str) {
    unsafe { sys::send_message(player.as_ptr(), player.len(), text.as_ptr(), text.len()) }
}

/// Shows text above a player's hotbar for a moment.
pub fn action_bar(player: &str, text: &str) {
    unsafe { sys::send_action_bar(player.as_ptr(), player.len(), text.as_ptr(), text.len()) }
}

/// Shows a big title, and a smaller line under it (may be empty). Times are in ticks.
pub fn show_title(player: &str, title: &str, subtitle: &str, fade_in: i32, stay: i32, fade_out: i32) {
    unsafe { sys::show_title(player.as_ptr(), player.len(), title.as_ptr(), title.len(), subtitle.as_ptr(), subtitle.len(), fade_in, stay, fade_out) }
}

/// Plays a sound to one player where they stand, for example `entity.experience_orb.pickup`.
pub fn play_sound(player: &str, sound: &str, volume: f32, pitch: f32) {
    unsafe { sys::play_sound(player.as_ptr(), player.len(), sound.as_ptr(), sound.len(), volume, pitch) }
}

/// Shows particles at a spot to the players near it, for example `heart`.
pub fn spawn_particle(name: &str, x: f64, y: f64, z: f64, count: i32) {
    unsafe { sys::spawn_particle(name.as_ptr(), name.len(), x, y, z, count) }
}

// --- Commands ---------------------------------------------------------------

/// Adds `/name` to the server. Call it from `on_load!`. Its uses arrive at `on_command!`.
pub fn register_command(name: &str, help: &str, op_only: bool) {
    unsafe { sys::register_command(name.as_ptr(), name.len(), help.as_ptr(), help.len(), i32::from(op_only)) }
}

/// Runs a command as the console would, for example `time set day`.
pub fn run_command(line: &str) {
    unsafe { sys::run_command(line.as_ptr(), line.len()) }
}

// --- Players ----------------------------------------------------------------

/// A player's game mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GameMode {
    Survival,
    Creative,
    Adventure,
    Spectator,
}

impl GameMode {
    fn from_id(id: i32) -> Option<GameMode> {
        Some(match id {
            0 => GameMode::Survival,
            1 => GameMode::Creative,
            2 => GameMode::Adventure,
            3 => GameMode::Spectator,
            _ => return None,
        })
    }
}

/// How many players are online.
pub fn player_count() -> usize {
    unsafe { sys::player_count() }.max(0) as usize
}

/// The names of the players online.
pub fn online_players() -> Vec<String> {
    read_out(512, |p, c| unsafe { sys::online_players(p, c) }).unwrap_or_default().lines().map(str::to_owned).collect()
}

/// Whether a player is an operator.
pub fn is_op(player: &str) -> bool {
    unsafe { sys::is_op(player.as_ptr(), player.len()) == 1 }
}

/// Sends a player off the server.
pub fn kick(player: &str, reason: &str) {
    unsafe { sys::kick(player.as_ptr(), player.len(), reason.as_ptr(), reason.len()) }
}

/// Where a player stands, if they are online.
pub fn position(player: &str) -> Option<(f64, f64, f64)> {
    let mut xyz = [0f64; 3];
    (unsafe { sys::get_player_position(player.as_ptr(), player.len(), xyz.as_mut_ptr()) } == 1).then_some((xyz[0], xyz[1], xyz[2]))
}

/// Where a player looks: yaw and pitch, in degrees.
pub fn rotation(player: &str) -> Option<(f32, f32)> {
    let mut look = [0f32; 2];
    (unsafe { sys::get_player_rotation(player.as_ptr(), player.len(), look.as_mut_ptr()) } == 1).then_some((look[0], look[1]))
}

/// `overworld`, `the_nether` or `the_end`.
pub fn dimension(player: &str) -> Option<String> {
    read_out(16, |p, c| unsafe { sys::get_player_dimension(player.as_ptr(), player.len(), p, c) })
}

/// The player's UUID, for example `069a79f4-44e9-4726-a5be-fca90e38aaf5`.
pub fn uuid(player: &str) -> Option<String> {
    read_out(40, |p, c| unsafe { sys::get_player_uuid(player.as_ptr(), player.len(), p, c) })
}

/// The player's game mode.
pub fn game_mode(player: &str) -> Option<GameMode> {
    GameMode::from_id(unsafe { sys::get_game_mode(player.as_ptr(), player.len()) })
}

/// Changes a player's game mode.
pub fn set_game_mode(player: &str, mode: GameMode) {
    unsafe { sys::set_game_mode(player.as_ptr(), player.len(), mode as i32) }
}

/// Health in points: 20 is full (ten hearts).
pub fn health(player: &str) -> Option<f32> {
    let health = unsafe { sys::get_player_health(player.as_ptr(), player.len()) };
    (health >= 0.0).then_some(health)
}

/// Food, 0 to 20.
pub fn food(player: &str) -> Option<i32> {
    let food = unsafe { sys::get_player_food(player.as_ptr(), player.len()) };
    (food >= 0).then_some(food)
}

/// Moves a player.
pub fn teleport(player: &str, x: f64, y: f64, z: f64) {
    unsafe { sys::teleport(player.as_ptr(), player.len(), x, y, z) }
}

/// Sends a player to `overworld`, `the_nether` or `the_end`, at a spot.
pub fn teleport_dimension(player: &str, dimension: &str, x: f64, y: f64, z: f64) -> bool {
    unsafe { sys::teleport_dimension(player.as_ptr(), player.len(), dimension.as_ptr(), dimension.len(), x, y, z) == 1 }
}

// --- Inventory --------------------------------------------------------------

/// One filled slot of a player's inventory. Slots: 0 to 8 the hotbar, 9 to 35
/// the rest, 36 to 39 feet, legs, chest and head, 40 the other hand.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Slot {
    pub slot: i32,
    pub item: String,
    pub count: i32,
}

/// Puts items in a player's inventory, for example `diamond`, 3.
pub fn give_item(player: &str, item: &str, count: i32) {
    unsafe { sys::give_item(player.as_ptr(), player.len(), item.as_ptr(), item.len(), count) }
}

/// What a player carries, filled slots only.
pub fn inventory(player: &str) -> Option<Vec<Slot>> {
    let text = read_out(1024, |p, c| unsafe { sys::get_inventory(player.as_ptr(), player.len(), p, c) })?;
    Some(
        text.lines()
            .filter_map(|line| {
                let mut parts = line.split(' ');
                Some(Slot { slot: parts.next()?.parse().ok()?, item: parts.next()?.to_owned(), count: parts.next()?.parse().ok()? })
            })
            .collect(),
    )
}

/// Puts items in a slot (numbered as in [`Slot`]); an empty item or a count of 0 empties it.
pub fn set_inventory_slot(player: &str, slot: i32, item: &str, count: i32) {
    unsafe { sys::set_inventory_slot(player.as_ptr(), player.len(), slot, item.as_ptr(), item.len(), count) }
}

// --- The world --------------------------------------------------------------

/// Changes a block: a block state as in `/setblock`, for example `oak_stairs[facing=east]`.
pub fn set_block(x: i32, y: i32, z: i32, block: &str) {
    unsafe { sys::set_block(x, y, z, block.as_ptr(), block.len()) }
}

/// The block there in full; `None` outside the world.
pub fn get_block(x: i32, y: i32, z: i32) -> Option<String> {
    read_out(128, |p, c| unsafe { sys::get_block(x, y, z, p, c) })
}

/// The time of day, as `/time query daytime` gives it.
pub fn world_time() -> i64 {
    unsafe { sys::world_time() }
}

/// A creature near a spot.
#[derive(Clone, Debug, PartialEq)]
pub struct Entity {
    pub id: i32,
    pub kind: String,
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

/// Makes a creature by the game's name (`zombie`, `villager`) and returns the
/// id it will have once the event returns.
pub fn spawn_entity(kind: &str, x: f64, y: f64, z: f64) -> Option<i32> {
    let id = unsafe { sys::spawn_entity(kind.as_ptr(), kind.len(), x, y, z) };
    (id >= 0).then_some(id)
}

/// Takes a creature away at once (no drops).
pub fn remove_entity(id: i32) {
    unsafe { sys::remove_entity(id) }
}

/// The creatures within `reach` blocks of a spot.
pub fn nearby_entities(x: f64, y: f64, z: f64, reach: f64) -> Vec<Entity> {
    let text = read_out(1024, |p, c| unsafe { sys::nearby_entities(x, y, z, reach, p, c) }).unwrap_or_default();
    text.lines()
        .filter_map(|line| {
            let mut parts = line.split(' ');
            Some(Entity {
                id: parts.next()?.parse().ok()?,
                kind: parts.next()?.to_owned(),
                x: parts.next()?.parse().ok()?,
                y: parts.next()?.parse().ok()?,
                z: parts.next()?.parse().ok()?,
            })
        })
        .collect()
}

// --- Boss bars and scores ---------------------------------------------------

/// A boss bar's colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BarColor {
    Pink,
    Blue,
    Red,
    Green,
    Yellow,
    Purple,
    White,
}

/// A boss bar's look: plain, or cut into notches.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BarStyle {
    Plain,
    Notched6,
    Notched10,
    Notched12,
    Notched20,
}

/// Shows (or changes) one of the plugin's boss bars to the players named.
pub fn bossbar_set(id: &str, title: &str, progress: f32, color: BarColor, style: BarStyle, players: &[&str]) {
    let players = players.join(",");
    unsafe { sys::bossbar_set(id.as_ptr(), id.len(), title.as_ptr(), title.len(), progress, color as i32, style as i32, players.as_ptr(), players.len()) }
}

/// Takes one of the plugin's boss bars away.
pub fn bossbar_remove(id: &str) {
    unsafe { sys::bossbar_remove(id.as_ptr(), id.len()) }
}

/// Sets a score; false if there is no such objective (make one with
/// `run_command("scoreboard objectives add coins dummy")`).
pub fn scoreboard_set(objective: &str, holder: &str, score: i32) -> bool {
    unsafe { sys::scoreboard_set(objective.as_ptr(), objective.len(), holder.as_ptr(), holder.len(), score) == 1 }
}

/// A score, if there is one.
pub fn scoreboard_get(objective: &str, holder: &str) -> Option<i32> {
    let score = unsafe { sys::scoreboard_get(objective.as_ptr(), objective.len(), holder.as_ptr(), holder.len()) };
    (score != i32::MIN).then_some(score)
}

// --- Storage, settings and time ---------------------------------------------

/// The plugin's own saved values, kept in `plugins/<name>.data` across restarts.
pub mod storage {
    use crate::sys;

    /// A value saved under a key.
    pub fn get(key: &str) -> Option<String> {
        crate::read_out(256, |p, c| unsafe { sys::storage_get(key.as_ptr(), key.len(), p, c) })
    }

    /// Saves a value under a key.
    pub fn set(key: &str, value: &str) {
        unsafe { sys::storage_set(key.as_ptr(), key.len(), value.as_ptr(), value.len()) }
    }

    /// Forgets a key.
    pub fn remove(key: &str) {
        unsafe { sys::storage_remove(key.as_ptr(), key.len()) }
    }
}

/// The plugin's settings file, `plugins/<name>.toml`, as text.
pub fn read_config() -> Option<String> {
    read_out(1024, |p, c| unsafe { sys::read_config(p, c) })
}

/// Writes the settings file only if there is none yet. Call it in `on_load!`.
pub fn write_default_config(text: &str) {
    unsafe { sys::write_default_config(text.as_ptr(), text.len()) }
}

/// Sets a timer: `on_timer!` gets `id` after `delay` ticks (20 a second), then
/// every `period` ticks if `period` is above 0.
pub fn schedule(id: i32, delay: i32, period: i32) {
    unsafe { sys::schedule(id, delay, period) }
}

/// Stops a timer.
pub fn cancel_timer(id: i32) {
    unsafe { sys::cancel_timer(id) }
}

/// The real time, in milliseconds since 1970.
pub fn now_millis() -> i64 {
    unsafe { sys::now_millis() }
}

/// A random number.
pub fn random() -> i64 {
    unsafe { sys::random() }
}

// --- The network ------------------------------------------------------------

/// Sockets and web requests. They work only for plugins the server's owner
/// named in `plugin_network` in `titan.toml`; what happens later arrives at
/// the network events (`on_socket_open!`, `on_socket_data!`, `on_http!`...).
pub mod net {
    use crate::sys;

    /// Why a network call failed.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Error {
        /// The server's owner has not let this plugin use the network.
        NotAllowed,
        /// It could not be done (a bad address, a port in use, too many handles).
        Failed,
    }

    fn handle(result: i32) -> Result<i32, Error> {
        match result {
            -2 => Err(Error::NotAllowed),
            h if h > 0 => Ok(h),
            _ => Err(Error::Failed),
        }
    }

    /// Starts a connection to `host:port`; `on_socket_open!` says when it is ready.
    pub fn tcp_connect(host: &str, port: u16) -> Result<i32, Error> {
        handle(unsafe { sys::tcp_connect(host.as_ptr(), host.len(), i32::from(port)) })
    }

    /// Listens for connections on a port; each arrives at `on_socket_accept!`.
    pub fn tcp_listen(port: u16) -> Result<i32, Error> {
        handle(unsafe { sys::tcp_listen(i32::from(port)) })
    }

    /// A UDP socket on a port (0 for any free one); datagrams arrive at `on_udp!`.
    pub fn udp_bind(port: u16) -> Result<i32, Error> {
        handle(unsafe { sys::udp_bind(i32::from(port)) })
    }

    /// Sends bytes on a connection (at most 64 KB at once).
    pub fn send(handle: i32, data: &[u8]) -> bool {
        unsafe { sys::socket_send(handle, data.as_ptr(), data.len()) == 1 }
    }

    /// Sends a datagram to `host:port`.
    pub fn udp_send(handle: i32, address: &str, data: &[u8]) -> bool {
        unsafe { sys::udp_send(handle, address.as_ptr(), address.len(), data.as_ptr(), data.len()) == 1 }
    }

    /// Closes a connection, listener or UDP socket.
    pub fn close(handle: i32) {
        unsafe { sys::socket_close(handle) }
    }

    /// Makes a web request; the answer arrives at `on_http!` with the id returned.
    /// `headers` is `Name: value` lines (may be empty).
    pub fn http_request(method: &str, url: &str, headers: &str, body: &[u8]) -> Result<i32, Error> {
        handle(unsafe { sys::http_request(method.as_ptr(), method.len(), url.as_ptr(), url.len(), headers.as_ptr(), headers.len(), body.as_ptr(), body.len()) })
    }
}

// --- Titan Proxy ------------------------------------------------------------

/// Calls only Titan Proxy has, for plugins in the proxy's `plugins` folder.
///
/// The proxy also has these of the calls above, which work as they do on the
/// server: `log`, `broadcast`, `tell`, `kick`, `register_command`,
/// `run_command` (a proxy console command), `player_count`,
/// `online_players` (everyone on the proxy), `is_op` (a proxy admin), `uuid`,
/// `player_ip`, `action_bar`, `show_title`, `play_sound`, the databases
/// (`sql_open` and so on), logins, permissions and `network_message`, the storage, `read_config` and `write_default_config`, `schedule`,
/// `cancel_timer`, `now_millis` and `random`. A plugin using any other call
/// is for the server only, and the proxy says so when it will not load it.
///
/// The proxy's events are `on_load!`, `on_join!`, `on_leave!`, `on_switch!`,
/// `on_command!`, `on_command_any!`, `on_tab_complete!`, `on_login!`, `on_sql!`,
/// `on_network_message!`, `on_plugin_message!`, `on_timer!`, `on_second!` and
/// `on_server_stop!`.
pub mod proxy {
    use crate::{read_out, sys};

    /// Sends a player to a server (or a group of them) by its name in the proxy's settings.
    pub fn send_to_server(player: &str, server: &str) {
        unsafe { sys::send_to_server(player.as_ptr(), player.len(), server.as_ptr(), server.len()) }
    }

    /// The server a player is on (empty while they move between servers); `None` if they are not online.
    pub fn server_of(player: &str) -> Option<String> {
        read_out(32, |p, c| unsafe { sys::get_player_server(player.as_ptr(), player.len(), p, c) })
    }

    /// The servers in the proxy's settings.
    pub fn servers() -> Vec<String> {
        read_out(256, |p, c| unsafe { sys::server_names(p, c) }).unwrap_or_default().lines().map(str::to_owned).collect()
    }

    /// How many players are on a server; `None` if it is not answering or not a server.
    pub fn players_on(server: &str) -> Option<usize> {
        let count = unsafe { sys::server_player_count(server.as_ptr(), server.len()) };
        (count >= 0).then_some(count as usize)
    }

    /// The names of the players on a server; `None` if it is not answering or not a server.
    pub fn names_on(server: &str) -> Option<Vec<String>> {
        read_out(256, |p, c| unsafe { sys::server_players(server.as_ptr(), server.len(), p, c) }).map(|all| all.lines().map(str::to_owned).collect())
    }

    /// Whether a player of that name is on the proxy.
    pub fn is_online(player: &str) -> bool {
        unsafe { sys::is_online(player.as_ptr(), player.len()) != 0 }
    }

    /// Sends everyone to a server (or a group of them).
    pub fn send_all_to(server: &str) {
        unsafe { sys::send_to_all(server.as_ptr(), server.len()) }
    }

    /// Sends a plugin message on a channel of the game's to the server a player is on. (For
    /// something between plugins of Titan's own, `network_message` is safer: it cannot be made up by a player.)
    pub fn plugin_message(player: &str, channel: &str, data: &[u8]) {
        unsafe { sys::plugin_message(player.as_ptr(), player.len(), channel.as_ptr(), channel.len(), data.as_ptr(), data.len()) }
    }
}

// --- Events -----------------------------------------------------------------

/// Defines an event with no arguments.
macro_rules! plain_event {
    ($($(#[$doc:meta])* $name:ident;)*) => {$(
        $(#[$doc])*
        #[macro_export]
        macro_rules! $name {
            ($handler:expr) => {
                #[unsafe(no_mangle)]
                pub extern "C" fn $name() {
                    let handler: fn() = $handler;
                    handler()
                }
            };
        }
    )*};
}

plain_event! {
    /// Once, when the plugin is loaded. Register commands here. `on_load!(|| { ... });`
    on_load;
    /// Once a second while players are online. `on_second!(|| { ... });`
    on_second;
    /// The server is stopping (players are still online). `on_server_stop!(|| { ... });`
    on_server_stop;
}

/// Defines an event whose arguments are a player and nothing else.
macro_rules! player_event {
    ($($(#[$doc:meta])* $name:ident;)*) => {$(
        $(#[$doc])*
        #[macro_export]
        macro_rules! $name {
            ($handler:expr) => {
                #[unsafe(no_mangle)]
                pub extern "C" fn $name(p: *const u8, l: usize) {
                    let handler: fn(&str) = $handler;
                    handler(unsafe { $crate::__private::text(p, l) })
                }
            };
        }
    )*};
}

player_event! {
    /// A player has joined. `on_join!(|player| { ... });`
    on_join;
    /// A player is leaving. `on_leave!(|player| { ... });`
    on_leave;
    /// A player has died. `on_death!(|player| { ... });`
    on_death;
    /// A player is coming back after dying. `on_respawn!(|player| { ... });`
    on_respawn;
}

/// Defines an event given two texts, which may be stopped (`stop`) or not.
macro_rules! two_text_event {
    ($($(#[$doc:meta])* $name:ident $($stop:ident)?;)*) => {$(
        two_text_event!(@one $(#[$doc])* $name $($stop)?);
    )*};
    (@one $(#[$doc:meta])* $name:ident stop) => {
        $(#[$doc])*
        #[macro_export]
        macro_rules! $name {
            ($handler:expr) => {
                #[unsafe(no_mangle)]
                pub extern "C" fn $name(ap: *const u8, al: usize, bp: *const u8, bl: usize) -> i32 {
                    let handler: fn(&str, &str) -> bool = $handler;
                    i32::from(handler(unsafe { $crate::__private::text(ap, al) }, unsafe { $crate::__private::text(bp, bl) }))
                }
            };
        }
    };
    (@one $(#[$doc:meta])* $name:ident) => {
        $(#[$doc])*
        #[macro_export]
        macro_rules! $name {
            ($handler:expr) => {
                #[unsafe(no_mangle)]
                pub extern "C" fn $name(ap: *const u8, al: usize, bp: *const u8, bl: usize) {
                    let handler: fn(&str, &str) = $handler;
                    handler(unsafe { $crate::__private::text(ap, al) }, unsafe { $crate::__private::text(bp, bl) })
                }
            };
        }
    };
}

two_text_event! {
    /// A chat message; return true to stop it. `on_chat!(|player, message| false);`
    on_chat stop;
    /// One of this plugin's commands was used. `line` is without the `/`; the
    /// player is `Server` in the console. `on_command!(|player, line| { ... });`
    on_command;
    /// Any command, before it runs; return true to stop it. `on_command_any!(|player, line| false);`
    on_command_any stop;
    /// One player hits another; return true to stop it. `on_attack!(|attacker, victim| false);`
    on_attack stop;
    /// A player killed a creature (`zombie`, `cow`). `on_kill!(|player, creature| { ... });`
    on_kill;
    /// A player right-clicks with an item, not at a block; return true to stop it.
    /// `on_item_use!(|player, item| false);`
    on_item_use stop;
    /// A player went to `overworld`, `the_nether` or `the_end`. `on_world_change!(|player, dimension| { ... });`
    on_world_change;
    /// A player completed an advancement, for example `story/mine_stone`.
    /// `on_advancement!(|player, advancement| { ... });`
    on_advancement;
}

/// Titan Proxy: a player is now on server `to`, having been on `from` (empty
/// when they have just joined). `on_switch!(|player, from, to| { ... });`
#[macro_export]
macro_rules! on_switch {
    ($handler:expr) => {
        #[unsafe(no_mangle)]
        pub extern "C" fn on_switch(pp: *const u8, pl: usize, fp: *const u8, fl: usize, tp: *const u8, tl: usize) {
            let handler: fn(&str, &str, &str) = $handler;
            handler(unsafe { $crate::__private::text(pp, pl) }, unsafe { $crate::__private::text(fp, fl) }, unsafe { $crate::__private::text(tp, tl) })
        }
    };
}

/// A player breaks a block; return true to keep it. `on_block_break!(|player, x, y, z| false);`
#[macro_export]
macro_rules! on_block_break {
    ($handler:expr) => {
        #[unsafe(no_mangle)]
        pub extern "C" fn on_block_break(p: *const u8, l: usize, x: i32, y: i32, z: i32) -> i32 {
            let handler: fn(&str, i32, i32, i32) -> bool = $handler;
            i32::from(handler(unsafe { $crate::__private::text(p, l) }, x, y, z))
        }
    };
}

/// A player places a block (`oak_planks`); return true to stop it.
/// `on_block_place!(|player, block, x, y, z| false);`
#[macro_export]
macro_rules! on_block_place {
    ($handler:expr) => {
        #[unsafe(no_mangle)]
        pub extern "C" fn on_block_place(p: *const u8, l: usize, bp: *const u8, bl: usize, x: i32, y: i32, z: i32) -> i32 {
            let handler: fn(&str, &str, i32, i32, i32) -> bool = $handler;
            i32::from(handler(unsafe { $crate::__private::text(p, l) }, unsafe { $crate::__private::text(bp, bl) }, x, y, z))
        }
    };
}

/// A player right-clicks a block; return true to stop it.
/// `on_interact!(|player, block, x, y, z| false);`
#[macro_export]
macro_rules! on_interact {
    ($handler:expr) => {
        #[unsafe(no_mangle)]
        pub extern "C" fn on_interact(p: *const u8, l: usize, bp: *const u8, bl: usize, x: i32, y: i32, z: i32) -> i32 {
            let handler: fn(&str, &str, i32, i32, i32) -> bool = $handler;
            i32::from(handler(unsafe { $crate::__private::text(p, l) }, unsafe { $crate::__private::text(bp, bl) }, x, y, z))
        }
    };
}

/// A player steps into another block. Keep it quick: it comes often.
/// `on_move!(|player, x, y, z| { ... });`
#[macro_export]
macro_rules! on_move {
    ($handler:expr) => {
        #[unsafe(no_mangle)]
        pub extern "C" fn on_move(p: *const u8, l: usize, x: i32, y: i32, z: i32) {
            let handler: fn(&str, i32, i32, i32) = $handler;
            handler(unsafe { $crate::__private::text(p, l) }, x, y, z)
        }
    };
}

/// A timer set with `schedule` has gone off. `on_timer!(|id| { ... });`
#[macro_export]
macro_rules! on_timer {
    ($handler:expr) => {
        #[unsafe(no_mangle)]
        pub extern "C" fn on_timer(id: i32) {
            let handler: fn(i32) = $handler;
            handler(id)
        }
    };
}

/// A player is about to be hurt; return true to spare them. `cause` is the
/// game's damage type (`fall`, `lava`); `amount` is in points, after armour.
/// `on_damage!(|player, cause, amount| false);`
#[macro_export]
macro_rules! on_damage {
    ($handler:expr) => {
        #[unsafe(no_mangle)]
        pub extern "C" fn on_damage(p: *const u8, l: usize, cp: *const u8, cl: usize, tenths: i32) -> i32 {
            let handler: fn(&str, &str, f32) -> bool = $handler;
            i32::from(handler(unsafe { $crate::__private::text(p, l) }, unsafe { $crate::__private::text(cp, cl) }, tenths as f32 / 10.0))
        }
    };
}

/// A player drops items (`count` is 1 for Q, the stack for Ctrl+Q); return
/// true to stop it. `on_drop!(|player, item, count| false);`
#[macro_export]
macro_rules! on_drop {
    ($handler:expr) => {
        #[unsafe(no_mangle)]
        pub extern "C" fn on_drop(p: *const u8, l: usize, ip: *const u8, il: usize, count: i32) -> i32 {
            let handler: fn(&str, &str, i32) -> bool = $handler;
            i32::from(handler(unsafe { $crate::__private::text(p, l) }, unsafe { $crate::__private::text(ip, il) }, count))
        }
    };
}

/// A connection made with `net::tcp_connect` is ready. `on_socket_open!(|handle| { ... });`
#[macro_export]
macro_rules! on_socket_open {
    ($handler:expr) => {
        #[unsafe(no_mangle)]
        pub extern "C" fn on_socket_open(handle: i32) {
            let handler: fn(i32) = $handler;
            handler(handle)
        }
    };
}

/// Bytes came in on a connection. `on_socket_data!(|handle, data| { ... });`
#[macro_export]
macro_rules! on_socket_data {
    ($handler:expr) => {
        #[unsafe(no_mangle)]
        pub extern "C" fn on_socket_data(dp: *const u8, dl: usize, handle: i32) {
            let handler: fn(i32, &[u8]) = $handler;
            handler(handle, unsafe { $crate::__private::bytes(dp, dl) })
        }
    };
}

/// A connection is closed; `reason` is empty when it simply ended.
/// `on_socket_close!(|handle, reason| { ... });`
#[macro_export]
macro_rules! on_socket_close {
    ($handler:expr) => {
        #[unsafe(no_mangle)]
        pub extern "C" fn on_socket_close(rp: *const u8, rl: usize, handle: i32) {
            let handler: fn(i32, &str) = $handler;
            handler(handle, unsafe { $crate::__private::text(rp, rl) })
        }
    };
}

/// Someone connected to a port the plugin listens on.
/// `on_socket_accept!(|listener, handle, peer| { ... });`
#[macro_export]
macro_rules! on_socket_accept {
    ($handler:expr) => {
        #[unsafe(no_mangle)]
        pub extern "C" fn on_socket_accept(pp: *const u8, pl: usize, listener: i32, handle: i32) {
            let handler: fn(i32, i32, &str) = $handler;
            handler(listener, handle, unsafe { $crate::__private::text(pp, pl) })
        }
    };
}

/// A datagram came to a UDP socket. `on_udp!(|handle, peer, data| { ... });`
#[macro_export]
macro_rules! on_udp {
    ($handler:expr) => {
        #[unsafe(no_mangle)]
        pub extern "C" fn on_udp(pp: *const u8, pl: usize, dp: *const u8, dl: usize, handle: i32) {
            let handler: fn(i32, &str, &[u8]) = $handler;
            handler(handle, unsafe { $crate::__private::text(pp, pl) }, unsafe { $crate::__private::bytes(dp, dl) })
        }
    };
}

/// A web request finished: `status` is the HTTP status, or 0 if it could not
/// be made (then `body` says why). `on_http!(|id, status, body| { ... });`
#[macro_export]
macro_rules! on_http {
    ($handler:expr) => {
        #[unsafe(no_mangle)]
        pub extern "C" fn on_http(bp: *const u8, bl: usize, id: i32, status: i32) {
            let handler: fn(i32, i32, &[u8]) = $handler;
            handler(id, status, unsafe { $crate::__private::bytes(bp, bl) })
        }
    };
}
