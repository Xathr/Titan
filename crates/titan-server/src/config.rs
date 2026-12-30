//! Server configuration, loaded from `titan.toml`.

use std::net::IpAddr;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("could not read config file {path}: {source}")]
    Read { path: String, source: std::io::Error },
    #[error("could not write default config file {path}: {source}")]
    Write { path: String, source: std::io::Error },
    #[error("invalid config file {path}: {source}{}", hint(source))]
    Parse { path: String, source: toml::de::Error },
    #[error("invalid configuration: {0}")]
    Invalid(String),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// Address the server listens on.
    pub address: IpAddr,
    /// TCP port the server listens on.
    pub port: u16,
    /// Message shown in the multiplayer server list.
    pub motd: String,
    /// Maximum number of players shown in the server list.
    pub max_players: u32,
    /// Async worker threads. 0 picks automatically (CPU count, at most 2).
    /// Lower values use less memory and CPU on small hosts.
    pub worker_threads: usize,
    /// Chunks sent around each player, in each direction (2-32). Lower values
    /// reduce bandwidth and CPU.
    pub view_distance: u8,
    /// Directory the world is saved in. Leave it empty to keep the world in
    /// memory only, so that every change is lost on restart.
    pub world_dir: PathBuf,
    /// Seconds between automatic saves of changed chunks. 0 saves only when
    /// the server stops.
    pub autosave_seconds: u64,
    /// "vanilla" for Minecraft's own generator, "terrain" for Titan's simpler
    /// one, or "flat" for a superflat.
    /// Only used when a world is first made; after that the world remembers.
    pub world_type: String,
    /// Threads that make new terrain. 0 uses three quarters of the cores, so the
    /// server keeps a steady 20 TPS while the world loads.
    pub generation_threads: usize,
    /// Seed for terrain. 0 picks a random one when the world is made.
    pub seed: i64,
    /// Experiments of the game this world has: `minecart_improvements` and the like.
    /// Also read as `initial_enabled_packs` or `initial-enabled-packs`, the game's own
    /// setting (a comma-separated list of names, or a TOML list).
    #[serde(alias = "initial_enabled_packs", alias = "initial-enabled-packs", deserialize_with = "read_packs")]
    pub experiments: Vec<String>,
    /// Packets at least this many bytes long are compressed. -1 turns
    /// compression off, which is best on a home network or the same machine
    /// and uses the least CPU. Around 256 saves bandwidth over the internet.
    pub compression_threshold: i32,
    /// Whether players on this machine or the local network are compressed
    /// too. Off: they are sent plain, which saves CPU where bandwidth is free.
    pub compress_local: bool,
    /// Check every player's account with Mojang and encrypt connections.
    /// Included in a normal build.
    pub online_mode: bool,
    /// Set when the server is behind a proxy (Titan Proxy or Velocity): the
    /// secret both share. Players are then only taken through the proxy.
    pub forwarding_secret: String,
    /// Whether a BungeeCord-style proxy stands in front and says who each player is.
    pub bungeecord: bool,
    /// Only players listed in `whitelist.txt` may join.
    pub whitelist: bool,
    /// Whether players can hurt each other.
    pub pvp: bool,
    /// The game mode of a player joining for the first time.
    pub default_gamemode: String,
    /// "peaceful", "easy", "normal" or "hard". A change here is taken on at
    /// the next start; `/difficulty` changes it while the server runs.
    pub difficulty: String,
    /// Whether survival players get hungry.
    pub hunger: bool,
    /// Whether falling hurts.
    pub fall_damage: bool,
    /// Whether survival players may float in the air without being disconnected (the game's `allow-flight`).
    pub allow_flight: bool,
    /// Who fights by 1.8's rules (no attack cooldown, no sweeping, 1.8's weapon damage):
    /// "off", "1.8_players" (players whose game is 1.8) or "everyone".
    pub old_combat: String,
    /// Whether pigs, cows, sheep and chickens appear.
    pub spawn_animals: bool,
    /// Whether zombies appear at night.
    pub spawn_monsters: bool,
    /// How many animals may live near each player.
    pub animals_per_player: u32,
    /// How many monsters may hunt each player.
    pub monsters_per_player: u32,
    /// Seconds before an item lying on the ground disappears.
    pub item_despawn_seconds: u32,
    /// Let clients on other Minecraft versions join, translated to this one.
    pub multiversion: bool,
    /// Which versions may join: "*" for all, a version ("26.2"), a family
    /// ("1.21.*") or a range ("1.21.5-26.3").
    pub allowed_versions: Vec<String>,
    /// The session server used to check accounts in online mode.
    pub session_server: String,
    /// Commands players who are not operators may use. Operators (listed in
    /// `ops.txt`) and the console may use every command.
    pub public_commands: Vec<String>,
    /// Whether the commands players run are written to the console.
    pub log_commands: bool,
    /// Whether what players say is passed on as their own games signed it.
    pub signed_chat: bool,
    /// Whether what Titan's own commands answer in chat is marked with symbols (✔ ✖ » and the like).
    pub command_symbols: bool,
    /// When the whitelist is turned on with `/whitelist on`, players already
    /// online who are not on it are sent away.
    pub enforce_whitelist: bool,
    /// How far creatures and things are shown, in percent of how far the game shows each kind.
    pub entity_broadcast_range_percentage: u32,
    /// The level of an operator whose line in `ops.txt` gives none (1 to 4).
    pub op_permission_level: u8,
    /// Minutes a player may do nothing before being kicked (0 = never).
    pub player_idle_timeout: u32,
    /// How many blocks round the world's spawn only operators may build in (0 = none).
    pub spawn_protection: u32,
    /// Whether a new world starts with a chest of tools and food by the spawn.
    pub bonus_chest: bool,
    /// Whether a player who dies may only watch from then on.
    pub hardcore: bool,
    /// How many chunks round each player the world lives in: plants grow, creatures spawn.
    pub simulation_distance: u8,
    /// Whether plugins made for Paper, Spigot or Bukkit (`.jar` files in `plugins`) are run.
    pub java_plugins: bool,
    /// The Java to run them with; empty for `JAVA_HOME` or the `java` on the path.
    pub java_home: String,
    /// The most memory Java may take for them, in megabytes.
    pub java_memory_mb: u32,
    /// Further options for Java, as on its command line; they come after Titan's own, so they win.
    pub java_options: String,
    /// Lines shown above and below the player list (Tab); `\n` starts a new line.
    pub tab_header: String,
    pub tab_footer: String,
    /// A resource pack offered to everyone who joins: where to get it, its SHA-1, whether
    /// those who refuse it are sent away, and what the offer says.
    pub resource_pack: String,
    pub resource_pack_sha1: String,
    pub resource_pack_required: bool,
    pub resource_pack_prompt: String,
    /// The port of the remote console (0 = off) and its password.
    pub rcon_port: u16,
    pub rcon_password: String,
    /// The management server (see [`crate::manage`]): whether it runs, where it listens (port 0 =
    /// any that is free), its secret, whether over TLS with the certificate and key in a file,
    /// and the web pages that may come in.
    pub management_enabled: bool,
    pub management_host: String,
    pub management_port: u16,
    pub management_secret: String,
    pub management_tls: bool,
    pub management_tls_file: String,
    pub management_allowed_origins: String,
    /// Seconds between the reports of its status it sends by itself (0 = none).
    pub status_heartbeat_seconds: u32,
    /// The port server lists ask for the players and settings on (0 = off).
    pub query_port: u16,
    /// Connection ids a handshake's host may carry (`<id>@<host>` or `?_id=<id>`);
    /// when set, only those may join or see the server list. Empty = any.
    pub allowed_connection_ids: Vec<String>,
    /// Sent in the server list entry as `contact`, for those who want to reach you.
    pub status_contact_details: String,
    /// Warn in the console when the server falls this many milliseconds behind
    /// (0 turns the warning off).
    pub slow_tick_warning_ms: u64,
    /// Megabytes of disk for generated chunks kept so they are made only once
    /// (0 makes them again every time).
    pub generated_cache_mb: u64,
    /// Load the WebAssembly plugins in the `plugins` folder.
    pub plugins: bool,
    /// The plugins that may use the network (TCP, UDP and HTTP), by name; `*` for all.
    pub plugin_network: Vec<String>,
    /// The plugins that may use databases, by name; `*` for all.
    pub plugin_sql: Vec<String>,
    /// Where the plugins' SQLite files are; "" for the `plugins` folder.
    pub plugin_sql_folder: String,
    /// How many seconds plugins have to say whether a player may join.
    pub plugin_login_timeout: u8,
    /// Whether a player is let in when a plugin has not said so in time.
    pub plugin_login_timeout_lets_in: bool,
    /// Say in the console when a newer Titan release is out.
    pub update_check: bool,
    /// Where the game's "Report Bug" button (pause menu, disconnect screen) leads; "" for none.
    pub bug_report_link: String,
    /// Whether players accept a code of conduct before they come in (`codeofconduct/<language>.txt`).
    pub code_of_conduct: bool,
    /// Whether another server may send players on to this one (`/transfer`).
    pub accept_transfers: bool,
    /// Whether the server answers a server list at all.
    pub server_list: bool,
    /// Whether it answers the server lists of games before 1.7.
    pub old_server_list: bool,
    /// Whether the server list leaves out who is on (it still says how many).
    pub hide_online_players: bool,
    /// Whether players' addresses are written to the console and the log.
    pub log_ips: bool,
    /// Whether the account check also asks if a player comes from where they signed in.
    pub prevent_proxy_connections: bool,
    /// The most packets a second a player may send before being sent away (0 = no limit).
    pub rate_limit: u32,
    /// Seconds of chat, at one message a second, a player may be ahead by (0 = no limit).
    pub chat_spam_seconds: u32,
    /// The same for commands.
    pub command_spam_seconds: u32,
    /// How many blocks one change may set off through redstone; the rest is left. Below 0, any number.
    pub max_chained_neighbor_updates: i64,
    /// With `signed_chat`: whether chat that is not signed is refused.
    pub require_signed_chat: bool,
    /// Whether operators are told what commands of the console did.
    pub broadcast_console_to_ops: bool,
    /// The same for the remote console.
    pub broadcast_rcon_to_ops: bool,
    /// Whether everyone who joins is put in `default_gamemode`, whatever mode they left in.
    pub force_gamemode: bool,
    /// The operator level commands in functions run with (1 to 4).
    pub function_permission_level: u8,
    /// The id of the resource pack; empty for one made from its link.
    pub resource_pack_id: String,
    /// Data packs a new world starts with turned off.
    /// Also read as `initial_disabled_packs` or `initial-disabled-packs`, the game's own
    /// setting (a comma-separated list of names, or a TOML list).
    #[serde(alias = "initial_disabled_packs", alias = "initial-disabled-packs", deserialize_with = "read_packs")]
    pub disabled_packs: Vec<String>,
    /// Seconds with nobody on after which the world stands still (0 = never).
    pub pause_when_empty_seconds: u32,
    /// Seconds one tick may take before the server is taken to have hung, and stopped (0 = never).
    pub max_tick_seconds: u32,
    /// Whether a new world has villages, strongholds and the like.
    pub generate_structures: bool,
    /// The layers of a new flat world, as the game's `generator-settings` writes them.
    pub generator_settings: String,
    /// How far from the middle the world border can ever be, in blocks.
    pub max_world_size: u32,
    /// Whether saved chunks are waited for until they are on the disk.
    pub sync_writes: bool,
    /// How saved chunks are packed: "deflate", "lz4" or "none".
    pub region_compression: String,
}

/// Titan's own issue page, where bugs and crashes are reported.
pub const ISSUES: &str = "https://github.com/Xathr/Titan/issues";
/// Where that was for a short while, before the repository was public. A file that still has
/// it is read as having the issue page.
const OLD_ISSUES: &str = "https://thetitanproject.dev/titan/docs/troubleshooting/";

/// What players who are not operators may use, unless `titan.toml` says otherwise.
pub const PUBLIC_COMMANDS: [&str; 13] = ["help", "list", "me", "msg", "tell", "w", "r", "ping", "version", "plugins", "tps", "mspt", "uptime"];

impl Default for Config {
    fn default() -> Self {
        Self {
            address: IpAddr::from([0, 0, 0, 0]),
            port: 25565,
            motd: "&#9b6bff&lT&#9086fb&lI&#85a0f8&lT&#7abbf4&lA&#6fd6f0&lN &#98a4b5Minecraft server\n&#c9a3ffLight, fast and true to the game".to_owned(),
            max_players: 20,
            worker_threads: 0,
            view_distance: 8,
            world_dir: PathBuf::from("world"),
            autosave_seconds: 30,
            world_type: "vanilla".to_owned(),
            generation_threads: 0,
            seed: 0,
            experiments: Vec::new(),
            compression_threshold: 256,
            compress_local: false,
            online_mode: true,
            forwarding_secret: String::new(),
            bungeecord: false,
            whitelist: false,
            pvp: true,
            default_gamemode: "survival".to_owned(),
            difficulty: "normal".to_owned(),
            hunger: true,
            fall_damage: true,
            allow_flight: false,
            old_combat: "off".to_owned(),
            spawn_animals: true,
            spawn_monsters: true,
            animals_per_player: 10,
            monsters_per_player: 70,
            item_despawn_seconds: 300,
            multiversion: false,
            allowed_versions: vec!["*".to_owned()],
            session_server: "https://sessionserver.mojang.com".to_owned(),
            public_commands: PUBLIC_COMMANDS.iter().map(|c| (*c).to_owned()).collect(),
            log_commands: true,
            signed_chat: false,
            command_symbols: true,
            enforce_whitelist: true,
            entity_broadcast_range_percentage: 100,
            op_permission_level: 4,
            player_idle_timeout: 0,
            spawn_protection: 0,
            bonus_chest: false,
            hardcore: false,
            simulation_distance: 10,
            java_plugins: false,
            java_home: String::new(),
            java_memory_mb: 512,
            java_options: String::new(),
            tab_header: String::new(),
            tab_footer: String::new(),
            resource_pack: String::new(),
            resource_pack_sha1: String::new(),
            resource_pack_required: false,
            resource_pack_prompt: String::new(),
            rcon_port: 0,
            rcon_password: String::new(),
            management_enabled: false,
            management_host: "localhost".to_owned(),
            management_port: 0,
            management_secret: String::new(),
            management_tls: true,
            management_tls_file: String::new(),
            management_allowed_origins: String::new(),
            status_heartbeat_seconds: 0,
            query_port: 0,
            allowed_connection_ids: Vec::new(),
            status_contact_details: String::new(),
            slow_tick_warning_ms: 2000,
            generated_cache_mb: 256,
            plugins: true,
            update_check: true,
            bug_report_link: ISSUES.to_owned(),
            code_of_conduct: false,
            plugin_network: Vec::new(),
            plugin_sql: Vec::new(),
            plugin_sql_folder: String::new(),
            plugin_login_timeout: 5,
            plugin_login_timeout_lets_in: false,
            accept_transfers: true,
            server_list: true,
            old_server_list: true,
            hide_online_players: false,
            log_ips: true,
            prevent_proxy_connections: false,
            rate_limit: 0,
            chat_spam_seconds: 10,
            command_spam_seconds: 10,
            max_chained_neighbor_updates: 1_000_000,
            require_signed_chat: false,
            broadcast_console_to_ops: true,
            broadcast_rcon_to_ops: true,
            force_gamemode: false,
            function_permission_level: 2,
            resource_pack_id: String::new(),
            disabled_packs: Vec::new(),
            pause_when_empty_seconds: 60,
            max_tick_seconds: 60,
            generate_structures: true,
            generator_settings: String::new(),
            max_world_size: 29_999_984,
            sync_writes: true,
            region_compression: "deflate".to_owned(),
        }
    }
}

/// The server list text files were first written with, in the orange of the logo.
const OLD_MOTD: &str = "&#ffc896&lT&#fbad6a&lI&#f5873a&lT&#df6d2a&lA&#c9541a&lN &7Minecraft server\n&#ffc896Light, fast and true to the game";

/// The game's pack lists, as a TOML list or the comma-separated text `initial-*-packs` uses.
fn read_packs<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<String>, D::Error> {
    struct Given;
    impl<'de> serde::de::Visitor<'de> for Given {
        type Value = Vec<String>;
        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("a list of experiment names, or the game's comma-separated text")
        }
        fn visit_seq<A: serde::de::SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
            let mut out = Vec::new();
            while let Some(name) = seq.next_element::<String>()? {
                out.push(name);
            }
            Ok(out)
        }
        fn visit_str<E: serde::de::Error>(self, v: &str) -> Result<Self::Value, E> {
            Ok(v.split(',').map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned).collect())
        }
    }
    d.deserialize_any(Given)
}

/// A word of help for the mistakes that are easy to make in the file.
fn hint(source: &toml::de::Error) -> &'static str {
    if source.to_string().contains("invalid escape sequence") {
        "\nA backslash inside double quotes starts an escape. For a Windows path, use forward slashes (\"C:/Program Files/Java\") or single quotes ('C:\\Program Files\\Java')."
    } else {
        ""
    }
}

/// The file the running server's settings are in. (Tests have none.)
static KEPT: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();

/// Says which file [`keep`] writes to.
pub fn kept_in(path: &Path) {
    let _ = KEPT.set(path.to_owned());
}

/// Changes a setting in the file, for the next start.
pub fn keep(change: impl FnOnce(&mut Config)) {
    static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let Some(path) = KEPT.get() else { return };
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let done = std::fs::read_to_string(path).map_err(|e| e.to_string()).and_then(|text| {
        let mut config: Config = toml::from_str(&text).map_err(|e| e.to_string())?;
        change(&mut config);
        // (Nothing the next start would refuse, and never half a file.)
        config.validate().map_err(|e| e.to_string())?;
        let new = path.with_extension("toml.new");
        std::fs::write(&new, config.render()).and_then(|()| std::fs::rename(&new, path)).map_err(|e| e.to_string())
    });
    if let Err(err) = done {
        tracing::warn!("could not keep a setting in {}: {err}", path.display());
    }
}

impl Config {
    /// Loads the config at `path`. If the file does not exist, a default one is
    /// written there first so operators have something to edit.
    pub fn load_or_create(path: &Path) -> Result<Self, ConfigError> {
        let shown = path.display().to_string();
        if !path.exists() {
            let default = Self::default();
            std::fs::write(path, default.render())
                .map_err(|source| ConfigError::Write { path: shown.clone(), source })?;
            return Ok(default);
        }
        let text = std::fs::read_to_string(path)
            .map_err(|source| ConfigError::Read { path: shown.clone(), source })?;
        let mut config: Self =
            toml::from_str(&text).map_err(|source| ConfigError::Parse { path: shown.clone(), source })?;
        if config.bug_report_link == OLD_ISSUES {
            config.bug_report_link = ISSUES.to_owned();
        }
        // (One the owner wrote is left alone.)
        let recoloured = config.motd == OLD_MOTD;
        if recoloured {
            config.motd = Self::default().motd;
        }
        config.validate()?;
        // Settings added in a newer version are written into the file, with the
        // values already there kept, so the file always shows every setting.
        let missing = config.missing_from(&text);
        if !missing.is_empty() {
            match std::fs::write(path, config.render()) {
                Ok(()) => tracing::info!("Added new settings to {shown}: {}", missing.join(", ")),
                Err(err) => tracing::warn!("could not add new settings to {shown}: {err}"),
            }
        } else if recoloured && let Err(err) = std::fs::write(path, config.render()) {
            tracing::warn!("could not write the new server list text to {shown}: {err}");
        }
        Ok(config)
    }

    /// The config as a documented file, ready to edit.
    pub fn render(&self) -> String {
        let motd = toml::Value::String(self.motd.clone());
        let world = toml::Value::String(self.world_dir.display().to_string());
        format!(
            r#"# ==========================================================
#   Titan - server settings
#   Edit this file, then restart the server to apply changes.
#   Anything you delete falls back to its default.
# ==========================================================

# --- Network -----------------------------------------------

# Address to listen on. 0.0.0.0 means every network card.
address = "{address}"

# TCP port. Minecraft's default is 25565.
port = {port}

# --- Server list -------------------------------------------

# The text shown under the server name in the multiplayer list. It can have colours
# (&a green, &c red, &#ff8800 any colour by its hex number, &l bold), a second line (\n),
# and {{online}} and {{max}} for the player counts.
motd = {motd}

# How many players may be online at once (also shown in the list).
max_players = {max_players}

# false = the server does not answer the server list at all: it shows there as
# offline, and can still be joined.
server_list = {server_list}

# false = games from before 1.7, which cannot join, get no answer either.
old_server_list = {old_server_list}

# true = the list says how many are on, but not who (resting the pointer on the
# number shows nobody).
hide_online_players = {hide_online_players}

# --- Performance -------------------------------------------

# Chunks sent around each player in every direction (2 to 32).
# Lower uses less bandwidth and CPU.
view_distance = {view_distance}

# Background threads. 0 picks automatically (your CPU count, at most 2).
worker_threads = {worker_threads}

# Compress packets at least this many bytes long, for players over the
# internet (cuts their download to about a quarter).
#   -1  = off: least CPU
#   256 = on
compression_threshold = {compression}

# Also compress players on this machine or the local network. Off sends
# them plain, which saves CPU where bandwidth costs nothing.
compress_local = {compress_local}

# Seconds with nobody on after which the world stands still until somebody
# joins, which costs next to nothing. 0 = it always runs on.
pause_when_empty_seconds = {pause_when_empty_seconds}

# If one tick takes this many seconds, the server is taken to have hung: it
# says so in the log and stops, so that what started it can start it again.
# 0 = never.
max_tick_seconds = {max_tick_seconds}

# The most packets a second a player's game may send before they are sent
# away. Playing sends 20 to 60. 0 = no limit.
rate_limit = {rate_limit}

# --- Accounts ----------------------------------------------

# false = anyone can join with any name (fine for friends on a LAN).
# true  = every player is checked with Mojang, so only real accounts can
#         join, and they keep their own skin and identity. Connections are
#         encrypted. A normal build includes this.
online_mode = {online}

# Only when this server is behind a proxy (Titan Proxy or Velocity, using
# "modern" forwarding): the same secret as in the proxy's forwarding.secret
# file. The proxy then checks accounts, whatever online_mode says, and players
# can ONLY join through the proxy. Leave empty for a server on its own.
forwarding_secret = {forwarding_secret}

# true = this server is behind BungeeCord, Waterfall or another proxy using
# the old "legacy" forwarding: the proxy says who each player is and where
# they come from. This way has no secret, so ANYONE who can reach this
# server's port directly can pose as any player: close the port to everything
# but the proxy. Prefer forwarding_secret above where the proxy offers it.
bungeecord = {bungeecord}

# true = with online_mode, Mojang is also asked whether the player comes from
# the address they signed in at. That turns away many who use a VPN or proxy.
prevent_proxy_connections = {prevent_proxy_connections}

# Whether another server may send its players here with /transfer. (The game's
# own server starts with this off.)
accept_transfers = {accept_transfers}

# false = players' addresses are left out of the console and the log.
log_ips = {log_ips}

# true = only names listed in whitelist.txt may join (one per line).
# Names in banned.txt can never join. Restart after editing either file.
whitelist = {whitelist}

# --- Play --------------------------------------------------

# true = survival players can hurt each other.
pvp = {pvp}

# The game mode a player gets the first time they join:
# "survival", "creative", "adventure" or "spectator".
# Players who have joined before keep the mode they had (/gamemode changes it).
default_gamemode = "{default_gamemode}"

# true = everyone is put in default_gamemode each time they join.
force_gamemode = {force_gamemode}

# "peaceful", "easy", "normal" or "hard": how hard monsters hit, whether
# hunger can kill, and on peaceful no monsters at all. A change here is used
# at the next start; /difficulty changes it straight away.
difficulty = "{difficulty}"

# false = survival players never get hungry.
hunger = {hunger}

# false = falling never hurts.
fall_damage = {fall_damage}

# true = survival players may hover in the air (with a mod or a flying cheat)
# without being disconnected after four seconds, as the game's allow-flight.
allow_flight = {allow_flight}

# Who fights by Minecraft 1.8's rules: every hit at full strength however fast
# you click, no sweeping, critical hits while sprinting, and 1.8's damage for
# swords, axes, pickaxes and shovels. "off" (the current game for everyone),
# "1.8_players" (only players whose game is 1.8; needs multiversion here or on
# Titan Proxy) or "everyone".
old_combat = "{old_combat}"

# Seconds before an item lying on the ground disappears (300 = 5 minutes).
# Lower keeps busy servers lighter.
item_despawn_seconds = {item_despawn}

# --- Mobs --------------------------------------------------

# Whether pigs, cows, sheep and chickens appear.
spawn_animals = {spawn_animals}

# Whether zombies appear at night.
spawn_monsters = {spawn_monsters}

# The most animals and monsters in the chunks round each player (the game's own
# numbers are 10 and 70). They come as fast as in the game until the number is
# reached. Lower uses less CPU.
animals_per_player = {animals}
monsters_per_player = {monsters}

# --- Other Minecraft versions ------------------------------

# true  = players on other versions (1.8 to 26.3) can join; what they send
#         and receive is translated. Things their version does not have show
#         as the nearest thing it does.
# false = only Minecraft 26.4.1 can join. This is the default.
multiversion = {multiversion}

# Which versions may join when multiversion is on. Each entry is "*" (all),
# a version ("26.2"), a family ("1.21.*") or a range ("1.21.5-26.3").
allowed_versions = {allowed_versions}

# Where accounts are checked in online mode. Leave this alone unless you
# know why you are changing it.
session_server = {session}

# --- Commands and admin ------------------------------------

# Commands every player may use. Operators may use them all; make someone an
# operator by typing "op <name>" in the server console (they are kept in
# ops.txt). The console may always use every command.
public_commands = {public_commands}

# true = write each command players run to the console.
log_commands = {log_commands}

# true = what Titan's own commands answer in chat takes the look of Titan's
# site: violet and ice blue, with a symbol before each kind of line (✦ a
# heading, ✖ a problem, • a line of help). false = plain lines in the game's
# own colours. The console is always plain.
command_symbols = {command_symbols}

# true = chat is passed on as each player's own game signed it, so other
# players' games show it as theirs and unaltered (and it can be reported, as
# on the game's own server). false = chat goes out as plain messages from the
# server. Players whose key the account service has not signed (an offline
# server's, or an older game's) are heard either way, unsigned.
signed_chat = {signed_chat}

# true = with signed_chat and online_mode, words that are not signed are refused.
# Players on other versions of the game cannot sign, so they cannot chat then.
require_signed_chat = {require_signed_chat}

# How far ahead a player may get in chat, and with commands, before they are sent
# away for spamming. Each message counts as one second, so 10 allows nine at once.
# Operators are let off. 0 = no limit.
chat_spam_seconds = {chat_spam_seconds}
command_spam_seconds = {command_spam_seconds}

# How many redstone parts one change may set off, one after another. Beyond that the
# rest is skipped and the console says where, so a machine gone wild cannot hold the
# server up for ever. -1 = no limit.
max_chained_neighbor_updates = {max_chained_neighbor_updates}

# Whether operators who are on are told, in grey, what commands typed in the
# console did, and the same for the remote console.
broadcast_console_to_ops = {broadcast_console_to_ops}
broadcast_rcon_to_ops = {broadcast_rcon_to_ops}

# true = turning the whitelist on with "/whitelist on" sends away players
# who are online but not on it.
enforce_whitelist = {enforce_whitelist}

# What an operator may do when their line in ops.txt gives no level of its
# own ("Name 2"): 2 = the game's commands, 3 = also kick, ban and make
# operators, 4 = also stop the server and save. (1 does none of these.)
op_permission_level = {op_permission_level}

# What the commands in a data pack's functions may do, by the same levels.
function_permission_level = {function_permission_level}

# Minutes a player may do nothing before they are kicked. 0 = never.
player_idle_timeout = {player_idle_timeout}

# How many blocks out from the world's spawn point only operators may place,
# break and use blocks (the game's own server uses 16). 0 = no protection.
# As in the game, it only applies once the server has an operator.
spawn_protection = {spawn_protection}

# true = when a NEW world is made, a chest with a few tools, some wood and
# food stands by the spawn, with torches round it (the game's "bonus chest").
# It does nothing for a world that already exists.
bonus_chest = {bonus_chest}

# true = hardcore: a player who dies cannot come back to life, and may only
# watch as a spectator. Hearts are drawn the hardcore way. The game's own
# hardcore worlds are also locked to difficulty = "hard"; set that yourself.
hardcore = {hardcore}

# How many chunks round each player the world is alive in: crops grow,
# water flows on, creatures spawn. Chunks further off (out to view_distance)
# are shown but stand still. Lower it to save CPU. 2 to 32.
simulation_distance = {simulation_distance}

# How far creatures, players and things are shown, in percent of how far the game
# shows each kind (a zombie 128 blocks, an arrow 64). From 10 to 1000. Less saves
# traffic. Nobody sees any of them further than their chunks go.
entity_broadcast_range_percentage = {entity_broadcast_range_percentage}

# true = plugins made for Paper, Spigot or Bukkit are run: put their .jar
# files in the plugins folder, beside Titan's own. This needs Java 25 or
# newer on this computer, and takes more memory (Java's own, and each
# plugin's). Java is only started when there is a .jar to run. It is a start:
# plugins that only use commands, chat, joining and leaving, and timers work;
# those that reach into the game's own code do not.
java_plugins = {java_plugins}

# Where that Java is, if not the one a terminal runs: the folder holding its
# bin folder. On Windows write it with forward slashes or in single quotes:
# "C:/Program Files/Java/jdk-25" or 'C:\Program Files\Java\jdk-25'. "" = find it.
java_home = {java_home}

# The most memory Java may take for the plugins, in megabytes.
java_memory_mb = {java_memory_mb}

# More options for Java, with spaces between, as on its command line. Titan
# starts Java set for little memory and a quick start. A server whose plugins
# do heavy work (very large WorldEdit edits, say) may run them faster, for more
# memory, with "-XX:TieredStopAtLevel=4".
java_options = {java_options}

# Text above and below the list of players shown while Tab is held. Colour
# codes work, and \\n starts a new line. "" = nothing.
tab_header = {tab_header}
tab_footer = {tab_footer}

# A resource pack offered to everyone who joins. resource_pack is the link
# to its .zip ("" = none); resource_pack_sha1 is the SHA-1 of that file (40
# letters and digits), so games need not download it twice.
# resource_pack_required = true sends away players who refuse it, and
# resource_pack_prompt is what the offer says ("" = the game's own words).
resource_pack = {resource_pack}
resource_pack_sha1 = {resource_pack_sha1}
resource_pack_required = {resource_pack_required}
resource_pack_prompt = {resource_pack_prompt}

# The id games know the pack by, such as "2f1c6c4e-8b0a-4a57-9d3e-5a1b7c9d0e2f".
# "" = one is made from the link.
resource_pack_id = {resource_pack_id}

# The remote console (RCON), which hosting panels use to run commands.
# rcon_port = 0 turns it off. It only starts with a password set, and
# whoever has the password can do anything the console can: keep the port
# closed to the internet.
rcon_port = {rcon_port}
rcon_password = {rcon_password}

# The game's management server, through which other programs look after this one:
# players, bans, the whitelist, operators, game rules and most settings here.
# management_port = 0 takes any port that is free (the console says which).
# Whoever has the secret (40 letters and digits, made for you if empty) can do all
# of that. management_tls = true needs management_tls_file: a PEM file with your
# certificate and its private key. Without it, keep management_host "localhost".
# Web pages only get in from the addresses in management_allowed_origins, such as
# "https://panel.example.com" (commas between several).
management_enabled = {management_enabled}
management_host = {management_host}
management_port = {management_port}
management_secret = {management_secret}
management_tls = {management_tls}
management_tls_file = {management_tls_file}
management_allowed_origins = {management_allowed_origins}

# How often it reports the server's status by itself, in seconds. 0 = never.
status_heartbeat_seconds = {status_heartbeat_seconds}

# The port server lists ask for players and settings on (the game's
# "query"). 0 = off.
query_port = {query_port}

# Connection ids that may join: the id in a server address of the form
# <id>@<host>, or in a ?_id=<id> property. Empty (the usual) lets everyone in.
allowed_connection_ids = {allowed_connection_ids}

# Sent in the server list entry as "contact", for those who want to reach you.
# "" = nothing.
status_contact_details = {status_contact_details}

# Warn in the console ("Can't keep up!") when the server falls this many
# milliseconds behind. 0 = never warn.
slow_tick_warning_ms = {slow_tick}

# Megabytes of disk for chunks the world generator made, kept so each is made
# only once (about 6 KB a chunk; making one again costs far more CPU than
# reading it). 0 = keep none.
generated_cache_mb = {generated_cache_mb}

# true = load the WebAssembly plugins (.wasm files) in the plugins folder.
# How to write one: docs/PLUGINS.md in Titan's source.
plugins = {plugins}

# The plugins allowed to use the network: to connect out, listen for
# connections, send and receive over UDP and make web requests. By name (the
# file name without .wasm), for example ["discord-bridge"]; ["*"] for all.
# Others are refused. Only allow plugins you trust: a plugin with the network
# can send what it sees anywhere.
plugin_network = {plugin_network}

# The plugins allowed to use databases: SQLite files, MySQL, MariaDB and
# PostgreSQL. By name as above, for example ["punishments", "permissions"].
plugin_sql = {plugin_sql}

# The folder the plugins' SQLite files are kept in. "" = the plugins folder. Give
# a server and Titan Proxy on the same computer the same folder to share them.
plugin_sql_folder = {plugin_sql_folder}

# How many seconds (1 to 20) a plugin that checks players as they join, such as
# one for bans, has to answer.
plugin_login_timeout = {plugin_login_timeout}

# What happens to a player when it has not: false = they are turned away and
# asked to try again, true = they are let in.
plugin_login_timeout_lets_in = {plugin_login_timeout_lets_in}

# true = at start-up, ask Titan's website whether a newer release is out, and say
# so in the console. Nothing about the server is sent.
update_check = {update_check}

# Where the game's "Report Bug" button leads: shown in the pause menu (Esc) and
# on the screen a player sees when the server disconnects or crashes (games
# from 1.21). "" = no button.
bug_report_link = {bug_report_link}

# true = players are shown a code of conduct they must accept before they come
# in (games from 1.21.9; those from 1.21.6 see it as a dialog). Put the text in
# the folder "codeofconduct" beside this file, one file for each language:
# en_us.txt, de_de.txt and so on. Players whose language has none get en_us.
code_of_conduct = {code_of_conduct}

# --- World -------------------------------------------------

# Folder the world is saved in. Leave it as "" to never save
# (everything is lost when the server stops).
world_dir = {world}

# Seconds between automatic saves of changed chunks.
# 0 saves only when the server stops.
autosave_seconds = {autosave}

# true = a save waits until the disk has the chunks, so that a power cut cannot
# harm the world. false saves faster and can.
sync_writes = {sync_writes}

# How saved chunks are packed: "deflate" (small), "lz4" (quicker, larger) or
# "none". Chunks packed any of these ways are always read.
region_compression = {region_compression}

# The farthest the world border can be from the middle of the world, in blocks.
max_world_size = {max_world_size}

# What a NEW world looks like (an existing world keeps its own):
#   "vanilla"      = Minecraft's own world generator: the same land, caves,
#                    structures and everything else as the real game makes
#                    from the same seed
#   "amplified"    = the game's amplified world: towering mountains and deep
#                    valleys (heavier to generate)
#   "large_biomes" = the game's large biomes world: every biome four times
#                    as wide
#   "terrain"      = Titan's own simpler hills, seas, caves and trees
#   "flat"         = an endless flat grass plain with nothing on it
#   "superflat"    = the game's flat world: the same plain, with villages
#                    and strongholds
#   "debug"        = the game's debug world: one chunk showing every block
#   "single_biome:plains" = flat land in one biome (any biome name)
world_type = "{world_type}"

# The layers of a NEW flat world (world_type "flat" or "superflat"), from the
# bottom up, as the game's generator-settings writes them. In single quotes:
#   '{{"layers":[{{"block":"bedrock","height":1}},{{"block":"sand","height":9}}],"biome":"desert"}}'
# "features":true and "lakes":true add what grows there, and lakes. Every
# structure that suits the biome is built; "structure_overrides":[] leaves them
# out, and ["villages"] has only those. "" = the usual grass.
generator_settings = {generator_settings}

# false = a NEW world has no villages, strongholds, mineshafts or other structures.
generate_structures = {generate_structures}

# Data packs (in the world's datapacks folder) a NEW world starts with turned off,
# by the names of their files (the game's "initial-disabled-packs").
# /datapack enable turns one on.
disabled_packs = {disabled_packs}

# How many threads make new terrain. 0 = three quarters of the cores (at least 1),
# which loads quickly and keeps ticks steady. More loads chunks faster but can
# make the server lag while players explore.
generation_threads = {gen_threads}

# Number that decides the terrain; the same seed gives the same world.
# 0 picks a random one when the world is first made.
seed = {seed}

# Experiments of the game to have on, by name, as a new world's settings offer them
# (the game's "initial-enabled-packs"; a world made with one in the game has it here too).
# Titan has:
#   "minecart_improvements" = minecarts take bends and slopes better, and the game
#                    rule max_minecart_speed (1 to 1000, usually 8) sets how fast
#                    they go
#   "redstone_experiments" = redstone dust settles from the source outwards, always in
#                    the same order
#   "trade_rebalance" = villagers trade by the biome they are from, for enchanted
#                    books above all
# For example: experiments = ["minecart_improvements", "trade_rebalance"]
experiments = {experiments}
"#,
            address = self.address,
            port = self.port,
            motd = motd,
            max_players = self.max_players,
            view_distance = self.view_distance,
            worker_threads = self.worker_threads,
            compression = self.compression_threshold,
            compress_local = self.compress_local,
            online = self.online_mode,
            forwarding_secret = toml::Value::String(self.forwarding_secret.clone()),
            bungeecord = self.bungeecord,
            whitelist = self.whitelist,
            pvp = self.pvp,
            default_gamemode = self.default_gamemode,
            difficulty = self.difficulty,
            hunger = self.hunger,
            fall_damage = self.fall_damage,
            allow_flight = self.allow_flight,
            old_combat = self.old_combat,
            item_despawn = self.item_despawn_seconds,
            spawn_animals = self.spawn_animals,
            spawn_monsters = self.spawn_monsters,
            animals = self.animals_per_player,
            monsters = self.monsters_per_player,
            multiversion = self.multiversion,
            allowed_versions = toml::Value::Array(self.allowed_versions.iter().cloned().map(toml::Value::String).collect()),
            session = toml::Value::String(self.session_server.clone()),
            world = world,
            autosave = self.autosave_seconds,
            world_type = self.world_type,
            seed = self.seed,
            experiments = toml::Value::Array(self.experiments.iter().cloned().map(toml::Value::String).collect()),
            gen_threads = self.generation_threads,
            public_commands = toml::Value::Array(self.public_commands.iter().cloned().map(toml::Value::String).collect()),
            log_commands = self.log_commands,
            signed_chat = self.signed_chat,
            command_symbols = self.command_symbols,
            enforce_whitelist = self.enforce_whitelist,
            entity_broadcast_range_percentage = self.entity_broadcast_range_percentage,
            op_permission_level = self.op_permission_level,
            player_idle_timeout = self.player_idle_timeout,
            spawn_protection = self.spawn_protection,
            bonus_chest = self.bonus_chest,
            hardcore = self.hardcore,
            simulation_distance = self.simulation_distance,
            java_plugins = self.java_plugins,
            java_home = toml::Value::String(self.java_home.clone()),
            java_memory_mb = self.java_memory_mb,
            java_options = toml::Value::String(self.java_options.clone()),
            tab_header = toml::Value::String(self.tab_header.clone()),
            tab_footer = toml::Value::String(self.tab_footer.clone()),
            resource_pack = toml::Value::String(self.resource_pack.clone()),
            resource_pack_sha1 = toml::Value::String(self.resource_pack_sha1.clone()),
            resource_pack_required = self.resource_pack_required,
            resource_pack_prompt = toml::Value::String(self.resource_pack_prompt.clone()),
            rcon_port = self.rcon_port,
            rcon_password = toml::Value::String(self.rcon_password.clone()),
            management_enabled = self.management_enabled,
            management_host = toml::Value::String(self.management_host.clone()),
            management_port = self.management_port,
            management_secret = toml::Value::String(self.management_secret.clone()),
            management_tls = self.management_tls,
            management_tls_file = toml::Value::String(self.management_tls_file.clone()),
            management_allowed_origins = toml::Value::String(self.management_allowed_origins.clone()),
            status_heartbeat_seconds = self.status_heartbeat_seconds,
            query_port = self.query_port,
            allowed_connection_ids = toml::Value::Array(self.allowed_connection_ids.iter().cloned().map(toml::Value::String).collect()),
            status_contact_details = toml::Value::String(self.status_contact_details.clone()),
            slow_tick = self.slow_tick_warning_ms,
            generated_cache_mb = self.generated_cache_mb,
            plugins = self.plugins,
            plugin_network = toml::Value::Array(self.plugin_network.iter().cloned().map(toml::Value::String).collect()),
            plugin_sql = toml::Value::Array(self.plugin_sql.iter().cloned().map(toml::Value::String).collect()),
            plugin_sql_folder = toml::Value::String(self.plugin_sql_folder.clone()),
            plugin_login_timeout = self.plugin_login_timeout,
            plugin_login_timeout_lets_in = self.plugin_login_timeout_lets_in,
            update_check = self.update_check,
            bug_report_link = toml::Value::String(self.bug_report_link.clone()),
            code_of_conduct = self.code_of_conduct,
            accept_transfers = self.accept_transfers,
            server_list = self.server_list,
            old_server_list = self.old_server_list,
            hide_online_players = self.hide_online_players,
            log_ips = self.log_ips,
            prevent_proxy_connections = self.prevent_proxy_connections,
            rate_limit = self.rate_limit,
            chat_spam_seconds = self.chat_spam_seconds,
            command_spam_seconds = self.command_spam_seconds,
            max_chained_neighbor_updates = self.max_chained_neighbor_updates,
            require_signed_chat = self.require_signed_chat,
            broadcast_console_to_ops = self.broadcast_console_to_ops,
            broadcast_rcon_to_ops = self.broadcast_rcon_to_ops,
            force_gamemode = self.force_gamemode,
            function_permission_level = self.function_permission_level,
            resource_pack_id = toml::Value::String(self.resource_pack_id.clone()),
            disabled_packs = toml::Value::Array(self.disabled_packs.iter().cloned().map(toml::Value::String).collect()),
            pause_when_empty_seconds = self.pause_when_empty_seconds,
            max_tick_seconds = self.max_tick_seconds,
            generate_structures = self.generate_structures,
            generator_settings = toml::Value::String(self.generator_settings.clone()),
            max_world_size = self.max_world_size,
            sync_writes = self.sync_writes,
            region_compression = toml::Value::String(self.region_compression.clone()),
        )
    }

    /// The settings a file does not mention.
    fn missing_from(&self, text: &str) -> Vec<String> {
        let Ok(toml::Value::Table(have)) = toml::from_str::<toml::Value>(text) else { return Vec::new() };
        let Ok(toml::Value::Table(all)) = toml::Value::try_from(self) else { return Vec::new() };
        all.keys().filter(|key| !have.contains_key(*key)).cloned().collect()
    }

    /// Whether a command may be used by players who are not operators.
    pub fn is_public(&self, command: &str) -> bool {
        self.public_commands.iter().any(|c| c.trim_start_matches('/').eq_ignore_ascii_case(command))
    }

    /// `default_gamemode` as the game's number for it.
    pub fn default_game_mode(&self) -> Option<i32> {
        ["survival", "creative", "adventure", "spectator"].iter().position(|m| *m == self.default_gamemode).map(|i| i as i32)
    }

    /// The kind of world a new one is: `world_type`, with the layers of `generator_settings` where that is flat.
    pub fn world_kind(&self) -> crate::terrain::Kind {
        use crate::terrain::Kind;
        let kind = Kind::parse(&self.world_type).unwrap_or(Kind::Terrain);
        if matches!(kind, Kind::Flat | Kind::Superflat) && !self.generator_settings.trim().is_empty() { Kind::written(&self.generator_settings).unwrap_or(kind) } else { kind }
    }

    /// Whether words that are not signed are refused.
    pub fn needs_signatures(&self) -> bool {
        self.signed_chat && self.require_signed_chat && self.online_mode
    }

    /// Resolves `worker_threads`, applying the automatic default.
    pub fn effective_worker_threads(&self) -> usize {
        match self.worker_threads {
            0 => std::thread::available_parallelism().map_or(1, |n| n.get()).min(2),
            n => n,
        }
    }

    fn validate(&self) -> Result<(), ConfigError> {
        if !(-1..=1_000_000).contains(&self.compression_threshold) {
            return Err(ConfigError::Invalid("compression_threshold must be -1 (off) or at least 0".into()));
        }
        if crate::terrain::Kind::parse(&self.world_type).is_none() {
            return Err(ConfigError::Invalid("world_type must be \"vanilla\", \"amplified\", \"large_biomes\", \"terrain\", \"flat\", \"superflat\", \"debug\", \"single_biome:<biome>\", \"flat_level_preset:<name>\" or \"world_preset:<name>\"".into()));
        }
        if !crate::gamerules::DIFFICULTIES.contains(&self.difficulty.as_str()) {
            return Err(ConfigError::Invalid("difficulty must be \"peaceful\", \"easy\", \"normal\" or \"hard\"".into()));
        }
        if self.port == 0 {
            return Err(ConfigError::Invalid("port must not be 0".into()));
        }
        if !(2..=32).contains(&self.simulation_distance) {
            return Err(ConfigError::Invalid("simulation_distance must be between 2 and 32".into()));
        }
        if !(10..=1000).contains(&self.entity_broadcast_range_percentage) {
            return Err(ConfigError::Invalid("entity_broadcast_range_percentage must be from 10 to 1000".into()));
        }
        if !(1..=20).contains(&self.plugin_login_timeout) {
            return Err(ConfigError::Invalid("plugin_login_timeout must be between 1 and 20".into()));
        }
        if !(2..=32).contains(&self.view_distance) {
            return Err(ConfigError::Invalid("view_distance must be between 2 and 32".into()));
        }
        if !matches!(self.old_combat.as_str(), "off" | "1.8_players" | "everyone") {
            return Err(ConfigError::Invalid("old_combat must be \"off\", \"1.8_players\" or \"everyone\"".into()));
        }
        if !(1..=4).contains(&self.op_permission_level) {
            return Err(ConfigError::Invalid("op_permission_level must be from 1 to 4".into()));
        }
        if !self.resource_pack_sha1.is_empty() && (self.resource_pack_sha1.len() != 40 || !self.resource_pack_sha1.bytes().all(|b| b.is_ascii_hexdigit())) {
            return Err(ConfigError::Invalid("resource_pack_sha1 must be 40 letters and digits, or empty".into()));
        }
        if !self.management_secret.is_empty() && (self.management_secret.len() != 40 || !self.management_secret.bytes().all(|b| b.is_ascii_alphanumeric())) {
            return Err(ConfigError::Invalid("management_secret must be 40 letters and digits, or empty to have one made".into()));
        }
        if !(1..=4).contains(&self.function_permission_level) {
            return Err(ConfigError::Invalid("function_permission_level must be from 1 to 4".into()));
        }
        if !self.resource_pack_id.is_empty() && uuid::Uuid::parse_str(&self.resource_pack_id).is_err() {
            return Err(ConfigError::Invalid("resource_pack_id must be a UUID such as \"2f1c6c4e-8b0a-4a57-9d3e-5a1b7c9d0e2f\", or empty".into()));
        }
        if crate::nbt::packing_of(&self.region_compression).is_none() {
            return Err(ConfigError::Invalid("region_compression must be \"deflate\", \"lz4\" or \"none\"".into()));
        }
        if !(1..=29_999_984).contains(&self.max_world_size) {
            return Err(ConfigError::Invalid("max_world_size must be from 1 to 29999984".into()));
        }
        if !self.generator_settings.trim().is_empty() && crate::terrain::Kind::written(&self.generator_settings).is_none() {
            return Err(ConfigError::Invalid("generator_settings must be JSON with a list of layers, each with a \"block\" there is and a \"height\"".into()));
        }
        if self.default_game_mode().is_none() {
            return Err(ConfigError::Invalid("default_gamemode must be \"survival\", \"creative\", \"adventure\" or \"spectator\"".into()));
        }
        if self.item_despawn_seconds == 0 {
            return Err(ConfigError::Invalid("item_despawn_seconds must be at least 1".into()));
        }
        if self.animals_per_player > 100 || self.monsters_per_player > 100 {
            return Err(ConfigError::Invalid("animals_per_player and monsters_per_player must be at most 100".into()));
        }
        if self.max_players == 0 {
            return Err(ConfigError::Invalid("max_players must be at least 1".into()));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_written_file_reads_back_the_same() {
        let config = Config { motd: "Say \"hi\" \\ there".into(), port: 30000, compression_threshold: 256, ..Config::default() };
        let text = config.render();
        assert!(text.contains("# ====") && text.contains("compression_threshold = 256"));
        let back: Config = toml::from_str(&text).unwrap();
        assert_eq!(back.motd, config.motd);
        assert_eq!((back.port, back.compression_threshold), (30000, 256));
        assert_eq!(back.world_dir, config.world_dir);
        assert_eq!(toml::to_string(&back).unwrap(), toml::to_string(&config).unwrap());
        let dir = tempfile_dir("written");
        let path = dir.join("titan.toml");
        let made = Config::load_or_create(&path).unwrap();
        assert_eq!(made.port, 25565);
        assert!(std::fs::read_to_string(&path).unwrap().starts_with("# ====="));
        let _ = std::fs::remove_dir_all(dir);
    }

    fn tempfile_dir(whose: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("titan-config-test-{whose}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn new_settings_are_added_to_an_old_file() {
        let dir = tempfile_dir("upgrade");
        let path = dir.join("titan.toml");
        std::fs::write(&path, "port = 30001\nmotd = \"Old\"\n").unwrap();
        let config = Config::load_or_create(&path).unwrap();
        assert_eq!(config.port, 30001);
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("port = 30001") && text.contains("motd = \"Old\"") && text.contains("public_commands = ["), "{text}");
        assert!(config.missing_from(&text).is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_old_server_list_text_takes_the_new_colours() {
        let dir = tempfile_dir("motd");
        let path = dir.join("titan.toml");
        std::fs::write(&path, Config { motd: OLD_MOTD.to_owned(), port: 30002, ..Config::default() }.render()).unwrap();
        let config = Config::load_or_create(&path).unwrap();
        assert_eq!((config.motd.as_str(), config.port), (Config::default().motd.as_str(), 30002));
        let written: Config = toml::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!((written.motd, written.port), (config.motd, 30002));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_old_bug_report_link_becomes_the_new_one() {
        let dir = tempfile_dir("report");
        let path = dir.join("titan.toml");
        std::fs::write(&path, format!("bug_report_link = \"{OLD_ISSUES}\"\n")).unwrap();
        assert_eq!(Config::load_or_create(&path).unwrap().bug_report_link, ISSUES);
        // One the owner chose is left alone, an empty one too.
        std::fs::write(&path, "bug_report_link = \"https://example.com/bugs\"\n").unwrap();
        assert_eq!(Config::load_or_create(&path).unwrap().bug_report_link, "https://example.com/bugs");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn partial_file_falls_back_to_defaults() {
        let config: Config = toml::from_str("port = 30000").unwrap();
        assert_eq!(config.port, 30000);
        assert_eq!(config.max_players, 20);
    }

    #[test]
    fn view_distance_is_bounded() {
        for bad in [0, 1, 33] {
            let config: Config = toml::from_str(&format!("view_distance = {bad}")).unwrap();
            assert!(config.validate().is_err(), "{bad}");
        }
        let ok: Config = toml::from_str("view_distance = 12").unwrap();
        assert!(ok.validate().is_ok());
    }

    #[test]
    fn worker_threads_default_to_a_small_pool() {
        let auto = Config::default().effective_worker_threads();
        assert!((1..=2).contains(&auto), "{auto}");
        let chosen = Config { worker_threads: 6, ..Config::default() };
        assert_eq!(chosen.effective_worker_threads(), 6, "an explicit setting is respected");
    }

    #[test]
    fn saving_defaults_and_overrides() {
        let config: Config = toml::from_str("").unwrap();
        assert_eq!((config.world_dir.as_path(), config.autosave_seconds), (Path::new("world"), 30));
        let config: Config = toml::from_str("world_dir = \"\"\nautosave_seconds = 0").unwrap();
        assert!(config.world_dir.as_os_str().is_empty());
        assert_eq!(config.autosave_seconds, 0);
    }

    #[test]
    fn zero_port_is_rejected() {
        let config: Config = toml::from_str("port = 0").unwrap();
        assert!(config.validate().is_err());
    }

    #[test]
    fn initial_enabled_packs_is_read_as_experiments() {
        let from_list: Config = toml::from_str("experiments = [\"minecart_improvements\", \"trade_rebalance\"]").unwrap();
        let from_game: Config = toml::from_str("initial_enabled_packs = \"minecraft:minecart_improvements, minecraft:trade_rebalance\"\n").unwrap();
        let from_hyphen: Config = toml::from_str("initial-enabled-packs = \"minecart_improvements\"").unwrap();
        assert_eq!(from_list.experiments, ["minecart_improvements", "trade_rebalance"]);
        assert_eq!(from_game.experiments, ["minecraft:minecart_improvements", "minecraft:trade_rebalance"]);
        assert_eq!(from_hyphen.experiments, ["minecart_improvements"]);
        assert_eq!(crate::gamerules::experiments_of(None, &from_game), ["minecraft:minecart_improvements", "minecraft:trade_rebalance"]);
        let from_disabled: Config = toml::from_str("initial_disabled_packs = \"vanilla,minecraft:redstone_experiments\"\n").unwrap();
        let from_disabled_hyphen: Config = toml::from_str("initial-disabled-packs = [\"vanilla\"]\n").unwrap();
        assert_eq!(from_disabled.disabled_packs, ["vanilla", "minecraft:redstone_experiments"]);
        assert_eq!(from_disabled_hyphen.disabled_packs, ["vanilla"]);
    }

    #[test]
    fn the_settings_added_last_are_written_read_and_checked() {
        let config = Config {
            generator_settings: r#"{"layers":[{"block":"bedrock","height":1}],"biome":"plains"}"#.into(),
            world_type: "flat".into(),
            region_compression: "lz4".into(),
            disabled_packs: vec!["a.zip".into(), "b c".into()],
            pause_when_empty_seconds: 0,
            hide_online_players: true,
            ..Config::default()
        };
        let back: Config = toml::from_str(&config.render()).unwrap();
        assert_eq!(back.render(), config.render());
        assert_eq!((&back.disabled_packs, &back.generator_settings, back.pause_when_empty_seconds, back.hide_online_players), (&config.disabled_packs, &config.generator_settings, 0, true));
        assert!(back.validate().is_ok() && back.world_kind().settings_written().is_some());
        assert!(Config::default().validate().is_ok());
        let wrong: [fn(&mut Config); 6] = [
            |c| c.function_permission_level = 5,
            |c| c.region_compression = "zip".into(),
            |c| c.resource_pack_id = "pack".into(),
            |c| c.max_world_size = 0,
            |c| c.generator_settings = "2;7,2x3,2;1".into(),
            |c| c.generator_settings = r#"{"layers":[{"block":"no_such_block","height":1}]}"#.into(),
        ];
        for (i, change) in wrong.iter().enumerate() {
            let mut c = Config::default();
            change(&mut c);
            assert!(c.validate().is_err(), "{i}");
        }
        // Signatures are only asked for where they can be checked.
        let c = Config { require_signed_chat: true, signed_chat: true, online_mode: false, ..Config::default() };
        assert!(!c.needs_signatures() && Config { online_mode: true, ..c }.needs_signatures());
    }
}
