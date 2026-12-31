//! What every connection shares: the settings and who is online.

use std::collections::{HashMap, HashSet};
use std::net::{IpAddr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, RwLock};
use std::time::{Duration, Instant};

use titan_multiversion::crypto::ServerKeys;
use titan_protocol::packets::login::Property;
use tokio::sync::mpsc::UnboundedSender;
use uuid::Uuid;

use crate::config::Config;

/// Something asked of a player's connection from outside it.
#[derive(Debug, Clone, PartialEq)]
pub enum Control {
    /// Move to this server.
    Connect(String),
    /// Disconnect, with this text.
    Kick(String),
    /// Show this in chat.
    Chat(String),
    /// Pass a plugin message to the server the player is on (channel, data).
    ToServer(String, Vec<u8>),
    /// Show this above the hotbar.
    ActionBar(String),
    /// Show a title, with how long it takes to come, stays and takes to go (in ticks).
    Title { title: String, subtitle: String, times: [i32; 3] },
    /// Play a sound to them.
    Sound { sound: String, volume: f32, pitch: f32 },
    /// Tell their game again which commands they may use.
    Commands,
}

/// Who a player is, as the proxy established it at login.
#[derive(Debug)]
pub struct Identity {
    pub uuid: Uuid,
    pub name: String,
    pub properties: Vec<Property>,
    /// The player's own address.
    pub addr: SocketAddr,
    pub protocol: i32,
    /// The address the player typed, lower case.
    pub host: String,
    /// The version their game is really on, when the proxy translates it to `protocol`.
    pub translated_from: Option<i32>,
}

/// A player who is online.
pub struct Player {
    pub identity: Arc<Identity>,
    /// The server they are on; empty until they are on one.
    server: Mutex<String>,
    /// Whether they are in that server's world, so that the server hears what is sent on their connection.
    settled: AtomicBool,
    control: UnboundedSender<Control>,
}

impl Player {
    pub fn new(identity: Arc<Identity>, control: UnboundedSender<Control>) -> Self {
        Self { identity, server: Mutex::new(String::new()), settled: AtomicBool::new(false), control }
    }

    pub fn server(&self) -> String {
        self.server.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn set_server(&self, name: &str) {
        name.clone_into(&mut self.server.lock().unwrap_or_else(|e| e.into_inner()));
    }

    pub fn is_settled(&self) -> bool {
        self.settled.load(Ordering::Relaxed)
    }

    pub fn settle(&self, settled: bool) {
        self.settled.store(settled, Ordering::Relaxed);
    }

    /// Asks something of the player's connection. False if they have gone.
    pub fn ask(&self, what: Control) -> bool {
        self.control.send(what).is_ok()
    }
}

/// Titan Proxy's own picture for the server list: its logo, 64 by 64.
const DEFAULT_ICON: &[u8] = include_bytes!("../data/icon.png");

/// The picture for the server list, as the text the game expects: `server-icon.png`
/// in `dir` if it is there and a PNG of a sensible size, otherwise the proxy's logo.
fn read_icon(dir: &Path) -> Option<Arc<str>> {
    let bytes = match std::fs::read(dir.join("server-icon.png")) {
        Ok(bytes) if bytes.starts_with(b"\x89PNG\r\n\x1a\n") && bytes.len() <= 64 * 1024 => bytes,
        Ok(_) => {
            crate::warn!("server-icon.png is not a PNG of 64 KB or less, so the proxy's own picture is shown");
            DEFAULT_ICON.to_vec()
        }
        Err(_) => DEFAULT_ICON.to_vec(),
    };
    Some(format!("data:image/png;base64,{}", base64(&bytes)).into())
}

fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = u32::from(chunk[0]) << 16 | u32::from(*chunk.get(1).unwrap_or(&0)) << 8 | u32::from(*chunk.get(2).unwrap_or(&0));
        for i in 0..4 {
            out.push(if i <= chunk.len() { ALPHABET[(n >> (18 - 6 * i) & 63) as usize] as char } else { '=' });
        }
    }
    out
}

/// Counts connections by address, to turn floods away.
#[derive(Default)]
pub struct Limiter {
    seen: Mutex<HashMap<IpAddr, Seen>>,
}

struct Seen {
    /// Connections open now.
    open: u32,
    /// New connections in the ten seconds since `since`.
    recent: u32,
    since: Instant,
}

/// A connection that was let in; when dropped, its place is free again.
pub struct Slot {
    proxy: Arc<Proxy>,
    ip: Option<IpAddr>,
}

impl Drop for Slot {
    fn drop(&mut self) {
        if let Some(ip) = self.ip {
            if let Some(seen) = self.proxy.limiter.seen.lock().unwrap_or_else(|e| e.into_inner()).get_mut(&ip) {
                seen.open = seen.open.saturating_sub(1);
            }
        }
    }
}

const WINDOW: Duration = Duration::from_secs(10);

impl Limiter {
    /// Counts a new connection from `ip`. False if that address has too many.
    fn enter(&self, ip: IpAddr, max_open: u32, max_recent: u32) -> bool {
        let mut seen = self.seen.lock().unwrap_or_else(|e| e.into_inner());
        // Forget addresses that have gone quiet, so the list stays short.
        if seen.len() >= 4096 {
            seen.retain(|_, s| s.open > 0 || s.since.elapsed() < WINDOW);
        }
        let entry = seen.entry(ip).or_insert(Seen { open: 0, recent: 0, since: Instant::now() });
        if entry.since.elapsed() >= WINDOW {
            entry.since = Instant::now();
            entry.recent = 0;
        }
        entry.recent = entry.recent.saturating_add(1);
        if (max_recent > 0 && entry.recent > max_recent) || (max_open > 0 && entry.open >= max_open) {
            return false;
        }
        entry.open += 1;
        true
    }
}

pub struct Proxy {
    /// The settings, which `reload` replaces.
    config: RwLock<Arc<Config>>,
    /// Where the settings are read from.
    pub path: PathBuf,
    pub limiter: Limiter,
    /// Whether only admins may join just now.
    pub maintenance: AtomicBool,
    /// Servers that did not answer when last asked whether they are up.
    down: RwLock<HashSet<String>>,
    /// The picture for the server list, ready to send.
    icon: RwLock<Option<Arc<str>>>,
    /// The key pair for the login encryption of versions before 26.4, made when first needed.
    pub keys: ServerKeys,
    pub agent: ureq::Agent,
    players: Mutex<HashMap<Uuid, Arc<Player>>>,
    /// Connections being served, players or not.
    pub connections: AtomicUsize,
    /// The last server list entry fetched from a server, and when (for `ping_passthrough`).
    pub status_cache: Mutex<HashMap<i32, (std::time::Instant, String)>>,
    /// The last server list entry each backend answered with, by address (for `server_ping`).
    pub server_pings: Mutex<HashMap<String, String>>,
    /// The plugins in the `plugins` folder beside the settings.
    pub plugins: crate::plugins::Plugins,
}

impl Proxy {
    pub fn new(config: Config, path: PathBuf) -> Self {
        let agent = ureq::AgentBuilder::new().timeout(std::time::Duration::from_secs(10)).max_idle_connections(2).build();
        let dir = path.parent().map(Path::to_owned).unwrap_or_default();
        let maintenance = AtomicBool::new(config.maintenance);
        let icon = RwLock::new(if path.as_os_str().is_empty() { None } else { read_icon(&dir) });
        let plugins = crate::plugins::Plugins::load((!path.as_os_str().is_empty()).then(|| dir.join("plugins")), &config);
        Self { config: RwLock::new(Arc::new(config)), path, limiter: Limiter::default(), maintenance, down: RwLock::new(HashSet::new()), icon, keys: ServerKeys::deferred(), agent, players: Mutex::new(HashMap::new()), connections: AtomicUsize::new(0), status_cache: Mutex::new(HashMap::new()), server_pings: Mutex::new(HashMap::new()), plugins }
    }

    /// The settings as they are now.
    pub fn config(&self) -> Arc<Config> {
        self.config.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Reads the settings file again. Players already on stay where they are.
    /// Returns what could not take effect without a restart.
    pub fn reload(&self) -> Result<Vec<&'static str>, String> {
        let new = Config::load(&self.path)?;
        let old = self.config();
        let mut needs_restart = Vec::new();
        if new.bind != old.bind {
            needs_restart.push("bind");
        }
        if new.worker_threads != old.worker_threads {
            needs_restart.push("worker_threads");
        }
        crate::log::set_debug(new.debug);
        // The picture is read again too. Maintenance follows the file only if the
        // file's own setting changed: otherwise what the console set stands.
        let dir = self.path.parent().map(Path::to_owned).unwrap_or_default();
        *self.icon.write().unwrap_or_else(|e| e.into_inner()) = read_icon(&dir);
        if new.maintenance != old.maintenance {
            self.maintenance.store(new.maintenance, Ordering::Relaxed);
        }
        *self.config.write().unwrap_or_else(|e| e.into_inner()) = Arc::new(new);
        self.status_cache.lock().unwrap_or_else(|e| e.into_inner()).clear();
        self.server_pings.lock().unwrap_or_else(|e| e.into_inner()).clear();
        Ok(needs_restart)
    }

    /// Counts a new connection. `None` if its address has too many already.
    pub fn admit(self: &Arc<Self>, ip: IpAddr) -> Option<Slot> {
        // The machine itself is never limited: a front on the same machine, or testing.
        if ip.is_loopback() {
            return Some(Slot { proxy: self.clone(), ip: None });
        }
        let config = self.config();
        self.limiter.enter(ip, config.max_connections_per_ip, config.new_connections_per_ip).then(|| Slot { proxy: self.clone(), ip: Some(ip) })
    }

    /// One of the proxy's messages for a player, with its `{places}` filled in.
    pub fn say(&self, pick: impl Fn(&crate::config::Messages) -> &String, player: &str, values: &[(&str, &str)]) -> String {
        let config = self.config();
        let filled = crate::config::fill(pick(&config.messages), values);
        crate::config::fill(&filled, &[("player", player), ("online", &self.online().to_string()), ("max", &config.max_players.to_string())])
    }

    /// Why a player may not join, if they may not: the network is closed for
    /// maintenance and they are not an admin. (Bans and whitelists are each
    /// server's own business.)
    pub fn refusal(&self, name: &str, uuid: Uuid) -> Option<String> {
        (self.maintenance.load(Ordering::Relaxed) && !self.config().is_admin(name, uuid)).then(|| self.say(|m| &m.maintenance, name, &[]))
    }

    pub fn icon(&self) -> Option<Arc<str>> {
        self.icon.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn is_down(&self, server: &str) -> bool {
        self.down.read().unwrap_or_else(|e| e.into_inner()).contains(server)
    }

    /// Notes whether a server answered. True if that is news.
    pub fn set_down(&self, server: &str, down: bool) -> bool {
        let mut list = self.down.write().unwrap_or_else(|e| e.into_inner());
        if down { list.insert(server.to_owned()) } else { list.remove(server) }
    }

    /// The server to put a player on for a name that is a server or a group:
    /// of those not in `skip`, one that is up before one that is down, and the
    /// one with the fewest players before the fuller.
    pub fn pick(&self, config: &Config, place: &String, skip: &[String], may_be_down: bool) -> Option<String> {
        let mut on: HashMap<String, usize> = HashMap::new();
        let members = config.members(place);
        if members.len() > 1 {
            for player in self.players().values() {
                *on.entry(player.server()).or_default() += 1;
            }
        }
        members
            .iter()
            .filter(|name| config.servers.contains_key(*name) && !skip.contains(name) && (may_be_down || !self.is_down(name)))
            .min_by_key(|name| (self.is_down(name), on.get(*name).copied().unwrap_or(0)))
            .cloned()
    }

    /// Where to put a player who connected by `host`: the first of the places to
    /// try that has a server up, or failing that the first with any server left.
    pub fn route(&self, host: &str, skip: &[String]) -> Option<String> {
        let config = self.config();
        let places = config.servers_for(host);
        places.iter().find_map(|place| self.pick(&config, place, skip, false)).or_else(|| places.iter().find_map(|place| self.pick(&config, place, skip, true)))
    }

    /// Sends players who typed `host` to `place` from now on (for tests).
    #[cfg(test)]
    pub fn reroute(&self, host: &str, place: &str) -> bool {
        let mut config = (*self.config()).clone();
        config.forced_hosts.insert(host.to_owned(), vec![place.to_owned()]);
        *self.config.write().unwrap() = Arc::new(config);
        true
    }

    fn players(&self) -> MutexGuard<'_, HashMap<Uuid, Arc<Player>>> {
        self.players.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Adds a player. Someone already online under the same account is told to go.
    pub fn join(&self, player: Arc<Player>) {
        // The list is let go of before the message is made, which counts who is online.
        let old = self.players().insert(player.identity.uuid, player);
        if let Some(old) = old {
            old.ask(Control::Kick(self.say(|m| &m.replaced, &old.identity.name, &[])));
        }
    }

    /// Takes a player off the list, unless someone newer has taken their place.
    pub fn leave(&self, player: &Arc<Player>) {
        let mut players = self.players();
        if players.get(&player.identity.uuid).is_some_and(|p| Arc::ptr_eq(p, player)) {
            players.remove(&player.identity.uuid);
        }
    }

    pub fn online(&self) -> usize {
        self.players().len()
    }

    pub fn everyone(&self) -> Vec<Arc<Player>> {
        self.players().values().cloned().collect()
    }

    pub fn find(&self, name: &str) -> Option<Arc<Player>> {
        self.players().values().find(|p| p.identity.name.eq_ignore_ascii_case(name)).cloned()
    }

    /// Has a player's game (or everyone's) told again which commands they may use.
    pub fn refresh_commands(&self, who: Option<Uuid>) {
        let players = self.players();
        for player in players.values().filter(|p| who.is_none_or(|who| p.identity.uuid == who)) {
            player.ask(Control::Commands);
        }
    }

    /// The names of the players on a server, sorted.
    pub fn names_on(&self, server: &str) -> Vec<String> {
        let mut names: Vec<String> = self.players().values().filter(|p| p.server() == server).map(|p| p.identity.name.clone()).collect();
        names.sort_unstable();
        names
    }

    pub fn note_connection(&self, delta: isize) {
        if delta > 0 {
            self.connections.fetch_add(1, Ordering::Relaxed);
        } else {
            self.connections.fetch_sub(1, Ordering::Relaxed);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_is_the_standard_kind() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
        assert_eq!(base64(&[0xfb, 0xff]), "+/8=");
    }

    #[test]
    fn an_address_is_limited_in_how_many_connections_it_opens_and_how_fast() {
        let limiter = Limiter::default();
        let ip: IpAddr = "203.0.113.7".parse().unwrap();
        let other: IpAddr = "203.0.113.8".parse().unwrap();
        // Three at once.
        assert!((0..3).all(|_| limiter.enter(ip, 3, 0)));
        assert!(!limiter.enter(ip, 3, 0), "a fourth at once is turned away");
        assert!(limiter.enter(other, 3, 0), "another address is not affected");
        // Five in ten seconds, however few are open.
        let limiter = Limiter::default();
        for n in 1..=7 {
            let let_in = limiter.enter(ip, 0, 5);
            assert_eq!(let_in, n <= 5, "connection {n}");
            if let_in {
                limiter.seen.lock().unwrap().get_mut(&ip).unwrap().open -= 1;
            }
        }
        // After the ten seconds it may connect again.
        limiter.seen.lock().unwrap().get_mut(&ip).unwrap().since = Instant::now() - WINDOW;
        assert!(limiter.enter(ip, 0, 5));
    }
}
