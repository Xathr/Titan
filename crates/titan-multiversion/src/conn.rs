//! One player connection: the client side (in its own protocol version) and, once logged in,
//! the backend side (Pumpkin, 26.3). Drives handshake → status/login → configuration/play.

use std::net::SocketAddr;

use crate::auth::{Profile, Property};
use crate::color;
use crate::config;
use crate::config::Config;
use crate::crypto::{self, ServerKeys};
use crate::net::reactor::Token;
use crate::platform::now_millis;
use crate::proto::buf::{offline_uuid, uuid_to_string, Reader, Writer};
use crate::proto::frame::{Inbound, Outbound};
use crate::proto::login;
use crate::proto::version::{Version, BACKEND};
use crate::translate::{self, Chain, Packet, State};

// 26.4 (backend) control packet ids.
pub mod ids {
    pub const LOGIN_C_DISCONNECT: i32 = 0x00;
    pub const LOGIN_C_HELLO: i32 = 0x01;
    pub const LOGIN_C_FINISHED: i32 = 0x02;
    pub const LOGIN_C_COMPRESSION: i32 = 0x03;
    pub const LOGIN_C_CUSTOM_QUERY: i32 = 0x04;
    pub const LOGIN_C_APPLY_OPTIONS: i32 = 0x06;
    pub const LOGIN_S_OPTIONS_APPLIED: i32 = 0x05;
    pub const LOGIN_S_HELLO: i32 = 0x00;
    pub const LOGIN_S_KEY: i32 = 0x01;
    pub const LOGIN_S_CUSTOM_QUERY_ANSWER: i32 = 0x02;
    pub const LOGIN_S_ACKNOWLEDGED: i32 = 0x03;
    pub const CONFIG_C_DISCONNECT: i32 = 0x02;
    pub const CONFIG_C_FINISH: i32 = 0x03;
    pub const CONFIG_S_FINISH: i32 = 0x03;
    pub const PLAY_C_DISCONNECT: i32 = 33;
    pub const PLAY_C_START_CONFIGURATION: i32 = 121;
    pub const PLAY_S_CONFIGURATION_ACKNOWLEDGED: i32 = 16;
    pub const STATUS_C_RESPONSE: i32 = 0x00;
    pub const STATUS_C_PONG: i32 = 0x01;
    pub const STATUS_S_REQUEST: i32 = 0x00;
    pub const STATUS_S_PING: i32 = 0x01;
    pub const VELOCITY_CHANNEL: &str = "velocity:player_info";
}

/// What a 26.4 login switches on after the acknowledgement: encryption and compression.
const OPTION_ENCRYPTION: u8 = 1;
const OPTION_COMPRESSION: u8 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Handshake,
    /// Waiting for status_request / ping from the client.
    Status,
    /// Fetching the backend's status to answer the client's request.
    StatusBackendHandshake,
    StatusBackendWait,
    LoginStart,
    /// Encryption request sent, waiting for the key response.
    LoginAwaitKey,
    /// 26.4 clients: told to switch encryption on, waiting for them to say they have.
    LoginAwaitOptions,
    /// Behind a proxy: asked it who the player is, waiting for its signed answer.
    LoginAwaitForward,
    /// hasJoined in flight.
    LoginAuth,
    /// Connecting + logging into the backend.
    BackendConnecting,
    BackendLogin,
    /// Backend finished login; waiting for the client's login_acknowledged.
    AwaitClientLoginAck,
    Configuration,
    Play,
    Closed,
}

pub enum Action {
    /// Queue bytes to the client socket.
    SendClient(Vec<u8>),
    /// Queue bytes to the backend socket.
    SendBackend(Vec<u8>),
    /// Open the backend connection.
    ConnectBackend,
    /// Start a session check; the proxy registers the pollable.
    StartAuth { username: String, server_hash: String, ip: Option<String> },
    /// Pumpkin's server-list reply, to reuse for pings in the next moment.
    CacheStatus(String),
    /// Close this connection's link to Pumpkin (after flushing), keeping the client.
    CloseBackend,
    /// Close the client (after flushing) with a reason for the log.
    Close(String),
    Log(String),
}

pub struct Connection {
    pub client: Token,
    pub backend: Option<Token>,
    pub peer: SocketAddr,
    pub phase: Phase,
    pub client_version: Version,
    pub client_in: Inbound,
    pub client_out: Outbound,
    pub backend_in: Inbound,
    pub backend_out: Outbound,
    pub created_ms: u64,
    pub username: String,
    /// The address and port the player typed, passed on to the server behind (a proxy picks
    /// a server by it).
    pub client_host: (String, u16),
    pub client_uuid: u128,
    pub profile: Option<Profile>,
    verify_token: Vec<u8>,
    pub chain: Option<Chain>,
    /// For clients on Pumpkin's own version: corrects the few packets Pumpkin sends that a
    /// client rejects (see `translate::v26_2::items::Repair`).
    native_repair: Option<translate::v26_3::V26_4To26_3>,
    /// 26.4 clients: the key exchange in progress, and the keys it gave once checked.
    exchange: Option<crate::key_exchange::Exchange>,
    stream_keys: Option<crate::key_exchange::StreamKeys>,
    /// 26.4 announces compression at login but switches it on only after the login acknowledgement.
    client_compression_later: Option<i32>,
    backend_compression_later: Option<i32>,
    state: State,
    /// Client-side state (lags the backend by one ack).
    client_state: State,
    /// Clientbound packets held while the client finishes its login/config ack.
    held_clientbound: Vec<Vec<u8>>,
    status_ping_payload: Option<i64>,
    pending_status_request: bool,
    /// The server-list reply has been sent; a connection gets one.
    status_answered: bool,
}

pub struct Shared<'a> {
    pub config: &'a Config,
    pub keys: &'a ServerKeys,
    pub backend_addr: SocketAddr,
    /// Pumpkin's server-list reply from the last second, if any: answered from here instead of
    /// opening a new connection to Pumpkin for every ping.
    pub cached_status: Option<&'a str>,
}

impl Connection {
    pub fn new(client: Token, peer: SocketAddr) -> Self {
        Self {
            client,
            backend: None,
            peer,
            phase: Phase::Handshake,
            client_version: BACKEND,
            client_in: Inbound::with_max_frame(crate::proto::frame::MAX_FRAME_BEFORE_LOGIN),
            client_out: Outbound::default(),
            backend_in: Inbound::default(),
            backend_out: Outbound::default(),
            created_ms: now_millis(),
            username: String::new(),
            client_host: (String::new(), 0),
            client_uuid: 0,
            profile: None,
            verify_token: Vec::new(),
            chain: None,
            native_repair: None,
            exchange: None,
            stream_keys: None,
            client_compression_later: None,
            backend_compression_later: None,
            state: State::Configuration,
            client_state: State::Configuration,
            held_clientbound: Vec::new(),
            status_ping_payload: None,
            pending_status_request: false,
            status_answered: false,
        }
    }

    /// Not yet in the game: handshake, server list ping or login.
    pub fn is_logging_in(&self) -> bool {
        !matches!(self.phase, Phase::Configuration | Phase::Play | Phase::Closed)
    }

    fn client_pkt(&mut self, pkt: &Packet, out: &mut Vec<Action>) {
        let mut bytes = Vec::new();
        self.client_out.frame_packet(pkt.id, &pkt.payload, &mut bytes);
        self.client_out.seal(&mut bytes);
        out.push(Action::SendClient(bytes));
    }

    fn backend_pkt(&mut self, pkt: &Packet, out: &mut Vec<Action>) {
        let mut bytes = Vec::new();
        self.backend_out.frame_packet(pkt.id, &pkt.payload, &mut bytes);
        out.push(Action::SendBackend(bytes));
    }

    /// Disconnects the client with one of the plugin's messages, by its language key.
    fn kick_key(&mut self, key: &str, values: &[(&str, &str)], out: &mut Vec<Action>) {
        let json = crate::i18n::kick(&config::get().language, self.client_version.protocol, key, values);
        // the console gets it in the server's language, whatever the player was told
        let reason = crate::i18n::console(key, values);
        self.kick_component(&json, &reason, out);
    }

    fn kick_json(&mut self, message: &str, out: &mut Vec<Action>) {
        // a coloured console text is sent as coloured parts, never as raw console codes
        let json = if message.contains('\x1b') { color::chat_json(message) } else { serde_json::json!({ "text": message }).to_string() };
        self.kick_component(&json, &color::strip(message), out);
    }

    /// Sends a login disconnect (a JSON text component, in all supported versions) and closes.
    fn kick_component(&mut self, json: &str, message: &str, out: &mut Vec<Action>) {
        let mut w = Writer::new();
        w.string(json);
        let pkt = Packet::new(ids::LOGIN_C_DISCONNECT, w.into_inner());
        if matches!(self.phase, Phase::LoginStart | Phase::LoginAwaitKey | Phase::LoginAwaitOptions | Phase::LoginAwaitForward | Phase::LoginAuth | Phase::BackendConnecting | Phase::BackendLogin) {
            self.client_pkt(&pkt, out);
        } else if matches!(self.phase, Phase::AwaitClientLoginAck | Phase::Configuration | Phase::Play) {
            // Past login the reason goes out as the server's own disconnect packet,
            // translated like any other, so the player sees why and not a bare "Disconnected".
            let id = if self.state == State::Play { ids::PLAY_C_DISCONNECT } else { ids::CONFIG_C_DISCONNECT };
            let text = message.as_bytes();
            let mut payload = vec![0x08];
            payload.extend_from_slice(&(text.len().min(usize::from(u16::MAX)) as u16).to_be_bytes());
            payload.extend_from_slice(&text[..text.len().min(usize::from(u16::MAX))]);
            let _ = self.relay_clientbound(id, payload, out);
        }
        self.phase = Phase::Closed;
        out.push(Action::Close(message.to_string()));
    }

    /// Bytes arrived from the client socket.
    pub fn on_client_data(&mut self, data: &[u8], shared: &Shared, out: &mut Vec<Action>) {
        self.client_in.feed(data);
        loop {
            match self.client_in.next_packet() {
                Ok(Some(pkt)) => {
                    if let Err(e) = self.handle_client_packet(pkt, shared, out) {
                        // In the world, a packet from the game that cannot be translated is
                        // left out and reported; the player stays.
                        if self.phase == Phase::Play {
                            err_log(out, color::bad(&format!("could not translate a packet from {}: {e}", self.username)));
                            continue;
                        }
                        self.kick_json(&e, out);
                        return;
                    }
                    if self.phase == Phase::Closed {
                        return;
                    }
                }
                Ok(None) => return,
                Err(e) => {
                    self.kick_key("kick.protocol_error", &[("error", &e.to_string())], out);
                    return;
                }
            }
        }
    }

    fn handle_client_packet(&mut self, raw: Vec<u8>, shared: &Shared, out: &mut Vec<Action>) -> Result<(), String> {
        let mut r = Reader::new(&raw);
        let id = r.varint().map_err(|e| e.to_string())?;
        let id_len = r.position();
        let mut payload = raw;
        payload.drain(..id_len);
        match self.phase {
            Phase::Handshake => self.handle_handshake(id, &payload, shared, out),
            Phase::Status | Phase::StatusBackendHandshake | Phase::StatusBackendWait => self.handle_status(id, &payload, shared, out),
            Phase::LoginStart => self.handle_login_start(id, &payload, shared, out),
            Phase::LoginAwaitKey => self.handle_login_key(id, &payload, shared, out),
            Phase::LoginAwaitOptions => self.handle_options_applied(id, shared, out),
            Phase::LoginAwaitForward => self.handle_forwarded(id, &payload, shared, out),
            Phase::LoginAuth | Phase::BackendConnecting | Phase::BackendLogin => {
                // Clients send nothing here (cookie responses aside); ignore.
                Ok(())
            }
            Phase::AwaitClientLoginAck => {
                if id == ids::LOGIN_S_ACKNOWLEDGED {
                    self.enter_configuration(shared, out);
                }
                Ok(())
            }
            Phase::Configuration | Phase::Play => self.relay_serverbound(id, payload, out),
            Phase::Closed => Ok(()),
        }
    }

    /// The client acknowledged login (or, for clients without a configuration phase, the proxy
    /// did for it): both sides enter configuration. Tell the backend, release held packets.
    fn enter_configuration(&mut self, shared: &Shared, out: &mut Vec<Action>) {
        if config::get().logging.joins {
            let auth = crate::i18n::console(if shared.config.auth.online_mode { "console.online" } else { "console.offline" }, &[]);
            let how = match &self.chain {
                Some(c) if !c.is_passthrough() => crate::i18n::console("console.join_translated", &[("server", &crate::proto::version::BACKEND.name()), ("auth", &auth)]),
                _ => crate::i18n::console("console.join_native", &[("auth", &auth)]),
            };
            out.push(Action::Log(format!("{} {} {}", self.describe(), color::good(&crate::i18n::console("console.joined", &[])), color::dim(&how))));
        }
        self.phase = Phase::Configuration;
        self.client_in.max_frame = crate::proto::frame::MAX_FRAME;
        // A native client with the same compression threshold as Pumpkin gets Pumpkin's
        // compressed frames unchanged. The threshold must be high enough that the small
        // packets used to track login/configuration state are never compressed.
        // Pumpkin's compressed frames used to be passed to native clients as they were. They are
        // decoded now, because some of Pumpkin's packets have to be corrected on the way
        // (`native_repair`), and a packet cannot be checked without reading it.
        self.backend_in.keep_compressed = false;
        self.state = State::Configuration;
        self.client_state = State::Configuration;
        let ack = Packet::new(ids::LOGIN_S_ACKNOWLEDGED, Vec::new());
        self.backend_pkt(&ack, out);
        // Compression announced at login starts now, on both links, after this acknowledgement.
        if let Some(threshold) = self.backend_compression_later.take() {
            self.backend_in.compression = threshold;
            self.backend_out.compression = threshold;
        }
        if let Some(threshold) = self.client_compression_later.take() {
            self.client_in.compression = threshold;
            self.client_out.compression = threshold;
        }
        let held = std::mem::take(&mut self.held_clientbound);
        for bytes in held {
            out.push(Action::SendClient(bytes));
        }
    }

    fn handle_handshake(&mut self, id: i32, payload: &[u8], shared: &Shared, out: &mut Vec<Action>) -> Result<(), String> {
        if id != 0 {
            return Err("expected handshake".into());
        }
        let mut r = Reader::new(payload);
        let protocol = r.varint().map_err(|e| e.to_string())?;
        let address = r.string_max(255).map_err(|e| e.to_string())?;
        let port = r.u16().map_err(|e| e.to_string())?;
        self.client_host = (address.to_string(), port);
        let next = r.varint().map_err(|e| e.to_string())?;
        self.client_version = Version { protocol };
        let peer = self.peer;
        debug_log(out, || format!("{peer} handshake: {} (protocol {protocol}), {}", Version { protocol }.name(), match next { 1 => "server list ping", 2 => "login", 3 => "transfer", _ => "unknown" }));
        match next {
            1 => {
                self.phase = Phase::Status;
                Ok(())
            }
            2 | 3 => {
                if !translate::is_supported(self.client_version) || !shared.config.versions.permits(self.client_version) {
                    self.phase = Phase::LoginStart; // so the kick is delivered as a login disconnect
                    // Sent before the client has said anything about itself, and to clients of any
                    // age: in the server's language, with any colours as ones every version knows.
                    let values = [("versions", translate::allowed_range(&shared.config.versions)), ("client", self.client_version.name())];
                    let values: Vec<(&str, &str)> = values.iter().map(|(name, value)| (*name, value.as_str())).collect();
                    self.kick_key("kick.unsupported_version", &values, out);
                    return Ok(());
                }
                self.chain = Chain::for_client(self.client_version);
                self.phase = Phase::LoginStart;
                Ok(())
            }
            _ => Err("bad next state".into()),
        }
    }

    fn handle_status(&mut self, id: i32, payload: &[u8], shared: &Shared, out: &mut Vec<Action>) -> Result<(), String> {
        match id {
            ids::STATUS_S_REQUEST => {
                // The game asks once per connection. Answering every repeat would let one
                // connection have megabytes of replies made and queued for it.
                if self.status_answered || self.pending_status_request {
                    return Err("more than one status request".into());
                }
                // Ask the backend for its status so MOTD/favicon/player count stay Pumpkin's.
                self.pending_status_request = true;
                if self.phase == Phase::Status
                    && let Some(json) = shared.cached_status
                {
                    self.finish_status(Some(json), shared, out);
                } else if self.phase == Phase::Status {
                    self.phase = Phase::StatusBackendHandshake;
                    out.push(Action::ConnectBackend);
                }
                Ok(())
            }
            ids::STATUS_S_PING => {
                let mut r = Reader::new(payload);
                let v = r.i64().map_err(|e| e.to_string())?;
                if self.pending_status_request {
                    self.status_ping_payload = Some(v);
                } else {
                    let mut w = Writer::new();
                    w.i64(v);
                    let pkt = Packet::new(ids::STATUS_C_PONG, w.into_inner());
                    self.client_pkt(&pkt, out);
                    self.phase = Phase::Closed;
                    out.push(Action::Close("status done".into()));
                }
                Ok(())
            }
            _ => Err("unexpected status packet".into()),
        }
    }

    /// Backend connected while in status mode: send handshake + request.
    fn status_backend_connected(&mut self, shared: &Shared, out: &mut Vec<Action>) {
        let mut w = Writer::new();
        w.varint(BACKEND.protocol);
        self.write_backend_host(&mut w, shared);
        w.varint(1);
        let hs = Packet::new(0, w.into_inner());
        self.backend_pkt(&hs, out);
        let req = Packet::new(ids::STATUS_S_REQUEST, Vec::new());
        self.backend_pkt(&req, out);
        self.phase = Phase::StatusBackendWait;
    }

    /// The address in a handshake to the server behind: the one the player typed, if known.
    fn write_backend_host(&self, w: &mut Writer, shared: &Shared) {
        if self.client_host.0.is_empty() {
            w.string(&shared.backend_addr.ip().to_string());
            w.u16(shared.backend_addr.port());
        } else {
            w.string(&self.client_host.0);
            w.u16(self.client_host.1);
        }
    }

    fn status_fallback_json(&self, shared: &Shared) -> String {
        serde_json::json!({
            "version": { "name": self.version_name(shared), "protocol": self.client_version.protocol },
            "players": { "max": 0, "online": 0 },
            "description": { "text": "Server starting..." }
        })
        .to_string()
    }

    fn version_name(&self, shared: &Shared) -> String {
        if shared.config.status.version_name.is_empty() { translate::allowed_range(&shared.config.versions) } else { shared.config.status.version_name.clone() }
    }

    fn finish_status(&mut self, backend_json: Option<&str>, shared: &Shared, out: &mut Vec<Action>) {
        let peer = self.peer;
        let live = backend_json.is_some();
        debug_log(out, || format!("{peer} server list reply ({})", if live { "from Pumpkin" } else { "Pumpkin unreachable, fallback" }));
        let mut json: serde_json::Value = backend_json
            .and_then(|j| serde_json::from_str(j).ok())
            .unwrap_or_else(|| serde_json::from_str(&self.status_fallback_json(shared)).unwrap());
        // Report a protocol the client accepts (its own, if we can translate it), and our version range.
        let supported = translate::is_supported(self.client_version) && shared.config.versions.permits(self.client_version);
        let protocol = if supported { self.client_version.protocol } else { BACKEND.protocol };
        json["version"] = serde_json::json!({ "name": self.version_name(shared), "protocol": protocol });
        let mut w = Writer::new();
        w.string(&json.to_string());
        let pkt = Packet::new(ids::STATUS_C_RESPONSE, w.into_inner());
        self.client_pkt(&pkt, out);
        self.pending_status_request = false;
        self.status_answered = true;
        if let Some(v) = self.status_ping_payload.take() {
            let mut w = Writer::new();
            w.i64(v);
            let pkt = Packet::new(ids::STATUS_C_PONG, w.into_inner());
            self.client_pkt(&pkt, out);
            self.phase = Phase::Closed;
            out.push(Action::Close("status done".into()));
        } else {
            self.phase = Phase::Status;
        }
    }

    fn handle_login_start(&mut self, id: i32, payload: &[u8], shared: &Shared, out: &mut Vec<Action>) -> Result<(), String> {
        if id != ids::LOGIN_S_HELLO {
            return Err("expected login start".into());
        }
        let start = login::parse_login_start(self.client_version.protocol, payload).map_err(|e| e.to_string())?;
        let name = start.name.to_string();
        if name.is_empty() || name.len() > 16 || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            return Err("Invalid characters in username".into());
        }
        // Only shown in the console: the uuid players get comes from Mojang or their name.
        let uuid = start.uuid.unwrap_or_else(|| offline_uuid(&name));
        self.username = name.clone();
        self.client_uuid = uuid;
        if !shared.config.auth.proxy_secret.is_empty() {
            // Behind a proxy: it has checked the player. Ask it who they are, the way Velocity
            // and Titan Proxy answer (a login plugin request; the byte is the newest layout known).
            let mut w = Writer::new();
            w.varint(0);
            w.string(ids::VELOCITY_CHANNEL);
            w.u8(4);
            let pkt = Packet::new(ids::LOGIN_C_CUSTOM_QUERY, w.into_inner());
            self.client_pkt(&pkt, out);
            self.phase = Phase::LoginAwaitForward;
            return Ok(());
        }
        let online = shared.config.auth.online_mode;
        debug_log(out, || format!("{} login start as {name} ({} mode)", self.peer, if online { "online" } else { "offline" }));
        if shared.config.auth.online_mode {
            if self.client_version.protocol >= 778 {
                let exchange = crate::key_exchange::Exchange::new(self.client_version.protocol, true);
                let pkt = Packet::new(ids::LOGIN_C_HELLO, login::encryption_request_26_4(exchange.salt, exchange.public_key(), true));
                self.exchange = Some(exchange);
                self.client_pkt(&pkt, out);
            } else {
                self.verify_token = crypto::random_bytes(4);
                let pkt = self.encode_encryption_request(shared.keys.public_der()?);
                self.client_pkt(&pkt, out);
            }
            self.phase = Phase::LoginAwaitKey;
            Ok(())
        } else {
            self.profile = Some(Profile { id: offline_uuid(&name), name, properties: Vec::new() });
            self.after_auth(shared, out);
            Ok(())
        }
    }

    /// The proxy's answer to "who is this player": taken only if it is signed with the secret.
    fn handle_forwarded(&mut self, id: i32, payload: &[u8], shared: &Shared, out: &mut Vec<Action>) -> Result<(), String> {
        const REFUSED: &str = "This server only takes players through its proxy.";
        if id != ids::LOGIN_S_CUSTOM_QUERY_ANSWER {
            return Err(REFUSED.into());
        }
        let mut r = Reader::new(payload);
        let understood = r.varint().is_ok() && r.bool().unwrap_or(false);
        let data = r.remaining();
        let Some((address, profile)) = understood.then(|| read_forwarded(&shared.config.auth.proxy_secret, data)).flatten() else {
            return Err(REFUSED.into());
        };
        if let Ok(ip) = address.parse::<std::net::IpAddr>() {
            self.peer = SocketAddr::new(ip, 0);
        }
        self.username = profile.name.clone();
        self.client_uuid = profile.id;
        self.profile = Some(profile);
        self.after_auth(shared, out);
        Ok(())
    }

    fn handle_login_key(&mut self, id: i32, payload: &[u8], shared: &Shared, out: &mut Vec<Action>) -> Result<(), String> {
        if id != ids::LOGIN_S_KEY {
            return Err("expected encryption response".into());
        }
        if self.client_version.protocol >= 778 {
            return self.handle_key_exchange(payload, shared, out);
        }
        let (enc_secret, enc_token) = login::parse_encryption_response(self.client_version.protocol, payload).map_err(|e| e.to_string())?;
        // One answer for every way this can fail. Telling a client whether the RSA padding, the
        // token or the key length was wrong would let it probe the server key one guess at a time.
        const FAILED: &str = "Encryption failed";
        let secret = shared.keys.decrypt(enc_secret).map_err(|_| FAILED)?;
        let key: [u8; 16] = secret[..].try_into().map_err(|_| FAILED)?;
        // A 1.19 to 1.19.2 client with a chat key signs the token instead of encrypting it, to
        // prove it owns that key. The key is not used here (those clients' chat goes unsigned), so
        // there is nothing to check; who the player is still rests on the session check with
        // Mojang below, which is tied to this shared secret.
        if let Some(enc_token) = enc_token {
            let token = shared.keys.decrypt(enc_token).map_err(|_| FAILED)?;
            if token != self.verify_token {
                return Err(FAILED.into());
            }
        }
        self.client_in.enable_encryption(key);
        self.client_out.enable_encryption(key);
        let hash = crypto::server_hash("", &secret, shared.keys.public_der().map_err(|_| FAILED)?);
        let ip = if shared.config.auth.prevent_proxy_connections { Some(self.peer.ip().to_string()) } else { None };
        self.phase = Phase::LoginAuth;
        debug_log(out, || format!("{} encryption set up, checking the session with Mojang", self.username));
        out.push(Action::StartAuth { username: self.username.clone(), server_hash: hash, ip });
        Ok(())
    }

    /// A 26.4 client's answer: its key and a signature over the exchange. Encryption starts only
    /// once the client confirms the options, after the session check.
    fn handle_key_exchange(&mut self, payload: &[u8], shared: &Shared, out: &mut Vec<Action>) -> Result<(), String> {
        const FAILED: &str = "Encryption failed";
        let (client_key, signature) = login::parse_key_exchange_response(payload).map_err(|_| FAILED)?;
        let exchange = self.exchange.take().ok_or(FAILED)?;
        let outcome = exchange.finish(client_key, signature, &self.username).map_err(|_| FAILED)?;
        self.stream_keys = Some(outcome.keys);
        let ip = if shared.config.auth.prevent_proxy_connections { Some(self.peer.ip().to_string()) } else { None };
        self.phase = Phase::LoginAuth;
        debug_log(out, || format!("{} key exchange checked, checking the session with Mojang", self.username));
        out.push(Action::StartAuth { username: self.username.clone(), server_hash: outcome.digest, ip });
        Ok(())
    }

    /// A 26.4 client has switched encryption on.
    fn handle_options_applied(&mut self, id: i32, shared: &Shared, out: &mut Vec<Action>) -> Result<(), String> {
        if id != ids::LOGIN_S_OPTIONS_APPLIED {
            return Err("expected the options acknowledgement".into());
        }
        let keys = self.stream_keys.take().ok_or("Unexpected acknowledgement packet")?;
        self.client_in.enable_encryption_with_iv(keys.inbound_key, keys.inbound_iv);
        self.client_out.enable_encryption_with_iv(keys.outbound_key, keys.outbound_iv);
        self.after_auth(shared, out);
        Ok(())
    }

    /// Called by the proxy when the session check finished.
    pub fn on_auth(&mut self, result: crate::auth::AuthOutcome, shared: &Shared, out: &mut Vec<Action>) {
        match result {
            crate::auth::AuthOutcome::Ok(profile) => {
                if !profile.name.eq_ignore_ascii_case(&self.username) {
                    self.kick_key("kick.username_mismatch", &[], out);
                    return;
                }
                self.username = profile.name.clone();
                debug_log(out, || format!("{} verified by Mojang (uuid {})", profile.name, uuid_to_string(profile.id)));
                self.profile = Some(profile);
                if self.stream_keys.is_some() {
                    // 26.4: tell the client to switch encryption on before anything else is sent.
                    let pkt = Packet::new(ids::LOGIN_C_APPLY_OPTIONS, vec![OPTION_ENCRYPTION]);
                    self.client_pkt(&pkt, out);
                    self.phase = Phase::LoginAwaitOptions;
                } else {
                    self.after_auth(shared, out);
                }
            }
            crate::auth::AuthOutcome::InvalidSession => {
                self.kick_key("kick.invalid_session", &[], out);
            }
            crate::auth::AuthOutcome::Error(e) => {
                err_log(out, color::bad(&crate::i18n::console("console.session_check_failed", &[("player", &self.username), ("error", &e)])));
                self.kick_key("kick.auth_servers_down", &[], out);
            }
        }
    }

    fn after_auth(&mut self, shared: &Shared, out: &mut Vec<Action>) {
        // Compression towards the client, then connect to Pumpkin.
        let threshold = shared.config.limits.compression_threshold;
        if threshold >= 0 {
            let mut w = Writer::new();
            w.varint(threshold);
            let pkt = Packet::new(ids::LOGIN_C_COMPRESSION, w.into_inner());
            self.client_pkt(&pkt, out);
            if self.client_version.protocol >= 778 {
                self.client_compression_later = Some(threshold);
            } else {
                self.client_in.compression = threshold;
                self.client_out.compression = threshold;
            }
        }
        self.phase = Phase::BackendConnecting;
        debug_log(out, || format!("{} connecting to Pumpkin at {}", self.username, shared.backend_addr));
        out.push(Action::ConnectBackend);
    }

    /// The backend socket is connected.
    pub fn on_backend_connected(&mut self, shared: &Shared, out: &mut Vec<Action>) {
        match self.phase {
            Phase::StatusBackendHandshake => self.status_backend_connected(shared, out),
            Phase::BackendConnecting => {
                let mut w = Writer::new();
                w.varint(BACKEND.protocol);
                self.write_backend_host(&mut w, shared);
                w.varint(2);
                let hs = Packet::new(0, w.into_inner());
                self.backend_pkt(&hs, out);
                let profile = self.profile.as_ref().expect("profile set before backend connect");
                let mut w = Writer::new();
                w.string(&profile.name);
                w.uuid(profile.id);
                let hello = Packet::new(ids::LOGIN_S_HELLO, w.into_inner());
                self.backend_pkt(&hello, out);
                debug_log(out, || format!("{} connected to Pumpkin, logging in with forwarded identity", self.username));
                self.phase = Phase::BackendLogin;
            }
            _ => {}
        }
    }

    pub fn on_backend_connect_failed(&mut self, error: &str, shared: &Shared, out: &mut Vec<Action>) {
        match self.phase {
            Phase::StatusBackendHandshake => self.finish_status(None, shared, out),
            _ => {
                err_log(out, color::bad(&crate::i18n::console("console.backend_connect_failed", &[("error", &error.to_string())])));
                self.kick_key("kick.server_starting", &[], out);
            }
        }
    }

    /// Bytes arrived from the backend socket.
    pub fn on_backend_data(&mut self, data: &[u8], shared: &Shared, out: &mut Vec<Action>) {
        self.backend_in.feed(data);
        loop {
            match self.backend_in.next_frame() {
                Ok(Some(crate::proto::frame::Frame::Compressed(body))) => {
                    // Native client, same compression threshold: forward Pumpkin's compressed
                    // frame as it is (only encryption is added).
                    let mut bytes = Vec::new();
                    self.client_out.frame_compressed(&body, &mut bytes);
                    self.client_out.seal(&mut bytes);
                    out.push(Action::SendClient(bytes));
                }
                Ok(Some(crate::proto::frame::Frame::Packet(pkt))) => {
                    if let Err(e) = self.handle_backend_packet(pkt, shared, out) {
                        err_log(out, color::bad(&crate::i18n::console("console.backend_packet_error", &[("player", &self.username), ("error", &e)])));
                        // In the world, one packet that cannot be translated is left out
                        // (and reported) rather than costing the player their connection.
                        if self.phase == Phase::Play {
                            continue;
                        }
                        self.kick_json(&format!("The server could not translate a packet for Minecraft {}: {e}", self.client_version.name()), out);
                        return;
                    }
                    if self.phase == Phase::Closed {
                        return;
                    }
                }
                Ok(None) => return,
                Err(e) => {
                    err_log(out, color::bad(&crate::i18n::console("console.backend_framing_error", &[("error", &e.to_string())])));
                    self.kick_key("kick.internal_error", &[], out);
                    return;
                }
            }
        }
    }

    pub fn on_backend_closed(&mut self, reason: &str, shared: &Shared, out: &mut Vec<Action>) {
        match self.phase {
            Phase::StatusBackendHandshake | Phase::StatusBackendWait => self.finish_status(None, shared, out),
            Phase::Closed => {}
            _ => {
                self.phase = Phase::Closed;
                out.push(Action::Close(format!("backend closed: {reason}")));
            }
        }
    }

    fn handle_backend_packet(&mut self, raw: Vec<u8>, shared: &Shared, out: &mut Vec<Action>) -> Result<(), String> {
        let mut r = Reader::new(&raw);
        let id = r.varint().map_err(|e| e.to_string())?;
        let id_len = r.position();
        let mut payload = raw;
        payload.drain(..id_len);
        match self.phase {
            Phase::StatusBackendWait => {
                if id == ids::STATUS_C_RESPONSE {
                    let mut r = Reader::new(&payload);
                    let json = r.string().map_err(|e| e.to_string())?.to_string();
                    out.push(Action::CacheStatus(json.clone()));
                    self.finish_status(Some(&json), shared, out);
                    out.push(Action::CloseBackend);
                }
                Ok(())
            }
            Phase::BackendLogin => match id {
                ids::LOGIN_C_CUSTOM_QUERY => {
                    let mut r = Reader::new(&payload);
                    let message_id = r.varint().map_err(|e| e.to_string())?;
                    let channel = r.string().map_err(|e| e.to_string())?;
                    if channel == ids::VELOCITY_CHANNEL {
                        let answer = self.velocity_answer(message_id, shared);
                        self.backend_pkt(&answer, out);
                    } else {
                        // Unknown plugin request: "not understood".
                        let mut w = Writer::new();
                        w.varint(message_id);
                        w.bool(false);
                        let pkt = Packet::new(ids::LOGIN_S_CUSTOM_QUERY_ANSWER, w.into_inner());
                        self.backend_pkt(&pkt, out);
                    }
                    Ok(())
                }
                ids::LOGIN_C_COMPRESSION => {
                    let mut r = Reader::new(&payload);
                    let t = r.varint().map_err(|e| e.to_string())?;
                    // Switched on after the login acknowledgement (see `enter_configuration`).
                    self.backend_compression_later = Some(t);
                    Ok(())
                }
                ids::LOGIN_C_HELLO => Err("Pumpkin asked for Mojang authentication instead of accepting the forwarded player: enable [networking.proxy] and [networking.proxy.velocity] in pumpkin.toml (see plugins/data/multiversion/pumpkin-settings.txt)".into()),
                ids::LOGIN_C_DISCONNECT => {
                    let mut r = Reader::new(&payload);
                    let reason = r.string().unwrap_or("{}").to_string();
                    err_log(out, color::bad(&crate::i18n::console("console.backend_refused", &[("player", &self.username), ("reason", &reason)])));
                    if reason.contains("Unable to verify player details") {
                        out.push(Action::Log(crate::i18n::console("console.secret_rejected", &[])));
                    }
                    // Forward the reason as-is (JSON text component is valid for all versions).
                    let pkt = Packet::new(ids::LOGIN_C_DISCONNECT, payload);
                    self.client_pkt(&pkt, out);
                    self.phase = Phase::Closed;
                    out.push(Action::Close("backend refused login".into()));
                    Ok(())
                }
                ids::LOGIN_C_FINISHED => {
                    // Backend profile (uuid, name, properties, session id). Re-encode for the client.
                    let mut r = Reader::new(&payload);
                    let uuid = r.uuid().map_err(|e| e.to_string())?;
                    let name = r.string_max(16).map_err(|e| e.to_string())?.to_string();
                    let props = r
                        .list(|r| {
                            let n = r.string()?.to_string();
                            let v = r.string()?.to_string();
                            let s = r.option(|r| r.string().map(str::to_string))?;
                            Ok(Property { name: n, value: v, signature: s })
                        })
                        .map_err(|e| e.to_string())?;
                    let session_id = r.uuid().unwrap_or(0);
                    let options = if self.client_compression_later.is_some() { OPTION_COMPRESSION } else { 0 };
                    let props: Vec<(&str, &str, Option<&str>)> = props.iter().map(|p| (p.name.as_str(), p.value.as_str(), p.signature.as_deref())).collect();
                    let pkt = Packet::new(ids::LOGIN_C_FINISHED, login::login_finished(self.client_version.protocol, uuid, &name, &props, session_id, options));
                    self.client_pkt(&pkt, out);
                    if let Some(chain) = self.chain.as_mut().filter(|c| c.emulates_configuration()) {
                        // 1.20.1 and older go straight to play and never acknowledge login: do it
                        // for them, and let the chain play their part in configuration.
                        debug_log(out, || format!("{name} accepted by Pumpkin, configuring on the client's behalf"));
                        let start = chain.login_acknowledged()?;
                        self.enter_configuration(shared, out);
                        self.send_backend_packets(start, out);
                    } else {
                        debug_log(out, || format!("{name} accepted by Pumpkin, waiting for the client to finish login"));
                        self.phase = Phase::AwaitClientLoginAck;
                    }
                    Ok(())
                }
                _ => Ok(()),
            },
            Phase::AwaitClientLoginAck => {
                // Backend may not send anything until we ack; hold just in case.
                let mut bytes = Vec::new();
                let pkt = Packet::new(id, payload);
                let translated = self.translate_clientbound(pkt)?;
                for p in translated {
                    self.client_out.frame_packet(p.id, &p.payload, &mut bytes);
                }
                self.client_out.seal(&mut bytes);
                self.held_clientbound.push(bytes);
                Ok(())
            }
            Phase::Configuration | Phase::Play => self.relay_clientbound(id, payload, out),
            _ => Ok(()),
        }
    }

    fn encode_encryption_request(&self, public_der: &[u8]) -> Packet {
        Packet::new(ids::LOGIN_C_HELLO, login::encryption_request(self.client_version.protocol, public_der, &self.verify_token))
    }

    /// Velocity modern forwarding v1 payload, signed with the shared secret (what Pumpkin checks).
    fn velocity_answer(&self, message_id: i32, shared: &Shared) -> Packet {
        let profile = self.profile.as_ref().expect("profile");
        velocity_answer(message_id, &self.peer.ip().to_string(), profile, &shared.config.backend.forwarding_secret)
    }
}

/// The answer to Pumpkin's `velocity:player_info` request for a player at `ip`.
pub fn velocity_answer(message_id: i32, ip: &str, profile: &Profile, secret: &str) -> Packet {
    let mut p = Writer::new();
    p.varint(1);
    p.string(ip);
    p.uuid(profile.id);
    p.string(&profile.name);
    p.varint(profile.properties.len() as i32);
    for prop in &profile.properties {
        p.string(&prop.name);
        p.string(&prop.value);
        p.option(prop.signature.as_deref(), |w, s| {
            w.string(s);
        });
    }
    let sig = crypto::hmac_sha256(secret.as_bytes(), &p.buf);
    let mut w = Writer::new();
    w.varint(message_id);
    w.bool(true);
    w.raw(&sig);
    w.raw(&p.buf);
    Packet::new(ids::LOGIN_S_CUSTOM_QUERY_ANSWER, w.into_inner())
}

/// Reads a proxy's signed answer: the player's address and profile, if the signature is right.
pub fn read_forwarded(secret: &str, data: &[u8]) -> Option<(String, Profile)> {
    if data.len() < 33 {
        return None;
    }
    let (signature, body) = data.split_at(32);
    let expected = crypto::hmac_sha256(secret.as_bytes(), body);
    if signature.iter().zip(&expected).fold(0u8, |acc, (a, b)| acc | (a ^ b)) != 0 {
        return None;
    }
    let mut r = Reader::new(body);
    if !matches!(r.varint().ok()?, 1 | 4) {
        return None;
    }
    let address = r.string().ok()?.to_string();
    let id = r.uuid().ok()?;
    let name = r.string_max(16).ok()?.to_string();
    let properties = r
        .list(|r| {
            let name = r.string()?.to_string();
            let value = r.string()?.to_string();
            let signature = r.option(|r| r.string().map(str::to_string))?;
            Ok(Property { name, value, signature })
        })
        .ok()?;
    Some((address, Profile { id, name, properties }))
}

impl Connection {

    fn translate_clientbound(&mut self, pkt: Packet) -> Result<Vec<Packet>, String> {
        match self.chain.as_mut() {
            Some(chain) if !chain.is_passthrough() => chain.clientbound(self.state, pkt),
            _ => Ok(vec![pkt]),
        }
    }

    fn translate_serverbound(&mut self, pkt: Packet) -> Result<Vec<Packet>, String> {
        match self.chain.as_mut() {
            Some(chain) if !chain.is_passthrough() => chain.serverbound(self.client_state, pkt),
            _ => Ok(vec![pkt]),
        }
    }

    fn relay_clientbound(&mut self, id: i32, payload: Vec<u8>, out: &mut Vec<Action>) -> Result<(), String> {
        // Track state changes on the backend (26.3) side before translating.
        let state_before = self.state;
        match (self.state, id) {
            (State::Configuration, ids::CONFIG_C_FINISH) => self.state = State::Play,
            (State::Play, ids::PLAY_C_START_CONFIGURATION) => self.state = State::Configuration,
            (State::Configuration, ids::CONFIG_C_DISCONNECT) | (State::Play, ids::PLAY_C_DISCONNECT) => {
                if config::get().logging.leaves {
                    out.push(Action::Log(format!("{} {}", color::name(&self.username), color::warn(&crate::i18n::console("console.disconnected_by_server", &[])))));
                }
            }
            _ => {}
        }
        let mut pkt = Packet::new(id, payload);
        let translated = match self.chain.as_mut() {
            Some(chain) if !chain.is_passthrough() => chain.clientbound(state_before, pkt).map_err(|e| format!("clientbound packet {id:#04x}: {e}"))?,
            _ => {
                if state_before == State::Play
                    && let Some(fixed) = self.native_repair.get_or_insert_with(translate::v26_3::V26_4To26_3::new).repair_native(&pkt)
                {
                    pkt.payload = fixed;
                }
                vec![pkt]
            }
        };
        let mut bytes = Vec::new();
        for p in translated {
            self.client_out.frame_packet(p.id, &p.payload, &mut bytes);
        }
        self.client_out.seal(&mut bytes);
        out.push(Action::SendClient(bytes));
        // what the chain answered on the client's behalf (known packs, cookies, and the whole
        // configuration phase for clients that have none)
        let replies = self.chain.as_mut().map(Chain::take_replies).unwrap_or_default();
        if !replies.is_empty() {
            self.send_backend_packets(replies, out);
        }
        Ok(())
    }

    fn relay_serverbound(&mut self, id: i32, payload: Vec<u8>, out: &mut Vec<Action>) -> Result<(), String> {
        let pkt = Packet::new(id, payload);
        let translated = self.translate_serverbound(pkt).map_err(|e| format!("serverbound packet {id:#04x}: {e}"))?;
        self.send_backend_packets(translated, out);
        let answers = self.chain.as_mut().map(Chain::take_answers).unwrap_or_default();
        if !answers.is_empty() {
            let mut bytes = Vec::new();
            for p in answers {
                self.client_out.frame_packet(p.id, &p.payload, &mut bytes);
            }
            self.client_out.seal(&mut bytes);
            out.push(Action::SendClient(bytes));
        }
        Ok(())
    }

    /// Backend-version packets to Pumpkin, following the client side's state changes.
    fn send_backend_packets(&mut self, translated: Vec<Packet>, out: &mut Vec<Action>) {
        let mut bytes = Vec::new();
        for p in translated {
            // State changes are tracked on the backend (26.3) ids after translation.
            match (self.client_state, p.id) {
                (State::Configuration, ids::CONFIG_S_FINISH) => {
                    self.client_state = State::Play;
                    self.phase = Phase::Play;
                }
                (State::Play, ids::PLAY_S_CONFIGURATION_ACKNOWLEDGED) => {
                    self.client_state = State::Configuration;
                    self.phase = Phase::Configuration;
                }
                _ => {}
            }
            self.backend_out.frame_packet(p.id, &p.payload, &mut bytes);
        }
        out.push(Action::SendBackend(bytes));
    }

    pub fn describe(&self) -> String {
        if self.username.is_empty() {
            format!("{} ({})", color::dim(&self.peer.to_string()), color::version(&self.client_version.name()))
        } else {
            format!(
                "{} {} ({}) {}",
                color::name(&self.username),
                color::dim(&format!("[{}]", self.peer)),
                color::version(&self.client_version.name()),
                color::dim(&format!("uuid {}", uuid_to_string(self.client_uuid)))
            )
        }
    }
}

/// Queues an error line for the console, unless `[logging] errors = false`.
fn err_log(out: &mut Vec<Action>, msg: String) {
    if config::get().logging.errors {
        out.push(Action::Log(msg));
    }
}

/// Queues a debug line for the console when `[logging] debug = true`.
fn debug_log(out: &mut Vec<Action>, msg: impl FnOnce() -> String) {
    if config::get().logging.debug {
        out.push(Action::Log(format!("{} {}", color::dim("debug:"), msg())));
    }
}


#[cfg(test)]
mod forwarding_tests {
    use super::*;

    #[test]
    fn a_proxys_signed_answer_is_read_and_a_forged_one_is_not() {
        let profile = Profile { id: 7, name: "Steve".into(), properties: vec![Property { name: "textures".into(), value: "abc".into(), signature: Some("sig".into()) }] };
        let answer = velocity_answer(0, "203.0.113.7", &profile, "secret");
        // The packet is the message id, "understood", then the signed details.
        let data = &answer.payload[2..];
        let (address, read) = read_forwarded("secret", data).expect("signed with the right secret");
        assert_eq!((address.as_str(), read.id, read.name.as_str()), ("203.0.113.7", 7, "Steve"));
        assert_eq!(read.properties[0].signature.as_deref(), Some("sig"));
        assert!(read_forwarded("other", data).is_none());
        let mut forged = data.to_vec();
        *forged.last_mut().unwrap() ^= 1;
        assert!(read_forwarded("secret", &forged).is_none());
    }

    #[test]
    fn a_kick_while_waiting_for_login_ack_sends_a_disconnect() {
        use crate::proto::frame::Inbound;
        let mut conn = Connection::new(0, SocketAddr::from(([127, 0, 0, 1], 25565)));
        conn.phase = Phase::AwaitClientLoginAck;
        let mut out = Vec::new();
        conn.kick_json("bad packet", &mut out);
        assert_eq!(conn.phase, Phase::Closed);
        let bytes = out.iter().find_map(|a| match a { Action::SendClient(b) => Some(b), _ => None }).expect("no disconnect sent to the client");
        let mut ib = Inbound::default();
        ib.feed(bytes);
        let pkt = ib.next_packet().unwrap().expect("a framed disconnect packet");
        assert_eq!(pkt[0], ids::CONFIG_C_DISCONNECT as u8);
        assert_eq!(&pkt[1..], [0x08, 0, 10, b'b', b'a', b'd', b' ', b'p', b'a', b'c', b'k', b'e', b't']);
        assert!(matches!(out.last(), Some(Action::Close(_))));
    }
}
