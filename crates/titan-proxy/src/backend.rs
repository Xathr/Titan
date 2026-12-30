//! The proxy's side towards a server: connecting and logging a player in.
//!
//! To the server the proxy is the player's game. It speaks the player's own
//! version, so whatever the server would send that version it sends here,
//! and the proxy can pass it on untouched.

use std::io;
use std::sync::Arc;
use std::time::{Duration, Instant};

use titan_protocol::forwarding::{self, Forwarded};
use titan_protocol::{Reader, WriteExt};
use tokio::net::TcpStream;

use crate::config::Forwarding;
use crate::ids::login;
use crate::state::{Identity, Proxy};
use crate::wire::{Inbound, Outbound};

/// A server a player has been logged in to, waiting in the configuration phase.
pub struct Backend {
    pub name: String,
    pub inbound: Inbound,
    pub outbound: Outbound,
}

/// Why a player could not be put on a server.
#[derive(Debug)]
pub enum ConnectError {
    /// The server could not be reached, or did not behave like one.
    Unreachable(String),
    /// The server turned the player away, with this reason (a JSON component).
    Refused(String),
}

impl ConnectError {
    /// The reason in plain words, for the console.
    pub fn plain(&self) -> String {
        match self {
            Self::Unreachable(why) => why.clone(),
            Self::Refused(json) => crate::text::plain_of_json(json),
        }
    }
}

fn unreachable(e: impl std::fmt::Display) -> ConnectError {
    ConnectError::Unreachable(e.to_string())
}

fn split_address(address: &str) -> (&str, u16) {
    match address.rsplit_once(':') {
        Some((host, port)) => (host.trim_start_matches('[').trim_end_matches(']'), port.parse().unwrap_or(25565)),
        None => (address, 25565),
    }
}

async fn open(proxy: &Proxy, address: &str) -> Result<(Inbound, Outbound), ConnectError> {
    let wait = Duration::from_secs(proxy.config().connect_timeout_seconds.max(1));
    let target = if address.contains(':') { address.to_owned() } else { format!("{address}:25565") };
    let stream = match tokio::time::timeout(wait, TcpStream::connect(&target)).await {
        Ok(Ok(stream)) => stream,
        Ok(Err(e)) => return Err(unreachable(e)),
        Err(_) => return Err(unreachable("it did not answer in time")),
    };
    let _ = stream.set_nodelay(true);
    let (read, write) = stream.into_split();
    Ok((Inbound::new(read), Outbound::new(write, proxy.config().compression_level)))
}

fn handshake(protocol: i32, host: &str, port: u16, intent: i32) -> Vec<u8> {
    let mut out = Vec::with_capacity(host.len() + 12);
    out.write_varint(protocol);
    out.write_string(host);
    out.write_u16(port);
    out.write_varint(intent);
    out
}

/// The start of login as the player's version writes it: the name, then
/// (from 1.19) no chat key, and (from 1.19.1) the UUID.
pub fn login_start(protocol: i32, name: &str, uuid: uuid::Uuid) -> Vec<u8> {
    let mut out = Vec::with_capacity(36);
    out.write_string(name);
    if (759..=760).contains(&protocol) {
        out.write_bool(false);
    }
    if (760..crate::ids::CONFIGURATION).contains(&protocol) {
        out.write_bool(true);
    }
    if protocol >= 760 {
        out.write_uuid(uuid);
    }
    out
}

/// Connects a player to a server and logs them in there.
pub async fn connect(proxy: Arc<Proxy>, who: Arc<Identity>, name: String) -> Result<Backend, ConnectError> {
    let config = proxy.config();
    let Some(address) = config.servers.get(&name) else {
        return Err(ConnectError::Unreachable("there is no such server".to_owned()));
    };
    let wait = Duration::from_secs(proxy.config().connect_timeout_seconds.max(1) + 10);
    match tokio::time::timeout(wait, log_in(&proxy, &who, &name, address)).await {
        Ok(done) => done,
        Err(_) => Err(unreachable("it took too long to log in")),
    }
}

async fn log_in(proxy: &Proxy, who: &Identity, name: &str, address: &str) -> Result<Backend, ConnectError> {
    let (mut inbound, mut outbound) = open(proxy, address).await?;
    let (host, port) = split_address(address);
    let mode = proxy.config().forwarding_for(name);
    let mut properties = who.properties.clone();
    // A player whose game is translated: the server is told which version it really is
    // (Titan uses it for `old_combat`, and takes it off the profile).
    if let Some(game) = who.translated_from {
        properties.push(titan_protocol::packets::login::Property { name: "titan:protocol".to_owned(), value: game.to_string(), signature: None });
    }
    let forwarded = Forwarded { address: who.addr.ip().to_string(), uuid: who.uuid, name: who.name.clone(), properties };
    let host = match mode {
        Forwarding::Legacy => forwarding::legacy_host(host, &forwarded, None),
        Forwarding::Bungeeguard => forwarding::legacy_host(host, &forwarded, Some(&String::from_utf8_lossy(&proxy.config().secret))),
        Forwarding::Modern | Forwarding::None => host.to_owned(),
    };
    let late = who.protocol >= 778;
    outbound.queue(0, &handshake(who.protocol, &host, port, 2));
    outbound.queue(login::S_START, &login_start(who.protocol, &who.name, who.uuid));
    outbound.flush().await.map_err(unreachable)?;

    let mut threshold = -1;
    let mut asked = false;
    loop {
        let (id, body) = inbound.next_packet().await.map_err(|e| if e.kind() == io::ErrorKind::UnexpectedEof { unreachable("it closed the connection during login") } else { unreachable(e) })?;
        match id {
            login::C_DISCONNECT => {
                let reason = Reader::new(&body).read_string(262_144).unwrap_or_else(|_| "{\"text\":\"Disconnected\"}".to_owned());
                return Err(ConnectError::Refused(reason));
            }
            login::C_ENCRYPTION => {
                return Err(unreachable("it asked to check the account itself: turn its online mode off (the proxy does the checking) and set up forwarding"));
            }
            login::C_COMPRESSION => {
                threshold = Reader::new(&body).read_varint().map_err(unreachable)?;
                if !late && threshold >= 0 {
                    inbound.compressed = true;
                    outbound.threshold = threshold;
                }
            }
            login::C_PLUGIN_REQUEST => {
                let mut r = Reader::new(&body);
                let message = r.read_varint().map_err(unreachable)?;
                let channel = r.read_string(32767).map_err(unreachable)?;
                let mut answer = Vec::new();
                answer.write_varint(message);
                if channel == forwarding::CHANNEL && mode == Forwarding::Modern {
                    let requested = r.read_bytes(r.remaining()).unwrap_or_default();
                    answer.write_bool(true);
                    answer.extend_from_slice(&forwarding::answer(&proxy.config().secret, requested, &forwarded));
                    asked = true;
                } else {
                    answer.write_bool(false);
                }
                outbound.send(login::S_PLUGIN_RESPONSE, &answer).await.map_err(unreachable)?;
            }
            login::C_COOKIE_REQUEST => {
                // The proxy keeps no cookies: answer that there is none.
                let key = Reader::new(&body).read_string(32767).map_err(unreachable)?;
                let mut answer = Vec::new();
                answer.write_string(&key);
                answer.write_bool(false);
                outbound.send(login::S_COOKIE_RESPONSE, &answer).await.map_err(unreachable)?;
            }
            login::C_APPLY_OPTIONS if late => {
                if body.first().is_some_and(|o| o & 1 != 0) {
                    return Err(unreachable("it asked for encryption: turn its online mode off"));
                }
                outbound.send(login::S_OPTIONS_APPLIED, &[]).await.map_err(unreachable)?;
                if body.first().is_some_and(|o| o & 2 != 0) && threshold >= 0 {
                    inbound.compressed = true;
                    outbound.threshold = threshold;
                }
            }
            login::C_SUCCESS => {
                if mode == Forwarding::Modern && !asked {
                    // Letting the player on would put them there under a made-up UUID,
                    // with the proxy's address: better to say what is wrong.
                    return Err(unreachable("it did not ask who the player is: it is not set up for modern (Velocity) forwarding with this proxy's secret"));
                }
                // Before 1.20.2 the server goes straight on to play; nothing is acknowledged.
                if !crate::ids::before_configuration(who.protocol) {
                    outbound.send(login::S_ACKNOWLEDGED, &[]).await.map_err(unreachable)?;
                }
                // From 26.4 the last byte says what starts now.
                if late && threshold >= 0 && body.last().is_some_and(|o| o & 2 != 0) {
                    inbound.compressed = true;
                    outbound.threshold = threshold;
                }
                return Ok(Backend { name: name.to_owned(), inbound, outbound });
            }
            _ => {}
        }
    }
}

/// Asks the server players would land on for its server list entry, on behalf of a
/// client on `protocol` who typed `host`. Kept for a few seconds, so a flood of pings does
/// not reach the server.
pub async fn status(proxy: &Proxy, protocol: i32, host: &str) -> Option<String> {
    const KEEP: Duration = Duration::from_secs(3);
    if let Some((when, json)) = proxy.status_cache.lock().unwrap_or_else(|e| e.into_inner()).get(&protocol) {
        if when.elapsed() < KEEP {
            return Some(json.clone());
        }
    }
    let config = proxy.config();
    let address = config.servers.get(&proxy.route(host, &[])?)?;
    let json = ping(proxy, address, protocol).await?;
    let mut cache = proxy.status_cache.lock().unwrap_or_else(|e| e.into_inner());
    cache.retain(|_, (when, _)| when.elapsed() < KEEP);
    cache.insert(protocol, (Instant::now(), json.clone()));
    Some(json)
}

/// Asks a server for its server list entry. `None` if it does not answer
/// within a few seconds: it is down, or not a Minecraft server.
pub async fn ping(proxy: &Proxy, address: &str, protocol: i32) -> Option<String> {
    let fetch = async {
        let (mut inbound, mut outbound) = open(proxy, address).await.ok()?;
        let (host, port) = split_address(address);
        outbound.queue(0, &handshake(protocol, host, port, 1));
        outbound.queue(0, &[]);
        outbound.flush().await.ok()?;
        let (id, body) = inbound.next_packet().await.ok()?;
        if id != 0 {
            return None;
        }
        Reader::new(&body).read_string(262_144).ok()
    };
    let json = tokio::time::timeout(Duration::from_secs(3), fetch).await.ok().flatten();
    let mut pings = proxy.server_pings.lock().unwrap_or_else(|e| e.into_inner());
    match &json {
        Some(json) => { pings.insert(address.to_owned(), json.to_owned()); }
        None => { pings.remove(address); }
    }
    json
}

/// The last server list entry a named server answered with, as Velocity's
/// `RegisteredServer.ping()` gives plugins (`None` if it has not answered or
/// is known to be down).
pub fn cached_ping(proxy: &Proxy, server: &str) -> Option<String> {
    let address = proxy.config().servers.get(server)?.clone();
    if proxy.is_down(server) {
        return None;
    }
    proxy.server_pings.lock().unwrap_or_else(|e| e.into_inner()).get(&address).cloned()
}

/// Asks every server whether it is up, now and then, for as long as the proxy
/// runs. What it finds decides where players are put and is shown by `/server`.
pub async fn watch_servers(proxy: std::sync::Arc<Proxy>) {
    loop {
        let config = proxy.config();
        let every = config.health_check_seconds;
        if every > 0 {
            // All at once: one slow server does not hold up word of the others.
            let asked: Vec<_> = config.servers.iter().map(|(name, address)| {
                let (proxy, name, address) = (proxy.clone(), name.clone(), address.clone());
                tokio::spawn(async move {
                    let up = ping(&proxy, &address, crate::ids::NEWEST).await.is_some();
                    (name, up)
                })
            }).collect();
            for task in asked {
                let Ok((name, up)) = task.await else { continue };
                if proxy.set_down(&name, !up) {
                    match up {
                        true => crate::info!("Server §b{name}§r is §aup"),
                        false => crate::warn!("Server §b{name}§r is not answering"),
                    }
                }
            }
        }
        tokio::time::sleep(Duration::from_secs(every.clamp(1, 3600))).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_are_split_into_host_and_port() {
        assert_eq!(split_address("127.0.0.1:25566"), ("127.0.0.1", 25566));
        assert_eq!(split_address("mc.example.com"), ("mc.example.com", 25565));
        assert_eq!(split_address("[::1]:25570"), ("::1", 25570));
    }

    #[tokio::test]
    async fn pinging_a_server_caches_its_status_for_plugins() {
        use crate::config::Config;

        let json = r#"{"version":{"name":"1.21"},"players":{"max":20,"online":3}}"#;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let answer = json.to_owned();
        let server = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let (read, write) = stream.into_split();
            let mut inbound = Inbound::new(read);
            assert_eq!(inbound.next_packet().await.unwrap().0, 0);
            assert_eq!(inbound.next_packet().await.unwrap().0, 0);
            let mut body = Vec::new();
            body.write_string(&answer);
            let mut outbound = Outbound::new(write, 4);
            outbound.queue(0, &body);
            outbound.flush().await.unwrap();
        });
        let mut config = Config::default();
        config.servers.insert("lobby".into(), addr.to_string());
        let proxy = std::sync::Arc::new(Proxy::new(config, std::path::PathBuf::new()));
        assert_eq!(ping(&proxy, &addr.to_string(), crate::ids::NEWEST).await.as_deref(), Some(json));
        assert_eq!(cached_ping(&proxy, "lobby").as_deref(), Some(json));
        server.await.unwrap();
    }
}
