//! What every connection shares: the settings and who is online.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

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

pub struct Proxy {
    pub config: Config,
    /// The shared secret for forwarding; empty if no server needs one.
    pub secret: Vec<u8>,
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
    pub fn new(config: Config, secret: Vec<u8>) -> Self {
        let agent = ureq::AgentBuilder::new().timeout(std::time::Duration::from_secs(10)).max_idle_connections(2).build();
        Self { config, secret, keys: ServerKeys::deferred(), agent, players: Mutex::new(HashMap::new()), connections: AtomicUsize::new(0), status_cache: Mutex::new(HashMap::new()) }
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
