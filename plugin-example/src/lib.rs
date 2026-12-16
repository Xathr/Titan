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
