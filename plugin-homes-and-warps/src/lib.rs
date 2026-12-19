//! Homes and Warps, a plugin for Titan.
//!
//! Players keep their own homes (`/sethome`, `/home`, `/delhome`, `/homes`),
//! operators set warps everyone may use (`/setwarp`, `/delwarp`; `/warp`,
//! `/warps` for all), and `/back` returns a player to where they were before
//! their last trip, or to where they died. A trip starts after a short wait
//! that moving cancels (operators go at once).
//!
//! Build with `cargo build --release --target wasm32-unknown-unknown` and put
//! `target/wasm32-unknown-unknown/release/homes_and_warps.wasm` in the
//! server's `plugins` folder (renamed `homes-and-warps.wasm` if you like).
//! Everything is kept in the plugin's own storage, `plugins/<name>.data`.

use std::cell::RefCell;

// --- What the server offers ---------------------------------------------------

#[link(wasm_import_module = "titan")]
unsafe extern "C" {
    fn log(text: *const u8, len: usize);
    fn send_message(player: *const u8, player_len: usize, text: *const u8, len: usize);
    fn send_action_bar(player: *const u8, player_len: usize, text: *const u8, len: usize);
    fn register_command(name: *const u8, name_len: usize, help: *const u8, help_len: usize, op_only: i32);
    fn teleport(player: *const u8, player_len: usize, x: f64, y: f64, z: f64);
    fn get_player_position(player: *const u8, player_len: usize, out: *mut f64) -> i32;
    fn is_op(player: *const u8, player_len: usize) -> i32;
    fn storage_get(key: *const u8, key_len: usize, out: *mut u8, capacity: usize) -> i32;
    fn storage_set(key: *const u8, key_len: usize, value: *const u8, value_len: usize);
    fn storage_remove(key: *const u8, key_len: usize);
}

fn console(text: &str) {
    unsafe { log(text.as_ptr(), text.len()) }
}
fn tell(player: &str, text: &str) {
    unsafe { send_message(player.as_ptr(), player.len(), text.as_ptr(), text.len()) }
}
fn bar(player: &str, text: &str) {
    unsafe { send_action_bar(player.as_ptr(), player.len(), text.as_ptr(), text.len()) }
}
fn add_command(name: &str, help: &str, op_only: bool) {
    unsafe { register_command(name.as_ptr(), name.len(), help.as_ptr(), help.len(), i32::from(op_only)) }
}
fn position(player: &str) -> Option<Spot> {
    let mut xyz = [0f64; 3];
    (unsafe { get_player_position(player.as_ptr(), player.len(), xyz.as_mut_ptr()) } == 1).then_some(Spot { x: xyz[0], y: xyz[1], z: xyz[2] })
}
fn operator(player: &str) -> bool {
    unsafe { is_op(player.as_ptr(), player.len()) == 1 }
}
fn recall(key: &str) -> Option<String> {
    let mut buffer = vec![0u8; 256];
    let needed = unsafe { storage_get(key.as_ptr(), key.len(), buffer.as_mut_ptr(), buffer.len()) };
    if needed < 0 {
        return None;
    }
    if needed as usize > buffer.len() {
        buffer = vec![0u8; needed as usize];
        unsafe { storage_get(key.as_ptr(), key.len(), buffer.as_mut_ptr(), buffer.len()) };
    }
    buffer.truncate(needed as usize);
    String::from_utf8(buffer).ok()
}
fn remember(key: &str, value: &str) {
    unsafe { storage_set(key.as_ptr(), key.len(), value.as_ptr(), value.len()) }
}
fn forget(key: &str) {
    unsafe { storage_remove(key.as_ptr(), key.len()) }
}
fn text(ptr: *const u8, len: usize) -> &'static str {
    unsafe { std::str::from_utf8(std::slice::from_raw_parts(ptr, len)).unwrap_or("") }
}

// --- Memory the server writes text into ------------------------------------

#[unsafe(no_mangle)]
pub extern "C" fn titan_alloc(len: usize) -> *mut u8 {
    let mut buffer = Vec::<u8>::with_capacity(len.max(1));
    let ptr = buffer.as_mut_ptr();
    std::mem::forget(buffer);
    ptr
}

/// The server hands back a buffer it got from `titan_alloc`.
#[allow(clippy::not_unsafe_ptr_arg_deref)]
#[unsafe(no_mangle)]
pub extern "C" fn titan_free(ptr: *mut u8, len: usize) {
    unsafe { drop(Vec::from_raw_parts(ptr, 0, len.max(1))) }
}

// --- Settings -----------------------------------------------------------------

/// How many homes a player may keep unless an operator sets another number with `/homelimit`.
const DEFAULT_HOMES: usize = 3;
/// Seconds a trip waits, unless an operator sets another with `/tpdelay`.
const DEFAULT_DELAY: u32 = 3;
/// The longest a home or warp name may be.
const LONGEST_NAME: usize = 16;

fn home_limit() -> usize {
    recall("setting.homes").and_then(|v| v.parse().ok()).unwrap_or(DEFAULT_HOMES)
}
fn delay() -> u32 {
    recall("setting.delay").and_then(|v| v.parse().ok()).unwrap_or(DEFAULT_DELAY)
}

// --- Places -------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Debug)]
struct Spot {
    x: f64,
    y: f64,
    z: f64,
}

impl Spot {
    fn save(self) -> String {
        format!("{:.3} {:.3} {:.3}", self.x, self.y, self.z)
    }
    fn load(text: &str) -> Option<Self> {
        let v: Vec<f64> = text.split_whitespace().filter_map(|n| n.parse().ok()).collect();
        (v.len() == 3 && v.iter().all(|n| n.is_finite())).then(|| Spot { x: v[0], y: v[1], z: v[2] })
    }
    fn far_from(self, other: Spot) -> f64 {
        ((self.x - other.x).powi(2) + (self.y - other.y).powi(2) + (self.z - other.z).powi(2)).sqrt()
    }
    fn shown(self) -> String {
        format!("{} {} {}", self.x.floor(), self.y.floor(), self.z.floor())
    }
}

/// A name for a home or warp: letters, digits, `-` and `_`, kept in lower case.
fn clean_name(name: &str) -> Option<String> {
    let name = name.to_lowercase();
    (!name.is_empty() && name.len() <= LONGEST_NAME && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')).then_some(name)
}

/// Storage keeps one list of names for each player's homes, and one of warps.
fn list(key: &str) -> Vec<String> {
    recall(key).map(|v| v.split(',').filter(|n| !n.is_empty()).map(str::to_owned).collect()).unwrap_or_default()
}
fn set_list(key: &str, names: &[String]) {
    if names.is_empty() {
        forget(key);
    } else {
        remember(key, &names.join(","));
    }
}
fn player_key(player: &str) -> String {
    player.to_lowercase()
}
fn homes_key(player: &str) -> String {
    format!("homes.{}", player_key(player))
}
fn home_key(player: &str, name: &str) -> String {
    format!("home.{}.{name}", player_key(player))
}
fn warp_key(name: &str) -> String {
    format!("warp.{name}")
}
fn back_key(player: &str) -> String {
    format!("back.{}", player_key(player))
}

// --- Trips with a wait --------------------------------------------------------

/// A trip waiting to happen: who, where to, a word for where, where they stood
/// when they asked (moving a block off calls it off), and seconds left.
struct Trip {
    player: String,
    to: Spot,
    label: String,
    from: Spot,
    left: u32,
}

thread_local! {
    static TRIPS: RefCell<Vec<Trip>> = const { RefCell::new(Vec::new()) };
}

/// Sends a player somewhere: at once for operators (and with no wait set), otherwise after the wait.
fn travel(player: &str, to: Spot, label: &str) {
    let Some(from) = position(player) else {
        tell(player, "§cOnly players can travel.");
        return;
    };
    let wait = delay();
    TRIPS.with(|t| t.borrow_mut().retain(|trip| trip.player != player));
    if wait == 0 || operator(player) {
        arrive(player, from, to, label);
        return;
    }
    tell(player, &format!("§7Going to §e{label}§7 in §e{wait}§7 seconds. Don't move."));
    TRIPS.with(|t| t.borrow_mut().push(Trip { player: player.to_owned(), to, label: label.to_owned(), from, left: wait }));
}

fn arrive(player: &str, from: Spot, to: Spot, label: &str) {
    remember(&back_key(player), &from.save());
    unsafe { teleport(player.as_ptr(), player.len(), to.x, to.y, to.z) };
    bar(player, &format!("§aWelcome to {label}"));
}

#[unsafe(no_mangle)]
pub extern "C" fn on_second() {
    let due: Vec<Trip> = TRIPS.with(|t| {
        let mut trips = t.borrow_mut();
        let mut due = Vec::new();
        let mut kept = Vec::new();
        for mut trip in trips.drain(..) {
            match position(&trip.player) {
                // Gone, or moved away: called off.
                None => {}
                Some(now) if now.far_from(trip.from) > 1.0 => tell(&trip.player, "§cYou moved, so the trip is off."),
                Some(_) => {
                    trip.left = trip.left.saturating_sub(1);
                    if trip.left == 0 {
                        due.push(trip);
                    } else {
                        bar(&trip.player, &format!("§7Going to §e{}§7 in §e{}", trip.label, trip.left));
                        kept.push(trip);
                    }
                }
            }
        }
        *trips = kept;
        due
    });
    for trip in due {
        arrive(&trip.player, trip.from, trip.to, &trip.label);
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn on_leave(player: *const u8, len: usize) {
    let name = text(player, len);
    TRIPS.with(|t| t.borrow_mut().retain(|trip| trip.player != name));
}

/// Where a player died is where `/back` takes them.
#[unsafe(no_mangle)]
pub extern "C" fn on_death(player: *const u8, len: usize) {
    let name = text(player, len);
    TRIPS.with(|t| t.borrow_mut().retain(|trip| trip.player != name));
    if let Some(at) = position(name) {
        remember(&back_key(name), &at.save());
        tell(name, "§7Type §e/back§7 to return to where you died.");
    }
}

// --- Commands -----------------------------------------------------------------

#[unsafe(no_mangle)]
pub extern "C" fn on_load() {
    add_command("sethome", "remember where you stand as a home: /sethome [name]", false);
    add_command("home", "go to one of your homes: /home [name]", false);
    add_command("delhome", "forget one of your homes: /delhome <name>", false);
    add_command("homes", "list your homes", false);
    add_command("warp", "go to a warp: /warp <name>", false);
    add_command("warps", "list the warps", false);
    add_command("back", "return to where you were before your last trip, or where you died", false);
    add_command("setwarp", "make a warp where you stand: /setwarp <name>", true);
    add_command("delwarp", "remove a warp: /delwarp <name>", true);
    add_command("homelimit", "how many homes each player may keep: /homelimit <number>", true);
    add_command("tpdelay", "seconds players wait before a trip: /tpdelay <seconds>", true);
    console("Homes and Warps 1.0.0 ready");
}

#[unsafe(no_mangle)]
pub extern "C" fn on_command(player: *const u8, player_len: usize, line: *const u8, len: usize) {
    let (player, line) = (text(player, player_len), text(line, len));
    let mut words = line.split_whitespace();
    let command = words.next().unwrap_or("").to_lowercase();
    let arg = words.next();
    let console_ok = matches!(command.as_str(), "warps" | "delwarp" | "homelimit" | "tpdelay");
    if player == "Server" && !console_ok {
        tell(player, "That command is for players.");
        return;
    }
    match command.as_str() {
        "sethome" => set_home(player, arg.unwrap_or("home")),
        "home" => go_home(player, arg),
        "delhome" => match arg {
            Some(name) => delete_home(player, name),
            None => tell(player, "§cUsage: /delhome <name>"),
        },
        "homes" => list_homes(player),
        "setwarp" => match arg {
            Some(name) => set_warp(player, name),
            None => tell(player, "§cUsage: /setwarp <name>"),
        },
        "delwarp" => match arg {
            Some(name) => delete_warp(player, name),
            None => tell(player, "§cUsage: /delwarp <name>"),
        },
        "warp" => match arg {
            Some(name) => go_warp(player, name),
            None => list_warps(player),
        },
        "warps" => list_warps(player),
        "back" => match recall(&back_key(player)).as_deref().and_then(Spot::load) {
            Some(spot) => travel(player, spot, "where you were"),
            None => tell(player, "§cThere is nowhere to go back to yet."),
        },
        "homelimit" => match arg.and_then(|n| n.parse::<usize>().ok()).filter(|n| *n <= 100) {
            Some(n) => {
                remember("setting.homes", &n.to_string());
                tell(player, &format!("§aPlayers may now keep §e{n}§a homes."));
            }
            None => tell(player, &format!("§7Players may keep §e{}§7 homes. Change it with §e/homelimit <0-100>§7.", home_limit())),
        },
        "tpdelay" => match arg.and_then(|n| n.parse::<u32>().ok()).filter(|n| *n <= 60) {
            Some(n) => {
                remember("setting.delay", &n.to_string());
                tell(player, &format!("§aTrips now wait §e{n}§a seconds."));
            }
            None => tell(player, &format!("§7Trips wait §e{}§7 seconds. Change it with §e/tpdelay <0-60>§7.", delay())),
        },
        _ => {}
    }
}

fn set_home(player: &str, name: &str) {
    let Some(name) = clean_name(name) else {
        tell(player, &format!("§cA home's name is up to {LONGEST_NAME} letters, digits, - or _."));
        return;
    };
    let Some(at) = position(player) else { return };
    let mut homes = list(&homes_key(player));
    let limit = if operator(player) { usize::MAX } else { home_limit() };
    if !homes.contains(&name) {
        if homes.len() >= limit {
            tell(player, &format!("§cYou already have {} homes, the most allowed. Remove one with /delhome.", homes.len()));
            return;
        }
        homes.push(name.clone());
        set_list(&homes_key(player), &homes);
    }
    remember(&home_key(player, &name), &at.save());
    tell(player, &format!("§aHome §e{name}§a set at {}.", at.shown()));
}

fn go_home(player: &str, name: Option<&str>) {
    let homes = list(&homes_key(player));
    // With no name: the one called "home", or the only one there is.
    let name = match name.and_then(clean_name) {
        Some(name) => name,
        None if homes.iter().any(|h| h == "home") => "home".to_owned(),
        None if homes.len() == 1 => homes[0].clone(),
        None if homes.is_empty() => {
            tell(player, "§cYou have no homes yet. Stand somewhere and type §e/sethome§c.");
            return;
        }
        None => {
            tell(player, &format!("§7Which one? §e{}", homes.join("§7, §e")));
            return;
        }
    };
    match recall(&home_key(player, &name)).as_deref().and_then(Spot::load) {
        Some(spot) => travel(player, spot, &name),
        None => tell(player, &format!("§cYou have no home called §e{name}§c. Your homes: /homes")),
    }
}

fn delete_home(player: &str, name: &str) {
    let name = name.to_lowercase();
    let mut homes = list(&homes_key(player));
    if !homes.contains(&name) {
        tell(player, &format!("§cYou have no home called §e{name}§c."));
        return;
    }
    homes.retain(|h| *h != name);
    set_list(&homes_key(player), &homes);
    forget(&home_key(player, &name));
    tell(player, &format!("§aHome §e{name}§a removed."));
}

fn list_homes(player: &str) {
    let homes = list(&homes_key(player));
    let of = if operator(player) { String::new() } else { format!(" of {}", home_limit()) };
    if homes.is_empty() {
        tell(player, "§7You have no homes yet. Set one with §e/sethome [name]§7.");
    } else {
        tell(player, &format!("§7Your homes ({}{of}): §e{}", homes.len(), homes.join("§7, §e")));
    }
}

fn set_warp(player: &str, name: &str) {
    let Some(name) = clean_name(name) else {
        tell(player, &format!("§cA warp's name is up to {LONGEST_NAME} letters, digits, - or _."));
        return;
    };
    let Some(at) = position(player) else {
        tell(player, "§cStand where the warp should be.");
        return;
    };
    let mut warps = list("warps");
    if !warps.contains(&name) {
        warps.push(name.clone());
        warps.sort();
        set_list("warps", &warps);
    }
    remember(&warp_key(&name), &at.save());
    tell(player, &format!("§aWarp §e{name}§a set at {}.", at.shown()));
}

fn delete_warp(player: &str, name: &str) {
    let name = name.to_lowercase();
    let mut warps = list("warps");
    if !warps.contains(&name) {
        tell(player, &format!("§cThere is no warp called §e{name}§c."));
        return;
    }
    warps.retain(|w| *w != name);
    set_list("warps", &warps);
    forget(&warp_key(&name));
    tell(player, &format!("§aWarp §e{name}§a removed."));
}

fn go_warp(player: &str, name: &str) {
    let name = name.to_lowercase();
    match recall(&warp_key(&name)).as_deref().and_then(Spot::load) {
        Some(spot) => travel(player, spot, &name),
        None => tell(player, &format!("§cThere is no warp called §e{name}§c. See /warps")),
    }
}

fn list_warps(player: &str) {
    let warps = list("warps");
    if warps.is_empty() {
        tell(player, "§7There are no warps yet.");
    } else {
        tell(player, &format!("§7Warps: §e{}", warps.join("§7, §e")));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_places_are_read_back() {
        assert_eq!(clean_name("Base_1"), Some("base_1".to_owned()));
        assert_eq!(clean_name("no spaces"), None);
        assert_eq!(clean_name(""), None);
        assert_eq!(clean_name("a-very-long-name-indeed"), None);
        let spot = Spot { x: 10.5, y: 64.0, z: -3.25 };
        assert_eq!(Spot::load(&spot.save()), Some(spot));
        assert_eq!(Spot::load("1 2"), None);
        assert_eq!(Spot::load("1 NaN 3"), None);
        assert_eq!(spot.shown(), "10 64 -4");
    }
}
