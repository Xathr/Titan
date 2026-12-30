#[macro_use]
mod happen;
mod access;
mod java;
mod admin;
mod bossbars;
mod world_border;
mod arrows;
mod attributes;
mod powers;
mod anvil;
mod blockdef;
mod blockentity;
mod blockuse;
mod beacon;
mod books;
mod building;
mod clouds;
mod combat;
mod commands;
mod components;
mod config;
mod drops;
mod enchant;
mod explosion;
mod extras;
mod container;
mod conduct;
mod conduit;
mod connect;
mod crafting;
mod crossing;
mod config_data;
mod connection;
mod farming;
mod fire;
mod fluid;
mod gravity;
mod hands;
mod hopper;
mod layout;
mod leaves;
mod lang;
mod leveldat;
mod iteminfo;
mod live;
mod locator;
mod land;
mod light;
mod mobs;
mod mounts;
mod movement;
mod multiversion;
mod wire;
mod logging;
mod login;
mod lz4;
mod manage;
mod nature;
mod nbt;
mod orbs;
mod overlays;
mod melee;
mod menu;
mod mining;
mod net;
#[cfg(feature = "online")]
mod online;
mod profiler;
mod profiles;
mod play;
mod plugin_net;
mod pathfind;
mod physics;
mod pick;
mod mapmaker;
mod spectating;
mod trials;
mod plugins;
mod unzip;
mod updates;
mod places;
mod placement;
mod playerdata;
mod dragon;
mod omens;
mod particles;
mod gamerules;
mod players;
mod redstone;
mod remote;
mod respawn;
mod rockets;
mod brewing;
mod bundle;
mod dispenser;
mod dwell;
mod effects;
mod archaeology;
mod fishing;
mod fitting;
mod shots;
mod golems;
mod scoreboard;
mod script;
mod sculk;
mod maps;
mod raids;
mod recipebook;
mod statistics;
mod advancements;
mod spawns;
mod genstore;
mod vaults;
mod vibrations;
mod vehicles;
mod portal;
mod props;
mod section;
mod server;
mod smelting;
mod sounds;
mod state;
mod steps;
mod sight;
mod signed;
mod suggest;
mod support;
mod store;
mod station;
mod trades;
mod transform;
mod storage;
mod stats;
mod status;
mod terrain;
mod things;
mod throwables;
mod tick;
mod upgrade;
mod vitals;
mod uses;
mod wear;
mod weapons;
mod clock;
mod environment;
mod textdata;
mod weather;
mod windows;
mod world;
mod xp;

use std::path::PathBuf;
use std::process::ExitCode;

use tracing::{error, info};
use tracing_subscriber::EnvFilter;

use crate::config::Config;
use crate::server::Server;

const CONFIG_PATH: &str = "titan.toml";

/// Holds back `server.rs`'s "Done (...)" line until the accept loops are really running:
/// panels connect as soon as they see it, and must not be refused.
struct HoldDone;

impl<S: tracing::Subscriber> tracing_subscriber::layer::Filter<S> for HoldDone {
    fn on_event(&self, event: &tracing::Event<'_>, _cx: &tracing_subscriber::layer::Context<'_, S>) -> bool {
        let meta = event.metadata();
        if crate::remote::READY.load(std::sync::atomic::Ordering::Relaxed)
            || meta.target() != "titan_server::server"
            || *meta.level() != tracing::Level::INFO
        {
            return true;
        }
        struct Message(String);
        impl tracing::field::Visit for Message {
            fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
                if field.name() == "message" {
                    self.0 = format!("{value:?}");
                }
            }
        }
        let mut message = Message(String::new());
        event.record(&mut message);
        !message.0.starts_with("Done (")
    }
}

fn main() -> ExitCode {
    let _ = logging::STARTED.set(std::time::Instant::now());
    stats::tune_allocator();
    let console = logging::Console::new();
    banner(console.colour());
    {
        use tracing_subscriber::prelude::*;
        // The console shows what matters; the file in `logs` keeps the detail too.
        let colour = console.colour();
        let shown = EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into());
        let kept = EnvFilter::try_from_default_env().unwrap_or_else(|_| "info,titan=debug,titan_multiversion=debug,titan_worldgen=debug".into());
        let file = logging::open_log_file(std::path::Path::new("logs")).map(|file| {
            tracing_subscriber::fmt::layer()
                .with_ansi(false)
                .event_format(logging::FileFormat)
                .with_writer(std::sync::Mutex::new(std::io::LineWriter::new(file)))
                .with_filter(kept)
                .with_filter(HoldDone)
        });
        tracing_subscriber::registry()
            .with(tracing_subscriber::fmt::layer().with_ansi(colour).event_format(console).with_filter(shown).with_filter(HoldDone))
            .with(file)
            .init();
    }
    logging::log_panics();
    tracing::debug!("Titan {} on {} {}, started in {}", updates::VERSION, std::env::consts::OS, std::env::consts::ARCH, std::env::current_dir().map(|d| d.display().to_string()).unwrap_or_default());

    let config = match Config::load_or_create(&PathBuf::from(CONFIG_PATH)) {
        Ok(config) => config,
        Err(err) => {
            error!("{err}");
            return ExitCode::FAILURE;
        }
    };

    config::kept_in(std::path::Path::new(CONFIG_PATH));

    if let Err(err) = lang::load_or_create(&PathBuf::from("lang.toml")) {
        error!("{err}");
        return ExitCode::FAILURE;
    }

    access::set_op_level(config.op_permission_level);
    players::set_idle_minutes(config.player_idle_timeout);
    if let Err(err) = access::load(config.whitelist) {
        error!("{err}");
        return ExitCode::FAILURE;
    }

    if !config.world_dir.as_os_str().is_empty() {
        script::packs::use_new_trades(gamerules::experiments_of(Some(&config.world_dir), &config).iter().any(|e| e == gamerules::TRADES));
        extras::load(&config.world_dir);
    }

    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .worker_threads(config.effective_worker_threads())
        .max_blocking_threads(4)
        .enable_all()
        .build()
    {
        Ok(rt) => rt,
        Err(err) => {
            error!("could not start async runtime: {err}");
            return ExitCode::FAILURE;
        }
    };
    runtime.block_on(run(config))
}

/// The logo printed once at start-up.
fn banner(colour: bool) {
    let info = [format!("Minecraft {} server", titan_protocol::GAME_VERSION), format!("version {}", updates::VERSION)];
    for line in titan_protocol::banner::lines(false, colour, [&info[0], &info[1]]) {
        println!("{line}");
    }
    println!();
}

async fn run(config: Config) -> ExitCode {
    updates::check(config.update_check);
    let readiness = remote::Readiness::new(&config);
    let server = match Server::bind(config).await {
        Ok(server) => server,
        Err(err) => {
            error!("could not bind listen socket: {err}");
            return ExitCode::FAILURE;
        }
    };
    let addr = server.local_addr().ok();
    // `run_with_console` prints "Done" before its accept loop; `HoldDone` holds that line
    // until `readiness.wait` sees the listener and remote ports serving connections.
    let mut running = Box::pin(server.run_with_console(shutdown_signal(), Some(server::console_lines())));
    tokio::select! {
        _ = readiness.wait(addr) => {}
        () = &mut running => return ExitCode::SUCCESS,
    }
    remote::announce_world_upgrade();
    remote::READY.store(true, std::sync::atomic::Ordering::Relaxed);
    let took = logging::STARTED.get().map_or(0.0, |t| t.elapsed().as_secs_f64());
    info!("Done ({took:.3}s)! For help, type \"help\"; \"stop\" or Ctrl+C saves and stops.");
    running.await;
    ExitCode::SUCCESS
}

/// Resolves when the server is asked to stop, so that it can save the world.
///
/// That is Ctrl+C everywhere, plus SIGTERM (what `systemctl stop` and `kill`
/// send) on Unix, and closing the console window or logging off on Windows.
async fn shutdown_signal() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        match signal(SignalKind::terminate()) {
            Ok(mut terminate) => {
                tokio::select! {
                    _ = tokio::signal::ctrl_c() => {}
                    _ = terminate.recv() => {}
                }
            }
            Err(_) => {
                let _ = tokio::signal::ctrl_c().await;
            }
        }
    }
    #[cfg(windows)]
    {
        use tokio::signal::windows;
        match (windows::ctrl_close(), windows::ctrl_shutdown(), windows::ctrl_logoff()) {
            (Ok(mut close), Ok(mut shutdown), Ok(mut logoff)) => {
                tokio::select! {
                    _ = tokio::signal::ctrl_c() => {}
                    _ = close.recv() => {}
                    _ = shutdown.recv() => {}
                    _ = logoff.recv() => {}
                }
            }
            _ => {
                let _ = tokio::signal::ctrl_c().await;
            }
        }
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = tokio::signal::ctrl_c().await;
    }
}
