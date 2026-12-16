# Writing plugins for Titan

Titan runs **WebAssembly plugins**: `.wasm` files you drop into the
`plugins` folder next to `titan.toml`. A plugin can greet players, add
commands, filter chat, protect blocks, build things and more. You can write
one in any language that compiles to WebAssembly; this guide uses Rust, and
there is a complete example in [`plugin-example/`](../plugin-example).

Plugins run in a sandbox inside the server:

- A plugin can only do what the functions below allow. It cannot read or
  write files, open network connections or touch the server's memory.
- Every call into a plugin has a budget of work. A plugin that loops forever
  is stopped (a warning is printed) and the server carries on.
- A plugin that fails only fails its own call; the other plugins and the
  server are not affected.
- Plugins are interpreted, not compiled to machine code, so they add almost
  nothing to the server's memory and start instantly. Keep the work done in
  `on_second` and `on_chat` small.

## Installing a plugin

1. Put the `.wasm` file in the `plugins` folder (Titan makes the folder the
   first time it starts).
2. Restart the server, or type `reload` in the console.
3. The console says `Plugin <name> loaded`, and `plugins` lists what is loaded.

The plugin's name is its file name without `.wasm`. Set `plugins = false` in
`titan.toml` to turn plugins off.

## Your first plugin, in Rust

You need Rust (<https://rustup.rs>) and its WebAssembly target:

```bash
rustup target add wasm32-unknown-unknown
```

Make a library crate:

```bash
cargo new --lib my-plugin
```

In `my-plugin/Cargo.toml`, make it build a `.wasm` file, and keep it small:

```toml
[lib]
crate-type = ["cdylib"]

[profile.release]
opt-level = "s"
lto = true
panic = "abort"
strip = true
```

Then `src/lib.rs`:

```rust
#[link(wasm_import_module = "titan")]
unsafe extern "C" {
    fn send_message(player: *const u8, player_len: usize, text: *const u8, len: usize);
    fn register_command(name: *const u8, name_len: usize, help: *const u8, help_len: usize, op_only: i32);
}

fn tell(player: &str, text: &str) {
    unsafe { send_message(player.as_ptr(), player.len(), text.as_ptr(), text.len()) }
}

fn text(ptr: *const u8, len: usize) -> &'static str {
    unsafe { std::str::from_utf8(std::slice::from_raw_parts(ptr, len)).unwrap_or("") }
}

// The server copies text (player names, messages) into memory the plugin hands it.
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

#[unsafe(no_mangle)]
pub extern "C" fn on_load() {
    let (name, help) = ("hello", "say hello");
    unsafe { register_command(name.as_ptr(), name.len(), help.as_ptr(), help.len(), 0) }
}

#[unsafe(no_mangle)]
pub extern "C" fn on_join(player: *const u8, len: usize) {
    tell(text(player, len), "§6Welcome to the server!");
}

#[unsafe(no_mangle)]
pub extern "C" fn on_command(player: *const u8, player_len: usize, line: *const u8, len: usize) {
    if text(line, len).starts_with("hello") {
        tell(text(player, player_len), "§aHello!");
    }
}
```

Build it and install it:

```bash
cargo build --release --target wasm32-unknown-unknown
```

The plugin is `target/wasm32-unknown-unknown/release/my_plugin.wasm`; copy
it into the server's `plugins` folder.

The example in [`plugin-example/`](../plugin-example) uses every call below:
it greets players, adds `/hello` (for everyone) and `/spawnpillar` (for
operators), stops chat messages containing a word, and keeps the bottom of
the world from being broken.

## How the server and a plugin talk

Everything passed is either a 32-bit integer or **text**: UTF-8 bytes given
as a pointer into the plugin's memory and a length (two integers). Text the
plugin gives the server may be up to 64 KiB.

To give the plugin text (a player's name, a chat message), the server calls
the plugin's `titan_alloc(len)`, writes the bytes there, and calls the event
with the pointer and length. After the event returns it calls
`titan_free(ptr, len)` if the plugin has it. A plugin that has events taking
text must export `titan_alloc`, and its memory as `memory` (Rust and most
languages do that for you).

What a plugin asks for (a message, a block change, a kick) is done as soon as
its event returns, in the order asked.

### Events (functions the plugin may export)

Every event is optional. Events that return an `i32` can **cancel** what
happened by returning `1`; `0` lets it go ahead.

| Export | Arguments | Returns | When |
|---|---|---|---|
| `on_load` | | | Once, when the plugin is loaded. Register commands here. |
| `on_join` | player | | A player has joined. |
| `on_leave` | player | | A player is leaving. |
| `on_chat` | player, message | 1 to stop the message | A player sends a chat message. |
| `on_command` | player, line | | Someone used a command this plugin registered. `line` is the whole command without the `/`, for example `warp home`. The player is `Server` when it was typed in the console. |
| `on_block_break` | player, x, y, z | 1 to keep the block | A player breaks a block. |
| `on_block_place` | player, block, x, y, z | 1 to stop it | A player places a block. `block` is its name, for example `oak_planks`. |
| `on_second` | | | Once a second while players are online. |
| `titan_alloc` | len | pointer | Needed by any plugin with events that take text. |
| `titan_free` | pointer, len | | Optional: called when the server is done with text it handed over. |

"player", "message", "line" and "block" are each a pointer and a length.

### Server calls (imported from the module `titan`)

| Import | Arguments | Returns | What it does |
|---|---|---|---|
| `log` | text | | Writes a line to the console, as `[plugin] text`. |
| `broadcast` | text | | Sends a chat line to everyone (and the console). |
| `send_message` | player, text | | Sends a chat line to one player (`Server` writes it to the console). |
| `run_command` | line | | Runs a command as the console would, for example `time set day` or `give Steve diamond 3`. |
| `kick` | player, reason | | Sends a player off the server. |
| `set_block` | x, y, z, block | | Changes a block. `block` is a block state as in `/setblock`, for example `stone` or `oak_stairs[facing=east]`. |
| `register_command` | name, help, op_only | | Adds `/name` to the server, shown in `/help` and tab completion. With `op_only` 1, only operators may use it. Call it from `on_load`. |
| `player_count` | | count | How many players are online. |
| `online_players` | out pointer, capacity | length | Writes the names of the players online, one per line, into the plugin's memory if they fit in `capacity` bytes, and returns how many bytes they need (call again with more room if that is more than you gave). |

Chat text may use `§` colour codes, for example `§a` for green and `§c` for red.

## Other languages

Any language that can build a WebAssembly module with imports from `titan`
and exported functions works; the module must not need WASI. Some notes:

- **C / C++** (clang): `clang --target=wasm32 -nostdlib -Wl,--no-entry -Wl,--export-dynamic -O2 plugin.c -o plugin.wasm`.
  Declare imports with `__attribute__((import_module("titan"), import_name("log")))`.
- **Zig**: `zig build-lib plugin.zig -target wasm32-freestanding -dynamic -rdynamic -O ReleaseSmall`,
  with `extern "titan" fn log(ptr: [*]const u8, len: usize) void;`.
- **AssemblyScript**: declare imports with `@external("titan", "log")` and
  export the event functions; strings must be encoded to UTF-8 before being passed.
- **TinyGo**: `tinygo build -target=wasm-unknown -o plugin.wasm`, with `//go:wasmimport titan log`.

## Limits and tips

- Each event may do about twenty million WebAssembly instructions. That is
  plenty for ordinary work; an endless loop is stopped and logged.
- A plugin keeps its memory between events, so it can remember things
  (homes, warps, counters) for as long as the server runs. It cannot save to
  disk; keep what must last in your own code's data and rebuild it in
  `on_load`, or ask for a storage call.
- `reload` in the console loads the plugins again, from scratch.
- Players who were online before a `reload` see new commands in tab
  completion after they rejoin (the commands work at once either way).

## What about Bukkit, Spigot or Paper plugins?

Those are Java programs written against the Bukkit API: thousands of Java
classes describing worlds, entities, inventories and events exactly as the
Java server holds them. Running them would mean starting a Java virtual
machine inside Titan (hundreds of megabytes of memory where Titan uses a few)
and re-creating that whole API on top of Titan's own world. That is a second
server's worth of work and would give up what makes Titan light, so Titan
does not run them. WebAssembly plugins do the common jobs (commands, chat,
welcome messages, protection, building) in a few kilobytes, and any language
can make them.
