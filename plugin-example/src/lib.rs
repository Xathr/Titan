//! An example Titan plugin. Build it with
//!
//! ```text
//! cargo build --release --target wasm32-unknown-unknown
//! ```
//!
//! and copy `target/wasm32-unknown-unknown/release/titan_plugin_example.wasm`
//! into the server's `plugins` folder. See `docs/PLUGINS.md` for every call.

// --- What the server offers (imported from the "titan" module) -------------

#[link(wasm_import_module = "titan")]
unsafe extern "C" {
    fn log(text: *const u8, len: usize);
    fn broadcast(text: *const u8, len: usize);
    fn send_message(player: *const u8, player_len: usize, text: *const u8, len: usize);
    fn run_command(line: *const u8, len: usize);
    fn kick(player: *const u8, player_len: usize, reason: *const u8, len: usize);
    fn set_block(x: i32, y: i32, z: i32, state: *const u8, len: usize);
    fn register_command(name: *const u8, name_len: usize, help: *const u8, help_len: usize, op_only: i32);
    fn player_count() -> i32;
    fn online_players(out: *mut u8, capacity: usize) -> i32;
    fn teleport(player: *const u8, player_len: usize, x: f64, y: f64, z: f64);
    fn get_player_position(player: *const u8, player_len: usize, out: *mut f64) -> i32;
    fn send_action_bar(player: *const u8, player_len: usize, text: *const u8, len: usize);
    fn is_op(player: *const u8, player_len: usize) -> i32;
    fn storage_get(key: *const u8, key_len: usize, out: *mut u8, capacity: usize) -> i32;
    fn storage_set(key: *const u8, key_len: usize, value: *const u8, value_len: usize);
    fn schedule(id: i32, delay: i32, period: i32);
}

// Small safe wrappers, so the rest of the plugin reads plainly.
fn say_to_console(text: &str) {
    unsafe { log(text.as_ptr(), text.len()) }
}
fn tell_everyone(text: &str) {
    unsafe { broadcast(text.as_ptr(), text.len()) }
}
fn tell(player: &str, text: &str) {
    unsafe { send_message(player.as_ptr(), player.len(), text.as_ptr(), text.len()) }
}
fn command(line: &str) {
    unsafe { run_command(line.as_ptr(), line.len()) }
}
fn place(x: i32, y: i32, z: i32, block: &str) {
    unsafe { set_block(x, y, z, block.as_ptr(), block.len()) }
}
fn add_command(name: &str, help: &str, op_only: bool) {
    unsafe { register_command(name.as_ptr(), name.len(), help.as_ptr(), help.len(), i32::from(op_only)) }
}
fn players() -> Vec<String> {
    let mut buffer = vec![0u8; 1024];
    let needed = unsafe { online_players(buffer.as_mut_ptr(), buffer.len()) } as usize;
    if needed > buffer.len() {
        buffer = vec![0u8; needed];
        unsafe { online_players(buffer.as_mut_ptr(), buffer.len()) };
    }
    buffer.truncate(needed);
    String::from_utf8(buffer).unwrap_or_default().lines().map(str::to_owned).collect()
}
fn position(player: &str) -> Option<(f64, f64, f64)> {
    let mut xyz = [0f64; 3];
    (unsafe { get_player_position(player.as_ptr(), player.len(), xyz.as_mut_ptr()) } == 1).then_some((xyz[0], xyz[1], xyz[2]))
}
fn action_bar(player: &str, text: &str) {
    unsafe { send_action_bar(player.as_ptr(), player.len(), text.as_ptr(), text.len()) }
}
fn operator(player: &str) -> bool {
    unsafe { is_op(player.as_ptr(), player.len()) == 1 }
}
fn remember(key: &str, value: &str) {
    unsafe { storage_set(key.as_ptr(), key.len(), value.as_ptr(), value.len()) }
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

#[allow(dead_code)]
fn send_away(player: &str, reason: &str) {
    unsafe { kick(player.as_ptr(), player.len(), reason.as_ptr(), reason.len()) }
}

/// Reads text the server handed over.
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

#[unsafe(no_mangle)]
pub extern "C" fn titan_free(ptr: *mut u8, len: usize) {
    unsafe { drop(Vec::from_raw_parts(ptr, 0, len.max(1))) }
}

// --- Events -----------------------------------------------------------------

#[unsafe(no_mangle)]
pub extern "C" fn on_load() {
    add_command("hello", "say hello, and see who is online", false);
    add_command("spawnpillar", "build a small pillar of gold at 0 64 0", true);
    add_command("sethome", "remember where you stand as your home", false);
    add_command("home", "go back to your home", false);
    // A tip for everyone every five minutes (20 ticks a second), the first after one.
    unsafe { schedule(TIP_TIMER, 20 * 60, 20 * 60 * 5) };
    say_to_console("example plugin ready");
}

#[unsafe(no_mangle)]
pub extern "C" fn on_join(player: *const u8, len: usize) {
    let name = text(player, len);
    tell(name, &format!("§6Welcome, {name}! §7Type /hello to try the example plugin."));
}

#[unsafe(no_mangle)]
pub extern "C" fn on_leave(player: *const u8, len: usize) {
    say_to_console(&format!("{} left; {} still online", text(player, len), unsafe { player_count() } - 1));
}

/// Returning 1 stops the message from being sent.
#[unsafe(no_mangle)]
pub extern "C" fn on_chat(player: *const u8, player_len: usize, message: *const u8, len: usize) -> i32 {
    if text(message, len).to_lowercase().contains("griefing") {
        tell(text(player, player_len), "§cLet's keep it friendly!");
        return 1;
    }
    0
}

/// Called for the commands this plugin added. `line` is the command without its `/`.
#[unsafe(no_mangle)]
pub extern "C" fn on_command(player: *const u8, player_len: usize, line: *const u8, len: usize) {
    let (name, line) = (text(player, player_len), text(line, len));
    match line.split_whitespace().next() {
        Some("hello") => tell(name, &format!("§aHello, {name}! Online now: {}", players().join(", "))),
        Some("spawnpillar") => {
            for y in 64..68 {
                place(0, y, 0, "gold_block");
            }
            tell_everyone(&format!("§e{name} built a golden pillar at the middle of the world"));
            command("say the pillar is up");
        }
        // Homes are kept in the plugin's storage, so they last across restarts.
        Some("sethome") => match position(name) {
            Some((x, y, z)) => {
                remember(&format!("home.{name}"), &format!("{x} {y} {z}"));
                action_bar(name, "§aHome set");
            }
            None => tell(name, "§cOnly players have a home"),
        },
        Some("home") => {
            let home = recall(&format!("home.{name}")).and_then(|t| {
                let v: Vec<f64> = t.split(' ').filter_map(|n| n.parse().ok()).collect();
                (v.len() == 3).then(|| (v[0], v[1], v[2]))
            });
            match home {
                Some((x, y, z)) => {
                    unsafe { teleport(name.as_ptr(), name.len(), x, y, z) };
                    action_bar(name, "§aWelcome home");
                }
                None => tell(name, "§cYou have no home yet: /sethome"),
            }
        }
        _ => {}
    }
}

/// Returning 1 keeps the block from being broken.
#[unsafe(no_mangle)]
pub extern "C" fn on_block_break(player: *const u8, len: usize, x: i32, y: i32, z: i32) -> i32 {
    if y <= -60 {
        tell(text(player, len), &format!("§cThe ground at {x} {y} {z} is protected"));
        return 1;
    }
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn on_death(player: *const u8, len: usize) {
    tell(text(player, len), "§7You died. Type /home after respawning to go back home.");
}

/// Any command, before it runs. Only operators may use /kill here.
#[unsafe(no_mangle)]
pub extern "C" fn on_command_any(player: *const u8, player_len: usize, line: *const u8, len: usize) -> i32 {
    let name = text(player, player_len);
    if text(line, len).starts_with("kill") && name != "Server" && !operator(name) {
        tell(name, "§cOnly operators may use /kill on this server");
        return 1;
    }
    0
}

const TIP_TIMER: i32 = 1;

#[unsafe(no_mangle)]
pub extern "C" fn on_timer(id: i32) {
    if id == TIP_TIMER {
        tell_everyone("§7Tip: /sethome remembers a spot, and /home takes you back to it.");
    }
}
