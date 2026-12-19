//! What every connection shares: the settings and who is online.

use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, RwLock};
use std::time::{Duration, Instant};

use titan_multiversion::crypto::ServerKeys;
use titan_protocol::packets::login::Property;
use tokio::sync::mpsc::UnboundedSender;
use uuid::Uuid;

use crate::config::Config;

/// Something asked of a player's connection from outside it.
#[derive(Debug)]
pub enum Control {
    /// Move to this server.
    Connect(String),
    /// Disconnect, with this text.
    Kick(String),
    /// Show this in chat.
    Chat(String),
    /// Pass a plugin message to the server the player is on (channel, data).
    ToServer(String, Vec<u8>),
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
}

/// A player who is online.
pub struct Player {
    pub identity: Arc<Identity>,
    /// The server they are on; empty until they are on one.
    server: Mutex<String>,
    control: UnboundedSender<Control>,
}

impl Player {
    pub fn new(identity: Arc<Identity>, control: UnboundedSender<Control>) -> Self {
        Self { identity, server: Mutex::new(String::new()), control }
    }

    pub fn server(&self) -> String {
        self.server.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn set_server(&self, name: &str) {
        name.clone_into(&mut self.server.lock().unwrap_or_else(|e| e.into_inner()));
    }

    /// Asks something of the player's connection. False if they have gone.
    pub fn ask(&self, what: Control) -> bool {
        self.control.send(what).is_ok()
    }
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
    /// The key pair for the login encryption of versions before 26.4, made when first needed.
    pub keys: ServerKeys,
    pub agent: ureq::Agent,
    players: Mutex<HashMap<Uuid, Arc<Player>>>,
    /// Connections being served, players or not.
    pub connections: AtomicUsize,
    /// The last server list entry fetched from a server, and when (for `ping_passthrough`).
    pub status_cache: Mutex<HashMap<i32, (std::time::Instant, String)>>,
}

impl Proxy {
    pub fn new(config: Config, path: PathBuf) -> Self {
        let agent = ureq::AgentBuilder::new().timeout(std::time::Duration::from_secs(10)).max_idle_connections(2).build();
        Self { config: RwLock::new(Arc::new(config)), path, limiter: Limiter::default(), keys: ServerKeys::deferred(), agent, players: Mutex::new(HashMap::new()), connections: AtomicUsize::new(0), status_cache: Mutex::new(HashMap::new()) }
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
        *self.config.write().unwrap_or_else(|e| e.into_inner()) = Arc::new(new);
        self.status_cache.lock().unwrap_or_else(|e| e.into_inner()).clear();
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

    fn players(&self) -> MutexGuard<'_, HashMap<Uuid, Arc<Player>>> {
        self.players.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Adds a player. Someone already online under the same account is told to go.
    pub fn join(&self, player: Arc<Player>) {
        if let Some(old) = self.players().insert(player.identity.uuid, player) {
            old.ask(Control::Kick("You logged in from another location".to_owned()));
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
