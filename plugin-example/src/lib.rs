//! An example Titan plugin, written with the `titan-plugin` library. Build it with
//!
//! ```text
//! cargo build --release --target wasm32-unknown-unknown
//! ```
//!
//! and copy `target/wasm32-unknown-unknown/release/titan_plugin_example.wasm`
//! into the server's `plugins` folder. See `docs/PLUGINS.md` for every call.

use titan_plugin::*;

const TIP_TIMER: i32 = 1;

on_load!(|| {
    register_command("hello", "say hello, and see who is online", false);
    register_command("spawnpillar", "build a small pillar of gold at 0 64 0", true);
    register_command("sethome", "remember where you stand as your home", false);
    register_command("home", "go back to your home", false);
    listen("fish");
    // A tip for everyone every five minutes (20 ticks a second), the first after one.
    schedule(TIP_TIMER, 20 * 60, 20 * 60 * 5);
    log("example plugin ready");
});

on_join!(|player| {
    tell(player, &format!("§6Welcome, {player}! §7Type /hello to try the example plugin."));
});

on_leave!(|player| {
    log(&format!("{player} left; {} still online", player_count().saturating_sub(1)));
});

// Returning true stops the message from being sent.
on_chat!(|player, message| {
    let rude = message.to_lowercase().contains("griefing");
    if rude {
        tell(player, "§cLet's keep it friendly!");
    }
    rude
});

// The commands this plugin added. `line` is the command without its `/`.
on_command!(|player, line| match line.split_whitespace().next() {
    Some("hello") => tell(player, &format!("§aHello, {player}! Online now: {}", online_players().join(", "))),
    Some("spawnpillar") => {
        for y in 64..68 {
            set_block(0, y, 0, "gold_block");
        }
        broadcast(&format!("§e{player} built a golden pillar at the middle of the world"));
        spawn_particle("happy_villager", 0.5, 68.0, 0.5, 20);
    }
    // Homes are kept in the plugin's storage, so they last across restarts.
    Some("sethome") => match position(player) {
        Some((x, y, z)) => {
            storage::set(&format!("home.{player}"), &format!("{x} {y} {z}"));
            action_bar(player, "§aHome set");
        }
        None => tell(player, "§cOnly players have a home"),
    },
    Some("home") => {
        let home = storage::get(&format!("home.{player}")).and_then(|t| {
            let v: Vec<f64> = t.split(' ').filter_map(|n| n.parse().ok()).collect();
            (v.len() == 3).then(|| (v[0], v[1], v[2]))
        });
        match home {
            Some((x, y, z)) => {
                teleport(player, x, y, z);
                play_sound(player, "entity.enderman.teleport", 1.0, 1.0);
                action_bar(player, "§aWelcome home");
            }
            None => tell(player, "§cYou have no home yet: /sethome"),
        }
    }
    _ => {}
});

// Returning true keeps the block from being broken.
on_block_break!(|player, x, y, z| {
    let protected = y <= -60;
    if protected {
        tell(player, &format!("§cThe ground at {x} {y} {z} is protected"));
    }
    protected
});

on_death!(|player| {
    tell(player, "§7You died. Type /home after respawning to go back home.");
});

// Any command, before it runs. Only operators may use /kill here.
on_command_any!(|player, line| {
    let refused = line.starts_with("kill") && player != "Server" && !is_op(player);
    if refused {
        tell(player, "§cOnly operators may use /kill on this server");
    }
    refused
});

// Everything else that happens, by name: only what `listen` was called for in `on_load!`.
on_event!(|event| {
    if event.name == "fish" && event.get("state") == "caught" {
        tell(&event.get("player"), "§bA fine catch!");
    }
    false
});

on_timer!(|id| {
    if id == TIP_TIMER {
        broadcast("§7Tip: /sethome remembers a spot, and /home takes you back to it.");
    }
});
