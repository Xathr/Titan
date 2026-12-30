//! The two side doors hosting panels and server lists use: the remote console (RCON), which
//! runs commands for whoever knows the password, and the query port, which tells anyone the
//! players and settings.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::{Duration, Instant};

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream, UdpSocket};

use crate::state::Shared;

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

#[cfg(test)]
mod tests {
    use super::*;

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
}
