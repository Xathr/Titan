//! Titan Proxy: one address in front of many Minecraft servers.
//!
//! Players connect to the proxy, which checks their account once and puts
//! them on one of the servers behind it. They can be moved between those
//! servers without disconnecting. The servers can be Titan, Paper, Folia,
//! Purpur or anything else that speaks the game's protocol.

mod backend;
mod client;
mod commands;
mod config;
mod ids;
mod java;
mod legacy;
mod log;
mod plugins;
mod session;
mod state;
mod text;
mod translated;
#[path = "../../titan-server/src/unzip.rs"]
mod unzip;
mod updates;
mod usage;
#[cfg(test)]
mod tests;
mod wire;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use tokio::net::TcpListener;

use crate::config::{Config, Forwarding};
use crate::state::{Control, Proxy};

fn main() {
    log::banner();
    let path = PathBuf::from(std::env::args().nth(1).unwrap_or_else(|| "titan-proxy.toml".to_owned()));
    let config = match Config::load(&path) {
        Ok(config) => config,
        Err(e) => {
            error!("{e}");
            std::process::exit(1);
        }
    };
    log::set_debug(config.debug);
    if config.log_to_file {
        log::open_file(&path.with_file_name("logs"));
    }
    let threads = match config.worker_threads {
        // Passing packets on is light work, and every extra thread is more waking up
        // and going back to sleep: two carry thousands of players.
        0 => std::thread::available_parallelism().map_or(1, usize::from).min(2),
        n => n,
    };
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(threads)
        // Blocking threads are only for the account check and name lookups: few, and not kept around.
        .max_blocking_threads(16)
        .thread_keep_alive(Duration::from_secs(10))
        .enable_all()
        .build()
        .expect("the runtime starts");
    let proxy = Arc::new(Proxy::new(config, path));
    let code = runtime.block_on(serve(proxy));
    // Do not wait for a console read that will never come back.
    runtime.shutdown_background();
    std::process::exit(code);
}

async fn serve(proxy: Arc<Proxy>) -> i32 {
    use std::sync::atomic::Ordering::Relaxed;
    let config = proxy.config();
    let listener = match TcpListener::bind(&config.bind).await {
        Ok(listener) => listener,
        Err(e) => {
            error!("Could not listen on {}: {e}", config.bind);
            return 1;
        }
    };
    info!("Ready on {} - up to {} players, {} server{} behind it", config.bind, config.max_players, config.servers.len(), if config.servers.len() == 1 { "" } else { "s" });
    for (name, address) in &config.servers {
        let how = match config.forwarding_for(name) {
            Forwarding::Modern => "modern forwarding",
            Forwarding::Legacy => "legacy forwarding",
            Forwarding::Bungeeguard => "BungeeGuard forwarding",
            Forwarding::None => "no forwarding",
        };
        info!("Server §b{name}§r at {address}§7 ({how})");
    }
    if !config.online_mode {
        warn!("online_mode is off: accounts are NOT checked. Anyone can join under any name.");
        if !config.admins.is_empty() {
            warn!("There are admins but online_mode is off: anyone can join under an admin's name.");
        }
    }
    info!("Players are put on §b{}§r; accounts are {}", config.try_order.join("§r, or failing that §b"), if config.online_mode { "checked with Mojang" } else { "not checked" });
    match config.compression_threshold {
        t if t >= 0 => info!("Compression on above {t} bytes{}", if config.compress_local { "" } else { " (not for players on the local network)" }),
        _ => info!("Compression off"),
    }
    if proxy.maintenance.load(Relaxed) {
        warn!("Maintenance is on: only admins may join. \"maintenance off\" opens the network again.");
    }
    updates::check(proxy.config().update_check);
    tokio::spawn(backend::watch_servers(proxy.clone()));
    tokio::spawn(report_usage(proxy.clone()));
    proxy.plugins.start(&proxy);
    // Plugins' timers, twenty times a second; with no plugin that keeps time, a look once a
    // second whether one has been loaded, so an idle proxy is not woken for nothing.
    let ticking = proxy.clone();
    tokio::spawn(async move {
        let mut every = tokio::time::interval(Duration::from_millis(50));
        every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            if !ticking.plugins.keeps_time() {
                tokio::time::sleep(Duration::from_secs(1)).await;
                every.reset();
                continue;
            }
            every.tick().await;
            ticking.plugins.tick(&ticking);
        }
    });
    info!("Done ({:.3}s)! For help, type \"help\"; \"stop\" or Ctrl+C stops.", log::uptime());

    let (lines_tx, mut lines) = tokio::sync::mpsc::unbounded_channel::<String>();
    std::thread::Builder::new()
        .name("console".to_owned())
        .stack_size(64 * 1024)
        .spawn(move || {
            for line in std::io::stdin().lines() {
                let Ok(line) = line else { break };
                if lines_tx.send(line).is_err() {
                    break;
                }
            }
        })
        .ok();

    let mut console_open = true;
    loop {
        tokio::select! {
            accepted = listener.accept() => match accepted {
                Ok((stream, peer)) => connection(stream, peer, proxy.clone()),
                // Out of file handles, most likely: give the others a moment to finish.
                Err(e) => {
                    debug!("could not accept a connection: {e}");
                    tokio::time::sleep(Duration::from_millis(50)).await;
                }
            },
            line = lines.recv(), if console_open => match line {
                Some(line) => {
                    if !command(&proxy, &line) {
                        break;
                    }
                }
                // No console (started without one): keep serving.
                None => console_open = false,
            },
            _ = tokio::signal::ctrl_c() => break,
        }
    }
    info!("Stopping the proxy");
    proxy.plugins.on_stop(&proxy);
    for player in proxy.everyone() {
        player.ask(Control::Kick(proxy.say(|m| &m.shutdown, &player.identity.name, &[])));
    }
    // Long enough for the goodbyes to be written.
    for _ in 0..50 {
        if proxy.online() == 0 && proxy.connections.load(Relaxed) == 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    // (What was asked of a database as they left is seen through too.)
    proxy.plugins.finish();
    0
}

/// What the proxy is using, in words: for the console now and then, and for `stats`.
fn usage_line(proxy: &Proxy, cpu: Option<f64>) -> String {
    let cpu = cpu.map_or_else(|| "unknown".to_owned(), |percent| format!("{percent:.1}%"));
    let memory = usage::memory().map_or_else(|| "unknown".to_owned(), usage::megabytes);
    let online = proxy.online();
    format!("Using §b{cpu}§r of a CPU core and §b{memory}§r of RAM§7 ({online} player{} online)", if online == 1 { "" } else { "s" })
}

/// Says in the console, every so often, how much processor and memory the
/// proxy is using. The processor share is the average since the last line.
async fn report_usage(proxy: Arc<Proxy>) {
    let mut last = (std::time::Instant::now(), usage::cpu_seconds());
    loop {
        let every = proxy.config().usage_report_seconds;
        tokio::time::sleep(Duration::from_secs(every.clamp(1, 3600))).await;
        let now = (std::time::Instant::now(), usage::cpu_seconds());
        if every > 0 {
            let cpu = last.1.zip(now.1).map(|(before, after)| usage::percent(before, after, now.0.duration_since(last.0).as_secs_f64()));
            info!("{}", usage_line(&proxy, cpu));
        }
        last = now;
    }
}

/// Serves a new connection, in a task of its own.
fn connection(mut stream: tokio::net::TcpStream, mut peer: std::net::SocketAddr, proxy: Arc<Proxy>) {
    tokio::spawn(async move {
        proxy.note_connection(1);
        // Behind a front that sends a PROXY header, take it off first when players on other
        // versions are translated, so their handshake can be looked at.
        let header_read = proxy.config().proxy_protocol && proxy.config().multiversion;
        if header_read {
            match client::take_proxy_header(&mut stream).await {
                Ok(Some(real)) => peer = real,
                Ok(None) => {}
                Err(e) => {
                    debug!("{peer}: {e}");
                    proxy.note_connection(-1);
                    return;
                }
            }
        }
        // A game older than 1.7 asks the server list in the protocol that came before the
        // handshake. It is answered, as the game's own server answers it.
        if client::serve_legacy_ping(&mut stream, &proxy).await {
            proxy.note_connection(-1);
            return;
        }
        // A player on another version, if the proxy translates theirs.
        if proxy.config().multiversion {
            if let Some(protocol) = translated::peek_protocol(&stream).await {
                if translated::translates(&proxy, protocol) {
                    translated::serve(stream, peer, proxy.clone()).await;
                    proxy.note_connection(-1);
                    return;
                }
            }
        }
        match client::accept(stream, peer, &proxy, header_read).await {
            Ok(Some(client)) => session::run(client, proxy.clone()).await,
            Ok(None) => {}
            Err(e) => debug!("{peer}: {e}"),
        }
        proxy.note_connection(-1);
    });
}

/// A command run by a plugin, as if typed at the console (it cannot stop the proxy).
pub(crate) fn console_command(proxy: &Proxy, line: &str) {
    if !command(proxy, line) {
        warn!("a plugin cannot stop the proxy");
    }
}

/// A command typed at the console. False to stop the proxy.
fn command(proxy: &Proxy, line: &str) -> bool {
    use std::sync::atomic::Ordering::Relaxed;
    let mut words = line.split_ascii_whitespace();
    let Some(first) = words.next() else { return true };
    match first.trim_start_matches('/').to_ascii_lowercase().as_str() {
        "stop" | "end" | "shutdown" => return false,
        "list" | "glist" => {
            info!("{} online ({} connections)", proxy.online(), proxy.connections.load(std::sync::atomic::Ordering::Relaxed));
            for name in proxy.config().servers.keys() {
                let names = proxy.names_on(name);
                match proxy.is_down(name) {
                    true => info!("  §b{name}§r §c(not answering)"),
                    false => info!("  §b{name}§r ({}): {}", names.len(), names.join(", ")),
                }
            }
        }
        "send" => match (words.next(), words.next()) {
            (Some(who), Some(server)) if proxy.config().is_place(server) => {
                let targets = if who.eq_ignore_ascii_case("all") { proxy.everyone() } else { proxy.find(who).into_iter().collect() };
                if targets.is_empty() {
                    info!("Nobody called {who} is online.");
                }
                for player in targets {
                    player.ask(Control::Connect(server.to_owned()));
                    info!("Sending {} to {server}.", player.identity.name);
                }
            }
            (Some(_), Some(server)) => info!("There is no server called {server}."),
            _ => info!("Usage: send <player|all> <server>"),
        },
        "kick" => match words.next().map(|who| (who, proxy.find(who))) {
            Some((_, Some(player))) => {
                let reason = words.collect::<Vec<_>>().join(" ");
                // A reason typed at the console may use & codes, as the settings do.
                player.ask(Control::Kick(if reason.is_empty() { proxy.say(|m| &m.kicked, &player.identity.name, &[]) } else { titan_protocol::text::ampersand(&reason) }));
                info!("Kicked {}.", player.identity.name);
            }
            Some((who, None)) => info!("Nobody called {who} is online."),
            None => info!("Usage: kick <player> [reason]"),
        },
        "alert" | "say" => {
            let message = words.collect::<Vec<_>>().join(" ");
            for player in proxy.everyone() {
                player.ask(Control::Chat(proxy.say(|m| &m.alert, &player.identity.name, &[("message", &titan_protocol::text::ampersand(&message))])));
            }
            info!("[Proxy] {message}");
        }
        "maintenance" => match (words.next(), words.next()) {
            (Some("on"), kick) => {
                proxy.maintenance.store(true, Relaxed);
                info!("Maintenance is §aon§r: only admins may join, and the server list says so.");
                if kick == Some("kick") {
                    let config = proxy.config();
                    for player in proxy.everyone() {
                        if !config.is_admin(&player.identity.name, player.identity.uuid) {
                            player.ask(Control::Kick(proxy.say(|m| &m.maintenance, &player.identity.name, &[])));
                        }
                    }
                } else {
                    info!("Players already on stay on; \"maintenance on kick\" would send them off as well.");
                }
            }
            (Some("off"), _) => {
                proxy.maintenance.store(false, Relaxed);
                info!("Maintenance is §coff§r: the network is open again.");
            }
            _ => info!("Maintenance is {}. Usage: maintenance on [kick], maintenance off", if proxy.maintenance.load(Relaxed) { "on" } else { "off" }),
        },
        "reload" => match proxy.reload() {
            Ok(needs_restart) => {
                let config = proxy.config();
                info!("Settings read again: {} server{}, players are put on §b{}", config.servers.len(), if config.servers.len() == 1 { "" } else { "s" }, config.try_order.join("§r, or failing that §b"));
                for setting in needs_restart {
                    warn!("{setting} was changed, which only takes effect when the proxy is restarted");
                }
                if !config.online_mode && !config.admins.is_empty() {
                    warn!("There are admins but online_mode is off: anyone can join under an admin's name.");
                }
            }
            // The settings in use stay as they were.
            Err(e) => error!("Not reloaded: {e}"),
        },
        "stats" => {
            use wire::counted::{BYTES_IN, BYTES_OUT, READS, WRITES};
            // The processor share since the proxy started, as an average.
            info!("{}", usage_line(proxy, usage::cpu_seconds().map(|used| usage::percent(0.0, used, log::uptime()))));
            let mb = |bytes: u64| format!("{:.1} MB", bytes as f64 / 1_048_576.0);
            info!("{} reads ({}), {} writes ({}) since the proxy started", READS.load(Relaxed), mb(BYTES_IN.load(Relaxed)), WRITES.load(Relaxed), mb(BYTES_OUT.load(Relaxed)));
        }
        "plugins" | "pl" => match words.next() {
            Some("reload") => {
                proxy.plugins.reload(proxy);
                info!("Plugins read again: {}", list_or_none(&proxy.plugins.names()));
            }
            _ => {
                info!("Plugins ({}): {}", proxy.plugins.names().len(), list_or_none(&proxy.plugins.names()));
                let velocity = java::list();
                if !velocity.is_empty() {
                    let names: Vec<String> = velocity.iter().map(|(name, version, on)| format!("{}{name} {version}§r", if *on { "§a" } else { "§c" })).collect();
                    info!("Velocity plugins ({}): {}", names.len(), names.join(", "));
                }
                for command in proxy.plugins.commands() {
                    info!("  /{}§7 - {} ({}{})", command.name, command.help, command.plugin, if command.op_only { ", admins only" } else { "" });
                }
            }
        },
        "help" | "?" => {
            info!("reload                    read titan-proxy.toml again, without disconnecting anyone");
            info!("plugins [reload]          the plugins in the plugins folder (and read it again)");
            info!("stats                     CPU and RAM in use, and how much has passed through");
            info!("list                      who is online, by server");
            info!("send <player|all> <server>  move players to a server");
            info!("kick <player> [reason]    disconnect a player");
            info!("maintenance on [kick]|off close the network to everyone but admins");
            info!("alert <message>           say something to everyone");
            info!("stop                      stop the proxy");
        }
        // (A Velocity plugin's command, perhaps.)
        _ if java::command(proxy, "", line.trim_start_matches('/')) => {}
        other => info!("Unknown command \"{other}\". Type \"help\"."),
    }
    true
}

/// Names in a list, or "none".
fn list_or_none(names: &[String]) -> String {
    if names.is_empty() { "none".to_owned() } else { names.join(", ") }
}
