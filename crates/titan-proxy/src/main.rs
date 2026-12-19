//! Titan Proxy: one address in front of many Minecraft servers.
//!
//! Players connect to the proxy, which checks their account once and puts
//! them on one of the servers behind it. They can be moved between those
//! servers without disconnecting. The servers can be Titan, Paper, Folia,
//! Purpur or anything else that speaks the game's protocol.

mod access;
mod backend;
mod client;
mod commands;
mod config;
mod ids;
mod log;
mod session;
mod state;
mod text;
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
    if proxy.whitelist.load(Relaxed) {
        info!("The whitelist is §aon§r: only players in whitelist.txt and admins may join");
    }
    if proxy.maintenance.load(Relaxed) {
        warn!("Maintenance is on: only admins may join. \"maintenance off\" opens the network again.");
    }
    tokio::spawn(backend::watch_servers(proxy.clone()));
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
    for player in proxy.everyone() {
        player.ask(Control::Kick("§eThe proxy is shutting down.".to_owned()));
    }
    // Long enough for the goodbyes to be written.
    for _ in 0..20 {
        if proxy.online() == 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    0
}

/// Serves a new connection, in a task of its own.
fn connection(stream: tokio::net::TcpStream, peer: std::net::SocketAddr, proxy: Arc<Proxy>) {
    tokio::spawn(async move {
        proxy.note_connection(1);
        match client::accept(stream, peer, &proxy).await {
            Ok(Some(client)) => session::run(client, proxy.clone()).await,
            Ok(None) => {}
            Err(e) => debug!("{peer}: {e}"),
        }
        proxy.note_connection(-1);
    });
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
                player.ask(Control::Kick(if reason.is_empty() { "Kicked from the proxy.".to_owned() } else { reason }));
                info!("Kicked {}.", player.identity.name);
            }
            Some((who, None)) => info!("Nobody called {who} is online."),
            None => info!("Usage: kick <player> [reason]"),
        },
        "alert" | "say" => {
            let message = words.collect::<Vec<_>>().join(" ");
            for player in proxy.everyone() {
                player.ask(Control::Chat(format!("§d[Proxy] §f{message}")));
            }
            info!("[Proxy] {message}");
        }
        "ban" => match words.next() {
            Some(who) => {
                let reason = words.collect::<Vec<_>>().join(" ");
                match proxy.access.write().unwrap_or_else(|e| e.into_inner()).ban(who, &reason) {
                    Ok(_) => info!("Banned {who} from the network{}", if reason.is_empty() { String::new() } else { format!(": {reason}") }),
                    Err(e) => error!("{e}"),
                }
                // Whoever it is goes now: by name, or everyone from that address.
                let shown = if reason.is_empty() { "You are banned from this network.".to_owned() } else { format!("You are banned from this network: {reason}") };
                for player in proxy.everyone() {
                    let id = &player.identity;
                    if id.name.eq_ignore_ascii_case(who) || id.uuid.to_string().eq_ignore_ascii_case(who) || id.addr.ip().to_string() == who {
                        player.ask(Control::Kick(shown.clone()));
                    }
                }
            }
            None => info!("Usage: ban <player, UUID or address> [reason]"),
        },
        "unban" | "pardon" => match words.next() {
            Some(who) => match proxy.access.write().unwrap_or_else(|e| e.into_inner()).unban(who) {
                Ok(true) => info!("{who} is no longer banned."),
                Ok(false) => info!("{who} was not banned."),
                Err(e) => error!("{e}"),
            },
            None => info!("Usage: unban <player, UUID or address>"),
        },
        "banlist" => {
            let bans = proxy.access.read().unwrap_or_else(|e| e.into_inner()).bans();
            info!("{} banned", bans.len());
            for (who, reason) in bans {
                info!("  {who}{}", if reason.is_empty() { String::new() } else { format!("§7: {reason}") });
            }
        }
        "whitelist" => {
            let change = |done: Result<bool, String>, yes: &str, no: &str| match done {
                Ok(true) => info!("{yes}"),
                Ok(false) => info!("{no}"),
                Err(e) => error!("{e}"),
            };
            match (words.next(), words.next()) {
                (Some("on"), _) => {
                    proxy.whitelist.store(true, Relaxed);
                    info!("The whitelist is §aon§r: only players in whitelist.txt and admins may join. Players already on stay on.");
                }
                (Some("off"), _) => {
                    proxy.whitelist.store(false, Relaxed);
                    info!("The whitelist is §coff§r.");
                }
                (Some("add"), Some(who)) => change(proxy.access.write().unwrap_or_else(|e| e.into_inner()).allow(who), &format!("{who} is on the whitelist."), &format!("{who} was on the whitelist already.")),
                (Some("remove"), Some(who)) => change(proxy.access.write().unwrap_or_else(|e| e.into_inner()).disallow(who), &format!("{who} is off the whitelist."), &format!("{who} was not on the whitelist.")),
                (Some("list"), _) => {
                    let names = proxy.access.read().unwrap_or_else(|e| e.into_inner()).whitelisted();
                    info!("The whitelist is {} and has {} on it: {}", if proxy.whitelist.load(Relaxed) { "on" } else { "off" }, names.len(), names.join(", "));
                }
                _ => info!("Usage: whitelist on|off|list, whitelist add|remove <player>"),
            }
        }
        "maintenance" => match (words.next(), words.next()) {
            (Some("on"), kick) => {
                proxy.maintenance.store(true, Relaxed);
                info!("Maintenance is §aon§r: only admins may join, and the server list says so.");
                if kick == Some("kick") {
                    let config = proxy.config();
                    for player in proxy.everyone() {
                        if !config.is_admin(&player.identity.name, player.identity.uuid) {
                            player.ask(Control::Kick("§eThe network is down for maintenance. Please come back later.".to_owned()));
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
            let mb = |bytes: u64| format!("{:.1} MB", bytes as f64 / 1_048_576.0);
            info!("{} reads ({}), {} writes ({}) since the proxy started", READS.load(Relaxed), mb(BYTES_IN.load(Relaxed)), WRITES.load(Relaxed), mb(BYTES_OUT.load(Relaxed)));
        }
        "help" | "?" => {
            info!("reload                    read titan-proxy.toml again, without disconnecting anyone");
            info!("stats                     how much has passed through");
            info!("list                      who is online, by server");
            info!("send <player|all> <server>  move players to a server");
            info!("kick <player> [reason]    disconnect a player");
            info!("ban <player> [reason]     keep a player (or a UUID or an address) off every server");
            info!("unban <player>            lift a ban; \"banlist\" shows them");
            info!("whitelist on|off|list     let in only the players on the whitelist");
            info!("whitelist add|remove <player>");
            info!("maintenance on [kick]|off close the network to everyone but admins");
            info!("alert <message>           say something to everyone");
            info!("stop                      stop the proxy");
        }
        other => info!("Unknown command \"{other}\". Type \"help\"."),
    }
    true
}
