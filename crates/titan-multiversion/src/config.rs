//! Plugin configuration: `plugins/data/multiversion/config.toml`.
//!
//! A default file is written on first start so the server owner only has to fill in the
//! forwarding secret and (optionally) change ports.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// Colour the plugin's console messages (ANSI codes, like Pumpkin's own output).
    pub console_colors: bool,
    /// The language of the console and of messages sent before a player's own language is
    /// known: a locale with a file in the `lang` folder ("de_de"), or "auto" for English with
    /// the game's own words (in each player's language) where the game has them.
    pub language: String,
    pub listen: Listen,
    pub backend: Backend,
    pub auth: Auth,
    pub status: Status,
    pub versions: Versions,
    pub limits: Limits,
    pub updates: Updates,
    pub logging: Logging,
}

/// Where players connect. This is the port you open in the firewall.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Listen {
    pub address: String,
}

/// The Pumpkin listener this plugin forwards to. Must be `networking.java.address` in
/// pumpkin.toml, bound to localhost, with velocity forwarding enabled.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Backend {
    pub address: String,
    /// Shared secret: must equal `networking.proxy.velocity.secret` in pumpkin.toml.
    pub forwarding_secret: String,
    /// Whether Pumpkin compresses what it sends to this plugin. Off by default: the link is
    /// localhost, and the plugin compresses again for each player anyway, so Pumpkin's compression
    /// only costs CPU. Players' connections are compressed either way ([limits].compression_threshold).
    pub pumpkin_compression: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Auth {
    /// Verify players with Mojang. Keep this on for a public server.
    pub online_mode: bool,
    /// Session server used for `hasJoined`. Change only for alternative auth servers.
    pub session_server: String,
    /// Reject players that connect through a proxy Mojang reports for their IP.
    pub prevent_proxy_connections: bool,
    /// When set, players come through a proxy that has already checked them: each login must
    /// carry the player's details signed with this secret (modern forwarding), and nobody
    /// gets in without. Online mode is then the proxy's business.
    #[serde(skip)]
    pub proxy_secret: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Status {
    /// Version name shown in the server list. Empty = "<lowest>-<highest>".
    pub version_name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Versions {
    /// Client versions allowed to join. Empty = every version the plugin can translate.
    /// Entries: a version ("26.2"), a family ("1.21.*") or a range ("1.21.5-26.3").
    pub allow: Vec<String>,
    /// Versions refused even if `allow` would admit them. Same syntax as `allow`.
    pub deny: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Limits {
    /// Packets to clients larger than this are zlib-compressed. -1 disables compression.
    pub compression_threshold: i32,
    pub max_connections: usize,
    /// Seconds a connection may sit in handshake/login before it is dropped.
    pub login_timeout_secs: u64,
    /// Connections one IP address may have that are still logging in (players already in the game
    /// don't count, so several people behind one router can all play). Stops one address from
    /// filling max_connections. 0 = no limit.
    pub max_logins_per_ip: usize,
    /// New connections one IP address may open per 10 seconds (server-list pings count). Stops
    /// one address from keeping the server busy with a stream of short connections. 0 = no limit.
    pub max_connections_per_ip_per_10s: u32,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            listen: Listen::default(),
            backend: Backend::default(),
            auth: Auth::default(),
            status: Status::default(),
            versions: Versions::default(),
            limits: Limits::default(),
            updates: Updates::default(),
            console_colors: true,
            language: "auto".into(),
            logging: Logging::default(),
        }
    }
}
/// The update check against the Pumpkin Market.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Updates {
    /// Ask the Pumpkin Market for the latest version when the server starts.
    pub check: bool,
    /// Tell operators in game, when they join, that a newer version is out.
    pub notify_ops: bool,
    /// Download a newer, Market-signed Multiversion.wasm into the data folder at startup.
    pub download: bool,
}
impl Default for Updates {
    fn default() -> Self {
        Self { check: true, notify_ops: true, download: false }
    }
}
impl Default for Listen {
    fn default() -> Self {
        Self { address: "0.0.0.0:25565".into() }
    }
}
impl Default for Backend {
    fn default() -> Self {
        Self { address: "127.0.0.1:25566".into(), forwarding_secret: String::new(), pumpkin_compression: false }
    }
}
impl Default for Auth {
    fn default() -> Self {
        Self {
            online_mode: true,
            session_server: "https://sessionserver.mojang.com".into(),
            prevent_proxy_connections: false,
            proxy_secret: String::new(),
        }
    }
}
impl Default for Status {
    fn default() -> Self {
        Self { version_name: String::new() }
    }
}
impl Default for Versions {
    fn default() -> Self {
        Self {
            allow: vec!["*".into()],
            deny: Vec::new(),
        }
    }
}
impl Default for Limits {
    fn default() -> Self {
        Self { compression_threshold: 256, max_connections: 200, login_timeout_secs: 30, max_logins_per_ip: 5, max_connections_per_ip_per_10s: 40 }
    }
}

/// What the plugin writes to the server console.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Logging {
    /// A line when a player joins, with their version and address.
    pub joins: bool,
    /// A line when a player leaves, with the reason.
    pub leaves: bool,
    /// Join and leave lines for Bedrock players (version and device).
    pub bedrock: bool,
    /// Errors such as refused logins and translation problems.
    pub errors: bool,
    /// Every connection step: handshakes, server-list pings, logins, backend connections.
    /// Useful when someone can't join; noisy otherwise.
    pub debug: bool,
}

impl Default for Logging {
    fn default() -> Self {
        Self { joins: true, leaves: true, bedrock: true, errors: true, debug: false }
    }
}

static ACTIVE: std::sync::OnceLock<Config> = std::sync::OnceLock::new();
static FOLDER: std::sync::OnceLock<String> = std::sync::OnceLock::new();

/// Where config.toml and the plugin's other files are. Set once when the plugin loads.
pub fn set_folder(folder: &str) {
    let _ = FOLDER.set(folder.to_string());
}

/// The plugin's data folder (empty before load).
pub fn folder() -> &'static str {
    FOLDER.get().map_or("", String::as_str)
}

/// Makes `config` the one `get()` returns. Called once when the plugin loads.
pub fn set_active(config: Config) {
    let _ = ACTIVE.set(config);
}

/// The loaded config (defaults before load, e.g. in tests).
pub fn get() -> &'static Config {
    static DEFAULT: std::sync::OnceLock<Config> = std::sync::OnceLock::new();
    ACTIVE.get().unwrap_or_else(|| DEFAULT.get_or_init(Config::default))
}

pub const FILE_HEADER: &str = "# multiversion: lets other Minecraft versions join this Pumpkin server.\n\
# Players connect to [listen].address, the port Pumpkin was on; the plugin translates their\n\
# protocol and forwards them to Pumpkin at [backend].address. In pumpkin.toml set:\n\
#   [networking.java]            address = <[backend].address below>   online_mode = false\n\
#   [networking.proxy]           enabled = true\n\
#   [networking.proxy.velocity]  enabled = true   secret = \"<same as forwarding_secret below>\"\n\
#   [networking.java.compression] enabled = false   (skip this if [backend].pumpkin_compression = true)\n\
#\n\
# [backend].pumpkin_compression: leave false to save CPU. Pumpkin's link to this plugin is local, and\n\
# players' connections are still compressed by the plugin ([limits].compression_threshold).\n\
#\n\
# [versions] chooses who may join. Entries are a version (\"1.21.4\"), a family (\"1.21.*\") or a\n\
# range (\"1.21.5-26.3\"). allow = [\"*\"] (the default) or [] means every version the plugin can\n\
# translate; deny wins over\n\
# allow. Versions that share a protocol count as one: 1.19.2 = 1.19.1, 1.20.1 = 1.20, 1.20.4 = 1.20.3, 1.20.6 = 1.20.5, 1.21.1 = 1.21,\n\
# 1.21.3 = 1.21.2, 1.21.8 = 1.21.7, 1.21.10 = 1.21.9. Example: allow = [\"1.21.*\", \"26.3\"], deny = [\"1.21\"].\n\n";

impl Config {
    pub fn load_or_create(path: &str) -> Result<Self, String> {
        match std::fs::read_to_string(path) {
            Ok(text) => {
                let original_len = text.len();
                let mut cfg: Self = toml::from_str(&text).map_err(|e| format!("{path}: {e}"))?;
                // the language used to be chosen under [messages]; keep that choice
                if let Ok(have) = toml::from_str::<toml::Value>(&text)
                    && have.get("language").is_none()
                    && let Some(old) = have.get("messages").and_then(|m| m.get("language")).and_then(|l| l.as_str())
                {
                    cfg.language = old.to_string();
                }
                // Messages used to be settings here; they live in the language files now. Take
                // them out of the file, keeping any the admin had reworded for the lang folder.
                let (text, reworded) = take_old_messages(&text);
                if !reworded.is_empty() {
                    *MOVED_MESSAGES.lock().unwrap_or_else(|e| e.into_inner()) = reworded;
                }
                // A file from an older version, or one written by hand, may not list every
                // setting. Add the ones it lacks so they can all be seen and changed.
                let filled = fill_missing(&text, &cfg);
                if filled.is_some() || text.len() != original_len {
                    let _ = std::fs::write(path, filled.unwrap_or(text));
                }
                Ok(cfg)
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                let mut cfg = Self::default();
                cfg.backend.forwarding_secret = crate::crypto::random_token();
                let body = toml::to_string_pretty(&cfg).map_err(|e| e.to_string())?;
                std::fs::write(path, format!("{FILE_HEADER}{body}")).map_err(|e| format!("{path}: {e}"))?;
                Ok(cfg)
            }
            Err(e) => Err(format!("{path}: {e}")),
        }
    }
}

/// Messages an older config.toml had reworded, as (language key, text), waiting to be written
/// to the language folder (see [`take_moved_messages`]).
static MOVED_MESSAGES: std::sync::Mutex<Vec<(String, String)>> = std::sync::Mutex::new(Vec::new());

/// The reworded messages found in an older config.toml, once.
pub fn take_moved_messages() -> Vec<(String, String)> {
    std::mem::take(&mut *MOVED_MESSAGES.lock().unwrap_or_else(|e| e.into_inner()))
}

/// What the message settings were called before they moved to the language files, the language
/// key each became, and the English text each had.
const OLD_MESSAGES: [(&str, &str, &str, &str); 8] = [
    ("messages", "server_starting", "kick.server_starting", "The server is starting up. Please try again in a moment."),
    ("messages", "auth_servers_down", "kick.auth_servers_down", "Authentication servers are down. Please try again later, sorry!"),
    ("messages", "invalid_session", "kick.invalid_session", "Invalid session (Try restarting your game and the launcher)"),
    ("messages", "username_mismatch", "kick.username_mismatch", "Username mismatch"),
    ("messages", "internal_error", "kick.internal_error", "Internal proxy error"),
    ("messages", "misconfigured", "kick.misconfigured", "Server misconfigured: see the server console."),
    ("messages", "protocol_error", "kick.protocol_error", "Protocol error: {error}"),
    ("versions", "kick_unsupported_message", "kick.unsupported_version", "This server supports Minecraft {versions}. You are on {client}."),
];

/// Takes the old message settings out of a config.toml: the whole `[messages]` section and
/// `kick_unsupported_message`. Returns the file without them and the messages whose text the
/// admin had changed, as (language key, text). A file without them comes back as it was.
pub fn take_old_messages(text: &str) -> (String, Vec<(String, String)>) {
    let Ok(have) = toml::from_str::<toml::Value>(text) else { return (text.to_string(), Vec::new()) };
    let reworded: Vec<(String, String)> = OLD_MESSAGES
        .iter()
        .filter_map(|(section, name, key, english)| {
            let value = have.get(section)?.get(name)?.as_str()?;
            (value != *english).then(|| (key.to_string(), value.to_string()))
        })
        .collect();
    let mut out: Vec<&str> = Vec::new();
    let mut section = String::new();
    let mut changed = false;
    for line in text.lines() {
        let trimmed = line.trim();
        if let Some(name) = trimmed.strip_prefix('[').and_then(|rest| rest.split(']').next()) {
            section = name.trim().to_string();
        }
        let name = trimmed.split('=').next().unwrap_or("").trim();
        let old = section == "messages" && (trimmed.starts_with('[') || OLD_MESSAGES.iter().any(|(s, n, _, _)| *s == "messages" && *n == name) || name == "language")
            || section == "versions" && name == "kick_unsupported_message";
        if old {
            changed = true;
        } else {
            out.push(line);
        }
    }
    if !changed {
        return (text.to_string(), Vec::new());
    }
    // no blank line left doubled where the section was
    let mut joined = String::with_capacity(text.len());
    let mut blank = false;
    for line in out {
        if line.trim().is_empty() && blank {
            continue;
        }
        blank = line.trim().is_empty();
        joined.push_str(line);
        joined.push('\n');
    }
    (joined, reworded)
}

/// One setting as a fresh config file writes it: its section ("" for none), its name, and its
/// line or lines.
fn settings_in_order(full: &str) -> Vec<(String, String, String)> {
    let mut out: Vec<(String, String, String)> = Vec::new();
    let mut section = String::new();
    for line in full.lines() {
        let trimmed = line.trim();
        if let Some(name) = trimmed.strip_prefix('[').and_then(|r| r.strip_suffix(']')) {
            section = name.to_string();
        } else if let Some((key, _)) = line.split_once(" = ").filter(|(k, _)| !k.is_empty() && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')) {
            out.push((section.clone(), key.to_string(), line.to_string()));
        } else if !trimmed.is_empty()
            && let Some(last) = out.last_mut()
        {
            // the rest of a value written over several lines (a list)
            last.2.push('\n');
            last.2.push_str(line);
        }
    }
    out
}

/// `text` (a config file) with every setting it does not mention added, at the value in `cfg`.
/// What is already there, comments and layout included, is left as it is. `None` if nothing is
/// missing or the text cannot be read.
pub fn fill_missing(text: &str, cfg: &Config) -> Option<String> {
    let have: toml::Value = toml::from_str(text).ok()?;
    let full = toml::to_string_pretty(cfg).ok()?;
    let missing: Vec<(String, String, String)> = settings_in_order(&full)
        .into_iter()
        .filter(|(section, key, _)| {
            let table = if section.is_empty() { Some(&have) } else { have.get(section) };
            table.and_then(|t| t.get(key)).is_none()
        })
        .collect();
    if missing.is_empty() {
        return None;
    }
    let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
    // Where each section of the file starts: the line of its [heading].
    let heading = |line: &str| line.trim().strip_prefix('[').and_then(|r| r.split(']').next()).map(|n| n.trim().to_string());
    let headings: Vec<(usize, String)> = lines.iter().enumerate().filter_map(|(i, l)| heading(l).map(|n| (i, n))).collect();
    let mut new_sections: Vec<String> = Vec::new();
    // Work from the bottom of the file up, so earlier line numbers stay right.
    let mut sections: Vec<&str> = Vec::new();
    for (section, _, _) in &missing {
        if !section.is_empty() && !sections.contains(&section.as_str()) {
            sections.push(section);
        }
    }
    let mut placed: Vec<(usize, Vec<String>)> = Vec::new();
    for section in sections {
        let added: Vec<String> = missing.iter().filter(|(s, _, _)| s == section).map(|(_, _, line)| line.clone()).collect();
        match headings.iter().position(|(_, name)| name == section) {
            Some(at) => {
                // After the section's last line that says something.
                let start = headings[at].0;
                let end = headings.get(at + 1).map_or(lines.len(), |(i, _)| *i);
                let last = (start..end).rev().find(|i| !lines[*i].trim().is_empty()).unwrap_or(start);
                placed.push((last + 1, added));
            }
            // In the file some other way (an inline table): leave it alone.
            None if have.get(section).is_some() => {}
            None => new_sections.push(format!("[{section}]\n{}", added.join("\n"))),
        }
    }
    placed.sort_by_key(|(at, _)| std::cmp::Reverse(*at));
    for (at, added) in placed {
        for (i, line) in added.into_iter().enumerate() {
            lines.insert(at + i, line);
        }
    }
    // Settings outside any section go under the comment that opens the file, above the rest.
    let top: Vec<String> = missing.iter().filter(|(s, _, _)| s.is_empty()).map(|(_, _, line)| line.clone()).collect();
    if !top.is_empty() {
        let opening = lines.iter().take_while(|l| l.trim_start().starts_with('#')).count();
        let mut block = Vec::new();
        if opening > 0 {
            block.push(String::new());
        }
        block.extend(top);
        block.push(String::new());
        let rest_from = (opening..lines.len()).find(|i| !lines[*i].trim().is_empty()).unwrap_or(lines.len());
        lines.splice(opening..rest_from, block);
    }
    let mut out = lines.join("\n");
    out.push('\n');
    for section in new_sections {
        if !out.ends_with("\n\n") {
            out.push('\n');
        }
        out.push_str(&section);
        out.push('\n');
    }
    Some(out)
}

/// The port of an address like `0.0.0.0:25565`.
pub fn port_of(address: &str) -> Option<u16> {
    address.rsplit_once(':').and_then(|(_, port)| port.parse().ok())
}

/// `address` with its port changed to `port`.
fn with_port(address: &str, port: u16) -> String {
    match address.rsplit_once(':') {
        Some((host, _)) => format!("{host}:{port}"),
        None => format!("{address}:{port}"),
    }
}

/// The config once Pumpkin was found on `pumpkin_port`: the plugin takes that port over, so
/// players keep using it, and Pumpkin moves to a free local one (`free` says whether a port is).
/// `None` when nothing changes.
pub fn take_over_port(cfg: &Config, pumpkin_port: u16, free: impl Fn(u16) -> bool) -> Option<Config> {
    let mut new = cfg.clone();
    new.listen.address = with_port(&cfg.listen.address, pumpkin_port);
    let backend = port_of(&cfg.backend.address).unwrap_or(25566);
    if backend == pumpkin_port || !free(backend) {
        let next = (pumpkin_port.saturating_add(1)..=u16::MAX).chain(1024..pumpkin_port).find(|p| *p != pumpkin_port && free(*p)).unwrap_or(backend);
        new.backend.address = with_port(&cfg.backend.address, next);
    }
    (new.listen.address != cfg.listen.address || new.backend.address != cfg.backend.address).then_some(new)
}

/// config.toml with `[listen]` and `[backend]` addresses set to those of `cfg`; comments and
/// everything else are kept.
pub fn with_addresses(text: &str, cfg: &Config) -> String {
    let mut section = String::new();
    let mut out = String::with_capacity(text.len() + 16);
    for line in text.split_inclusive('\n') {
        let trimmed = line.trim_start();
        if trimmed.starts_with('[') {
            section = trimmed.trim_end().trim_start_matches('[').split(']').next().unwrap_or("").trim().to_string();
        }
        let wanted = match section.as_str() {
            "listen" => Some(&cfg.listen.address),
            "backend" => Some(&cfg.backend.address),
            _ => None,
        };
        let key = trimmed.split('=').next().unwrap_or("").trim();
        match wanted {
            Some(address) if key == "address" && trimmed.contains('=') => {
                let indent = &line[..line.len() - trimmed.len()];
                // whatever follows the value (a comment) stays
                let after = trimmed.split_once('"').and_then(|(_, rest)| rest.split_once('"')).map_or("", |(_, rest)| rest.trim_end_matches(['\r', '\n']));
                let end = if line.ends_with("\r\n") { "\r\n" } else if line.ends_with('\n') { "\n" } else { "" };
                out.push_str(&format!("{indent}address = \"{address}\"{after}{end}"));
            }
            _ => out.push_str(line),
        }
    }
    out
}

/// A pumpkin.toml line the plugin depends on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Need {
    /// Pumpkin listens on the backend address, leaving the public port to the plugin.
    Address,
    ProxyEnabled,
    VelocityEnabled,
    /// Pumpkin's forwarding secret equals the plugin's.
    Secret,
}

pub const ALL_NEEDS: [Need; 4] = [Need::Address, Need::ProxyEnabled, Need::VelocityEnabled, Need::Secret];

/// The lines to change in pumpkin.toml for `needs`: the heading each is found under, then the
/// line as it should read. Every one of them is already in the file Pumpkin writes.
pub fn setup_lines(cfg: &Config, needs: &[Need]) -> Vec<String> {
    let secret = cfg.backend.forwarding_secret.replace('\\', "\\\\").replace('"', "\\\"");
    needs
        .iter()
        .map(|need| {
            let (heading, line) = match need {
                Need::Address => ("[networking.java]", format!("address = \"{}\"", cfg.backend.address)),
                Need::ProxyEnabled => ("[networking.proxy]", "enabled = true".to_string()),
                Need::VelocityEnabled => ("[networking.proxy.velocity]", "enabled = true".to_string()),
                Need::Secret => ("[networking.proxy.velocity]", format!("secret = \"{secret}\"")),
            };
            format!("{heading:<29} {line}")
        })
        .collect()
}

/// What the console says when setup is not finished: the lines still to change, and where.
pub fn setup_message(cfg: &Config, needs: &[Need]) -> Vec<String> {
    let mut out = vec![if needs.len() == 1 { crate::i18n::console("console.setup_needed_one", &[]) } else { crate::i18n::console("console.setup_needed_many", &[("count", &needs.len().to_string())]) }];
    out.extend(setup_lines(cfg, needs).into_iter().map(|l| format!("    {l}")));
    out.push(crate::i18n::console("console.setup_each", &[]));
    out.push(crate::i18n::console("console.setup_file", &[]));
    out
}

/// `pumpkin-settings.txt`: the same setup steps as a file to read next to pumpkin.toml. Pumpkin's
/// `online_mode` can stay on: with forwarding enabled it trusts the signed profile instead of
/// asking Mojang.
pub fn pumpkin_snippet(cfg: &Config) -> String {
    let lines: String = setup_lines(cfg, &ALL_NEEDS).iter().map(|l| format!("    {l}\n")).collect();
    let backend_port = cfg.backend.address.rsplit(':').next().unwrap_or("25566");
    let compression = if cfg.backend.pumpkin_compression {
        String::new()
    } else {
        format!(
            "    {:<29} enabled = false\n\
             \x20       Saves CPU: Pumpkin stops compressing its local link to the plugin. Players'\n\
             \x20       connections are still compressed by the plugin.\n\n",
            "[networking.java.compression]"
        )
    };
    format!(
        "multiversion: one-time setup\n\
         ============================\n\
         \n\
         1. Stop the server.\n\
         2. Open pumpkin.toml (in the server folder) in a text editor and change these lines.\n\
         \x20  Each one is already in the file, under the heading shown in [brackets]:\n\
         \n\
         {lines}\
         \n\
         3. Save the file and start the server.\n\
         \n\
         Players keep connecting to port {public_port}. Keep port {backend_port} closed in your firewall.\n\
         Every time the server starts, the plugin checks these settings and says in the console\n\
         either that it is ready or which line is still wrong.\n\
         \n\
         Optional\n\
         --------\n\
         \n\
         {compression}\
         \x20   To stop Pumpkin asking to approve the plugin's permissions when it starts, add these\n\
         \x20   two lines at the very end of pumpkin.toml:\n\
         \n\
         [plugins.overrides.multiversion]\n\
         allowed_permissions = [\"network.tcp\", \"http.outbound\", \"fs.read.data\", \"fs.write.data\"]\n",
        public_port = cfg.listen.address.rsplit(':').next().unwrap_or("25565"),
    )
}

impl Limits {
    /// Whether an address that already has `logging_in` connections still logging in may open another.
    pub fn allows_login_from(&self, logging_in: usize) -> bool {
        self.max_logins_per_ip == 0 || logging_in < self.max_logins_per_ip
    }
}

impl Versions {
    /// Whether a client version passes the allow/deny lists (translator support is checked separately).
    pub fn permits(&self, v: crate::proto::version::Version) -> bool {
        if self.deny.iter().any(|e| selector_matches(e, v)) {
            return false;
        }
        self.allow.is_empty() || self.allow.iter().any(|e| selector_matches(e, v))
    }
}

/// Resolves a version name, including names of releases that share a protocol with a listed one
/// (1.19.2 -> 1.19.1, 1.20.1 -> 1.20, 1.20.4 -> 1.20.3, 1.20.6 -> 1.20.5, 1.21.1 -> 1.21, 1.21.3 -> 1.21.2, 1.21.8 -> 1.21.7, 1.21.10 -> 1.21.9).
fn resolve(name: &str) -> Option<crate::proto::version::Version> {
    use crate::proto::version::Version;
    let name = name.trim().trim_start_matches("minecraft ").trim_start_matches('v');
    if let Some(v) = Version::from_name(name) {
        return Some(v);
    }
    if let Ok(p) = name.parse::<i32>() {
        return Some(Version { protocol: p });
    }
    // Patch release sharing the protocol of an earlier one: walk the patch number down.
    let mut parts: Vec<u32> = name.split('.').map(|x| x.parse().ok()).collect::<Option<_>>()?;
    if parts.len() != 3 {
        return None;
    }
    while parts[2] > 0 {
        parts[2] -= 1;
        let candidate = if parts[2] == 0 { format!("{}.{}", parts[0], parts[1]) } else { format!("{}.{}.{}", parts[0], parts[1], parts[2]) };
        if let Some(v) = Version::from_name(&candidate) {
            return Some(v);
        }
    }
    None
}

/// `"26.2"`, `"1.21.*"` (family) or `"1.21.5-26.3"` (inclusive range, either end may be omitted).
pub fn selector_matches(selector: &str, v: crate::proto::version::Version) -> bool {
    let sel = selector.trim();
    if sel == "*" || sel.eq_ignore_ascii_case("all") {
        return true;
    }
    if let Some(family) = sel.strip_suffix(".*") {
        let name = v.name();
        return name == family || name.starts_with(&format!("{family}."));
    }
    if let Some((lo, hi)) = sel.split_once('-') {
        let lo_ok = lo.trim().is_empty() || resolve(lo).is_some_and(|l| v.protocol >= l.protocol);
        let hi_ok = hi.trim().is_empty() || resolve(hi).is_some_and(|h| v.protocol <= h.protocol);
        return lo_ok && hi_ok && (resolve(lo).is_some() || resolve(hi).is_some());
    }
    resolve(sel) == Some(v)
}

#[cfg(test)]
mod version_selector_tests {
    use super::*;
    use crate::proto::version::Version;
    fn v(name: &str) -> Version {
        Version::from_name(name).unwrap()
    }
    #[test]
    fn selectors() {
        assert!(selector_matches("26.2", v("26.2")));
        assert!(!selector_matches("26.2", v("26.3")));
        assert!(selector_matches("1.21.*", v("1.21.5")));
        assert!(selector_matches("1.21.*", v("1.21")));
        assert!(!selector_matches("1.21.*", v("26.1")));
        assert!(selector_matches("1.21.5-26.1", v("1.21.9")));
        assert!(!selector_matches("1.21.5-26.1", v("26.2")));
        assert!(selector_matches("-1.21.4", v("1.21")));
        assert!(selector_matches("26.2-", v("26.3")));
        assert!(selector_matches("1.21.1", v("1.21")));
        assert!(selector_matches("1.20.6", v("1.20.5")));
        assert!(selector_matches("1.20.4", v("1.20.3")));
        assert!(selector_matches("1.20.1", v("1.20")));
        assert!(selector_matches("1.19.2", v("1.19.1")));
        assert!(selector_matches("1.19.*", v("1.19.4")) && selector_matches("1.19.*", v("1.19")));
        assert!(selector_matches("1.21.10", v("1.21.9")));
        assert!(!selector_matches("bogus", v("26.3")));
    }
    #[test]
    fn allow_and_deny() {
        let cfg = Versions { allow: vec!["1.21.*".into(), "26.3".into()], deny: vec!["1.21".into()], ..Default::default() };
        assert!(cfg.permits(v("1.21.4")));
        assert!(cfg.permits(v("26.3")));
        assert!(!cfg.permits(v("1.21")));
        assert!(!cfg.permits(v("26.2")));
        assert!(Versions::default().permits(v("1.21.2")));
        assert!(Versions::default().permits(v("26.3")));
        assert!(Versions { allow: Vec::new(), ..Default::default() }.permits(v("1.21")));
    }
}

#[cfg(test)]
mod snippet_tests {
    use super::*;

    /// A config.toml from before the language files loses its message settings; the ones the
    /// admin had reworded are handed on, the rest are simply dropped.
    #[test]
    fn old_message_settings_move_out_of_the_config() {
        let old = "console_colors = true\n\n[versions]\nallow = [\"*\"]\nkick_unsupported_message = \"Use {versions}, not {client}!\"\n\n[messages]                         # what players see\nserver_starting = \"The server is starting up. Please try again in a moment.\"\ninvalid_session = \"Log in again\"\nprotocol_error = \"Protocol error: {error}\"\n\n[logging]\njoins = true\n";
        let (new, reworded) = take_old_messages(old);
        assert_eq!(new, "console_colors = true\n\n[versions]\nallow = [\"*\"]\n\n[logging]\njoins = true\n");
        assert_eq!(reworded, [("kick.invalid_session".to_string(), "Log in again".to_string()), ("kick.unsupported_version".to_string(), "Use {versions}, not {client}!".to_string())]);
        // the result still loads, and a file without the old settings is left alone
        let cfg: Config = toml::from_str(&new).unwrap();
        assert_eq!(cfg.language, "auto");
        assert_eq!(take_old_messages(&new), (new.clone(), Vec::new()));
        assert_eq!(take_old_messages("not = [toml"), ("not = [toml".to_string(), Vec::new()));
        // the English the old settings had is the English the language file has
        for (_, _, key, english) in OLD_MESSAGES {
            assert_eq!(crate::i18n::Catalog::bundled().get("en_us", key), english, "{key}");
        }
        // a new config has no message settings at all
        let fresh = toml::to_string_pretty(&Config::default()).unwrap();
        assert!(!fresh.contains("[messages]") && !fresh.contains("kick_unsupported") && fresh.contains("language = \"auto\""), "{fresh}");
    }

    #[test]
    fn logins_per_ip() {
        let l = Limits::default();
        assert!(l.allows_login_from(4));
        assert!(!l.allows_login_from(5));
        let off = Limits { max_logins_per_ip: 0, ..Limits::default() };
        assert!(off.allows_login_from(1000));
    }

    #[test]
    fn snippet_follows_pumpkin_compression() {
        let mut cfg = Config::default();
        assert!(pumpkin_snippet(&cfg).contains("[networking.java.compression] enabled = false"));
        cfg.backend.pumpkin_compression = true;
        assert!(!pumpkin_snippet(&cfg).contains("[networking.java.compression]"));
        let parsed: Config = toml::from_str("[backend]\npumpkin_compression = true\n").unwrap();
        assert!(parsed.backend.pumpkin_compression);
        let old: Config = toml::from_str("[backend]\naddress = \"127.0.0.1:1\"\n").unwrap();
        assert!(!old.backend.pumpkin_compression, "configs without the setting turn Pumpkin's compression off");
    }

    #[test]
    fn missing_settings_are_added_to_an_existing_file() {
        let text = "# multiversion settings (players connect to [listen].address).\n\n[listen]\naddress = \"0.0.0.0:25570\"  # my port\n\n[backend]\naddress = \"127.0.0.1:25566\"\nforwarding_secret = \"abc\"\n\n[limits]\nmax_connections = 50\n";
        let cfg: Config = toml::from_str(text).unwrap();
        let filled = fill_missing(text, &cfg).expect("settings were missing");
        // What was there is untouched, comments included.
        assert!(filled.starts_with("# multiversion settings (players connect to [listen].address).\n\nconsole_colors = true\nlanguage = \"auto\"\n\n[listen]\naddress = \"0.0.0.0:25570\"  # my port\n"), "{filled}");
        // A file with no opening comment, and one that sets the top-level setting itself.
        assert!(fill_missing("[listen]\naddress = \"0.0.0.0:1\"\n", &cfg).unwrap().starts_with("console_colors = true\nlanguage = \"auto\"\n\n[listen]\n"));
        let own = fill_missing("console_colors = false\n[listen]\naddress = \"0.0.0.0:1\"\n", &Config { console_colors: false, ..Config::default() }).unwrap();
        assert!(own.starts_with("language = \"auto\"\n\nconsole_colors = false\n[listen]\n") && own.matches("console_colors").count() == 1, "{own}");
        // It reads back as the same settings, now all present.
        let back: Config = toml::from_str(&filled).unwrap();
        assert_eq!(back.listen.address, "0.0.0.0:25570");
        assert!(back.console_colors);
        assert_eq!(back.backend.forwarding_secret, "abc");
        assert_eq!(back.limits.max_connections, 50);
        let value: toml::Value = toml::from_str(&filled).unwrap();
        let full: toml::Value = toml::from_str(&toml::to_string(&Config::default()).unwrap()).unwrap();
        for (section, keys) in full.as_table().unwrap() {
            match keys.as_table() {
                Some(keys) => {
                    for key in keys.keys() {
                        assert!(value[section].get(key).is_some(), "{section}.{key} is in the file");
                    }
                }
                None => assert!(value.get(section).is_some(), "{section} is in the file"),
            }
        }
        // Keys added to a section that was already there sit in that section.
        assert!(filled.contains("[limits]\nmax_connections = 50\n"));
        assert_eq!(back.limits.max_connections_per_ip_per_10s, 40);
        assert!(back.updates.check);
        // A complete file is left alone.
        assert!(fill_missing(&filled, &back).is_none());
        assert!(fill_missing("not [toml", &cfg).is_none());
    }

    #[test]
    fn setup_lines_name_the_heading_and_the_line() {
        let mut cfg = Config::default();
        cfg.backend.forwarding_secret = "s3cret".into();
        let lines = setup_lines(&cfg, &ALL_NEEDS);
        assert_eq!(lines[0], "[networking.java]             address = \"127.0.0.1:25566\"");
        assert_eq!(lines[1], "[networking.proxy]            enabled = true");
        assert_eq!(lines[2], "[networking.proxy.velocity]   enabled = true");
        assert_eq!(lines[3], "[networking.proxy.velocity]   secret = \"s3cret\"");
        // Only what is still wrong is listed.
        let msg = setup_message(&cfg, &[Need::Secret]);
        assert!(msg[0].contains("change this line"));
        assert_eq!(msg.iter().filter(|l| l.contains("[networking.")).count(), 1);
        let file = pumpkin_snippet(&cfg);
        for line in &lines {
            assert!(file.contains(line.as_str()), "{line} is in the settings file");
        }
        assert!(file.contains("1. Stop the server.") && file.contains("Keep port 25566 closed"));
    }

    #[test]
    fn the_plugin_takes_over_the_port_pumpkin_was_found_on() {
        let cfg = Config::default();
        let everything_free = |_| true;
        // Pumpkin is on the default port: nothing changes
        assert!(take_over_port(&cfg, 25565, everything_free).is_none());
        // on another port: players keep it, and the backend stays where it was
        let moved = take_over_port(&cfg, 25570, everything_free).unwrap();
        assert_eq!((moved.listen.address.as_str(), moved.backend.address.as_str()), ("0.0.0.0:25570", "127.0.0.1:25566"));
        let file = pumpkin_snippet(&moved);
        assert!(file.contains("Players keep connecting to port 25570. Keep port 25566 closed"));
        // on the backend's port, or with the backend's port taken: the next free one after it
        let moved = take_over_port(&cfg, 25566, everything_free).unwrap();
        assert_eq!((moved.listen.address.as_str(), moved.backend.address.as_str()), ("0.0.0.0:25566", "127.0.0.1:25567"));
        let moved = take_over_port(&cfg, 30000, |p| p != 25566 && p != 30001).unwrap();
        assert_eq!(moved.backend.address, "127.0.0.1:30002");
        assert_eq!(setup_lines(&moved, &[Need::Address])[0], "[networking.java]             address = \"127.0.0.1:30002\"");
        // the host part of the public address is kept
        let mut own = cfg.clone();
        own.listen.address = "192.168.1.5:25565".into();
        assert_eq!(take_over_port(&own, 25570, everything_free).unwrap().listen.address, "192.168.1.5:25570");
        // with no free port to be found the backend is left as it is
        assert_eq!(take_over_port(&cfg, 25570, |_| false).unwrap().backend.address, cfg.backend.address);
    }

    #[test]
    fn only_the_two_address_lines_are_rewritten() {
        let text = "# my notes\n[listen]\naddress = \"0.0.0.0:25565\"  # public\n\n[backend]\naddress = \"127.0.0.1:25566\"\nforwarding_secret = \"x\"\n\n[status]\naddress = \"keep\"\n";
        let mut cfg = Config::default();
        cfg.listen.address = "0.0.0.0:25570".into();
        cfg.backend.address = "127.0.0.1:25571".into();
        assert_eq!(
            with_addresses(text, &cfg),
            "# my notes\n[listen]\naddress = \"0.0.0.0:25570\"  # public\n\n[backend]\naddress = \"127.0.0.1:25571\"\nforwarding_secret = \"x\"\n\n[status]\naddress = \"keep\"\n"
        );
        let read: Config = toml::from_str(&with_addresses(text, &cfg)).unwrap();
        assert_eq!((read.listen.address, read.backend.address), (cfg.listen.address, cfg.backend.address));
    }
}
