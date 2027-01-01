//! Players on other Minecraft versions, translated by the proxy (`multiversion = true`).
//!
//! The translator from `titan-multiversion`, the same one standalone Titan uses, does the
//! handshake, the server list and login in the player's own version, checking the account
//! itself. It then logs in to the proxy on the player's behalf, as a 26.4.1 player, over a
//! pipe inside the proxy, and translates every packet both ways. From there on the proxy
//! treats them like anyone else on 26.4.1, so the servers behind only need that version
//! and moving between servers works the same for everyone.

use std::collections::VecDeque;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use titan_multiversion::auth::{AuthOutcome, check_url, outcome};
use titan_multiversion::conn::{self, Action, Connection};
use titan_multiversion::proto::version::Version;
use titan_protocol::packets::login::Property;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use uuid::Uuid;

use crate::state::Proxy;
use crate::debug;

/// The protocol number in a connection's first packet, without taking it off the wire.
/// `None` if it is not an ordinary handshake (an old server-list ping, a PROXY header).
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
            None if buf[0] == 0xFE || n >= buf.len() => return None,
            None => tokio::time::sleep(Duration::from_millis(5)).await,
        }
    }
}

/// Whether the proxy translates a player on `protocol` (rather than passing them on as they are).
pub fn translates(proxy: &Proxy, protocol: i32) -> bool {
    let config = proxy.config();
    protocol != titan_multiversion::proto::version::BACKEND.protocol && config.multiversion && titan_multiversion::translate::is_supported(Version { protocol }) && translator_config(proxy).versions.permits(Version { protocol })
}

fn translator_config(proxy: &Proxy) -> titan_multiversion::config::Config {
    let config = proxy.config();
    let mut cfg = titan_multiversion::config::Config::default();
    cfg.auth.online_mode = config.online_mode;
    cfg.auth.session_server = config.session_server.clone();
    cfg.versions.allow = config.allowed_versions.clone();
    cfg.limits.compression_threshold = config.compression_threshold;
    // The server list says what the proxy takes, translated or passed on.
    cfg.status.version_name = format!("Titan Proxy {}-{}", crate::ids::version_name(crate::ids::OLDEST), crate::ids::version_name(crate::ids::NEWEST));
    cfg
}

/// Serves a player on another version until they leave.
pub async fn serve(stream: TcpStream, peer: SocketAddr, proxy: Arc<Proxy>) {
    let _ = stream.set_nodelay(true);
    // Counted once, here, for the whole connection; too many from one address are
    // dropped without a word.
    let Some(slot) = proxy.admit(peer.ip()) else { return };
    let mut slot = Some(slot);
    let (mut client_read, mut client_write) = stream.into_split();
    let cfg = translator_config(&proxy);
    let ctx = conn::Shared { config: &cfg, keys: &proxy.keys, backend_addr: SocketAddr::from(([127, 0, 0, 1], 25565)), cached_status: None };
    let mut conn = Connection::new(0, peer);
    // The pipe to the proxy's own side, once the translator asks for it.
    let mut inner: Option<(tokio::io::ReadHalf<tokio::io::DuplexStream>, tokio::io::WriteHalf<tokio::io::DuplexStream>)> = None;
    let mut auth: Option<tokio::task::JoinHandle<AuthOutcome>> = None;
    let (mut from_client, mut from_inner) = (vec![0u8; 16 * 1024], vec![0u8; 64 * 1024]);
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
                    conn.on_backend_closed("the proxy closed the connection", &ctx, &mut fresh);
                }
            },
            answer = async { auth.as_mut().expect("guarded").await }, if auth.is_some() => {
                auth = None;
                conn.on_auth(answer.unwrap_or_else(|e| AuthOutcome::Error(e.to_string())), &ctx, &mut fresh);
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
                            conn.on_backend_closed("the proxy closed the connection", &ctx, &mut more);
                        }
                    }
                }
                Action::ConnectBackend => {
                    // The proxy's own side of the player, over a pipe: through login with the
                    // profile the translator checked, then a session like any other.
                    let profile = conn.profile.as_ref().map(|p| (Uuid::from_u128(p.id), p.name.clone(), p.properties.iter().map(|x| Property { name: x.name.clone(), value: x.value.clone(), signature: x.signature.clone() }).collect::<Vec<_>>()));
                    let Some(place) = slot.take().or_else(|| proxy.admit(peer.ip())) else { return };
                    let from = conn.client_version.protocol;
                    let (ours, theirs) = tokio::io::duplex(256 * 1024);
                    let side = proxy.clone();
                    tokio::spawn(async move {
                        match crate::client::accept_piped(theirs, peer, profile, from, place, &side).await {
                            Ok(Some(client)) => crate::session::run(client, side.clone()).await,
                            Ok(None) => {}
                            Err(e) => debug!("{peer} (translated): {e}"),
                        }
                    });
                    inner = Some(tokio::io::split(ours));
                    conn.on_backend_connected(&ctx, &mut more);
                }
                Action::StartAuth { username, server_hash, ip } => {
                    let ip = if proxy.config().prevent_proxy_connections { ip } else { None };
                    let url = check_url(&cfg.auth.session_server, &username, &server_hash, ip.as_deref());
                    let agent = proxy.agent.clone();
                    auth = Some(tokio::task::spawn_blocking(move || match agent.get(&url).call() {
                        Ok(reply) => {
                            let status = reply.status();
                            let mut body = Vec::new();
                            match std::io::Read::read_to_end(&mut std::io::Read::take(reply.into_reader(), 1 << 20), &mut body) {
                                Ok(_) => outcome(status, &body),
                                Err(e) => AuthOutcome::Error(e.to_string()),
                            }
                        }
                        Err(ureq::Error::Status(status, _)) => outcome(status, &[]),
                        Err(e) => AuthOutcome::Error(e.to_string()),
                    }));
                }
                Action::CacheStatus(_) => {}
                Action::CloseBackend => inner = None,
                Action::Close(reason) => {
                    debug!("{peer} (Minecraft {}, translated) closed: {reason}", conn.client_version.name());
                    crate::wire::close_socket(&mut client_read, &mut client_write).await;
                    return;
                }
                Action::Log(line) => debug!("{}", titan_multiversion::color::strip(&line)),
            }
            actions.extend(more);
        }
    }
}
