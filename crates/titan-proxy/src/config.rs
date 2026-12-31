//! Settings, read from `titan-proxy.toml` beside the program.

use std::collections::BTreeMap;
use std::path::Path;

use serde::Deserialize;

/// How a server behind the proxy is told who a player really is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Forwarding {
    /// Signed with the shared secret. Titan, Paper and its forks (Folia, Purpur, ...).
    Modern,
    /// Packed into the handshake, unsigned. Spigot and other BungeeCord-style servers.
    Legacy,
    /// The legacy way, with the secret added as a BungeeGuard token.
    Bungeeguard,
    /// Nothing is passed on: the server sees the proxy's address and its own idea of the UUID.
    None,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub bind: String,
    pub motd: String,
    pub max_players: u32,
    pub online_mode: bool,
    pub session_server: String,
    pub prevent_proxy_connections: bool,
    pub forwarding: Forwarding,
    pub forwarding_secret_file: String,
    pub compression_threshold: i32,
    pub compression_level: u32,
    pub compress_local: bool,
    /// Translate players on other versions to 26.4.1, so the servers behind need only that.
    pub multiversion: bool,
    /// The versions translated when `multiversion` is on.
    pub allowed_versions: Vec<String>,
    pub max_connections_per_ip: u32,
    pub new_connections_per_ip: u32,
    pub admins: Vec<String>,
    pub restricted_servers: Vec<String>,
    pub disabled_commands: Vec<String>,
    pub disabled_plugin_requests: Vec<String>,
    /// No longer a setting (each server keeps its own whitelist); still read so
    /// that a settings file written by an earlier version starts.
    pub(crate) whitelist: Option<bool>,
    pub maintenance: bool,
    pub maintenance_motd: String,
    pub show_players_in_list: bool,
    pub health_check_seconds: u64,
    pub usage_report_seconds: u64,
    pub log_to_file: bool,
    pub proxy_protocol: bool,
    pub ping_passthrough: bool,
    /// Say in the console when a newer release is out.
    pub update_check: bool,
    pub fallback_on_kick: bool,
    pub server_command: bool,
    pub hub_command: bool,
    pub worker_threads: usize,
    pub connect_timeout_seconds: u64,
    pub debug: bool,
    /// Whether Velocity plugins (`.jar` files in `plugins`) are run, which starts Java inside the proxy.
    pub java_plugins: bool,
    /// Where the Java to run is installed; "" finds it.
    pub java_home: String,
    /// The most memory Java may take for the plugins, in megabytes.
    pub java_memory_mb: u32,
    /// Further options for Java, as on its command line.
    pub java_options: String,
    /// The plugins that may use databases, by name; `*` for all.
    pub plugin_sql: Vec<String>,
    /// Where the plugins' SQLite files are; "" for the `plugins` folder.
    pub plugin_sql_folder: String,
    /// How many seconds plugins have to say whether a player may join.
    pub plugin_login_timeout: u8,
    /// Whether a player is let in when a plugin has not said so in time.
    pub plugin_login_timeout_lets_in: bool,
    /// Servers a player is sent to when joining, first one that takes them.
    #[serde(rename = "try")]
    pub try_order: Vec<String>,
    /// Name to address.
    pub servers: BTreeMap<String, String>,
    /// The address a player typed to the servers to try for it.
    pub forced_hosts: BTreeMap<String, Vec<String>>,
    /// Servers that are told who a player is in another way than `forwarding`.
    pub server_forwarding: BTreeMap<String, Forwarding>,
    /// A name for several servers that do the same job: players are spread over them.
    pub groups: BTreeMap<String, Vec<String>>,
    /// The server list's message for players who typed a given address.
    pub host_motd: BTreeMap<String, String>,
    pub messages: Messages,
    /// The shared secret for forwarding, read from `forwarding_secret_file`.
    #[serde(skip)]
    pub secret: Vec<u8>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            bind: "0.0.0.0:25565".to_owned(),
            motd: "§#9b6bff§lT§#9677fd§lI§#9183fc§lT§#8c8ffa§lA§#879bf8§lN §#83a6f7§lP§#7eb2f5§lR§#79bef3§lO§#74caf2§lX§#6fd6f0§lY §#98a4b5Every server, one address\n§#c9a3ffJoin and pick where to play".to_owned(),
            max_players: 100,
            online_mode: true,
            session_server: "https://sessionserver.mojang.com".to_owned(),
            prevent_proxy_connections: false,
            forwarding: Forwarding::Modern,
            forwarding_secret_file: "forwarding.secret".to_owned(),
            compression_threshold: 256,
            compression_level: 4,
            compress_local: false,
            multiversion: false,
            allowed_versions: vec!["*".to_owned()],
            max_connections_per_ip: 10,
            new_connections_per_ip: 30,
            admins: Vec::new(),
            restricted_servers: Vec::new(),
            disabled_commands: Vec::new(),
            disabled_plugin_requests: Vec::new(),
            whitelist: None,
            maintenance: false,
            maintenance_motd: "§#9b6bff§lTITAN §#6fd6f0§lPROXY §#5d6878| §#f87171Down for maintenance\n§#98a4b5Back soon, thanks for waiting".to_owned(),
            show_players_in_list: true,
            health_check_seconds: 10,
            usage_report_seconds: 60,
            log_to_file: true,
            proxy_protocol: false,
            ping_passthrough: false,
            update_check: true,
            fallback_on_kick: true,
            server_command: true,
            hub_command: true,
            worker_threads: 0,
            connect_timeout_seconds: 5,
            debug: false,
            java_plugins: false,
            java_home: String::new(),
            java_memory_mb: 256,
            java_options: String::new(),
            plugin_sql: Vec::new(),
            plugin_sql_folder: String::new(),
            plugin_login_timeout: 5,
            plugin_login_timeout_lets_in: false,
            try_order: vec!["lobby".to_owned()],
            servers: BTreeMap::from([("lobby".to_owned(), "127.0.0.1:25566".to_owned())]),
            forced_hosts: BTreeMap::new(),
            server_forwarding: BTreeMap::new(),
            groups: BTreeMap::new(),
            host_motd: BTreeMap::new(),
            messages: Messages::default(),
            secret: Vec::new(),
        }
    }
}

/// What the proxy says to players. Each can be changed in the settings.
#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Messages {
    pub maintenance: String,
    pub unsupported_version: String,
    pub not_verified: String,
    pub auth_unavailable: String,
    pub no_server: String,
    pub replaced: String,
    pub shutdown: String,
    pub kicked: String,
    pub unknown_server: String,
    pub already_moving: String,
    pub already_there: String,
    pub connecting: String,
    pub connect_failed: String,
    pub connect_refused: String,
    pub kicked_from: String,
    pub lost: String,
    pub moving: String,
    pub alert: String,
}

impl Default for Messages {
    fn default() -> Self {
        let mut messages = Self {
            maintenance: "&cThe network is down for maintenance.\n&7Please come back later.".to_owned(),
            unsupported_version: "&cThis server takes Minecraft {oldest} to {newest}.".to_owned(),
            not_verified: "&cFailed to verify username!\n&7Try restarting your game and the launcher.".to_owned(),
            auth_unavailable: "&cCould not reach the authentication servers.\n&7Please try again.".to_owned(),
            no_server: "&cNo server could take you.\n&7Please try again.".to_owned(),
            replaced: "&eYou logged in from another location.".to_owned(),
            shutdown: "&eThe proxy is shutting down.".to_owned(),
            kicked: "&cYou were kicked from the network.".to_owned(),
            unknown_server: "&cThere is no server called {server}.".to_owned(),
            already_moving: "&cYou are already being moved to a server.".to_owned(),
            already_there: "&cYou are already on {server}.".to_owned(),
            connecting: "&7Connecting you to {server}...".to_owned(),
            connect_failed: "&cCould not connect you to {server}.\n&7Try again in a moment.".to_owned(),
            connect_refused: "&cCould not connect you to {server}:".to_owned(),
            kicked_from: "&cYou were disconnected from {server}:".to_owned(),
            lost: "&cThe connection to {server} was lost.".to_owned(),
            moving: "&7Moving you to {server}...".to_owned(),
            alert: "&d[Proxy] &f{message}".to_owned(),
        };
        messages.read_codes();
        messages
    }
}

impl Messages {
    /// Turns the `&` codes they are written with into the codes used inside the proxy.
    fn read_codes(&mut self) {
        for message in [&mut self.maintenance, &mut self.unsupported_version, &mut self.not_verified, &mut self.auth_unavailable, &mut self.no_server, &mut self.replaced, &mut self.shutdown, &mut self.kicked, &mut self.unknown_server, &mut self.already_moving, &mut self.already_there, &mut self.connecting, &mut self.connect_failed, &mut self.connect_refused, &mut self.kicked_from, &mut self.lost, &mut self.moving, &mut self.alert] {
            *message = titan_protocol::text::ampersand(message);
        }
    }
}

/// Puts values in a message's `{places}`.
pub fn fill(message: &str, values: &[(&str, &str)]) -> String {
    let mut out = message.to_owned();
    for (name, value) in values {
        if out.contains('{') {
            out = out.replace(&format!("{{{name}}}"), value);
        }
    }
    out
}

/// The proxy's own commands in game.
pub const COMMANDS: [&str; 7] = ["server", "hub", "lobby", "glist", "find", "send", "alert"];
/// What plugins on a server may ask of the proxy.
pub const PLUGIN_REQUESTS: [&str; 16] = [
    "Connect", "ConnectOther", "IP", "IPOther", "PlayerCount", "PlayerList", "GetServers", "GetServer", "GetPlayerServer", "UUID", "UUIDOther", "ServerIP", "Message", "KickPlayer", "Forward",
    "ForwardToPlayer",
];

/// The server list texts files were first written with, in the logo's colours, and those written now.
const RECOLOURED: [(&str, &str); 2] = [
    (r"&#ffc896&lT&#fbad6a&lI&#f5873a&lT&#df6d2a&lA&#c9541a&lN &#b8eef9&lP&#86d6e9&lR&#4fb8d2&lO&#3a9cb6&lX&#24809a&lY &7Every server, one address\n&#b8eef9Join and pick where to play", r"&#9b6bff&lT&#9677fd&lI&#9183fc&lT&#8c8ffa&lA&#879bf8&lN &#83a6f7&lP&#7eb2f5&lR&#79bef3&lO&#74caf2&lX&#6fd6f0&lY &#98a4b5Every server, one address\n&#c9a3ffJoin and pick where to play"),
    (r"&#f5873a&lTITAN &#4fb8d2&lPROXY &8| &cDown for maintenance\n&7Back soon, thanks for waiting", r"&#9b6bff&lTITAN &#6fd6f0&lPROXY &#5d6878| &#f87171Down for maintenance\n&#98a4b5Back soon, thanks for waiting"),
];

/// The same file with the old texts in the new colours, if it still has them. (Those the owner wrote are left alone.)
fn recoloured(text: &str) -> Option<String> {
    let new = RECOLOURED.iter().fold(text.to_owned(), |t, (old, new)| t.replace(&format!("motd = \"{old}\""), &format!("motd = \"{new}\"")));
    (new != text).then_some(new)
}

/// The file written on first start.
pub const TEMPLATE: &str = r#"# Titan Proxy settings. Restart the proxy after changing them.

# Where players connect.
bind = "0.0.0.0:25565"

# Shown in the game's server list. Colours, a second line and {online}/{max} work
# here as in [messages] at the end of this file.
motd = "&#9b6bff&lT&#9677fd&lI&#9183fc&lT&#8c8ffa&lA&#879bf8&lN &#83a6f7&lP&#7eb2f5&lR&#79bef3&lO&#74caf2&lX&#6fd6f0&lY &#98a4b5Every server, one address\n&#c9a3ffJoin and pick where to play"
max_players = 100

# Ask the first server in `try` for the server list entry instead of using the two lines above.
ping_passthrough = false
# Show who is online when the mouse is over the player count in the server list.
show_players_in_list = true
# A picture for the server list: put a 64x64 PNG called server-icon.png beside this file
# (without one, the server list shows Titan Proxy's logo).

# Start with the network closed to everyone but admins, with this message in the server
# list. "maintenance on" and "maintenance off" in the console switch it while running.
maintenance = false
maintenance_motd = "&#9b6bff&lTITAN &#6fd6f0&lPROXY &#5d6878| &#f87171Down for maintenance\n&#98a4b5Back soon, thanks for waiting"

# Check each player's account with Mojang. Leave on unless every player is offline-mode.
# The servers behind the proxy must have their own online mode OFF: the proxy does the checking.
online_mode = true
session_server = "https://sessionserver.mojang.com"
# Also make Mojang check that the player logged in from the address they connect from.
prevent_proxy_connections = false

# How the servers behind the proxy learn who a player is (their real UUID, skin and address):
#   "modern"       signed with the secret in forwarding_secret_file. For Titan, Paper, Folia,
#                  Purpur and other Paper forks. The safest; use it wherever you can.
#   "legacy"       the BungeeCord way, unsigned. For Spigot and servers that only know that.
#                  Such a server MUST NOT be reachable except from the proxy.
#   "bungeeguard"  legacy, with the secret sent as a BungeeGuard token.
#   "none"         nothing is passed on.
forwarding = "modern"
forwarding_secret_file = "forwarding.secret"

# Packets this size or larger are compressed on the way to players (-1 turns it off).
# Packets a server has already compressed are passed on as they are, at no cost, so it is
# cheapest to leave compression ON in the servers behind the proxy.
compression_threshold = 256
# 1 (fastest) to 9 (smallest). Only used for packets a server sent uncompressed.
compression_level = 4
# Players on this machine or the local network are sent everything uncompressed:
# bandwidth is free there, and it saves the proxy the work.
compress_local = false

# Players on other Minecraft versions:
#   false = they are passed on to the servers as they are, so each server has to take
#           their version itself (Titan does, and Paper with ViaVersion).
#   true  = the proxy translates them to 26.4.1, as Titan does on its own: the servers
#           behind only need 26.4.1, and switching servers works the same for everyone.
#           Versions the proxy cannot translate yet are still passed on as they are.
multiversion = false
# Which versions it translates when multiversion is on. Each entry is "*" (all), a version
# ("1.20.4"), a family ("1.21.*") or a range ("1.19-1.20.6").
allowed_versions = ["*"]

# Players kicked from a server (or whose server stops) are moved to the next one in `try`
# instead of being disconnected.
fallback_on_kick = true

# Let players move themselves with /server <name>, and go back to the first server with /hub or /lobby.
server_command = true
hub_command = true

# Players who may use the proxy's admin commands in game: /send <player|all> <server>,
# /alert <message>, /glist and /find <player>. By name or UUID. Only safe with online_mode
# on: without it anyone can join under an admin's name.
admins = []
# Servers only admins may move to with /server (a staff server, say). Plugins on a server
# and the console can still send anyone there.
restricted_servers = []

# Commands of the proxy's own to switch off in game, any of:
#   "server", "hub", "lobby", "glist", "find", "send", "alert"
# A command that is off is no longer the proxy's: it goes to the server the player is on,
# so a plugin there can have a /hub or /lobby of its own. The console is not affected.
disabled_commands = []

# Things plugins on a server may ask of the proxy (over the BungeeCord plugin channel) to
# switch off, by the name plugins use, for example:
#   "Connect", "ConnectOther", "KickPlayer", "Message", "Forward", "ForwardToPlayer",
#   "IP", "IPOther", "UUID", "UUIDOther", "PlayerCount", "PlayerList", "GetServers",
#   "GetServer", "GetPlayerServer", "ServerIP"
# or "*" for all of them. A request that is off is ignored.
disabled_plugin_requests = []

# Protection against floods of connections, counted for each address. Connections from
# this machine itself are never limited.
# How many connections one address may have open at once (0 = no limit).
max_connections_per_ip = 10
# How many new connections one address may make in 10 seconds, pings included (0 = no limit).
new_connections_per_ip = 30

# Set to true if the proxy itself sits behind HAProxy or a similar front that sends the
# PROXY protocol header (v1 or v2). Leave off otherwise, or nobody can connect.
proxy_protocol = false

# Threads handling connections. 0 uses two (one on a single-core machine), which is
# enough for thousands of players; more threads cost a little more CPU, not less.
worker_threads = 0
connect_timeout_seconds = 5
# How often each server is asked whether it is up, in seconds (0 = never). A server
# that is down is passed over at once instead of being waited for.
health_check_seconds = 10
# How often the console says how much CPU and RAM the proxy is using, in seconds
# (0 = never). "stats" in the console shows it at any time.
usage_report_seconds = 60
# Keep what the console shows in logs/latest.log as well (older logs are packed away).
log_to_file = true
# At start-up, ask Titan's website whether a newer release is out and say so in the console.
# Nothing about the proxy is sent.
update_check = true
debug = false

# The plugins (.wasm) allowed to use databases: SQLite files, MySQL, MariaDB and
# PostgreSQL. By name (the file name without .wasm), for example
# ["punishments", "permissions"]; ["*"] for all.
plugin_sql = []
# The folder the plugins' SQLite files are kept in; "" = the plugins folder. Give the
# proxy and a Titan server on the same computer the same folder to share them.
plugin_sql_folder = ""
# How many seconds (1 to 20) a plugin that checks players as they join, such as one for
# bans, has to answer.
plugin_login_timeout = 5
# What happens to a player when it has not: false = they are turned away and asked to try
# again, true = they are let in.
plugin_login_timeout_lets_in = false

# true = run Velocity plugins: .jar files in the plugins folder, beside the
# proxy's own (.wasm). This starts Java inside the proxy, so Java 25 or newer
# has to be installed; the Velocity API (about 8 MB) is fetched into a
# libraries folder the first time. What works is in docs/PLUGINS.md.
java_plugins = false
# Where that Java is installed (the folder that holds its bin folder); "" = find
# it. On Windows write it with forward slashes: "C:/Program Files/Java/jdk-25".
java_home = ""
# The most memory Java may take for the plugins, in megabytes.
java_memory_mb = 256
# More options for Java, with spaces between, as on its command line.
java_options = ""

# Where a player goes on joining: the first server in the list that lets them in.
# A name here (and in /server, /send and [forced_hosts]) can also be a group from [groups].
try = ["lobby"]

# The servers behind the proxy: a name for each and its address.
[servers]
lobby = "127.0.0.1:25566"
# survival = "127.0.0.1:25567"

# Send players who connect by a given address straight to given servers.
[forced_hosts]
# "survival.example.com" = ["survival"]

# Servers that need another kind of forwarding than the one set above.
[server_forwarding]
# oldspigot = "legacy"

# Several servers that do the same job under one name. A player sent to the group is put
# on whichever of them is up and has the fewest players.
[groups]
# lobbies = ["lobby1", "lobby2"]

# A different message in the server list for players who typed a given address.
[host_motd]
# "survival.example.com" = "&aSurvival"

# What the proxy says to players. In these, and in motd and maintenance_motd above:
#   &0-&9, &a-&f   the game's sixteen colours (&c is red, &a green, &7 grey, &e yellow...)
#   &#ff8800       any colour, by its hex number
#   &l &o &n &m &k bold, italic, underlined, struck through, scrambled;  &r back to plain
#   \n             a new line (disconnect screens and the server list can have several)
#   {player}       the player's name       {online}  how many are on the proxy
#   {max}          max_players             {server}  the server the message is about
[messages]
# Shown to players who cannot join during maintenance, and to those sent off by "maintenance on kick".
maintenance = "&cThe network is down for maintenance.\n&7Please come back later."
# A game too old or too new to join.
unsupported_version = "&cThis server takes Minecraft {oldest} to {newest}."
# Mojang does not vouch for the account.
not_verified = "&cFailed to verify username!\n&7Try restarting your game and the launcher."
# Mojang could not be asked.
auth_unavailable = "&cCould not reach the authentication servers.\n&7Please try again."
# Nowhere to put the player.
no_server = "&cNo server could take you.\n&7Please try again."
# The same account joined again.
replaced = "&eYou logged in from another location."
# The proxy is stopped while players are on.
shutdown = "&eThe proxy is shutting down."
# "kick <player>" without a reason. With one, the reason is what is shown.
kicked = "&cYou were kicked from the network."
# /server with a name that is not a server.
unknown_server = "&cThere is no server called {server}."
already_moving = "&cYou are already being moved to a server."
already_there = "&cYou are already on {server}."
connecting = "&7Connecting you to {server}..."
# The server could not be reached.
connect_failed = "&cCould not connect you to {server}.\n&7Try again in a moment."
# The server turned the player away; its own reason follows.
connect_refused = "&cCould not connect you to {server}:"
# A server kicked the player, who is being moved on; its own reason follows.
kicked_from = "&cYou were disconnected from {server}:"
# A server stopped.
lost = "&cThe connection to {server} was lost."
moving = "&7Moving you to {server}..."
# How "alert" and /alert show what was said.
alert = "&d[Proxy] &f{message}"
"#;

impl Config {
    /// Reads the settings, writing the file with its notes if there is none.
    pub fn load(path: &Path) -> Result<Self, String> {
        if !path.exists() {
            std::fs::write(path, TEMPLATE).map_err(|e| format!("could not write {}: {e}", path.display()))?;
            crate::info!("Wrote {} with the default settings.", path.display());
        }
        let mut text = std::fs::read_to_string(path).map_err(|e| format!("could not read {}: {e}", path.display()))?;
        if let Some(new) = recoloured(&text) {
            if let Err(e) = std::fs::write(path, &new) {
                crate::warn!("could not write the new server list texts to {}: {e}", path.display());
            }
            text = new;
        }
        let mut config: Config = toml::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
        config.check()?;
        config.read_codes();
        if config.whitelist.take().is_some() {
            crate::warn!("`whitelist` is no longer a proxy setting and is ignored: each server keeps its own whitelist and bans. The line can be removed from {}.", path.display());
        }
        if config.needs_secret() {
            config.secret = load_secret(&path.with_file_name(&config.forwarding_secret_file))?;
        }
        Ok(config)
    }

    fn check(&self) -> Result<(), String> {
        if self.servers.is_empty() {
            return Err("no servers are listed under [servers]".to_owned());
        }
        if !(1..=20).contains(&self.plugin_login_timeout) {
            return Err("plugin_login_timeout must be between 1 and 20".to_owned());
        }
        let known = |name: &String, place: &str| if self.servers.contains_key(name) { Ok(()) } else { Err(format!("{place} names the server \"{name}\", which is not under [servers]")) };
        let place = |name: &String, where_: &str| if self.is_place(name) { Ok(()) } else { Err(format!("{where_} names \"{name}\", which is neither under [servers] nor under [groups]")) };
        for (group, members) in &self.groups {
            if self.servers.contains_key(group) {
                return Err(format!("\"{group}\" is both a server and a group: give one of them another name"));
            }
            if members.is_empty() {
                return Err(format!("the group \"{group}\" has no servers in it"));
            }
            for name in members {
                known(name, &format!("the group \"{group}\""))?;
            }
        }
        if self.try_order.is_empty() {
            return Err("`try` lists no servers".to_owned());
        }
        for name in &self.try_order {
            place(name, "`try`")?;
        }
        for (host, names) in &self.forced_hosts {
            for name in names {
                place(name, &format!("[forced_hosts] \"{host}\""))?;
            }
        }
        for name in self.server_forwarding.keys() {
            known(name, "[server_forwarding]")?;
        }
        for name in &self.restricted_servers {
            known(name, "`restricted_servers`")?;
        }
        for name in &self.disabled_commands {
            if !COMMANDS.iter().any(|c| c.eq_ignore_ascii_case(name.trim_start_matches('/'))) {
                return Err(format!("`disabled_commands` names \"{name}\", which is not one of the proxy's commands ({})", COMMANDS.join(", ")));
            }
        }
        for name in &self.disabled_plugin_requests {
            if name != "*" && !PLUGIN_REQUESTS.iter().any(|r| r.eq_ignore_ascii_case(name)) {
                return Err(format!("`disabled_plugin_requests` names \"{name}\", which is not a request the proxy answers ({}, or \"*\")", PLUGIN_REQUESTS.join(", ")));
            }
        }
        if !(1..=9).contains(&self.compression_level) {
            return Err("compression_level must be from 1 to 9".to_owned());
        }
        Ok(())
    }

    /// How a server is told who a player is.
    pub fn forwarding_for(&self, server: &str) -> Forwarding {
        self.server_forwarding.get(server).copied().unwrap_or(self.forwarding)
    }

    /// Whether any server needs the shared secret.
    pub fn needs_secret(&self) -> bool {
        self.servers.keys().any(|s| matches!(self.forwarding_for(s), Forwarding::Modern | Forwarding::Bungeeguard))
    }

    /// Turns the `&` codes in messages into the codes used inside the proxy.
    pub(crate) fn read_codes(&mut self) {
        use titan_protocol::text::ampersand;
        self.messages.read_codes();
        self.motd = ampersand(&self.motd);
        self.maintenance_motd = ampersand(&self.maintenance_motd);
        self.host_motd.values_mut().for_each(|motd| *motd = ampersand(motd));
    }

    /// Whether a name is a server or a group of them.
    pub fn is_place(&self, name: &str) -> bool {
        self.servers.contains_key(name) || self.groups.contains_key(name)
    }

    /// A server's or group's name as it is written in the settings, whatever the case it was typed in.
    pub fn place_named(&self, typed: &str) -> Option<&String> {
        self.servers.keys().chain(self.groups.keys()).find(|name| name.eq_ignore_ascii_case(typed))
    }

    /// The servers a name stands for: itself, or the members of the group it names.
    pub fn members<'a>(&'a self, place: &'a String) -> &'a [String] {
        self.groups.get(place).map_or(std::slice::from_ref(place), Vec::as_slice)
    }

    /// Whether one of the proxy's in-game commands is switched on.
    pub fn command_on(&self, command: &str) -> bool {
        let allowed = match command {
            "server" => self.server_command,
            "hub" | "lobby" => self.hub_command,
            _ => true,
        };
        allowed && !self.disabled_commands.iter().any(|c| c.trim_start_matches('/').eq_ignore_ascii_case(command))
    }

    /// Whether plugins on a server may ask this of the proxy.
    pub fn plugin_request_on(&self, request: &str) -> bool {
        !self.disabled_plugin_requests.iter().any(|r| r == "*" || r.eq_ignore_ascii_case(request))
    }

    /// Whether a player may use the proxy's admin commands.
    pub fn is_admin(&self, name: &str, uuid: uuid::Uuid) -> bool {
        self.admins.iter().any(|a| a.eq_ignore_ascii_case(name) || uuid::Uuid::parse_str(a).is_ok_and(|u| u == uuid))
    }

    /// Whether a player may move themselves to a server.
    pub fn may_choose(&self, server: &str, admin: bool) -> bool {
        admin || !self.restricted_servers.iter().any(|s| s == server)
    }

    /// The servers to try for a player who connected by `host`.
    pub fn servers_for(&self, host: &str) -> &[String] {
        self.forced_hosts.get(host).filter(|l| !l.is_empty()).unwrap_or(&self.try_order)
    }
}

/// Reads the shared secret, making one if the file is not there.
fn load_secret(path: &Path) -> Result<Vec<u8>, String> {
    if let Ok(text) = std::fs::read_to_string(path) {
        let secret = text.trim();
        if !secret.is_empty() {
            return Ok(secret.as_bytes().to_vec());
        }
    }
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";
    let secret: String = titan_multiversion::crypto::random_bytes(16).iter().map(|b| ALPHABET[usize::from(*b) % ALPHABET.len()] as char).collect();
    std::fs::write(path, &secret).map_err(|e| format!("could not write {}: {e}", path.display()))?;
    crate::info!("Made a forwarding secret in {}. Give the same secret to each server behind the proxy.", path.display());
    Ok(secret.into_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_old_server_list_texts_take_the_new_colours() {
        let old = RECOLOURED.iter().fold(TEMPLATE.to_owned(), |t, (old, new)| t.replace(new, old));
        assert_ne!(old, TEMPLATE);
        assert_eq!(recoloured(&old).as_deref(), Some(TEMPLATE));
        assert_eq!(recoloured(TEMPLATE), None);
        assert_eq!(recoloured("motd = \"Mine\""), None);
    }

    #[test]
    fn the_file_written_on_first_start_gives_the_defaults() {
        let mut config: Config = toml::from_str(TEMPLATE).unwrap();
        config.read_codes();
        config.check().unwrap();
        let default = Config::default();
        assert_eq!(config.bind, default.bind);
        assert_eq!(config.motd, default.motd);
        assert_eq!(config.forwarding, Forwarding::Modern);
        assert_eq!(config.try_order, default.try_order);
        assert_eq!(config.servers, default.servers);
        assert_eq!((config.compression_threshold, config.compression_level, config.online_mode), (256, 4, true));
        assert_eq!((config.max_connections_per_ip, config.new_connections_per_ip), (default.max_connections_per_ip, default.new_connections_per_ip));
        assert!(config.admins.is_empty() && config.restricted_servers.is_empty());
        assert_eq!(config.maintenance_motd, default.maintenance_motd);
        assert_eq!(format!("{:?}", config.messages), format!("{:?}", default.messages), "the messages written out are the built-in ones");
    }

    #[test]
    fn mistakes_are_named() {
        let err = |text: &str| toml::from_str::<Config>(text).map_err(|e| e.to_string()).and_then(|c| c.check()).unwrap_err();
        assert!(err("try = [\"hub\"]\n[servers]\nlobby = \"127.0.0.1:1\"").contains("\"hub\""));
        assert!(err("forwarding = \"sideways\"").contains("sideways") || err("forwarding = \"sideways\"").contains("variant"));
        assert!(err("compression_level = 0").contains("1 to 9"));
        assert!(err("bnid = \"x\"").contains("bnid"));
    }

    #[test]
    fn hosts_and_servers_can_have_their_own_rules() {
        let config: Config = toml::from_str("try = [\"a\"]\nforwarding = \"modern\"\n[servers]\na = \"h:1\"\nb = \"h:2\"\n[forced_hosts]\n\"b.example.com\" = [\"b\", \"a\"]\n[server_forwarding]\nb = \"legacy\"").unwrap();
        config.check().unwrap();
        assert_eq!(config.servers_for("b.example.com"), ["b", "a"]);
        assert_eq!(config.servers_for("other"), ["a"]);
        assert_eq!((config.forwarding_for("a"), config.forwarding_for("b")), (Forwarding::Modern, Forwarding::Legacy));
        assert!(config.needs_secret());
    }

    #[test]
    fn a_settings_file_from_before_the_whitelist_was_dropped_still_starts() {
        let config: Config = toml::from_str("whitelist = false\nmaintenance = true").unwrap();
        config.check().unwrap();
        assert!(config.maintenance);
    }

    #[test]
    fn messages_take_colours_hex_and_values() {
        let mut config: Config = toml::from_str("motd = \"&#ff8800Orange &lbold\"\n[messages]\nconnecting = \"&aOff to &#00ffcc{server}&a, {player}!\\n&7({online}/{max})\"").unwrap();
        config.read_codes();
        assert_eq!(config.motd, "§#ff8800Orange §lbold");
        assert_eq!(fill(&config.messages.connecting, &[("server", "lobby"), ("player", "Steve"), ("online", "3"), ("max", "100")]), "§aOff to §#00ffcclobby§a, Steve!\n§7(3/100)");
        // The rest keep what they say when nothing is set, and a misspelt one is named.
        assert_eq!(config.messages.replaced, Messages::default().replaced);
        assert!(toml::from_str::<Config>("[messages]\nconecting = \"x\"").unwrap_err().to_string().contains("conecting"));
    }

    #[test]
    fn groups_stand_for_their_servers() {
        let config: Config = toml::from_str("try = [\"lobbies\", \"b\"]\n[servers]\nl1 = \"h:1\"\nl2 = \"h:2\"\nb = \"h:3\"\n[groups]\nlobbies = [\"l1\", \"l2\"]").unwrap();
        config.check().unwrap();
        assert_eq!(config.members(&"lobbies".to_owned()), ["l1", "l2"]);
        assert_eq!(config.members(&"b".to_owned()), ["b"]);
        assert_eq!(config.place_named("LOBBIES").map(String::as_str), Some("lobbies"));
        assert!(config.is_place("lobbies") && config.is_place("b") && !config.is_place("c"));
        let err = |text: &str| toml::from_str::<Config>(text).unwrap().check().unwrap_err();
        assert!(err("[groups]\nlobby = [\"lobby\"]").contains("both a server and a group"));
        assert!(err("[groups]\nall = [\"nowhere\"]").contains("\"nowhere\""));
        assert!(err("[groups]\nnone = []").contains("no servers"));
    }

    #[test]
    fn commands_and_plugin_requests_can_be_switched_off() {
        let config: Config = toml::from_str("disabled_commands = [\"/Hub\", \"send\"]\ndisabled_plugin_requests = [\"kickplayer\"]").unwrap();
        config.check().unwrap();
        assert!(!config.command_on("hub") && !config.command_on("send"));
        assert!(config.command_on("lobby") && config.command_on("server") && config.command_on("alert"));
        assert!(!config.plugin_request_on("KickPlayer") && config.plugin_request_on("Connect"));
        let all: Config = toml::from_str("disabled_plugin_requests = [\"*\"]\nhub_command = false").unwrap();
        assert!(PLUGIN_REQUESTS.iter().all(|r| !all.plugin_request_on(r)));
        assert!(!all.command_on("hub") && !all.command_on("lobby"), "the older switch still works");
        let err = |text: &str| toml::from_str::<Config>(text).unwrap().check().unwrap_err();
        assert!(err("disabled_commands = [\"fly\"]").contains("\"fly\""));
        assert!(err("disabled_plugin_requests = [\"Teleport\"]").contains("\"Teleport\""));
    }

    #[test]
    fn admins_are_known_by_name_or_uuid() {
        let config: Config = toml::from_str("admins = [\"Notch\", \"069a79f4-44e9-4726-a5be-fca90e38aaf5\"]\nrestricted_servers = [\"lobby\"]").unwrap();
        config.check().unwrap();
        let someone = uuid::Uuid::from_u128(5);
        assert!(config.is_admin("notch", someone));
        assert!(config.is_admin("Renamed", uuid::Uuid::from_u128(0x069a79f444e94726a5befca90e38aaf5)));
        assert!(!config.is_admin("Steve", someone));
        assert!(config.may_choose("lobby", true) && !config.may_choose("lobby", false) && config.may_choose("other", false));
    }
}
