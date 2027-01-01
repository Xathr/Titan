//! Players on other Minecraft versions.
//!
//! A client that is not on 26.4 is handled by the translator
//! (`titan-multiversion`): it does the handshake, status and login in the
//! client's own version, then joins the server on the client's behalf through
//! an in-memory connection and translates every packet in both directions.
//! The server itself only ever sees an ordinary 26.4 player.

use std::collections::VecDeque;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use titan_multiversion::auth::AuthOutcome;
use titan_multiversion::conn::{self, Action, Connection};
use titan_multiversion::crypto::ServerKeys;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tracing::{debug, info};

use crate::connection::Trusted;

/// The profile property in which Titan Proxy says which version a player's game is (taken
/// off before anyone else sees the profile).
pub const GAME_PROTOCOL: &str = "titan:protocol";
use crate::login::Verified;
use crate::state::Shared;

/// The protocol number in a connection's first packet, without taking the
/// packet off the wire. `None` if it is not a normal handshake.
pub async fn peek_protocol(stream: &TcpStream) -> Option<i32> {
    fn varint(bytes: &[u8], at: &mut usize) -> Option<i32> {
        let (mut value, mut shift) = (0u32, 0u32);
        loop {
            // A VarInt is five bytes at most: refuse a sixth before shifting by 35.
            if shift > 28 {
                return None;
            }
            let b = *bytes.get(*at)?;
            *at += 1;
            value |= u32::from(b & 0x7F) << shift;
            if b & 0x80 == 0 {
                return Some(value as i32);
            }
            shift += 7;
        }
    }
    let mut buf = [0u8; 16];
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        let n = tokio::time::timeout_at(deadline, stream.peek(&mut buf)).await.ok()?.ok()?;
        if n == 0 {
            return None;
        }
        let mut at = 0;
        // Length, packet id 0, protocol number.
        let parsed = varint(&buf[..n], &mut at).and_then(|_| varint(&buf[..n], &mut at)).and_then(|id| if id == 0 { varint(&buf[..n], &mut at) } else { Some(-1) });
        match parsed {
            Some(-1) => return None,
            Some(protocol) => return Some(protocol),
            // An old "legacy" ping, or not enough bytes yet.
            None if buf[0] == 0xFE || n >= buf.len() => return None,
            None => tokio::time::sleep(Duration::from_millis(5)).await,
        }
    }
}

fn keys() -> &'static ServerKeys {
    static KEYS: OnceLock<ServerKeys> = OnceLock::new();
    KEYS.get_or_init(ServerKeys::deferred)
}

fn translator_config(shared: &Shared, peer: SocketAddr) -> titan_multiversion::config::Config {
    let mut cfg = titan_multiversion::config::Config::default();
    cfg.auth.online_mode = shared.config.online_mode;
    cfg.auth.session_server = shared.config.session_server.clone();
    cfg.auth.prevent_proxy_connections = shared.config.prevent_proxy_connections;
    cfg.auth.proxy_secret = shared.config.forwarding_secret.clone();
    cfg.versions.allow = shared.config.allowed_versions.clone();
    cfg.limits.compression_threshold = crate::connection::threshold_for(&shared.config, peer.ip());
    cfg
}

/// Asks the session server whether the player really is who they say (blocking).
fn check_session(url: String) -> AuthOutcome {
    #[cfg(feature = "online")]
    {
        let agent = ureq::AgentBuilder::new().timeout(Duration::from_secs(10)).build();
        match agent.get(&url).call() {
            Ok(reply) => {
                let status = reply.status();
                let mut body = Vec::new();
                match std::io::Read::read_to_end(&mut std::io::Read::take(reply.into_reader(), 1 << 20), &mut body) {
                    Ok(_) => titan_multiversion::auth::outcome(status, &body),
                    Err(e) => AuthOutcome::Error(e.to_string()),
                }
            }
            Err(ureq::Error::Status(status, _)) => titan_multiversion::auth::outcome(status, &[]),
            Err(e) => AuthOutcome::Error(e.to_string()),
        }
    }
    #[cfg(not(feature = "online"))]
    {
        let _ = url;
        AuthOutcome::Error("this build cannot check accounts".to_owned())
    }
}

/// Serves a client that is on another version until it leaves.
pub async fn serve(stream: TcpStream, peer: SocketAddr, shared: Arc<Shared>) {
    let (mut client_read, mut client_write) = stream.into_split();
    let cfg = translator_config(&shared, peer);
    let ctx = conn::Shared { config: &cfg, keys: keys(), backend_addr: SocketAddr::from(([127, 0, 0, 1], shared.config.port)), cached_status: None };
    let mut conn = Connection::new(0, peer);
    // The inner connection to the server, once the player is through login.
    let mut inner: Option<(tokio::io::ReadHalf<tokio::io::DuplexStream>, tokio::io::WriteHalf<tokio::io::DuplexStream>)> = None;
    let mut auth: Option<tokio::task::JoinHandle<AuthOutcome>> = None;
    let (mut from_client, mut from_inner) = (vec![0u8; 16 * 1024], vec![0u8; 64 * 1024]);
    let mut announced = false;
    loop {
        let mut actions: VecDeque<Action> = VecDeque::new();
        let mut fresh = Vec::new();
        tokio::select! {
            read = client_read.read(&mut from_client) => match read {
                Ok(n) if n > 0 => conn.on_client_data(&from_client[..n], &ctx, &mut fresh),
                _ => break,
            },
            read = async { inner.as_mut().expect("guarded").0.read(&mut from_inner).await }, if inner.is_some() => match read {
                Ok(n) if n > 0 => conn.on_backend_data(&from_inner[..n], &ctx, &mut fresh),
                _ => {
                    inner = None;
                    conn.on_backend_closed("the server closed the connection", &ctx, &mut fresh);
                }
            },
            outcome = async { auth.as_mut().expect("guarded").await }, if auth.is_some() => {
                auth = None;
                conn.on_auth(outcome.unwrap_or_else(|e| AuthOutcome::Error(e.to_string())), &ctx, &mut fresh);
            }
        }
        actions.extend(fresh);
        while let Some(action) = actions.pop_front() {
            let mut more = Vec::new();
            match action {
                Action::SendClient(bytes) => {
                    if client_write.write_all(&bytes).await.is_err() {
                        return;
                    }
                }
                Action::SendBackend(bytes) => {
                    if let Some((_, write)) = inner.as_mut() {
                        if write.write_all(&bytes).await.is_err() {
                            inner = None;
                            conn.on_backend_closed("the server closed the connection", &ctx, &mut more);
                        }
                    }
                }
                Action::ConnectBackend => {
                    // The player is verified: hand the profile straight to the server's own
                    // login, over a pipe inside the process.
                    let profile = conn.profile.as_ref().map(|p| Verified {
                        uuid: uuid::Uuid::from_u128(p.id),
                        name: p.name.clone(),
                        properties: p.properties.iter().map(|x| titan_protocol::packets::login::Property { name: x.name.clone(), value: x.value.clone(), signature: x.signature.clone() }).collect(),
                    });
                    let trusted: Trusted = Arc::new(Mutex::new(crate::connection::Handover { profile, game_protocol: conn.client_version.protocol }));
                    let (ours, theirs) = tokio::io::duplex(256 * 1024);
                    let (read, write) = tokio::io::split(theirs);
                    // Behind a proxy, the player's own address is the one the proxy vouched for.
                    tokio::spawn(crate::connection::handle_stream(read, write, conn.peer, shared.clone(), Some(trusted)));
                    inner = Some(tokio::io::split(ours));
                    if !announced && conn.profile.is_some() {
                        announced = true;
                        info!("§7{} is joining with Minecraft {}", conn.username, conn.client_version.name());
                    }
                    conn.on_backend_connected(&ctx, &mut more);
                }
                Action::StartAuth { username, server_hash, ip } => {
                    let url = titan_multiversion::auth::check_url(&cfg.auth.session_server, &username, &server_hash, ip.as_deref());
                    auth = Some(tokio::task::spawn_blocking(move || check_session(url)));
                }
                Action::CacheStatus(_) => {}
                Action::CloseBackend => inner = None,
                Action::Close(reason) => {
                    if announced && reason != "status done" {
                        info!("§c! §f{}§r (Minecraft {}) was disconnected: §c{reason}", conn.username, conn.client_version.name());
                    } else {
                        debug!(%peer, "translated connection closed: {reason}");
                    }
                    #[cfg(test)]
                    eprintln!("translated connection closed: {reason}");
                    // (What still comes is read and forgotten for a moment: a socket dropped with
                    // something unread is reset, and the reason may be lost with it.)
                    let _ = client_write.shutdown().await;
                    let hang_up = async { while client_read.read(&mut from_client).await.is_ok_and(|n| n > 0) {} };
                    let _ = tokio::time::timeout(std::time::Duration::from_secs(1), hang_up).await;
                    return;
                }
                Action::Log(line) => info!("{}", titan_multiversion::color::strip(&line)),
            }
            actions.extend(more);
        }
    }
}
