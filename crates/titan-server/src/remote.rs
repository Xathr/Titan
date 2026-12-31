//! The two side doors hosting panels and server lists use: the remote console (RCON), which
//! runs commands for whoever knows the password, and the query port, which tells anyone the
//! players and settings.

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream, UdpSocket};

use crate::config::Config;
use crate::state::Shared;

/// Set once the server is genuinely accepting connections, so the startup line is not
/// announced early by `server.rs`.
pub static READY: AtomicBool = AtomicBool::new(false);

/// What a remote console's commands are run as.
pub const RCON: &str = "Rcon";
const LOGIN: i32 = 3;
const COMMAND: i32 = 2;
const ANSWER: i32 = 0;
/// The most one packet of an answer carries; longer answers come in several.
const MOST: usize = 4096;

/// One RCON packet: its length, a number of the asker's, a kind, and text ending in two noughts.
fn packet(id: i32, kind: i32, body: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(body.len() + 14);
    out.extend_from_slice(&(body.len() as i32 + 10).to_le_bytes());
    out.extend_from_slice(&id.to_le_bytes());
    out.extend_from_slice(&kind.to_le_bytes());
    out.extend_from_slice(body);
    out.extend_from_slice(&[0, 0]);
    out
}

/// Runs a command as the console does, and gives back what it said, without colours.
fn run(shared: &Shared, line: &str) -> String {
    let command = line.trim().trim_start_matches('/');
    if command.is_empty() {
        return String::new();
    }
    let command = match crate::happen::tell(crate::happen::Of::Remote, || about![command]) {
        crate::happen::Answer::Yes => std::borrow::Cow::Borrowed(command),
        crate::happen::Answer::No => return String::new(),
        crate::happen::Answer::Instead(other) => other.into(),
    };
    let command = command.as_ref();
    tracing::info!("§7[{RCON}: {command}]");
    let ctx = crate::commands::Context { players: &shared.players, name: RCON, world: &shared.world, position: shared.world.spawn(), stats: Some(&shared.stats), latency: None, server: Some(shared), op: true, source: None };
    let said = crate::commands::run(command, &ctx);
    crate::commands::told(shared, RCON, command, &said, shared.config.broadcast_rcon_to_ops);
    let lines: Vec<String> = said.iter().map(|l| titan_protocol::text::strip_codes(l.strip_prefix("# ").or(l.strip_prefix("! ")).unwrap_or(l))).collect();
    lines.join("\n")
}

async fn serve(mut stream: TcpStream, shared: Arc<Shared>, password: Arc<str>) -> std::io::Result<()> {
    let mut known = false;
    loop {
        let length = stream.read_i32_le().await?;
        // (Two numbers and two noughts at the least; nobody types four thousand letters.)
        if !(10..=4110).contains(&length) {
            return Ok(());
        }
        let mut rest = vec![0u8; length as usize];
        stream.read_exact(&mut rest).await?;
        let id = i32::from_le_bytes([rest[0], rest[1], rest[2], rest[3]]);
        let kind = i32::from_le_bytes([rest[4], rest[5], rest[6], rest[7]]);
        let text = String::from_utf8_lossy(rest[8..].split(|b| *b == 0).next().unwrap_or_default()).into_owned();
        match kind {
            LOGIN => {
                known = text.as_bytes() == password.as_bytes();
                stream.write_all(&packet(if known { id } else { -1 }, COMMAND, &[])).await?;
                if !known {
                    // A wrong password costs a second and the connection, so guessing is slow.
                    tokio::time::sleep(Duration::from_secs(1)).await;
                    return Ok(());
                }
            }
            COMMAND if known => {
                let server = shared.clone();
                let said = tokio::task::spawn_blocking(move || run(&server, &text)).await.unwrap_or_default();
                let mut parts = said.as_bytes().chunks(MOST).peekable();
                if parts.peek().is_none() {
                    stream.write_all(&packet(id, ANSWER, &[])).await?;
                }
                for part in parts {
                    stream.write_all(&packet(id, ANSWER, part)).await?;
                }
            }
            COMMAND => stream.write_all(&packet(-1, COMMAND, &[])).await?,
            // (Some tools send an empty packet of another kind to find the end of a long answer.)
            _ => stream.write_all(&packet(id, ANSWER, &[])).await?,
        }
    }
}

/// Listens for remote consoles until the server stops.
pub async fn rcon(shared: Arc<Shared>, port: u16, password: String) {
    if password.is_empty() {
        tracing::warn!("The remote console is not started: rcon_port is set, but rcon_password is empty");
        return;
    }
    let listener = match TcpListener::bind((shared.config.address, port)).await {
        Ok(listener) => listener,
        Err(err) => {
            tracing::error!("The remote console could not listen on port {port}: {err}");
            return;
        }
    };
    tracing::info!("§7Remote console (RCON) listening on port {port}");
    let password: Arc<str> = password.into();
    loop {
        let Ok((stream, peer)) = listener.accept().await else {
            tokio::time::sleep(std::time::Duration::from_millis(200)).await;
            continue;
        };
        tracing::info!("§7Remote console connection from {}", if shared.config.log_ips { peer.ip().to_string() } else { "a hidden address".to_owned() });
        tokio::spawn(serve(stream, shared.clone(), password.clone()));
    }
}

/// A string of the query's, ending in a nought.
fn word(out: &mut Vec<u8>, text: &str) {
    out.extend_from_slice(text.as_bytes());
    out.push(0);
}

/// The answer to one query packet (`QueryThreadGs4`), if it deserves one. `token` is what this
/// asker was told to say; `fresh` a new one to tell them.
fn answer(shared: &Shared, port: u16, asked: &[u8], token: Option<i32>, fresh: i32) -> Option<Vec<u8>> {
    if asked.len() < 7 || asked[0] != 0xFE || asked[1] != 0xFD {
        return None;
    }
    let mut out = vec![asked[2]];
    out.extend_from_slice(&asked[3..7]);
    let config = &shared.config;
    let motd = titan_protocol::text::strip_codes(&titan_protocol::text::ampersand(&shared.live.motd())).replace('\n', " ");
    let (players, most) = (shared.players.online().to_string(), shared.players.max().to_string());
    let map = config.world_dir.file_name().map_or_else(|| "world".to_owned(), |n| n.to_string_lossy().into_owned());
    let host = config.address.to_string();
    match asked[2] {
        // Who are you? Say this number back.
        9 => word(&mut out, &fresh.to_string()),
        0 if asked.len() >= 11 && token == Some(i32::from_be_bytes([asked[7], asked[8], asked[9], asked[10]])) => {
            if asked.len() < 15 {
                for text in [motd.as_str(), "SMP", map.as_str(), players.as_str(), most.as_str()] {
                    word(&mut out, text);
                }
                out.extend_from_slice(&port.to_le_bytes());
                word(&mut out, &host);
            } else {
                out.extend_from_slice(b"splitnum\0\x80\0");
                let version = titan_protocol::GAME_VERSION;
                let hostport = port.to_string();
                for (key, value) in [("hostname", motd.as_str()), ("gametype", "SMP"), ("game_id", "MINECRAFT"), ("version", version), ("plugins", "Titan"), ("map", map.as_str()), ("numplayers", players.as_str()), ("maxplayers", most.as_str()), ("hostport", hostport.as_str()), ("hostip", host.as_str())] {
                    word(&mut out, key);
                    word(&mut out, value);
                }
                out.push(0);
                out.extend_from_slice(b"\x01player_\0\0");
                for name in shared.players.names() {
                    word(&mut out, &name);
                }
                out.push(0);
            }
        }
        _ => return None,
    }
    Some(out)
}

/// Answers the query port until the server stops.
pub async fn query(shared: Arc<Shared>, port: u16) {
    let socket = match UdpSocket::bind((shared.config.address, port)).await {
        Ok(socket) => socket,
        Err(err) => {
            tracing::error!("The query port {port} could not be opened: {err}");
            return;
        }
    };
    tracing::info!("§7Query listening on port {port}");
    // What each asker was told to say back, for half a minute.
    let mut tokens: HashMap<SocketAddr, (i32, Instant)> = HashMap::new();
    let mut packet = [0u8; 1500];
    loop {
        let Ok((length, from)) = socket.recv_from(&mut packet).await else { continue };
        tokens.retain(|_, (_, since)| since.elapsed() < Duration::from_secs(30));
        // (No more askers at once than anybody honest brings.)
        if tokens.len() > 4096 {
            tokens.clear();
        }
        let fresh = (crate::enchant::chance(u32::MAX) >> 8) as i32;
        let token = tokens.get(&from).map(|t| t.0);
        let Some(reply) = answer(&shared, shared.config.port, &packet[..length], token, fresh) else { continue };
        if packet[2] == 9 {
            tokens.insert(from, (fresh, Instant::now()));
        }
        let _ = socket.send_to(&reply, from).await;
    }
}

/// Vanilla's four lines around a world upgrade, for panels that watch the console for them, and
/// the management notifications that go with them. Titan brings old chunks up to date as it reads
/// them, so there is no bulk conversion to report, and nothing that can fail the upgrade.
pub fn announce_world_upgrade() {
    let started = Instant::now();
    crate::manage::tell("world/upgrade_started", || None);
    tracing::info!("Upgrading entities");
    tracing::info!("Upgrading POIs");
    tracing::info!("Upgrading blocks");
    // (Titan brings chunks up to date as they load, so there is only the last step to report.)
    crate::manage::tell("world/upgrade_progress", || Some(serde_json::json!({ "progress": 1.0 })));
    tracing::info!("World optimization finished after {} seconds", started.elapsed().as_secs());
    crate::manage::tell("world/upgrade_finished", || None);
}

/// Which remote doors are open, and whether the game port answers server-list requests.
#[derive(Debug, Clone)]
pub struct Readiness {
    status: bool,
    rcon: Vec<SocketAddr>,
    query: Vec<SocketAddr>,
    manage: bool,
}

/// The loopback addresses to probe for a listener on `address`. An unspecified IPv6 listener
/// answers on `::1` and, where the system allows IPv4 on the same socket, on `127.0.0.1` too.
fn loopbacks(address: IpAddr) -> Vec<IpAddr> {
    match address {
        IpAddr::V4(Ipv4Addr::UNSPECIFIED) => vec![IpAddr::V4(Ipv4Addr::LOCALHOST)],
        IpAddr::V6(Ipv6Addr::UNSPECIFIED) => vec![IpAddr::V6(Ipv6Addr::LOCALHOST), IpAddr::V4(Ipv4Addr::LOCALHOST)],
        IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
            Some(v4) => vec![IpAddr::V4(v4)],
            None => vec![IpAddr::V6(v6)],
        },
        ip => vec![ip],
    }
}

fn endpoints(address: IpAddr, port: u16) -> Vec<SocketAddr> {
    loopbacks(address).into_iter().map(|ip| SocketAddr::new(ip, port)).collect()
}

impl Readiness {
    pub fn new(config: &Config) -> Self {
        Self {
            status: config.server_list && config.allowed_connection_ids.is_empty(),
            rcon: if config.rcon_port != 0 && !config.rcon_password.is_empty() { endpoints(config.address, config.rcon_port) } else { Vec::new() },
            query: if config.query_port != 0 { endpoints(config.address, config.query_port) } else { Vec::new() },
            manage: config.management_enabled,
        }
    }

    /// Waits until the listener accepts connections and the enabled remote ports answer, so
    /// panels that connect as soon as the server says it has started are not refused.
    pub async fn wait(&self, addr: Option<SocketAddr>) {
        if tokio::time::timeout(Duration::from_secs(8), async {
            // Give `run_with_console` a turn first: its start-up line must be
            // suppressed before readiness is announced here.
            let mut wait = Duration::from_millis(20);
            loop {
                tokio::time::sleep(wait).await;
                let status_ok = match (self.status, addr) {
                    (true, Some(addr)) => {
                        let mut ok = false;
                        for peer in endpoints(addr.ip(), addr.port()) {
                            if status_responds(peer).await {
                                ok = true;
                                break;
                            }
                        }
                        ok
                    }
                    _ => true,
                };
                let mut rcon_ok = self.rcon.is_empty();
                for peer in &self.rcon {
                    if rcon_responds(*peer).await {
                        rcon_ok = true;
                        break;
                    }
                }
                let mut query_ok = self.query.is_empty();
                for peer in &self.query {
                    if query_responds(*peer).await {
                        query_ok = true;
                        break;
                    }
                }
                let manage_ok = !self.manage || crate::manage::READY.load(Ordering::Relaxed);
                if status_ok && rcon_ok && query_ok && manage_ok {
                    return;
                }
                // (Back off so probes do not fill the console while the ports are coming up.)
                wait = (wait * 2).min(Duration::from_millis(200));
            }
        }).await.is_ok() {
            return;
        }
        tracing::debug!("connections were not yet being accepted when start-up was announced");
    }
}

/// Asks the server list over a real connection, which only succeeds once the accept loop runs.
async fn status_responds(addr: SocketAddr) -> bool {
    let Ok(Ok(mut stream)) = tokio::time::timeout(Duration::from_millis(250), TcpStream::connect(addr)).await else { return false };
    let Ok(replied) = tokio::time::timeout(Duration::from_millis(250), async {
        use titan_protocol::Packet;
        use titan_protocol::frame::{encode_typed, read_packet};
        use titan_protocol::packets::handshake::{Handshake, Intent};
        use titan_protocol::packets::status::{StatusRequest, StatusResponse};
        let handshake = Handshake {
            protocol_version: titan_protocol::PROTOCOL_VERSION,
            server_address: if addr.is_ipv6() { "::1".into() } else { "127.0.0.1".into() },
            server_port: addr.port(),
            intent: Intent::Status,
        };
        let mut out = Vec::new();
        if encode_typed(&mut out, &handshake).is_err() || encode_typed(&mut out, &StatusRequest).is_err() {
            return false;
        }
        stream.write_all(&out).await.is_ok()
            && read_packet(&mut stream).await.is_ok_and(|reply| reply.id == StatusResponse::ID)
    }).await else { return false };
    replied
}

/// Sends an empty login to the remote console and checks that it refuses it with an RCON
/// packet, so another service on the port cannot make start-up look ready.
async fn rcon_responds(addr: SocketAddr) -> bool {
    let Ok(Ok(mut stream)) = tokio::time::timeout(Duration::from_millis(250), TcpStream::connect(addr)).await else { return false };
    let Ok(replied) = tokio::time::timeout(Duration::from_millis(250), async {
        if stream.write_all(&packet(-1, LOGIN, &[])).await.is_err() {
            return false;
        }
        let Ok(length) = stream.read_i32_le().await else { return false };
        if !(10..=4110).contains(&length) {
            return false;
        }
        let mut rest = vec![0u8; length as usize];
        if stream.read_exact(&mut rest).await.is_err() {
            return false;
        }
        let id = i32::from_le_bytes([rest[0], rest[1], rest[2], rest[3]]);
        let kind = i32::from_le_bytes([rest[4], rest[5], rest[6], rest[7]]);
        id == -1 && kind == COMMAND
    }).await else { return false };
    replied
}

/// Asks the query port for a token, which only succeeds once it has bound and started serving.
async fn query_responds(addr: SocketAddr) -> bool {
    let Ok(socket) = UdpSocket::bind(SocketAddr::new(addr.ip(), 0)).await else { return false };
    let hello = [0xFE, 0xFD, 9, 0, 0, 0, 5];
    if socket.send_to(&hello, addr).await.is_err() {
        return false;
    }
    let mut buf = [0u8; 64];
    tokio::time::timeout(Duration::from_millis(250), socket.recv_from(&mut buf))
        .await
        .is_ok_and(|r| r.is_ok_and(|(n, _)| n >= 7 && buf[0] == 0xFE && buf[1] == 0xFD && buf[2] == 9))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::sync::broadcast;

    #[test]
    fn a_remote_console_runs_commands_and_a_query_is_answered() {
        let shared = crate::script::tests::flat(None);
        assert_eq!(packet(7, ANSWER, b"hi"), [12, 0, 0, 0, 7, 0, 0, 0, 0, 0, 0, 0, b'h', b'i', 0, 0]);
        // As the console: every command, and what it says without its colours.
        let said = run(&shared, "/list");
        assert!(said.contains("0") && !said.contains('§'), "{said}");
        assert!(run(&shared, "nonsense").contains("Unknown command"));
        assert_eq!(run(&shared, "  "), "");

        // The query: a number to say back, then the answer for those who do.
        let hello = [0xFE, 0xFD, 9, 0, 0, 0, 5];
        assert_eq!(answer(&shared, 25565, &hello, None, 4242).as_deref(), Some(&[9, 0, 0, 0, 5, b'4', b'2', b'4', b'2', 0][..]));
        let ask = |token: i32, full: bool| {
            let mut asked = vec![0xFE, 0xFD, 0, 0, 0, 0, 5];
            asked.extend_from_slice(&token.to_be_bytes());
            asked.extend_from_slice(if full { &[0; 4] } else { &[] });
            asked
        };
        assert_eq!(answer(&shared, 25565, &ask(1, false), Some(4242), 0), None, "the wrong number");
        assert_eq!(answer(&shared, 25565, &ask(4242, false), None, 0), None, "no number given out");
        let basic = answer(&shared, 25565, &ask(4242, false), Some(4242), 0).unwrap();
        let text = String::from_utf8_lossy(&basic[5..]).into_owned();
        assert!(text.contains("\0SMP\0") && text.contains(&format!("\0{}\0", shared.players.max())), "{text:?}");
        let full = answer(&shared, 25565, &ask(4242, true), Some(4242), 0).unwrap();
        let text = String::from_utf8_lossy(&full[5..]).into_owned();
        assert!(text.starts_with("splitnum\0") && text.contains("game_id\0MINECRAFT\0") && text.contains("numplayers\x000\x00") && text.contains("player_\0\0"), "{text:?}");
        assert_eq!(answer(&shared, 25565, &[1, 2, 3], None, 0), None);
    }

    #[tokio::test]
    async fn readiness_waits_for_the_listener_to_serve_connections() {
        use titan_protocol::packets::status::StatusResponse;
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let addr = listener.local_addr().unwrap();
        let readiness = Readiness { status: true, rcon: Vec::new(), query: Vec::new(), manage: false };
        let served = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut buf = [0u8; 256];
            assert!(stream.read(&mut buf).await.unwrap() > 0);
            let mut out = Vec::new();
            titan_protocol::frame::encode_typed(&mut out, &StatusResponse { json: "{}".into() }).unwrap();
            stream.write_all(&out).await.unwrap();
        });
        tokio::time::timeout(Duration::from_secs(2), readiness.wait(Some(addr)))
            .await
            .expect("readiness resolves once a status request is answered");
        served.await.unwrap();

        let unused = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let unused_addr = unused.local_addr().unwrap();
        drop(unused);
        assert!(!status_responds(unused_addr).await);

        // An IPv6-bound listener is probed over loopback IPv6, not only IPv4.
        if let Ok(listener) = TcpListener::bind((Ipv6Addr::LOCALHOST, 0)).await {
            let addr = listener.local_addr().unwrap();
            let served = tokio::spawn(async move {
                let (mut stream, _) = listener.accept().await.unwrap();
                let mut buf = [0u8; 256];
                assert!(stream.read(&mut buf).await.unwrap() > 0);
                let mut out = Vec::new();
                titan_protocol::frame::encode_typed(&mut out, &StatusResponse { json: "{}".into() }).unwrap();
                stream.write_all(&out).await.unwrap();
            });
            assert!(status_responds(addr).await);
            served.await.unwrap();
        }
    }

    #[test]
    fn loopback_probes_cover_ipv4_ipv6_and_mapped_addresses() {
        assert_eq!(loopbacks(IpAddr::V4(Ipv4Addr::UNSPECIFIED)), vec![IpAddr::V4(Ipv4Addr::LOCALHOST)]);
        assert_eq!(loopbacks(IpAddr::V6(Ipv6Addr::UNSPECIFIED)), vec![IpAddr::V6(Ipv6Addr::LOCALHOST), IpAddr::V4(Ipv4Addr::LOCALHOST)]);
        assert_eq!(loopbacks(IpAddr::V6(Ipv6Addr::LOCALHOST)), vec![IpAddr::V6(Ipv6Addr::LOCALHOST)]);
        assert_eq!(loopbacks(IpAddr::V6(Ipv4Addr::LOCALHOST.to_ipv6_mapped())), vec![IpAddr::V4(Ipv4Addr::LOCALHOST)]);
        assert_eq!(loopbacks(IpAddr::V4(Ipv4Addr::new(192, 168, 1, 5))), vec![IpAddr::V4(Ipv4Addr::new(192, 168, 1, 5))]);
    }

    #[tokio::test]
    async fn readiness_checks_that_rcon_refuses_a_wrong_password() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let addr = listener.local_addr().unwrap();
        let served = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let len = stream.read_i32_le().await.unwrap();
            let mut rest = vec![0u8; len as usize];
            stream.read_exact(&mut rest).await.unwrap();
            assert_eq!(i32::from_le_bytes([rest[4], rest[5], rest[6], rest[7]]), LOGIN);
            stream.write_all(&packet(-1, COMMAND, &[])).await.unwrap();
        });
        assert!(rcon_responds(addr).await);
        served.await.unwrap();

        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let addr = listener.local_addr().unwrap();
        let _idle = tokio::spawn(async move {
            let (_stream, _) = listener.accept().await.unwrap();
            tokio::time::sleep(Duration::from_millis(400)).await;
        });
        assert!(!rcon_responds(addr).await);
    }

    #[tokio::test]
    async fn readiness_waits_for_the_management_server_to_listen() {
        let _guard = crate::manage::BELL_TEST.lock().unwrap_or_else(|e| e.into_inner());
        crate::manage::READY.store(false, Ordering::Relaxed);
        let readiness = Readiness { status: false, rcon: Vec::new(), query: Vec::new(), manage: true };
        assert!(tokio::time::timeout(Duration::from_millis(120), readiness.wait(None)).await.is_err());
        crate::manage::READY.store(true, Ordering::Relaxed);
        tokio::time::timeout(Duration::from_secs(2), readiness.wait(None))
            .await
            .expect("readiness resolves once the management server is listening");
        crate::manage::READY.store(false, Ordering::Relaxed);
    }

    #[tokio::test]
    async fn a_world_upgrade_tells_management_clients_in_order() {
        let _guard = crate::manage::BELL_TEST.lock().unwrap_or_else(|e| e.into_inner());
        let mut heard = crate::manage::bell();
        announce_world_upgrade();
        let mut names = Vec::new();
        let mut progress = None;
        loop {
            match heard.try_recv() {
                Ok(said) => {
                    let said: serde_json::Value = serde_json::from_str(&said).unwrap();
                    let name = said["method"].as_str().unwrap();
                    if let Some(step) = name.strip_prefix("minecraft:notification/world/upgrade_") {
                        names.push(step.to_owned());
                        if step == "progress" {
                            progress = Some(said["params"].clone());
                        }
                    }
                }
                Err(broadcast::error::TryRecvError::Empty) => break,
                Err(broadcast::error::TryRecvError::Lagged(_)) => panic!("too many notifications"),
                Err(broadcast::error::TryRecvError::Closed) => break,
            }
        }
        assert_eq!(names, ["started", "progress", "finished"]);
        assert_eq!(progress, Some(serde_json::json!([{ "progress": 1.0 }])));
    }
}
