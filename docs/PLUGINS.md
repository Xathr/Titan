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

Add Titan's plugin library, which turns every server call into a plain Rust
function and every event into a macro:

```toml
[dependencies]
titan-plugin = { git = "https://github.com/Xathr/Titan" }
```

Then `src/lib.rs`:

```rust
use titan_plugin::*;

on_load!(|| {
    register_command("hello", "say hello", false);
});

on_join!(|player| {
    tell(player, "§6Welcome to the server!");
});

on_command!(|player, line| {
    if line.starts_with("hello") {
        tell(player, "§aHello!");
    }
});

// Events that can be stopped return true to stop them.
on_chat!(|player, message| {
    let rude = message.contains("griefing");
    if rude {
        tell(player, "§cLet's keep it friendly!");
    }
    rude
});
```

Each event is written once, with the macro of the same name as the event in
the tables below (`on_join!`, `on_block_break!`, `on_http!`...); only the
events you write are exported, so the server never calls the plugin for
nothing. The library's calls take and give plain Rust values:
`position(player)` gives `Option<(f64, f64, f64)>`, `inventory(player)` a list
of slots, `storage::get(key)` an `Option<String>`, `net::tcp_connect(host,
port)` a `Result` with the handle, and so on; `on_damage!` hands the amount
in points (an `f32`), not tenths. Run `cargo doc --open` in your plugin to
read them all. The rest of this guide describes the calls underneath, which
is what you need for other languages or to do without the library.

Build it and install it:

```bash
cargo build --release --target wasm32-unknown-unknown
```

The plugin is `target/wasm32-unknown-unknown/release/my_plugin.wasm`; copy
it into the server's `plugins` folder.

The example in [`plugin-example/`](../plugin-example) is built with the
library: it greets players, adds `/hello`, `/sethome` and `/home` (homes are
kept in its storage, so they last across restarts) and `/spawnpillar` (for
operators), stops chat messages containing a word, lets only operators use
`/kill`, and keeps the bottom of the world from being broken.

## How the server and a plugin talk

Everything passed is either a 32-bit integer or **text**: UTF-8 bytes given
as a pointer into the plugin's memory and a length (two integers). Text the
plugin gives the server may be up to 64 KiB. Numbers are `i32` unless the
tables say `f64` or `i64`.

When the server hands back text through an "out pointer, capacity" pair, it
writes the text there only if it fits and always returns the length it
needs, so call again with more room if the length is larger than what you gave.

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
| `on_interact` | player, block, x, y, z | 1 to stop it | A player right-clicks a block (a door, chest, lever, button...). |
| `on_command_any` | player, line | 1 to stop it | Any command, built in or not, before it runs. `line` is without the `/`; the player is `Server` in the console. |
| `on_move` | player, x, y, z | | A player steps into another block (the block their feet are in). Only plugins that have it are called, but keep it quick: it comes often. |
| `on_death` | player | | A player has died. |
| `on_respawn` | player | | A player is coming back after dying. |
| `on_second` | | | Once a second while players are online. |
| `on_server_stop` | | | The server is stopping (players are still online). |
| `on_timer` | id | | A timer set with `schedule` has gone off. |
| `on_damage` | player, cause, amount | 1 to spare them | A player is about to be hurt. `cause` is the game's damage type (`fall`, `lava`, `mob_attack`, `cactus`, `ender_pearl`...); `amount` is in tenths of a point (35 is 3.5, a heart and three quarters), after armour. |
| `on_attack` | attacker, victim | 1 to stop it | One player hits another. |
| `on_kill` | player, creature | | A player killed a creature, by the game's name for it (`zombie`, `cow`). |
| `on_item_use` | player, item | 1 to stop it | A player right-clicks with an item, not at a block (eating, throwing, drawing a bow). |
| `on_drop` | player, item, count | 1 to stop it | A player drops items with Q (`count` is 1) or Ctrl+Q (the stack). |
| `on_world_change` | player, dimension | | A player went to `overworld`, `the_nether` or `the_end`. |
| `on_advancement` | player, advancement | | A player completed an advancement, for example `story/mine_stone`. |
| `on_socket_open` | handle | | A connection made with `tcp_connect` is ready. (Network events: see below.) |
| `on_socket_data` | data, handle | | Bytes came in on a connection. `data` is any bytes, not always text. |
| `on_socket_close` | reason, handle | | A connection is closed: the other side went, or it could not be made (`reason` says why; empty when it simply ended). |
| `on_socket_accept` | peer, listener, handle | | Someone connected to a port the plugin listens on. `peer` is their address, `handle` the new connection. |
| `on_udp` | peer, data, handle | | A datagram came to a UDP socket. |
| `on_http` | body, id, status | | A web request finished. `status` is the HTTP status, or 0 if it could not be made (then `body` says why). |
| `on_login` | player, uuid, ip, login id | | Somebody is logging in, and waits for `login_allow` or `login_deny`. See [who may join](#who-may-join). |
| `on_sql` | answer, id | | What came of a query or batch. See [databases](#databases). |
| `on_tab_complete` | player, line | | A player is typing one of this plugin's commands: call `answer` with what the last word may be, one a line. `line` is without the `/` and ends where they are (with a space when a new word begins); words that do not go on from what is typed are left out. |
| `on_plugin_message` | player, channel, data | on the proxy, 1 to keep it from the game | A plugin message: on the server from the player's game, on the proxy from the server they are on. |
| `on_network_message` | from, channel, data | | Something from the plugins [on the proxy or a server](#between-the-proxy-and-its-servers). |
| `titan_alloc` | len | pointer | Needed by any plugin with events that take text. |
| `titan_free` | pointer, len | | Optional: called when the server is done with text it handed over. |

"player", "message", "line" and "block" are each a pointer and a length.

### Everything else that happens

The events above are the common ones. Everything else goes through one export, and only for what
the plugin says it wants:

- `listen(name) -> i32` (import): asks to be told of something, usually from `on_load`. 1, or 0
  if there is no such thing.
- `on_event(name, about) -> i32` (export): something listened for has happened. `about` is a
  field a line, `field value`; a line break inside a value is written `\n` and a backslash `\\`.
  Return 1 to stop it.
- `answer(text)` (import): called inside `on_event`, says what it is to be instead (where the
  table has a star), and return 0.

With the library:

```rust
on_load!(|| {
    listen("fish");
    listen("experience");
});

on_event!(|event| match event.name {
    // Nobody fishes in the rain.
    "fish" => event.get("state") == "cast" && ask("weather", "", "").as_deref() == Some("1"),
    // Twice the experience.
    "experience" => {
        answer(&(event.number("amount") * 2.0).to_string());
        false
    }
    _ => false,
});
```

A player is given by name, any other entity by its number (see `being` below), a block's place
as `x`, `y`, `z` with its `dimension` (0 the overworld, 1 the nether, 2 the end), an item as the
game's own text (`{id: "minecraft:stone", count: 1}`) and `-` stands for nothing.

| Name | Fields | Can be stopped | When |
|---|---|---|---|
| `fish` | player state entity item | yes | A line is `cast`, a fish `caught`, a creature `hooked`, the hook in the `ground`, or it comes back `in`. |
| `item_damage` | player slot amount item | yes * | An item wears by so much. |
| `item_break` | player slot item |  | An item has broken. |
| `experience` | player amount | yes * | A player gets experience points. |
| `level` | player from to |  | Their level changed. |
| `fly` | player on | yes | A player starts or stops flying. |
| `glide` | player on | yes | A player spreads elytra. |
| `portal` | player from to cause | yes | A player is about to go through a portal. |
| `shear` | player entity item | yes | A player shears something. |
| `leash` | player entity | yes | A lead is tied to something. |
| `unleash` | player entity | yes | A lead is taken off. |
| `swing` | player | yes | A player swings their arm. |
| `jump` | player |  | A player jumps. |
| `edit_book` | player slot item | yes | A player writes in a book, or signs it. |
| `lectern_take` | player x y z | yes | A player takes the book off a lectern. |
| `harvest` | player x y z item | yes | Berries are picked off a bush or a cave vine. `item` is what comes of it. |
| `name_creature` | player entity name | yes * | A player uses a name tag. Answer with another name. |
| `riptide` | player item | yes | A riptide trident takes a player along. |
| `elytra_boost` | player item | yes | A gliding player uses a firework rocket. |
| `mend` | player slot item amount | yes * | Mending uses experience to repair something. |
| `swim` | player on | yes | A player starts or stops swimming. |
| `beacon_set` | player x y z primary secondary | yes | A player chooses a beacon's powers. |
| `furnace_extract` | player x y z item count experience | yes * | A player takes what a furnace made. Answer with how much experience they get. |
| `set_spawn` | player dimension x y z why | yes | Where a player comes back to changes. `why` is bed, respawn_anchor or command. |
| `lectern_put` | player x y z item | yes | A player lays a book on a lectern. |
| `lectern_page` | player x y z from to | yes * | A player turns the page of a book on a lectern. |
| `recipe_learn` | player recipe | yes | A player learns a recipe. |
| `statistic` | player statistic from to |  | A statistic went up (this comes often). |
| `armor_change` | player slot from to |  | What a player wears changed. |
| `shoot_bow` | player force bow | yes | A player lets an arrow go. |
| `creative_slot` | player slot item | yes | A player in creative puts an item in a slot. |
| `client_settings` | player language view_distance |  | A player's game says how it is set. |
| `heal` | entity amount reason | yes * | A player gets health back. |
| `burn` | entity seconds |  | A player was set alight. |
| `effect` | entity effect level ticks | yes | An effect is given. |
| `potion_splash` | dimension potion_entity x y z item entities | yes | A splash potion breaks, on these entities. |
| `potion_linger` | dimension potion_entity x y z item | yes | A lingering potion breaks. |
| `tame` | entity player | yes | A creature is tamed (a horse has been by the time you hear). |
| `breed` | child mother father player |  | A creature was born to two others. |
| `love` | entity player |  | A creature was fed and looks for a mate. |
| `mount` | entity vehicle | yes | A player gets on something. |
| `dismount` | entity vehicle | yes | A player gets off. |
| `explosion_prime` | dimension kind x y z power | yes * | Something is about to go off (the power can be changed). |
| `lightning` | dimension x y z harmless | yes | Lightning is about to strike. |
| `item_spawn` | entity item | taken away | An item lies in the world. |
| `item_despawn` | entity item |  | An item lay too long and is gone. |
| `transform` | entity into why | lightning only | A creature becomes another kind. |
| `target` | entity player | yes | A creature goes after a player. Stopped, it leaves them alone from then on. |
| `slime_split` | dimension entity kind x y z count |  | A slime, magma cube or sulfur cube splits into smaller ones. |
| `barter` | entity item |  | A piglin throws something out for its gold. |
| `wool_regrow` | entity |  | A shorn sheep has its wool back. |
| `creeper_lit` | entity |  | Somebody lights a creeper. |
| `entity_teleport` | entity from_x from_y from_z x y z |  | An enderman or a shulker teleports. |
| `firework_burst` | dimension entity x y z item |  | A firework rocket goes off. |
| `vehicle_move` | entity from_x from_y from_z x y z |  | A boat or minecart moved, told once a tick. |
| `vehicle_create` | entity | taken away | A boat or minecart is in the world. |
| `vehicle_destroy` | entity player | yes | A boat or minecart is about to be broken. |
| `sponge` | dimension x y z count | yes | A sponge soaks up so many blocks of water. |
| `tree_grow` | dimension x y z sapling | yes | A sapling grows. |
| `block_change` | dimension x y z from to |  | Any block changed (this comes very often). |
| `dispense` | dimension x y z item | yes * | A dispenser or dropper is about to work. |
| `furnace_burn` | dimension x y z ticks fuel |  | A furnace has taken fuel. |
| `smelt` | dimension x y z source result |  | A furnace has finished an item. |
| `brew` | dimension x y z ingredient | yes | A brewing stand is about to finish. |
| `brew_fuel` | dimension x y z item power | yes * | A brewing stand uses up blaze powder. |
| `campfire_cook` | dimension x y z source result | yes * | Something on a campfire is done. |
| `compost` | dimension x y z item rises | yes * | Something goes into a composter. Answer 1 for it to fill up further, 0 for not. |
| `cauldron` | dimension x y z to why player | yes | A player fills, empties or washes something in a cauldron. |
| `tnt_prime` | dimension x y z why | yes | TNT is lit. `why` is player, redstone, fire, explosion or projectile. |
| `crafter` | dimension x y z item | yes * | A crafter makes something. |
| `hopper_pickup` | dimension x y z entity item | yes | A hopper takes in an item lying on it. |
| `fertilize` | player x y z | yes | A player uses bone meal. |
| `note` | dimension x y z instrument note | yes * | A note block is about to play. |
| `bell` | dimension x y z face player | yes | A bell is rung. |
| `hopper_move` | dimension from_x from_y from_z to_x to_y to_z item | yes | A hopper is about to move an item. |
| `commands_shown` | player commands | yes * | A player's game is told which commands there are; answer the names to keep, with spaces between. |
| `client_loaded` | player |  | A player's game has drawn the world, and they are in it. |
| `input` | player keys |  | The keys a player holds change: 1 forward, 2 back, 4 left, 8 right, 16 jump, 32 sneak and 64 sprint, added together. |
| `pick_block` | player x y z with_data | yes | A middle click on a block. |
| `pick_entity` | player entity with_data | yes | A middle click on a creature or thing. |
| `trade_select` | player entity offer | yes | One of a villager's offers is chosen. |
| `recipe_click` | player recipe all | yes | A recipe is chosen in the recipe book. |
| `spectate` | player entity | yes | A spectator looks through something's eyes. |
| `spectate_end` | player entity | yes | They go back to their own. |
| `wool_dye` | player entity color | yes | A sheep is dyed. |
| `cloud_touch` | dimension cloud entities | yes * | A lingering potion's cloud works on those in it; answer the entity numbers it is to work on. |
| `frost_walk` | dimension entity x y z block | yes | Water freezes under somebody's enchanted boots. |
| `window_open` | player window x y z | yes | A chest, workstation, mount or merchant is looked into (`x y z` are `-` where it is no block). |
| `window_close` | player window |  | A window is shut, or their own `inventory`. |
| `window_click` | player window x y z slot click button cursor | yes | A click in any window but a plugin's own; `click` is left, right, shift_left, shift_right, number, swap_offhand, middle, drop, drop_all, double, outside_left or outside_right. |
| `window_drag` | player window x y z how slots cursor | yes | Something is dragged across several slots. |
| `result_prepare` | player window item cost | yes * | A grid, anvil or other workstation is about to make `item`; answer another item (or `cost item`), or cancel for nothing. |
| `craft` | player item |  | A player crafted something. |
| `enchant` | player x y z level cost item | yes | A player enchants an item at a table. |
| `trade` | player entity item |  | A player traded. |
| `portal_create` | dimension x y z why | yes | A portal is lit. |
| `spawn_change` | x y z |  | The world's spawn was moved. |
| `world_save` |  |  | The world was saved. |
| `raid` | dimension x y z state wave |  | A raid is at its `start`, a `wave`, `won` or `lost`. |
| `tab_complete` | player line | yes * | A player presses Tab (the answer is what to offer, one a line). |
| `time_skip` | ticks | yes | The night is slept through. |
| `game_rule` | rule value | yes * | A game rule is set. |
| `difficulty` | to |  | The difficulty changed. |
| `border_size` | from to ticks | yes | The world border gets another size. |
| `border_center` | x z | yes | The world border moves. |
| `whitelist` | on |  | The whitelist is turned on or off. |
| `remote_command` | command | yes * | A command comes in over RCON. |
| `tick` |  |  | Every tick. Keep it quick. |
| `respawned` | player |  | A player is back after dying, where they are to be. |
| `totem` | player slot item | yes | A totem is about to save a player. |
| `shield_disable` | player ticks | yes * | A player's shield is knocked aside for so long. |
| `open_sign` | player x y z front | yes | A player is about to write on a sign. |
| `unknown_command` | player line | yes * | There is no such command (the answer is what to say). |
| `egg_land` | player entity x y z chicks | yes * | A thrown egg breaks and hatches so many. |
| `experience_bottle` | dimension entity x y z amount | yes * | A bottle breaks and gives so much experience. |
| `creeper_power` | entity | yes | Lightning is about to charge a creeper. |
| `block_experience` | player x y z amount | yes * | A block a player broke gives experience. |
| `moisture` | dimension x y z to | yes | Farmland gets wetter or drier. |
| `held_slot` | player from to |  | A player picks another slot of the hotbar. |
| `sneak` | player on |  | A player starts or stops sneaking. |
| `sprint` | player on |  | The same of sprinting. |
| `game_mode` | player mode |  | A player's game mode changes. |
| `consume` | player off_hand item | yes | A player is about to eat or drink. |
| `food` | player level | yes | How fed a player is changes. |
| `console` | command | yes | A command is typed in the console. |
| `ping` | ip port online max protocol |  | Somebody looks at the server in their list. |
| `weather` | thunder on | yes | Rain (or thunder) starts or stops. |
| `spawn` | entity reason |  | A creature came into the world. |
| `swap_hands` | player | yes | A player swaps what is in their hands. |
| `kick` | player reason | yes | A player is about to be kicked. |
| `bed_enter` | player x y z | yes | A player gets into bed. |
| `bed_leave` | player x y z |  | A player gets up. |
| `projectile_launch` | entity |  | Something was thrown or shot. |
| `projectile_hit` | dimension entity kind x y z by victim block_x block_y block_z | yes | It hit something. |
| `leaves_decay` | dimension x y z | yes | Leaves are about to fall away. |
| `block_grow` | dimension x y z block from_x from_y from_z | yes | A plant grows. |
| `block_spread` | dimension x y z block from_x from_y from_z | yes | Grass, fire, vines and the like spread. |
| `block_fade` | dimension x y z block from_x from_y from_z | yes | A block goes, as ice melting does. |
| `block_form` | dimension x y z block | yes | Ice, snow or stone forms. |
| `chunks_load` | chunks |  | Chunks came into memory. |
| `chunks_unload` | chunks |  | Chunks were let go. |
| `piston_extend` | dimension x y z face blocks | yes | A piston pushes these blocks. |
| `piston_retract` | dimension x y z face blocks | yes | A piston pulls these blocks. |
| `fluid_flow` | dimension from_x from_y from_z x y z | yes | Water or lava flows. |
| `entity_change_block` | dimension entity kind entity_x entity_y entity_z by x y z block | yes | A creature changes a block. |
| `sign` | player x y z front lines | yes | A player writes a sign. |
| `pickup` | player entity item count x y z arrow | yes | A player picks something up. |
| `trample` | player x y z | yes | A player tramples farmland. |
| `entity_touch` | player entity kind x y z attack off_hand | yes | A player uses or hits an entity. |
| `bucket` | player what x y z face item off_hand | yes | A player fills or empties a bucket. |
| `explosion` | dimension kind x y z power blocks | yes | An explosion is about to break these blocks. |
| `ignite` | dimension cause x y z from_x from_y from_z player | yes | Fire is about to start. |
| `block_hit` | player x y z | yes | A player starts to break a block. |

### Asking for anything

`ask(what, a, b) -> i32` (import) puts a question to the server, or has it do something, **at
once** (not when the event returns). It gives the length of the answer, or -1 if there is none;
`take_answer(out, capacity) -> i32` then writes it. The library has `ask("height", "0 100 200",
"")`, which gives an `Option<String>`, and friendlier calls for the most used: `command`,
`being`, `select`, `being.data(path)` and `block_data`.

`who` is a player's name, a UUID or an entity's number; `place` is `dimension x y z`.

| What | a | b | Answer |
|---|---|---|---|
| `run` | dimension | command | Runs any command as the server: `1 value` or `0 value`, then what it said, a line each. |
| `being` | who | | `id kind dimension x y z uuid yaw pitch` |
| `select` | selector | | The same, a line for each entity found. |
| `look` | who | path | Its data as `/data get entity` has it (`Health`, `Inventory[0].id`). |
| `look_block` | place | path | A block's data in the same way. |
| `slots` | who or place | | What is in it: `slot item` a line. |
| `put` | who or place | slot item | Puts an item in a slot; `slot ` and nothing empties it. |
| `give` | player | item | Gives an item; answers how many there was no room for. |
| `shove` | player | x y z | Pushes them, in blocks a tick. |
| `vital` | player | what number | Sets `health`, `food`, `saturation`, `exhaustion`, `absorption` or `air`. |
| `hold` | player | 0 to 8 | Has them hold a slot of the hotbar. |
| `pace` | player | `walk` or `fly`, number | How fast they go (1 is usual). |
| `open` | player | x y z kind title | Shows the window of a kind of block. An anvil, crafting table or other workstation needs no block there, and can have a title of your own. |
| `gone` | who | | Takes an entity away. |
| `explode` | dimension x y z power | fire breaks | An explosion (1 or 0 for fire and for breaking blocks). |
| `ray` | dimension x y z dx dy dz reach | | The first block on the way, the side met and the spot: `x y z side px py pz`. |
| `drops` | place | tool | What a block would drop, an item a line. |
| `powered` | place | | 1 if it has redstone power. |
| `light` | place | | `sky block` |
| `biome` | place | | Its biome. |
| `height` | dimension x z | height map | How high the land is. |
| `statistic` | player | name, or name number | Reads or sets one (`minecraft.mined:minecraft.stone`). |
| `recipes` | | | The names of all recipes. |
| `item_text` | item | | An item as `/give` has it (`stone[custom_name="Hi"]`), written out in full. |
| `show_block` | player | x y z, a bar, block | Shows one player another block than is there. |
| `list_name` | player | name | What the list of players calls them. |
| `hide`, `unhide` | player | other | Whether one player sees another. |
| `rule` | game rule | | How a game rule is set. |
| `weather` | | | 0 clear, 1 rain, 2 thunder. |
| `day_time`, `seed`, `spawn`, `difficulty`, `tps`, `mspt` | | | What they say. |
| `events` | | | Everything there is to `listen` for, with its fields. |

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
| `register_command_with` | name, help, node, aliases | | The same for those with a [permission](#permissions) (empty: for everybody), with other names it goes by, one a line. |
| `player_ip` | player, out pointer, capacity | length, or -1 | The address a player joined from. |
| `player_count` | | count | How many players are online. |
| `teleport` | player, x, y, z (`f64`) | | Moves a player. |
| `set_game_mode` | player, mode | | 0 survival, 1 creative, 2 adventure, 3 spectator. |
| `give_item` | player, item, count | | Puts items in a player's inventory, for example `diamond`, 3. |
| `send_action_bar` | player, text | | Shows text above a player's hotbar for a moment. |
| `get_player_position` | player, out pointer | 1 if online | Writes the player's x, y and z as three little-endian `f64`s (24 bytes) at the pointer. |
| `get_block` | x, y, z, out pointer, capacity | length, or -1 | Writes the block there in full, for example `oak_stairs[facing=east,half=bottom,shape=straight,waterlogged=false]`, if it fits; -1 outside the world. |
| `is_op` | player | 1 or 0 | Whether the player is an operator. |
| `world_time` | | ticks (`i64`) | The time of day, as `/time query daytime` gives it. |
| `storage_get` | key, out pointer, capacity | length, or -1 | Reads a value this plugin saved; -1 if there is none. Written into the plugin's memory if it fits. |
| `storage_set` | key, value | | Saves a value under a key. Kept in `plugins/<name>.data`, so it lasts across restarts and reloads. |
| `storage_remove` | key | | Forgets a key. |
| `schedule` | id, delay, period | | Sets a timer: `on_timer(id)` is called after `delay` ticks (20 a second), then every `period` ticks if `period` is above 0. Setting the same id again replaces the timer. |
| `cancel_timer` | id | | Stops a timer. |
| `online_players` | out pointer, capacity | length | Writes the names of the players online, one per line, into the plugin's memory if they fit in `capacity` bytes, and returns how many bytes they need (call again with more room if that is more than you gave). |

| `get_player_dimension` | player, out pointer, capacity | length, or -1 | Writes `overworld`, `the_nether` or `the_end`. |
| `get_player_uuid` | player, out pointer, capacity | length, or -1 | Writes the player's UUID, for example `069a79f4-44e9-4726-a5be-fca90e38aaf5`. |
| `get_player_rotation` | player, out pointer | 1 if online | Writes the yaw and pitch as two little-endian `f32`s (8 bytes). |
| `get_game_mode` | player | mode, or -1 | 0 survival, 1 creative, 2 adventure, 3 spectator. |
| `get_player_health` | player | health (`f32`), or -1 | In points: 20 is full (ten hearts). |
| `get_player_food` | player | food, or -1 | 0 to 20. |
| `play_sound` | player, sound, volume (`f32`), pitch (`f32`) | | Plays a sound to one player where they stand, for example `entity.experience_orb.pickup`, 1.0, 1.0. |
| `show_title` | player, title, subtitle, fade in, stay, fade out | | Shows a big title (and a smaller line under it; may be empty) on a player's screen. The times are in ticks, for example 10, 70, 20. |
| `spawn_particle` | name, x, y, z (`f64`), count | | Shows particles at a spot to the players near it, for example `heart`. |
| `now_millis` | | milliseconds (`i64`) | The real time, in milliseconds since 1970. |
| `random` | | number (`i64`) | A random number. |
| `read_config` | out pointer, capacity | length, or -1 | The plugin's own settings file, `plugins/<name>.toml`, as text, for the plugin to read as it likes; -1 if there is none. |
| `write_default_config` | text | | Writes the settings file, but only if there is none yet, so the server owner's changes are kept. Call it in `on_load`. |
| `spawn_entity` | name, x, y, z (`f64`) | id, or -1 | Makes a creature by the game's name (`zombie`, `villager`); returns the entity id it will have (it appears once the event returns). |
| `remove_entity` | id | | Takes a creature away at once (no drops). |
| `nearby_entities` | x, y, z, reach (`f64`), out pointer, capacity | length | The creatures within `reach` blocks, one a line: `id kind x y z`. |
| `get_inventory` | player, out pointer, capacity | length, or -1 | What a player carries, one slot a line: `slot item count`. Slots: 0 to 8 the hotbar, 9 to 35 the rest, 36 to 39 feet, legs, chest and head, 40 the other hand. |
| `set_inventory_slot` | player, slot, item, count | | Puts items in a slot (numbered as above); an empty item name or a count of 0 empties it. |
| `bossbar_set` | id, title, progress (`f32`), colour, style, players | | Shows (or changes) a bar of the plugin's own: `progress` 0 to 1; colour 0 pink, 1 blue, 2 red, 3 green, 4 yellow, 5 purple, 6 white; style 0 plain, 1 to 4 cut into 6, 10, 12 or 20; `players` the names who see it, split by commas or spaces. |
| `bossbar_remove` | id | | Takes the plugin's bar away. |
| `teleport_dimension` | player, dimension, x, y, z (`f64`) | 1, or 0 | Sends a player to `overworld`, `the_nether` or `the_end`, at a spot. |
| `scoreboard_set` | objective, holder, score | 1, or 0 | Sets a score (0 if there is no such objective: make one with `run_command("scoreboard objectives add coins dummy")`). The holder is a player's name or any other. |
| `scoreboard_get` | objective, holder | score | A score, or the smallest `i32` (-2147483648) if there is none. |

Chat text, titles and messages may use `§` colour codes, for example `§a` for green and `§c` for red, and `§#rrggbb` for any colour.
Words can also have a box and a click: `§<What the box says§>words§<§>` shows the box when the
pointer rests on the words, and `§[url:https://example.com§]words§[§]` opens a page when they are
clicked (`run:/list` runs a command as the player, `suggest:/msg ` puts one in their chat box and
`copy:text` copies). Take `§` out of anything a player wrote before you put it in such a line.

### The network

A plugin may connect to other programs, listen for connections, use UDP and
make web requests: to talk to a Discord bot, a website, a database proxy or
another server. Because a plugin with the network can send anything it sees
anywhere, **it is off unless the server's owner allows it**, by name, in
`titan.toml`:

```toml
plugin_network = ["discord-bridge"]   # or ["*"] for every plugin
```

Every network call returns -2 to a plugin that is not allowed, and the console
says once how to allow it.

None of it waits: a call returns at once with a handle (a number above 0) or
-1 if it failed, and what happens later arrives as events on the next tick
(`on_socket_open`, `on_socket_data`, `on_socket_close`, `on_socket_accept`,
`on_udp`, `on_http`, above). A slow or silent peer never holds the server up.

| Import | Arguments | Returns | What it does |
|---|---|---|---|
| `tcp_connect` | host, port | handle, or -1 | Starts a connection to `host:port` (a name or an address). Sends made before it is open wait for it; `on_socket_open` says when it is, `on_socket_close` if it could not be made. |
| `tcp_listen` | port | handle, or -1 | Listens for connections on a port (on every address). Each arrives with `on_socket_accept`. |
| `socket_send` | handle, data | 1, or 0 | Sends bytes on a connection (at most 64 KB at once). 0 if it is closed, not this plugin's, or too far behind. |
| `socket_close` | handle | | Closes a connection, listener or UDP socket. |
| `udp_bind` | port | handle, or -1 | A UDP socket on a port (0 for any free one). Datagrams arrive with `on_udp`. |
| `udp_send` | handle, address, data | 1, or 0 | Sends a datagram to `host:port`. |
| `http_request` | method, url, headers, body | id, or -1 | Makes a web request (`http://` or `https://`). `headers` is `Name: value` lines (may be empty). The answer comes with `on_http` (the body cut at 1 MB). |

Each plugin may have 32 handles open at once (connections, listeners, UDP
sockets and requests waiting for an answer). Everything a plugin has open is
closed when plugins are reloaded or the server stops.

A web request from Rust, for example to post to a Discord webhook:

```rust
#[link(wasm_import_module = "titan")]
unsafe extern "C" {
    fn http_request(method: *const u8, method_len: usize, url: *const u8, url_len: usize,
                    headers: *const u8, headers_len: usize, body: *const u8, body_len: usize) -> i32;
}

fn post(url: &str, json: &str) -> i32 {
    let (method, headers) = ("POST", "Content-Type: application/json");
    unsafe { http_request(method.as_ptr(), method.len(), url.as_ptr(), url.len(),
                          headers.as_ptr(), headers.len(), json.as_ptr(), json.len()) }
}

#[unsafe(no_mangle)]
pub extern "C" fn on_http(body: *const u8, len: usize, id: i32, status: i32) {
    // status 204 is Discord's "done"; anything else, `body` says what went wrong.
}
```

### Databases

A plugin may keep its data in a database: SQLite (a file, for a single machine), MySQL, MariaDB
or PostgreSQL. As with the network it is **off unless the owner allows it**, by name, in
`titan.toml` (or `titan-proxy.toml`):

```toml
plugin_sql = ["punishments", "permissions"]   # or ["*"] for every plugin
```

Queries run on threads of their own, never on the server's tick. A call returns at once with a
number, and what came of it arrives at `on_sql` with the same number, whether or not anyone is
online.

| Import | Arguments | Returns | What it does |
|---|---|---|---|
| `sql_open` | url | handle, -1 or -2 | Opens a database: `sqlite:bans.db`, `sqlite::memory:`, `mysql://user:password@host:3306/name` (MariaDB too) or `postgres://user:password@host:5432/name`. It connects when first used. |
| `sql_query` | handle, sql, values | id, -1 or -2 | Runs one statement, with a value for each `?` in it. |
| `sql_batch` | handle, statements | id, -1 or -2 | Runs several as one transaction: all of them are done, or none. |
| `sql_close` | handle | | Closes it. What was asked already is still done. |

-1 is a failure (the console says why a database could not be opened) and -2 means the owner has
not allowed it.

With the library:

```rust
use std::cell::Cell;
use titan_plugin::*;

thread_local!(static DB: Cell<i32> = const { Cell::new(0) });

on_load!(|| match sql_open("mysql://titan:secret@127.0.0.1/network") {
    Ok(db) => {
        DB.set(db);
        let _ = sql_query(db, "CREATE TABLE IF NOT EXISTS bans (uuid CHAR(36) PRIMARY KEY, reason TEXT, until_ms BIGINT)", &[]);
    }
    Err(why) => log(&format!("no database: {why:?}")),
});

on_sql!(|id, result| match result {
    Ok(rows) => log(&format!("query {id}: {} rows, {} changed", rows.len(), rows.affected)),
    Err(why) => log(&format!("query {id} failed: {why}")),
});
```

- **Always hand values over** with `&params![uuid, 5, reason]` and a `?` for each; never put them
  in the text yourself, or what a player typed could be read as SQL. `?` is used for PostgreSQL
  too (write `??` for a question mark of its own). A value is nothing (`SqlValue::Null` or
  `None`), a whole number, a number with a fraction, text or bytes.
- A row's values are read by column: `rows.get(0, "reason")`, or all at once with `rows.rows()`.
  `rows.last_insert_id` is for SQLite, MySQL and MariaDB; with PostgreSQL ask for it with
  `INSERT ... RETURNING id`. A batch gives the rows of its last statement.
- Each database has up to four connections (SQLite one), made when needed and let go after a
  minute without work, so **queries sent one after another may finish in another order**. What must
  happen in order belongs in one `sql_batch`, or in the `on_sql` of what comes before it.
- A query has 30 seconds and a connection 10. When the database goes away, queries fail at once
  with the reason and Titan connects again by itself. A query is never tried a second time for
  you, as it may have been done already.
- An answer may be up to 4 MB: use `LIMIT`. A plugin may have 8 databases open and 4,096 queries
  waiting on each.
- Connections to MySQL and PostgreSQL are encrypted where the database offers it. `?sslmode=require`
  after the address insists on it, `verify-full` also checks the certificate, and `disable` turns it off.
- SQLite files are kept in the `plugins` folder, or the one named by `plugin_sql_folder`. They end
  in `.db`, `.sqlite` or `.sqlite3`. Give the proxy and a server on the same machine the same
  folder and they can share one. Across machines use MySQL, MariaDB or PostgreSQL.
- The database's password is in your plugin's settings file: keep that file to yourself.

For other languages, numbers are little-endian. A value is one byte for its kind, then what it
holds: 0 nothing, 1 an `i64`, 2 an `f64`, 3 text and 4 bytes, both with a `u32` length first.
The values for `sql_query` are a `u32` count and then each value (or nothing at all for none);
`sql_batch` takes a `u32` count, then each statement's text (with its `u32` length) and its
values. `on_sql(data, id)` is given byte 0 and what went wrong, or byte 1, the rows changed
(`u64`), the last new number (`i64`), the columns (`u32` count, then names with their lengths),
how many rows there are (`u32`) and their values, row by row.

### Who may join

`on_join` is called once a player is in. `on_login!(|login_id, name, uuid, ip| ...)` is called
before, and **holds the door**: the player waits until every plugin that has the event has
answered with `login_allow(login_id)` or `login_deny(login_id, reason)`. The answer can come
later, such as when a database has answered. One refusal is enough. The reason may have `§`
colours and several lines.

```rust
on_login!(|login_id, _name, uuid, _ip| {
    match sql_query(DB.get(), "SELECT reason FROM bans WHERE uuid = ? AND until_ms > ?", &params![uuid, now_millis()]) {
        Ok(query) => WAITING.with_borrow_mut(|w| { w.insert(query, login_id); }),
        // No database: decide by what you kept from last time.
        Err(_) => login_allow(login_id),
    }
});

on_sql!(|id, result| {
    let Some(login_id) = WAITING.with_borrow_mut(|w| w.remove(&id)) else { return };
    match result.as_ref().ok().and_then(|rows| rows.get(0, "reason")).and_then(SqlValue::text) {
        Some(reason) => login_deny(login_id, &format!("§cYou are banned.\n§7{reason}")),
        None => login_allow(login_id),
    }
});
```

(`WAITING` is a `thread_local!` with a `RefCell<HashMap<i32, i32>>`.) A plugin that has not
answered after `plugin_login_timeout` seconds (5) turns the player away with a request to try
again, or lets them in with `plugin_login_timeout_lets_in = true`.

A ban for the whole network belongs on the proxy: a server's kick only moves the player to
another server while `fallback_on_kick` is on.

### Permissions

A permissions plugin works out what each player has (their ranks and what those inherit) and
hands over the outcome with `set_permissions(uuid, nodes)`: all of it each time, with `-` before
a node they may not have. Call it from `on_login`, so that it is there from their first moment,
and again whenever it changes: their game is told at once which commands they have.

```rust
set_permissions(uuid, &["minecraft.command.gamemode", "chat.*", "-chat.colour"]);
```

- `has_permission(player, node)` tells any plugin what was said: `Some(true)`, `Some(false)`, or
  `None` where nobody has said.
- The node itself counts first, then the closest `*` above it (`chat.*`), then `*` alone. If two
  plugins speak of the same player, one that denies has its way.
- Built-in commands are `minecraft.command.<name>`, under the command's main name:
  `minecraft.command.teleport` is for `/tp` as well. What is said of one counts for operators
  too; where nothing is said it is as before (operators, and `public_commands` for everybody).
- On the proxy its own commands are `titanproxy.command.` with `server`, `hub`, `glist`, `find`,
  `alert` or `send`.
- `register_command_with(name, help, node, aliases)` adds a command for those with a node (`""` for
  everybody). Where nobody has set the node, operators may use it, or the proxy's admins.
  `on_command` is given the command's own name, whichever alias was typed.
- It is all forgotten when the player leaves or plugins are reloaded, so after a reload set it
  again in `on_load` for `online_players()`.

### Between the proxy and its servers

`network_message(target, channel, data)` reaches the plugins at the other end, which hear it with
`on_network_message!(|from, channel, data| ...)`: for a mute or a new rank that should count
everywhere at once. On the proxy the target is a server's name, or `*` for all of them; on a
server it is `proxy`.

It travels on the connection of a player on that server, so it returns `false` when nobody is there
(who joins later is looked up in the database anyway). It is signed with the
`forwarding_secret`, which has to be the same on both, and a player's game can neither send nor
see it. At most 30,000 bytes.

## Plugins for Titan Proxy

Titan Proxy runs plugins too, written the same way with the same
`titan-plugin` library, and built the same way. Put the `.wasm` file in the
`plugins` folder beside `titan-proxy.toml` and restart the proxy, or type
`plugins reload` in its console (`plugins` on its own lists what is loaded
and the commands they add).

A plugin on the proxy sees the whole network: everyone on the proxy, and
which server each player is on. Many calls are the same as the server's, and
a plugin that only uses those runs on either:

| Call | On the proxy |
|---|---|
| `log`, `broadcast`, `tell` | The console, everyone on the network, one player. |
| `kick` | Off the network altogether. |
| `register_command`, `on_command!` | A command anyone on the network can use, on any server, shown in the game's suggestions. |
| `run_command` | A proxy console command, like `send Amy survival` or `alert hello`. |
| `player_count`, `online_players`, `uuid` | Everyone on the proxy. |
| `is_op` | Whether the player is one of the proxy's admins. |
| storage, `read_config`, `write_default_config` | As on the server, in `plugins/<name>.data` and `plugins/<name>.toml`. |
| `schedule`, `cancel_timer` | Timers in ticks, twenty a second, as on the server. They run whether or not anyone is online. |
| `now_millis`, `random` | As on the server. |
| `sql_open` and the other [database](#databases) calls, `on_sql!` | As on the server, allowed with `plugin_sql` in `titan-proxy.toml`. |
| `on_login!`, `login_allow`, `login_deny` | Before the player reaches any server. See [who may join](#who-may-join). |
| `set_permissions`, `has_permission`, `register_command_with` | For the proxy's own commands and its plugins'. See [permissions](#permissions). |
| `network_message`, `on_network_message!` | To and from [the plugins on the servers](#between-the-proxy-and-its-servers). |
| `player_ip` | The address a player joined from. |
| `action_bar`, `show_title` | As on the server, in every version of the game. |
| `play_sound` | As on the server, by the sound's full name. Heard in 26.4.1, and in older versions the proxy translates (`multiversion`). |
| `on_tab_complete!` | As on the server; asked for by the same versions as `play_sound`. |

and the proxy has its own, in `titan_plugin::proxy`:

| Call | What it does |
|---|---|
| `proxy::send_to_server(player, server)` | Sends a player to a server, or to a group from `[groups]`. |
| `proxy::server_of(player)` | The server a player is on. |
| `proxy::servers()` | The servers in `titan-proxy.toml`. |
| `proxy::players_on(server)` | How many players are on a server, or `None` if it isn't answering. |
| `proxy::names_on(server)` | Their names. |
| `proxy::is_online(player)` | Whether somebody is on the network. |
| `proxy::send_all_to(server)` | Sends everybody to a server or group. |
| `proxy::plugin_message(player, channel, data)` | Sends a plugin message to the server a player is on (for plugins that are not Titan's). |

Its events are `on_load!`, `on_join!` and `on_leave!` (joining and leaving
the network), `on_switch!` (a player arrived on a server: `|player, from, to|`,
with `from` empty when they've just joined), `on_command!`,
`on_command_any!` (any command a player types, before the proxy or the
server sees it; return true to stop it), `on_timer!`, `on_second!` and
`on_server_stop!`. The proxy doesn't see chat, so there is no `on_chat!`.

A plugin that uses a call only the server has (blocks, inventories,
creatures and so on) won't load on the proxy, and the console says so.

```rust
use titan_plugin::*;

// /lobby from anywhere on the network, and a welcome on every server.
on_load!(|| register_command("lobby", "go back to the lobby", false));

on_command!(|player, _line| proxy::send_to_server(player, "lobby"));

on_switch!(|player, _from, to| {
    tell(player, &format!("§7You are on §b{to}§7 ({} here)", proxy::players_on(to).unwrap_or(0)));
});
```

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
- A plugin keeps its memory between events, so it can remember things for as
  long as the server runs. What must last across restarts goes in its storage
  (`storage_set` / `storage_get`), saved in `plugins/<name>.data` as plain
  text, one `key<TAB>value` a line. Each plugin sees only its own storage.
- Timers run whether or not anyone is online. (`on_second` waits for a player.)
  `reload` clears all timers (set them again in `on_load`).
- `reload` in the console loads the plugins again, from scratch.

## What about Bukkit, Spigot or Paper plugins?

Titan can run some of them: see [Java plugins](#java-plugins) below. They are Java
programs written against the Bukkit API (thousands of Java classes describing worlds,
entities, inventories and events as the Java server holds them), so running them means
loading a Java runtime into Titan and standing in for that API. Titan does that only
when asked, and so far for a small part of the API. Where a WebAssembly plugin can do
the job (commands, chat, welcome messages, protection, building), it does it in a few
kilobytes and without Java, and any language can make one.

## Java plugins

Titan can also run plugins made for Paper, Spigot and Bukkit: the `.jar` files those
servers use. This is new and far from complete; read "What works" before counting on it.

To turn it on:

1. Install Java 25 or newer on the computer the server runs on.
2. Set `java_plugins = true` in `titan.toml`.
3. Put the plugins' `.jar` files in the `plugins` folder, beside Titan's own `.wasm` ones.
4. Start the server. The first time, it fetches what the plugins are written against
   (the Paper API and the libraries that come with it, about 45 MB) into a `libraries` folder.

`/plugins` lists them after Titan's own: green for running, red for one that would not
start, and the log says why. `/plugins <name>` or `/help <name>` lists the commands one
plugin added. If Titan finds the wrong Java, or none, name the right one
with `java_home`.

Java runs inside the server, and only when there is a `.jar` to run: with `java_plugins`
off, or no `.jar` files, Titan never loads it. When it does run, it takes memory of its
own (up to `java_memory_mb`), so a server with Java plugins is not the small server one
without them is. Titan starts Java set for little memory and a quick start, and it takes next
to nothing of the processor once it has started.
Plugins that do heavy work (very large WorldEdit edits) run faster, for more memory, with
`java_options = "-XX:TieredStopAtLevel=4"`.

Most of that is Java itself and what each plugin keeps, so the way to less is fewer or
lighter plugins. Measured on Linux just after starting, the server with LuckPerms, WorldEdit
and Strings takes about 110 MB of its own.

Titan keeps what Java learnt of the plugins' classes in `libraries/java-classes.jsa` (about
100 MB of disk) and has Java read it from there from then on, which is what makes it start
sooner and take less. The first start after adding or updating plugins notes what they use,
the second takes a few seconds longer to make the file, and it is in use from then on. You can
delete it; it is made again.

LuckPerms' usual database (H2) is some 25 MB, and a small server does not need it. To keep its
data in files instead:

1. Run `/lp export before`, then stop the server.
2. In `plugins/LuckPerms/config.yml`, set `storage-method: json`.
3. Start the server and run `/lp import before`.

### What works

- Plugins load in the order their `plugin.yml` asks for (`depend`, `softdepend`), with
  their own data folder and `config.yml`.
- Commands, from `plugin.yml` or added while the plugin starts, with their aliases, for
  players and the console, and tab completion of them.
- Permissions as `plugin.yml` gives them: for everyone, for operators only, and the
  ones that come with another.
- Events: a player joining, leaving, speaking (which a plugin may change or stop),
  typing a command (likewise), hitting, breaking or placing a block or using one (which
  a plugin may stop), moving, dying and coming back.
- The three dimensions as worlds (`world`, `world_nether`, `world_the_end`): which one a
  player is in, blocks read and set in each, and teleporting between them.
- Creatures: those about are listed, each as the kind it is; a plugin can make one, move it,
  take it away, and read and change its health, gear, effects, attributes and the settings of
  its kind (a sheep's colour, a villager's job and trades, a display's text). Not yet: whom it
  is after.
- More events: a player being hurt (which a plugin may stop), hitting another player,
  killing a creature, using what is in hand, dropping it, being teleported by a plugin,
  changing dimension and finishing an advancement; buckets emptied and filled; frames and
  paintings hung and broken; using or hitting a creature or a boat; explosions (a plugin may
  spare some of the blocks); fire lit, spreading and burning what is beside it; pistons
  pushing and drawing back, water and lava flowing; creatures changing blocks; an arrow or
  trident hitting something, with who shot it; farmland trodden on; signs written (a plugin
  may change the words); and items and arrows picked up. Not yet: a snow golem's snow, bees
  growing crops, turtle eggs trodden on, and items creatures pick up.
- Flying by a plugin's leave, potion effects given and taken, hunger and fire.
- Scoreboards of a plugin's own, shown to the players it chooses (sidebar, player list,
  under names; scores; teams with colour, prefix and suffix), and boss bars of both kinds.
  A line may have words of its own, and its number hidden or replaced. Not yet: scores
  the server counts itself (health, kills) on a plugin's board.
- Chests, barrels, furnaces and the like in the world as inventories, and signs, skulls,
  spawners and banners read and changed.
- Recipes: the game's looked up, a plugin's own added and any taken out.
- Statistics, bans, the whitelist, players who are away, chunks kept loaded, and the server's
  icon and words in the server list.
- Creatures appearing; sneaking, sprinting, eating, hunger, the held slot, swapping hands, beds,
  game mode and kicks; weather; crops growing, leaves decaying, snow and ice forming; arrows and
  the like thrown; chunks coming and going; console commands. Not yet: potions splashing,
  fishing, redstone, dispensers, trees growing, and dragging in a menu.
- Plugins made for older versions of the API. What has been renamed since goes by its new name,
  as on Paper.
- Menus: inventories a plugin makes and opens for a player, with named items, clicks the
  plugin may stop, and opening and closing told of. Not yet: anvils, workbenches and the
  other special windows, what the cursor holds, and enchantments on a plugin's items
  beyond the shimmer.
- The scheduler, Bukkit's and Paper's newer ones: tasks now, later and repeating, on
  the tick or on another thread.
- Players: their name and id, messages, the action bar, titles, sounds, kicking, where
  they are, teleporting, health, food, game mode, whether they are an operator, running
  a command as them.
- What a player carries: reading it, giving items, setting a slot, clearing it.
- Items a plugin makes: what, how many, and a name and lore.
- Blocks of all three dimensions: what one is, with its properties, and setting it. Asking
  about a block far from everyone reads or makes its chunk, as on Paper.
- The game's lists of things (sounds, enchantments, effects, biomes and the rest), so
  that a plugin can name one.
- The console as a sender, the server's settings, broadcasting, and services plugins
  offer each other.

### What does not, yet

Anything that reaches into the game's own code (often called NMS), which Titan does not
have at all: a plugin, or a library it brings, that looks for the server's internal
classes stops there. Short of that, some of what plugins ask for is still missing: the
special windows (anvils, workbenches), worlds beyond the three, maps, whom a creature is
after, and the rarer events. A plugin that asks for one of these is given nothing back, and the log
says what it asked for, once:

    A Java plugin used Player.getInventory, which Titan does not have yet

### How much memory they take

Java itself takes about 35 MB once it is running, before any plugin. Each plugin then adds
what it keeps: measured here, LuckPerms about 45 MB and WorldEdit about 25 MB, much the same
as they take on Paper. Titan without Java plugins runs in about 80 MB with a player on.

LuckPerms keeps its messages in every language it has fetched, 35 of them, which is about
17 MB of that. If English is enough, set `auto-install-translations: false` in
`plugins/LuckPerms/config.yml` and delete the folder `plugins/LuckPerms/translations/repository`.

### Plugins that work on connections

Plugins like ViaVersion read and change the packets themselves, through netty, the network
library the game uses. Titan does its own networking, so it only brings netty in when a
plugin asks to be told of connections the way Paper offers (`ChannelInitializeListener`).
From then on every packet of a new connection passes through a netty channel, with handlers
by the names the game uses (`splitter`, `decoder`, `prepender`, `encoder`,
`packet_handler`), as whole packets with their number in front. Titan still does the
compressing and encrypting, so there are no `compress`, `decompress` or `encrypt` handlers.
With no such plugin, connections never go near Java.

### Plugins tried

| Plugin | How it does |
|---|---|
| PlaceholderAPI | Loads and runs; its commands work. |
| LuckPerms | 5.5.95 runs: players are loaded as they come in, `/lp` commands work, and the permissions it gives decide plugin commands. Titan's own commands follow it too, by the names Paper uses: a player given `minecraft.command.gamemode` may use `/gamemode` without being an operator. |
| WorldEdit | 7.4.7-beta-01 runs: selecting with the wand or `//pos1` and `//pos2`, `//set` (with block properties), `//replace`, `//copy`, `//paste` and `//undo` are tried and work. Titan stands in for the part of WorldEdit that on Paper reaches into the game's code, so what needs the game's insides (copying what is inside chests, entities, biomes, regenerating land) does not. |
| EssentialsX | 2.22.1 runs: it greets players, and `/bal`, `/nick`, `/heal`, `/msg` and its own `/help` are tried and work, alongside LuckPerms and WorldEdit. What reaches for parts of a player Titan does not hand over yet (flying, potion effects) says so in the log and does nothing. Its `/help` takes the place of Titan's, as it does on Paper. |
| Chunky | 1.5.123 runs: its commands are added the newer way Paper has and work, with their words offered while typing. Titan makes a chunk when it is first wanted and keeps no queue, so there is little for Chunky to do ahead of time. |
| veinminer | 2.14.1 loads and starts: the libraries it asks the server for are fetched, as on Paper. Its own command reaches into the game's code, which Titan does not have, and is not added. |
| CarbonChat | 3.0.0-beta.39 loads as a Paper plugin, after LuckPerms, and fetches its libraries, but does not start: the command library it brings (cloud, in its older mode) needs some twenty of the game's own classes. |
| Strings | 1.8.0 runs: chat takes its format, with the player's head before their name, and its channels decide who sees a line. A player who is no operator needs its channel permissions given (with LuckPerms, say). |
| Vault | 1.7.3 runs: it ties EssentialsX's economy and LuckPerms' permissions and chat to the plugins that ask for them. |
| WorldGuard | 7.0.22 runs beside WorldEdit, and `/rg define`, `/rg info` and `/rg list` work. In a region, a player who is not a member was tried and stopped from breaking and placing blocks, opening a chest, pouring water, lighting a fire and hitting a cow, and TNT set off beside the region left its blocks whole. So were pistons pushing blocks in, the player's arrows, falling on farmland, and with their flags set to deny, picking things up and endermen and ravagers taking blocks. WorldGuard only stops water and lava flowing in with `protect-against-liquid-flow: true` in its `config.yml`, as on any server; so set, it does. |
| BlueMap | 5.31 loads and starts, and finds the world's folders. It draws nothing until you set `accept-download` in its `core.conf`, which says you accept Mojang's terms and lets it fetch the game's textures. Its maps are not tried. |
| Multiverse-Core | 5.9.0 loads and starts, and takes up the three dimensions. `/mv list`, `/mv info`, `/mv who`, `/mv tp` between them, `/mv setspawn` and `/mv gamerule list` work. Making more worlds (`/mv create`) does not: Titan has the game's three dimensions and no others. A spawn it sets for the nether or the end lasts till the server stops, and Multiverse sets it again when it starts. |
| ViaVersion | 5.13.3 runs, alone or with ViaBackwards and ViaRewind, and lets games of other versions in. Test clients of 1.7.10, 1.8, 1.12.2, 1.20.1, 1.20.6 and 1.21.11 joined, were sent the world and stayed. Titan can also do this by itself, without Java and for far less memory: `multiversion = true`. If both are on, Titan's own does it. |
| Plasmo Voice | Loads and starts. Talking has not been tried. |
| Simple Voice Chat | 2.6.28 starts its voice server and greets players. It does not know this version of the game yet and says so in the log: its messages are plainer for it. Talking has not been tried. |
| DiscordSRV | 1.30.6 starts, and stops at asking for a bot token. It has not been tried with one. |
| AdvancedBackups, CalcMod, VillagerInABukkit, CustomizablePlayerModels | Load and start; their commands are added. Not tried further. |

The 45 most downloaded Paper plugins were each started on Titan with a player joining. 30 load and start without error (ViaBackwards and ViaRewind beside the ViaVersion they need). Most of the others cannot, as they reach into the game's own code (packetevents, dynmap, FancyNpcs, Emotecraft and SkinsRestorer among them), which Titan does not have. Loading is not the same as working: only the plugins in the table above have had their commands tried.

Those lines are the list of what to add next, so they are worth sending in with a report.
