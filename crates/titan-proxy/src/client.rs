//! A player's side of the proxy: the handshake, the server list and login.
//!
//! The proxy is the server as far as the player's game can tell. It checks
//! the account with Mojang itself, in whichever way the player's version
//! does it, and only then looks for a server to put the player on.

use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use titan_multiversion::auth::{AuthOutcome, check_url, outcome};
use titan_multiversion::crypto::{random_bytes, server_hash};
use titan_multiversion::key_exchange::Exchange;
use titan_multiversion::proto::buf::offline_uuid;
use titan_multiversion::proto::login as wire_login;
use titan_plugins::permissions::Here;
use titan_protocol::crypto::ciphers;
use titan_protocol::packets::login::Property;
use titan_protocol::text::{strip_codes, styled_json};
use titan_protocol::{Reader, WriteExt};
use tokio::net::TcpStream;
use uuid::Uuid;

use crate::ids::{self, login};
use crate::state::{Identity, Proxy, Slot};
use crate::wire::{Inbound, Outbound};

/// How long a player has to get through the handshake and login.
const LOGIN_TIME: Duration = Duration::from_secs(30);
const OPTION_ENCRYPTION: u8 = 1;
const OPTION_COMPRESSION: u8 = 2;

/// A player who is through login and waiting in the configuration phase.
pub struct Client {
    pub inbound: Inbound,
    pub outbound: Outbound,
    pub identity: Identity,
    /// The connection's place in its address's allowance, held for as long as it lasts.
    pub slot: Slot,
    /// What plugins say the player may do is kept for as long as this is.
    pub here: Option<Here>,
}

fn bad(what: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, what)
}

/// Sees a new connection through to the end of login. `None` if it was only
/// asking for the server list, or was turned away.
/// `header_read`: the PROXY header was already taken off the connection (and `peer` is the
/// address it gave), so it is not looked for again.
pub async fn accept(stream: TcpStream, peer: SocketAddr, proxy: &Arc<Proxy>, header_read: bool) -> io::Result<Option<Client>> {
    let _ = stream.set_nodelay(true);
    let (read, write) = stream.into_split();
    let conn = Connection { inbound: Inbound::new(read), outbound: Outbound::new(write, proxy.config().compression_level), peer, slot: None, here: None, trusted: None, translated_from: None, header_read };
    conn.finish(proxy).await
}

/// A player on another version, through the translator (see `translated`): it has
/// already checked the account and holds the connection's place in its address's
/// allowance. It speaks 26.4.1 over a pipe inside the proxy, without encryption or
/// compression. `profile` is `None` when it only asks for the server list.
pub async fn accept_piped(pipe: tokio::io::DuplexStream, peer: SocketAddr, profile: Option<Trusted>, from: i32, slot: Slot, proxy: &Arc<Proxy>) -> io::Result<Option<Client>> {
    let (read, write) = tokio::io::split(pipe);
    let conn = Connection { inbound: Inbound::new(read), outbound: Outbound::new(write, 1), peer, slot: Some(slot), here: None, trusted: Some(profile), translated_from: Some(from), header_read: true };
    conn.finish(proxy).await
}

/// Who the translator vouches for: their UUID, name and skin.
pub type Trusted = (Uuid, String, Vec<Property>);

impl Connection {
    /// Sees the connection through to the end of login.
    async fn finish(mut self, proxy: &Arc<Proxy>) -> io::Result<Option<Client>> {
        match tokio::time::timeout(LOGIN_TIME, self.greet(proxy)).await {
            Ok(Ok(Some(identity))) => match self.slot.take() {
                Some(slot) => Ok(Some(Client { inbound: self.inbound, outbound: self.outbound, identity, slot, here: self.here })),
                None => Ok(None),
            },
            Ok(Ok(None)) => {
                crate::wire::close(&mut self.inbound, &mut self.outbound).await;
                Ok(None)
            }
            Ok(Err(e)) => Err(e),
            Err(_) => Err(io::ErrorKind::TimedOut.into()),
        }
    }
}

struct Connection {
    inbound: Inbound,
    outbound: Outbound,
    peer: SocketAddr,
    slot: Option<Slot>,
    here: Option<Here>,
    /// Through the translator: who it vouches for, if anyone, and the player's own version.
    trusted: Option<Option<Trusted>>,
    translated_from: Option<i32>,
    /// The PROXY header was read before this (see `take_proxy_header`).
    header_read: bool,
}

impl Connection {
    async fn greet(&mut self, proxy: &Arc<Proxy>) -> io::Result<Option<Identity>> {
        if self.trusted.is_some() {
            return self.handshake(proxy).await;
        }
        if proxy.config().proxy_protocol && !self.header_read {
            if let Some(real) = self.proxy_header().await? {
                self.peer = real;
            }
        }
        // Counted once the real address is known. An address with too many connections
        // is dropped without a word: an answer is what a flood wants.
        self.slot = proxy.admit(self.peer.ip());
        if self.slot.is_none() {
            return Err(io::Error::other("too many connections from this address"));
        }
        self.handshake(proxy).await
    }

    async fn handshake(&mut self, proxy: &Arc<Proxy>) -> io::Result<Option<Identity>> {
        let (id, body) = self.inbound.next_packet().await?;
        if id != 0 {
            return Err(bad("not a handshake"));
        }
        let mut r = Reader::new(&body);
        let protocol = r.read_varint().map_err(|_| bad("a bad handshake"))?;
        let host = r.read_string(255).map_err(|_| bad("a bad handshake"))?;
        let _port = r.read_u16().map_err(|_| bad("a bad handshake"))?;
        let intent = r.read_varint().map_err(|_| bad("a bad handshake"))?;
        // Mod loaders add their own notes after a NUL; a typed address may end in a dot.
        let host = host.split('\0').next().unwrap_or("").trim_end_matches('.').to_ascii_lowercase();
        match intent {
            1 => {
                self.status(proxy, protocol, &host).await?;
                Ok(None)
            }
            2 | 3 => self.login(proxy, protocol, host).await,
            _ => Err(bad("an unknown handshake intent")),
        }
    }

    /// Answers the game's server list.
    async fn status(&mut self, proxy: &Arc<Proxy>, protocol: i32, host: &str) -> io::Result<()> {
        loop {
            let (id, body) = self.inbound.next_packet().await?;
            match id {
                0 => {
                    let closed = proxy.maintenance.load(std::sync::atomic::Ordering::Relaxed);
                    let json = match proxy.config().ping_passthrough && !closed {
                        true => crate::backend::status(proxy, protocol, host).await,
                        false => None,
                    };
                    let json = json.unwrap_or_else(|| own_status(proxy, protocol, host));
                    // Velocity plugins may change it (a MOTD plugin, one for maintenance).
                    let json = crate::java::ping(&json, &self.peer.to_string()).unwrap_or(json);
                    let mut out = Vec::with_capacity(json.len() + 3);
                    out.write_string(&json);
                    self.outbound.send(0, &out).await?;
                }
                1 => {
                    self.outbound.send(1, &body).await?;
                    return Ok(());
                }
                _ => return Err(bad("an unexpected packet in the server list exchange")),
            }
        }
    }

    async fn refuse(&mut self, message: &str) -> io::Result<Option<Identity>> {
        let mut out = Vec::new();
        out.write_string(&styled_json(message));
        self.outbound.send(login::C_DISCONNECT, &out).await?;
        Ok(None)
    }

    async fn login(&mut self, proxy: &Arc<Proxy>, protocol: i32, host: String) -> io::Result<Option<Identity>> {
        if !ids::supported(protocol) {
            let message = proxy.say(|m| &m.unsupported_version, "", &[("oldest", ids::version_name(ids::OLDEST)), ("newest", ids::version_name(ids::NEWEST))]);
            return self.refuse(&message).await;
        }
        let (id, body) = self.inbound.next_packet().await?;
        if id != login::S_START {
            return Err(bad("expected the start of login"));
        }
        let start = wire_login::parse_login_start(protocol, &body).map_err(|_| bad("a bad login start"))?;
        let name = start.name.to_owned();
        if !good_name(&name) {
            return self.refuse("Invalid characters in username").await;
        }

        let trusted = match &self.trusted {
            Some(Some(profile)) => Some(profile.clone()),
            Some(None) => return Err(bad("a login through the translator with nobody vouched for")),
            None => None,
        };
        let (uuid, name, properties) = if let Some(profile) = trusted {
            profile
        } else if proxy.config().online_mode {
            match self.verify(proxy, protocol, &name).await? {
                Some(profile) => profile,
                None => return Ok(None),
            }
        } else {
            (Uuid::from_u128(offline_uuid(&name)), name, Vec::new())
        };

        // A Velocity plugin may say what this player is known by (a skin, another name or id),
        // as it may on Velocity, before any server hears of them.
        let (uuid, name, properties) = match crate::java::profile(&name, uuid, &properties, &self.peer.to_string(), proxy.config().online_mode) {
            Some((made_name, made_id, made_properties)) if good_name(&made_name) => (made_id, made_name, made_properties),
            _ => (uuid, name, properties),
        };

        // Closed for maintenance: told now, before any server hears of them.
        if let Some(reason) = proxy.refusal(&name, uuid) {
            crate::info!("§c! §f{name}§r ({}) was turned away: {}", self.peer.ip(), strip_codes(&reason).replace('\n', " "));
            return self.refuse(&reason).await;
        }

        // From here on what a plugin says they may do is kept, until they are gone again.
        let here = proxy.plugins.permissions.arrives(uuid);
        if let Some(reason) = proxy.plugins.ask_login(proxy, uuid, &name, self.peer.ip()).await {
            crate::info!("§c! §f{name}§r ({}) was turned away by a plugin: {}", self.peer.ip(), strip_codes(&reason).replace('\n', " "));
            return self.refuse(&reason).await;
        }
        self.here = Some(here);

        // Compression: versions before 26.4 switch it on as soon as they are told the
        // threshold; from 26.4 it starts once login has been acknowledged.
        let threshold = if self.trusted.is_some() || (is_local(self.peer.ip()) && !proxy.config().compress_local) { -1 } else { proxy.config().compression_threshold };
        let late = protocol >= 778;
        if threshold >= 0 {
            let mut out = Vec::new();
            out.write_varint(threshold);
            self.outbound.send(login::C_COMPRESSION, &out).await?;
            if !late {
                self.outbound.threshold = threshold;
                self.inbound.compressed = true;
            }
        }
        let options = if threshold >= 0 { OPTION_COMPRESSION } else { 0 };
        let props: Vec<(&str, &str, Option<&str>)> = properties.iter().map(|p| (p.name.as_str(), p.value.as_str(), p.signature.as_deref())).collect();
        let session = u128::from_be_bytes(random_bytes(16).try_into().expect("16 bytes"));
        self.outbound.send(login::C_SUCCESS, &login_success(protocol, uuid, &name, &props, session, options)).await?;

        // Before 1.20.2 the game goes straight into the world; it acknowledges nothing.
        if !ids::before_configuration(protocol) {
            let (id, _) = self.inbound.next_packet().await?;
            if id != login::S_ACKNOWLEDGED {
                return Err(bad("expected login to be acknowledged"));
            }
        }
        if threshold >= 0 && late {
            self.outbound.threshold = threshold;
            self.inbound.compressed = true;
        }
        Ok(Some(Identity { uuid, name, properties, addr: self.peer, protocol, host, translated_from: self.translated_from }))
    }

    /// Encrypts the connection and checks the account with Mojang. `None` if
    /// the player was turned away.
    async fn verify(&mut self, proxy: &Arc<Proxy>, protocol: i32, name: &str) -> io::Result<Option<(Uuid, String, Vec<Property>)>> {
        let ip = proxy.config().prevent_proxy_connections.then(|| self.peer.ip().to_string());
        let (digest, pending) = if protocol >= 778 {
            // 26.4: both sides swap keys and derive the stream keys from them.
            let exchange = Exchange::new(protocol, true);
            self.outbound.send(login::C_ENCRYPTION, &wire_login::encryption_request_26_4(exchange.salt, exchange.public_key(), true)).await?;
            let (id, body) = self.inbound.next_packet().await?;
            if id != login::S_ENCRYPTION {
                return Err(bad("expected the key exchange"));
            }
            let (key, signature) = wire_login::parse_key_exchange_response(&body).map_err(|_| bad("a bad key exchange"))?;
            let Ok(done) = exchange.finish(key, signature, name) else {
                return self.refuse("Encryption failed.").await.map(|_| None);
            };
            (done.digest, Some(done.keys))
        } else {
            // Older versions: the player picks the key and sends it under the proxy's public key.
            let keys = proxy.clone();
            let der = tokio::task::spawn_blocking(move || keys.keys.public_der().map(<[u8]>::to_vec)).await.map_err(io::Error::other)?.map_err(io::Error::other)?;
            let token = random_bytes(4);
            self.outbound.send(login::C_ENCRYPTION, &wire_login::encryption_request(protocol, &der, &token)).await?;
            let (id, body) = self.inbound.next_packet().await?;
            if id != login::S_ENCRYPTION {
                return Err(bad("expected the encryption response"));
            }
            let (secret, answered) = wire_login::parse_encryption_response(protocol, &body).map_err(|_| bad("a bad encryption response"))?;
            let secret = proxy.keys.decrypt(secret).map_err(|_| bad("an undecipherable secret"))?;
            let Ok(key) = <[u8; 16]>::try_from(secret.as_slice()) else {
                return Err(bad("a secret of the wrong length"));
            };
            // 1.19 to 1.19.2 may sign the token with the player's chat key instead of
            // sending it back. The secret came under the proxy's own key either way, and
            // Mojang checks the account with it below.
            if let Some(answered) = answered {
                let answered = proxy.keys.decrypt(answered).map_err(|_| bad("an undecipherable token"))?;
                if answered != token {
                    return Err(bad("the wrong token"));
                }
            }
            let (encrypt, decrypt) = ciphers(&key, &key, &key, &key);
            self.outbound.enable_encryption(encrypt);
            self.inbound.enable_encryption(decrypt);
            (server_hash("", &secret, &der), None)
        };

        let url = check_url(&proxy.config().session_server, name, &digest, ip.as_deref());
        let agent = proxy.agent.clone();
        let answer = tokio::task::spawn_blocking(move || match agent.get(&url).call() {
            Ok(reply) => {
                let status = reply.status();
                let mut body = Vec::new();
                match io::Read::read_to_end(&mut io::Read::take(reply.into_reader(), 1 << 20), &mut body) {
                    Ok(_) => outcome(status, &body),
                    Err(e) => AuthOutcome::Error(e.to_string()),
                }
            }
            Err(ureq::Error::Status(status, _)) => outcome(status, &[]),
            Err(e) => AuthOutcome::Error(e.to_string()),
        })
        .await
        .unwrap_or_else(|e| AuthOutcome::Error(e.to_string()));
        let profile = match answer {
            AuthOutcome::Ok(profile) => profile,
            AuthOutcome::InvalidSession => {
                crate::info!("§c! §f{name}§r ({}) could not be verified by Mojang", self.peer.ip());
                return self.refuse(&proxy.say(|m| &m.not_verified, name, &[])).await.map(|_| None);
            }
            AuthOutcome::Error(e) => {
                crate::warn!("Could not check {name}'s account: {e}");
                return self.refuse(&proxy.say(|m| &m.auth_unavailable, name, &[])).await.map(|_| None);
            }
        };

        if let Some(keys) = pending {
            self.outbound.send(login::C_APPLY_OPTIONS, &[OPTION_ENCRYPTION]).await?;
            let (id, _) = self.inbound.next_packet().await?;
            if id != login::S_OPTIONS_APPLIED {
                return Err(bad("expected the options to be applied"));
            }
            let (encrypt, decrypt) = ciphers(&keys.outbound_key, &keys.outbound_iv, &keys.inbound_key, &keys.inbound_iv);
            self.outbound.enable_encryption(encrypt);
            self.inbound.enable_encryption(decrypt);
        }
        let properties = profile.properties.into_iter().map(|p| Property { name: p.name, value: p.value, signature: p.signature }).collect();
        Ok(Some((Uuid::from_u128(profile.id), profile.name, properties)))
    }

    /// Reads the PROXY protocol header a front such as HAProxy puts before
    /// everything else: the player's real address, or `None` if it gives none.
    async fn proxy_header(&mut self) -> io::Result<Option<SocketAddr>> {
        loop {
            match parse_proxy_header(self.inbound.unread())? {
                Some((used, addr)) => {
                    self.inbound.skip(used);
                    return Ok(addr);
                }
                None => self.inbound.fill().await?,
            }
        }
    }
}

/// Login success in the player's version. Before 1.16 the UUID is written as text.
fn login_success(protocol: i32, uuid: Uuid, name: &str, props: &[(&str, &str, Option<&str>)], session: u128, options: u8) -> Vec<u8> {
    if protocol < 735 {
        let mut out = Vec::with_capacity(54);
        out.write_string(&uuid.hyphenated().to_string());
        out.write_string(name);
        return out;
    }
    wire_login::login_finished(protocol, uuid.as_u128(), name, props, session, options)
}

/// Whether a name is one the game would take: what a plugin made of a profile must be too.
fn good_name(name: &str) -> bool {
    !name.is_empty() && name.len() <= 16 && name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
}

/// Whether an address is on this machine or the local network.
fn is_local(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => v4.is_loopback() || v4.is_private() || v4.is_link_local(),
        IpAddr::V6(v6) => v6.is_loopback() || v6.to_ipv4_mapped().is_some_and(|v4| v4.is_loopback() || v4.is_private() || v4.is_link_local()) || (v6.segments()[0] & 0xfe00) == 0xfc00 || (v6.segments()[0] & 0xffc0) == 0xfe80,
    }
}

/// Takes the PROXY header off a new connection, leaving the game's first packet unread (so it
/// can still be looked at): the real address it gives, if any.
pub async fn take_proxy_header(stream: &mut TcpStream) -> io::Result<Option<SocketAddr>> {
    use tokio::io::AsyncReadExt;
    // a header is at most 232 bytes (v2 with IPv6) or 107 (v1)
    let mut buf = [0u8; 256];
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        let n = tokio::time::timeout_at(deadline, stream.peek(&mut buf)).await.map_err(|_| io::Error::from(io::ErrorKind::TimedOut))??;
        if n == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        match parse_proxy_header(&buf[..n])? {
            Some((used, addr)) => {
                let mut skip = vec![0u8; used];
                stream.read_exact(&mut skip).await?;
                return Ok(addr);
            }
            None if n == buf.len() => return Err(bad("a PROXY header that is too long")),
            None => tokio::time::sleep(std::time::Duration::from_millis(5)).await,
        }
    }
}

/// A PROXY protocol header at the start of `buf`: how long it is and the
/// address it gives. `Ok(None)` while more bytes are needed.
fn parse_proxy_header(buf: &[u8]) -> io::Result<Option<(usize, Option<SocketAddr>)>> {
    const V2: [u8; 12] = [0x0D, 0x0A, 0x0D, 0x0A, 0x00, 0x0D, 0x0A, 0x51, 0x55, 0x49, 0x54, 0x0A];
    if buf.len() >= 12 && buf[..12] == V2 {
        if buf.len() < 16 {
            return Ok(None);
        }
        let len = usize::from(u16::from_be_bytes([buf[14], buf[15]]));
        if buf.len() < 16 + len {
            return Ok(None);
        }
        let data = &buf[16..16 + len];
        let addr = match (buf[12] & 0x0F, buf[13] >> 4) {
            // A real connection passed on, over IPv4 or IPv6.
            (1, 1) if data.len() >= 12 => Some(SocketAddr::new(IpAddr::V4(Ipv4Addr::new(data[0], data[1], data[2], data[3])), u16::from_be_bytes([data[8], data[9]]))),
            (1, 2) if data.len() >= 36 => {
                let ip: [u8; 16] = data[..16].try_into().expect("16 bytes");
                Some(SocketAddr::new(IpAddr::V6(Ipv6Addr::from(ip)), u16::from_be_bytes([data[32], data[33]])))
            }
            _ => None,
        };
        return Ok(Some((16 + len, addr)));
    }
    if buf.starts_with(b"PROXY ") || (buf.len() < 6 && b"PROXY ".starts_with(buf)) || (buf.len() < 12 && V2.starts_with(buf)) {
        let Some(end) = buf.windows(2).position(|w| w == b"\r\n") else {
            return if buf.len() > 107 { Err(bad("a PROXY header that is too long")) } else { Ok(None) };
        };
        let line = std::str::from_utf8(&buf[..end]).map_err(|_| bad("a bad PROXY header"))?;
        let mut parts = line.split(' ').skip(2);
        let addr = match (parts.next().and_then(|ip| ip.parse::<IpAddr>().ok()), parts.nth(1).and_then(|port| port.parse::<u16>().ok())) {
            (Some(ip), Some(port)) => Some(SocketAddr::new(ip, port)),
            _ => None,
        };
        return Ok(Some((end + 2, addr)));
    }
    Err(bad("the PROXY header is missing (proxy_protocol is on)"))
}

/// The answer to a game older than 1.7 asking the proxy's server list. Such a game starts with
/// `0xFE` instead of a handshake; it is told the proxy's entry for the list, and cannot then
/// join. True if this connection was such an ask and has been answered.
pub async fn serve_legacy_ping(stream: &mut TcpStream, proxy: &Proxy) -> bool {
    use tokio::io::AsyncWriteExt;
    let mut buf = [0u8; 8];
    let Ok(mut n) = stream.peek(&mut buf).await else { return false };
    if n == 0 || buf[0] != 0xFE {
        return false;
    }
    // A game from 1.4 to 1.6 says what it is with a second byte, 1; before that the ask is the
    // one byte alone. Give a second byte a moment to come before taking it for the older kind.
    for _ in 0..10 {
        if n >= 2 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
        n = stream.peek(&mut buf).await.unwrap_or(0);
    }
    let config = proxy.config();
    let maintenance = proxy.maintenance.load(std::sync::atomic::Ordering::Relaxed);
    let motd = if maintenance { &config.maintenance_motd } else { &config.motd };
    let motd = crate::config::fill(motd, &[("online", &proxy.online().to_string()), ("max", &config.max_players.to_string())]);
    let version = format!("Titan Proxy {}-{}", ids::version_name(ids::OLDEST), ids::version_name(ids::NEWEST));
    let answer = titan_protocol::legacy::pong(&motd, &version, proxy.online() as u32, config.max_players, n < 2 || buf[1] != 0x01);
    let _ = stream.write_all(&answer).await;
    let _ = stream.shutdown().await;
    true
}

/// The proxy's own entry for the game's server list.
fn own_status(proxy: &Proxy, protocol: i32, host: &str) -> String {
    let config = proxy.config();
    let maintenance = proxy.maintenance.load(std::sync::atomic::Ordering::Relaxed);
    // A client is told its own version is spoken if it is one of those taken,
    // so the entry does not show as out of date. During maintenance it is told
    // a version nobody has, which makes the game show the word in red where
    // the player count would be.
    let version = match maintenance {
        true => serde_json::json!({ "name": "Maintenance", "protocol": -1 }),
        false => serde_json::json!({
            "name": format!("Titan Proxy {}-{}", ids::version_name(ids::OLDEST), ids::version_name(ids::NEWEST)),
            "protocol": if ids::supported(protocol) { protocol } else { ids::NEWEST },
        }),
    };
    let motd = if maintenance { &config.maintenance_motd } else { config.host_motd.get(host).unwrap_or(&config.motd) };
    let motd = crate::config::fill(motd, &[("online", &proxy.online().to_string()), ("max", &config.max_players.to_string())]);
    // Colours, hex ones included, as the game reads them in a server list entry.
    let description: serde_json::Value = serde_json::from_str(&styled_json(&motd)).unwrap_or_else(|_| serde_json::json!({ "text": motd }));
    let mut players = serde_json::json!({ "max": config.max_players, "online": proxy.online() });
    if config.show_players_in_list {
        // Shown when the mouse is over the player count: a dozen names is what fits.
        let mut everyone = proxy.everyone();
        everyone.sort_by(|a, b| a.identity.name.cmp(&b.identity.name));
        players["sample"] = everyone.iter().take(12).map(|p| serde_json::json!({ "name": p.identity.name, "id": p.identity.uuid.to_string() })).collect();
    }
    let mut status = serde_json::json!({ "version": version, "players": players, "description": description });
    if let Some(icon) = proxy.icon() {
        status["favicon"] = serde_json::Value::String(icon.to_string());
    }
    status.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn proxy_headers_of_both_kinds_are_read() {
        let v1 = b"PROXY TCP4 203.0.113.7 10.0.0.1 51234 25565\r\n\x10\x00";
        assert_eq!(parse_proxy_header(v1).unwrap(), Some((v1.len() - 2, Some("203.0.113.7:51234".parse().unwrap()))));
        assert_eq!(parse_proxy_header(b"PROXY UNKNOWN\r\n").unwrap(), Some((15, None)));
        assert_eq!(parse_proxy_header(b"PROXY TCP4 203.0").unwrap(), None, "not all here yet");
        assert_eq!(parse_proxy_header(b"PRO").unwrap(), None);
        let mut v2 = vec![0x0D, 0x0A, 0x0D, 0x0A, 0x00, 0x0D, 0x0A, 0x51, 0x55, 0x49, 0x54, 0x0A, 0x21, 0x11, 0, 12];
        v2.extend([203, 0, 113, 7, 10, 0, 0, 1, 0xC8, 0x22, 0x63, 0xDD]);
        assert_eq!(parse_proxy_header(&v2).unwrap(), Some((28, Some("203.0.113.7:51234".parse().unwrap()))));
        assert_eq!(parse_proxy_header(&v2[..20]).unwrap(), None);
        // A game handshake where a header should be is refused.
        assert!(parse_proxy_header(&[0x10, 0x00, 0x8B, 0x06, 0x09, b'l', b'o', b'c', b'a', b'l', b'h', b'o', b's', b't']).is_err());
    }
}
