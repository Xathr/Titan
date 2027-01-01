//! The proxy end to end: a pretend game on one side, pretend servers on the
//! other, and the real proxy between them.

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use titan_multiversion::proto::login as wire_login;
use titan_protocol::forwarding::{self, Forwarded};
use titan_protocol::{Reader, WriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};

use crate::config::{Config, Forwarding};
use crate::ids::{self, Ids, login};
use crate::state::Proxy;
use crate::wire::{Inbound, Outbound};

const SECRET: &[u8] = b"s3cret";
/// A packet of the play phase that means nothing to the proxy, in every version.
const PLAIN: i32 = 2;
/// A packet of the configuration phase that means nothing to the proxy.
const DATA: i32 = 7;

/// One end of a connection, for the pretend game and the pretend servers.
struct Conn {
    inbound: Inbound,
    outbound: Outbound,
}

impl Conn {
    fn new(stream: TcpStream) -> Self {
        let (read, write) = stream.into_split();
        Self { inbound: Inbound::new(read), outbound: Outbound::new(write, 4) }
    }

    async fn send(&mut self, id: i32, body: &[u8]) {
        self.outbound.send(id, body).await.unwrap();
    }

    async fn try_recv(&mut self) -> Option<(i32, Vec<u8>)> {
        tokio::time::timeout(Duration::from_secs(5), self.inbound.next_packet()).await.expect("a packet in time").ok()
    }

    async fn recv(&mut self) -> (i32, Vec<u8>) {
        self.try_recv().await.expect("the connection stays open")
    }

    /// Reads until a packet with this number, returning those before it too.
    async fn recv_until(&mut self, id: i32) -> Vec<(i32, Vec<u8>)> {
        let mut seen = Vec::new();
        loop {
            let packet = self.recv().await;
            let found = packet.0 == id;
            seen.push(packet);
            if found {
                return seen;
            }
        }
    }

    fn compress(&mut self, threshold: i32) {
        self.outbound.threshold = threshold;
        self.inbound.compressed = true;
    }
}

fn string(text: &str) -> Vec<u8> {
    let mut out = Vec::new();
    out.write_string(text);
    out
}

/// What a pretend server saw of one login.
#[derive(Debug, Clone)]
struct Login {
    protocol: i32,
    host: String,
    name: String,
    forwarded: Option<Forwarded>,
}

#[derive(Default)]
struct Seen {
    logins: Vec<Login>,
    /// Packets from the game: `(configuration phase?, number, body)`.
    packets: Vec<(bool, i32, Vec<u8>)>,
    /// Connections that have closed.
    closed: usize,
}

/// The way to send a packet to the player a pretend server has in play.
type ToPlayer = Mutex<Option<UnboundedSender<(i32, Vec<u8>)>>>;

/// A pretend server: takes logins as a real one behind a proxy would, sends a
/// little of its own in each phase, and records what reaches it.
struct Server {
    addr: SocketAddr,
    seen: Arc<Mutex<Seen>>,
    /// Sends a packet to the player most recently logged in.
    to_player: Arc<ToPlayer>,
}

#[derive(Clone, Copy)]
struct ServerKind {
    name: &'static str,
    /// The compression threshold it asks for; negative for none.
    threshold: i32,
    /// Whether it asks the proxy who the player is.
    modern: bool,
    /// Turn every player away at login, with this JSON reason.
    refuse: Option<&'static str>,
}

fn kind(name: &'static str) -> ServerKind {
    ServerKind { name, threshold: -1, modern: true, refuse: None }
}

impl Server {
    async fn start(kind: ServerKind) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let seen = Arc::new(Mutex::new(Seen::default()));
        let to_player = Arc::new(Mutex::new(None));
        let (seen2, to_player2) = (seen.clone(), to_player.clone());
        tokio::spawn(async move {
            loop {
                let (stream, _) = listener.accept().await.unwrap();
                let (seen, to_player) = (seen2.clone(), to_player2.clone());
                tokio::spawn(async move {
                    let _ = Self::serve(Conn::new(stream), kind, &seen, &to_player).await;
                    seen.lock().unwrap().closed += 1;
                });
            }
        });
        Self { addr, seen, to_player }
    }

    async fn serve(mut conn: Conn, kind: ServerKind, seen: &Mutex<Seen>, to_player: &ToPlayer) -> Option<()> {
        let (id, body) = conn.try_recv().await?;
        assert_eq!(id, 0);
        let mut r = Reader::new(&body);
        let protocol = r.read_varint().unwrap();
        let host = r.read_string(32767).unwrap();
        r.read_u16().unwrap();
        if r.read_varint().unwrap() == 1 {
            // The server list.
            conn.try_recv().await?;
            conn.send(0, &string(&format!("{{\"description\":\"{}\"}}", kind.name))).await;
            return None;
        }
        let ids = ids::for_protocol(protocol).unwrap();
        let (id, body) = conn.try_recv().await?;
        assert_eq!(id, login::S_START);
        let name = Reader::new(&body).read_string(16).unwrap();
        if let Some(reason) = kind.refuse {
            conn.send(login::C_DISCONNECT, &string(reason)).await;
            return None;
        }
        let mut forwarded = None;
        if kind.modern {
            let mut ask = Vec::new();
            ask.write_varint(7);
            ask.write_string(forwarding::CHANNEL);
            ask.push(4);
            conn.send(login::C_PLUGIN_REQUEST, &ask).await;
            let (id, body) = conn.try_recv().await?;
            assert_eq!(id, login::S_PLUGIN_RESPONSE);
            let mut r = Reader::new(&body);
            assert_eq!(r.read_varint().unwrap(), 7);
            assert!(r.read_bool().unwrap());
            forwarded = forwarding::verify(SECRET, r.read_bytes(r.remaining()).unwrap());
            assert!(forwarded.is_some(), "the proxy signed the details with the shared secret");
        }
        let late = protocol >= 778;
        if kind.threshold >= 0 {
            let mut out = Vec::new();
            out.write_varint(kind.threshold);
            conn.send(login::C_COMPRESSION, &out).await;
            if !late {
                conn.compress(kind.threshold);
            }
        }
        let options = if kind.threshold >= 0 { 2 } else { 0 };
        if ids::before_configuration(protocol) {
            // Straight into play, the way games before 1.20.2 go.
            let mut success = string("00000000-0000-0000-0000-000000000001");
            success.write_string(&name);
            conn.send(login::C_SUCCESS, &success).await;
            seen.lock().unwrap().logins.push(Login { protocol, host, name, forwarded });
            conn.send(ids.c_join, &join_packet(protocol, 7)).await;
            return Self::play(conn, kind, seen, to_player).await;
        }
        conn.send(login::C_SUCCESS, &wire_login::login_finished(protocol, 1, &name, &[], 2, options)).await;
        let (id, _) = conn.try_recv().await?;
        assert_eq!(id, login::S_ACKNOWLEDGED);
        if late && kind.threshold >= 0 {
            conn.compress(kind.threshold);
        }
        seen.lock().unwrap().logins.push(Login { protocol, host, name, forwarded });

        // Configuration: something of its own, then on to play.
        conn.send(DATA, format!("configuring {}", kind.name).as_bytes()).await;
        conn.send(ids.cc_finish, &[]).await;
        loop {
            let (id, body) = conn.try_recv().await?;
            seen.lock().unwrap().packets.push((true, id, body));
            if id == ids.sc_finish {
                break;
            }
        }
        Self::play(conn, kind, seen, to_player).await
    }

    async fn play(mut conn: Conn, kind: ServerKind, seen: &Mutex<Seen>, to_player: &ToPlayer) -> Option<()> {
        let (tx, mut rx) = unbounded_channel();
        *to_player.lock().unwrap() = Some(tx);
        conn.send(PLAIN, format!("world of {}", kind.name).as_bytes()).await;
        loop {
            tokio::select! {
                packet = conn.inbound.next_packet() => {
                    let (id, body) = packet.ok()?;
                    seen.lock().unwrap().packets.push((false, id, body));
                }
                Some((id, body)) = rx.recv() => conn.send(id, &body).await,
            }
        }
    }

    fn send(&self, id: i32, body: &[u8]) {
        self.to_player.lock().unwrap().as_ref().expect("a player in play").send((id, body.to_vec())).unwrap();
    }

    fn logins(&self) -> Vec<Login> {
        self.seen.lock().unwrap().logins.clone()
    }

    /// Waits until the server has had a packet with this number from the game.
    async fn got(&self, configuration: bool, id: i32) -> Vec<u8> {
        for _ in 0..500 {
            if let Some((_, _, body)) = self.seen.lock().unwrap().packets.iter().rev().find(|(c, i, _)| *c == configuration && *i == id) {
                return body.clone();
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("the server never had packet {id}");
    }

    async fn closed(&self, connections: usize) {
        for _ in 0..500 {
            if self.seen.lock().unwrap().closed >= connections {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("the server's connection stayed open");
    }
}

/// Starts the proxy in front of these servers; players are tried on them in order.
async fn proxy_with(servers: &[(&str, &Server)], change: impl FnOnce(&mut Config)) -> (SocketAddr, Arc<Proxy>) {
    let mut config = Config {
        online_mode: false,
        servers: servers.iter().map(|(name, server)| ((*name).to_owned(), server.addr.to_string())).collect::<BTreeMap<_, _>>(),
        try_order: servers.iter().map(|(name, _)| (*name).to_owned()).collect(),
        connect_timeout_seconds: 2,
        ..Config::default()
    };
    change(&mut config);
    config.secret = SECRET.to_vec();
    let proxy = Arc::new(Proxy::new(config, std::path::PathBuf::new()));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let serving = proxy.clone();
    tokio::spawn(async move {
        loop {
            let (stream, peer) = listener.accept().await.unwrap();
            crate::connection(stream, peer, serving.clone());
        }
    });
    (addr, proxy)
}

async fn proxy(servers: &[(&str, &Server)]) -> (SocketAddr, Arc<Proxy>) {
    proxy_with(servers, |_| {}).await
}

/// Starts a proxy with a WASM plugin in its folder, so a plugin's hooks can be
/// tested end to end. The folder is returned so the test can clean it up.
async fn proxy_with_plugin(wat: &str, servers: &[(&str, &Server)], change: impl FnOnce(&mut Config)) -> (SocketAddr, Arc<Proxy>, std::path::PathBuf) {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let dir = std::env::temp_dir().join(format!("titan-proxy-plugin-{}-{}", std::process::id(), NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
    std::fs::create_dir_all(dir.join("plugins")).unwrap();
    std::fs::write(dir.join("plugins").join("test.wasm"), wat::parse_str(wat).unwrap()).unwrap();
    let mut config = Config {
        online_mode: false,
        servers: servers.iter().map(|(name, server)| ((*name).to_owned(), server.addr.to_string())).collect::<BTreeMap<_, _>>(),
        try_order: servers.iter().map(|(name, _)| (*name).to_owned()).collect(),
        connect_timeout_seconds: 2,
        ..Config::default()
    };
    change(&mut config);
    config.secret = SECRET.to_vec();
    let proxy = Arc::new(Proxy::new(config, dir.join("titan-proxy.toml")));
    proxy.plugins.start(&proxy);
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let serving = proxy.clone();
    tokio::spawn(async move {
        loop {
            let (stream, peer) = listener.accept().await.unwrap();
            crate::connection(stream, peer, serving.clone());
        }
    });
    (addr, proxy, dir)
}

fn handshake(protocol: i32, host: &str, intent: i32) -> Vec<u8> {
    let mut out = Vec::new();
    out.write_varint(protocol);
    out.write_string(host);
    out.write_u16(25565);
    out.write_varint(intent);
    out
}

/// A pretend game: logs in (without encryption) and stops in the configuration phase.
async fn join_as(addr: SocketAddr, protocol: i32, name: &str, host: &str) -> (Conn, &'static Ids) {
    let mut conn = Conn::new(TcpStream::connect(addr).await.unwrap());
    conn.send(0, &handshake(protocol, host, 2)).await;
    let mut start = string(name);
    start.write_uuid(uuid::Uuid::nil());
    conn.send(login::S_START, &start).await;
    finish_login(&mut conn, protocol).await;
    (conn, ids::for_protocol(protocol).unwrap())
}

/// The end of login, the same with or without encryption: compression, success, acknowledgement.
async fn finish_login(conn: &mut Conn, protocol: i32) -> Vec<u8> {
    let late = protocol >= 778;
    let mut threshold = None;
    loop {
        let (id, body) = conn.recv().await;
        match id {
            login::C_COMPRESSION => {
                threshold = Some(Reader::new(&body).read_varint().unwrap());
                if !late {
                    conn.compress(threshold.unwrap());
                }
            }
            login::C_SUCCESS => {
                if !ids::before_configuration(protocol) {
                    conn.send(login::S_ACKNOWLEDGED, &[]).await;
                }
                if let (true, Some(threshold)) = (late, threshold) {
                    assert_eq!(body.last(), Some(&2), "compression is among the options");
                    conn.compress(threshold);
                }
                return body;
            }
            other => panic!("unexpected login packet {other}"),
        }
    }
}

/// Goes from configuration into the world, as a game does: says its settings
/// and brand, and acknowledges the end of configuration.
async fn into_play(conn: &mut Conn, ids: &Ids, first: bool) -> Vec<(i32, Vec<u8>)> {
    if first {
        conn.send(ids.sc_client_information, b"my settings").await;
        let mut brand = string("minecraft:brand");
        brand.extend_from_slice(&string("vanilla"));
        conn.send(ids.sc_payload, &brand).await;
    }
    let seen = conn.recv_until(ids.cc_finish).await;
    conn.send(ids.sc_finish, &[]).await;
    seen
}

async fn join(addr: SocketAddr, name: &str) -> (Conn, &'static Ids) {
    let (mut conn, ids) = join_as(addr, 779, name, "play.example.com").await;
    into_play(&mut conn, ids, true).await;
    assert_eq!(conn.recv().await.0, PLAIN, "the server's world");
    (conn, ids)
}

fn command(ids: &Ids, line: &str) -> (i32, Vec<u8>) {
    (ids.s_chat_command, string(line))
}

#[tokio::test]
async fn a_player_is_put_on_the_first_server_with_their_identity_passed_on() {
    let lobby = Server::start(kind("lobby")).await;
    let (addr, proxy) = proxy(&[("lobby", &lobby)]).await;
    let (mut game, ids) = join_as(addr, 779, "Steve", "Play.Example.com.").await;
    let configuration = into_play(&mut game, ids, true).await;
    assert_eq!(configuration[0], (DATA, b"configuring lobby".to_vec()), "the server's packets arrive as it sent them");
    assert_eq!(game.recv().await, (PLAIN, b"world of lobby".to_vec()));

    let login = &lobby.logins()[0];
    assert_eq!((login.protocol, login.name.as_str()), (779, "Steve"));
    let forwarded = login.forwarded.as_ref().unwrap();
    assert_eq!(forwarded.address, "127.0.0.1", "the player's own address");
    assert_eq!(forwarded.uuid.to_string(), "5627dd98-e6be-3c21-b8a8-e92344183641", "the offline UUID of Steve");
    assert_eq!(lobby.got(true, ids.sc_client_information).await, b"my settings");

    // Both ways in play, untouched.
    game.send(PLAIN, b"a step").await;
    assert_eq!(lobby.got(false, PLAIN).await, b"a step");
    lobby.send(PLAIN, b"a block");
    assert_eq!(game.recv().await, (PLAIN, b"a block".to_vec()));
    assert_eq!(proxy.names_on("lobby"), ["Steve"]);

    // The player leaves: the server sees them go and the proxy forgets them.
    drop(game);
    lobby.closed(1).await;
    for _ in 0..200 {
        if proxy.online() == 0 {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("the proxy still lists the player");
}

#[tokio::test]
async fn the_server_command_moves_a_player_without_disconnecting_them() {
    let lobby = Server::start(kind("lobby")).await;
    let survival = Server::start(kind("survival")).await;
    let (addr, proxy) = proxy(&[("lobby", &lobby), ("survival", &survival)]).await;
    let (mut game, ids) = join(addr, "Alex").await;

    // The lobby shows a boss bar: it would stay on screen for good after a move.
    let mut bar = vec![9u8; 16];
    bar.push(0);
    bar.extend_from_slice(b"rest of the bar");
    lobby.send(ids.c_boss_event, &bar);
    assert_eq!(game.recv().await.0, ids.c_boss_event);

    let (id, body) = command(ids, "server survival");
    game.send(id, &body).await;
    let before = game.recv_until(ids.c_start_configuration).await;
    let mut removed = vec![9u8; 16];
    removed.push(1);
    assert!(before.contains(&(ids.c_boss_event, removed)), "the old server's boss bar is taken down: {before:?}");
    assert!(before.iter().any(|(id, _)| *id == ids.c_system_chat), "and the player is told what is happening");
    lobby.closed(1).await;

    // Whatever the game still sends before it has gone back to configuration is for nobody.
    game.send(PLAIN, b"a last step").await;
    game.send(ids.s_configuration_acknowledged, &[]).await;
    let configuration = into_play(&mut game, ids, false).await;
    assert_eq!(configuration[0], (DATA, b"configuring survival".to_vec()));
    assert_eq!(game.recv().await, (PLAIN, b"world of survival".to_vec()));
    // The new server hears the settings and brand the game gave when it first joined.
    assert_eq!(survival.got(true, ids.sc_client_information).await, b"my settings");
    assert!(survival.got(true, ids.sc_payload).await.ends_with(b"vanilla"));
    assert!(!survival.seen.lock().unwrap().packets.iter().any(|(_, _, body)| body == b"a last step"));
    assert!(lobby.seen.lock().unwrap().packets.iter().all(|(_, id, body)| *id != ids.s_chat_command || body != &string("server survival")), "the command was the proxy's, not the server's");
    assert_eq!((proxy.names_on("lobby").len(), proxy.names_on("survival")), (0, vec!["Alex".to_owned()]));

    // Play goes on with the new server.
    game.send(PLAIN, b"hello survival").await;
    assert_eq!(survival.got(false, PLAIN).await, b"hello survival");

    // Commands that are not the proxy's still reach the server; mistakes are answered.
    let (id, body) = command(ids, "gamemode creative");
    game.send(id, &body).await;
    assert_eq!(survival.got(false, ids.s_chat_command).await, string("gamemode creative"));
    for line in ["server nowhere", "server survival", "server"] {
        let (id, body) = command(ids, line);
        game.send(id, &body).await;
        assert_eq!(game.recv().await.0, ids.c_system_chat, "{line}");
    }
}

#[tokio::test]
async fn a_player_turned_out_of_a_server_is_moved_to_the_next() {
    let lobby = Server::start(kind("lobby")).await;
    let other = Server::start(kind("other")).await;
    let (addr, _) = proxy(&[("lobby", &lobby), ("other", &other)]).await;
    let (mut game, ids) = join(addr, "Kicked").await;
    lobby.send(ids.c_disconnect, b"\x08\x00\x06banned");
    let before = game.recv_until(ids.c_start_configuration).await;
    let mut reason = b"\x08\x00\x06banned".to_vec();
    reason.push(0);
    assert!(before.contains(&(ids.c_system_chat, reason)), "the reason is shown in chat as the server gave it: {before:?}");
    game.send(ids.s_configuration_acknowledged, &[]).await;
    into_play(&mut game, ids, false).await;
    assert_eq!(game.recv().await, (PLAIN, b"world of other".to_vec()));

    // With nowhere else to go, the player is disconnected with the server's own reason.
    let only = Server::start(kind("only")).await;
    let (addr, _) = proxy(&[("only", &only)]).await;
    let (mut game, ids) = join(addr, "Kicked").await;
    only.send(ids.c_disconnect, b"\x08\x00\x03bye");
    let last = game.recv_until(ids.c_disconnect).await;
    assert_eq!(last.last().unwrap().1, b"\x08\x00\x03bye");
    assert!(game.try_recv().await.is_none(), "and the connection is closed");
}

#[tokio::test]
async fn a_server_that_is_down_or_refuses_is_passed_over_when_joining() {
    let down = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let down_addr = down.local_addr().unwrap();
    drop(down);
    let full = Server::start(ServerKind { refuse: Some("{\"text\":\"Server is full\"}"), ..kind("full") }).await;
    let lobby = Server::start(kind("lobby")).await;
    let (addr, _) = proxy_with(&[("full", &full), ("lobby", &lobby)], |config| {
        config.servers.insert("down".to_owned(), down_addr.to_string());
        config.try_order.insert(0, "down".to_owned());
    })
    .await;
    let (mut game, ids) = join_as(addr, 779, "Patient", "h").await;
    into_play(&mut game, ids, true).await;
    assert_eq!(game.recv().await, (PLAIN, b"world of lobby".to_vec()));

    // If every server fails, the last reason is what the player is shown.
    let (addr, _) = proxy(&[("full", &full)]).await;
    let (mut game, ids) = join_as(addr, 779, "Unlucky", "h").await;
    let (id, body) = game.recv().await;
    assert_eq!(id, ids.cc_disconnect, "still in configuration, so a configuration disconnect");
    assert_eq!(body, [10, 8, 0, 4, b't', b'e', b'x', b't', 0, 14, b'S', b'e', b'r', b'v', b'e', b'r', b' ', b'i', b's', b' ', b'f', b'u', b'l', b'l', 0], "the server's JSON reason, as NBT");
}

#[tokio::test]
async fn packets_survive_every_mix_of_compression() {
    let big: Vec<u8> = (0..40_000u32).map(|i| (i * 7 % 251) as u8).collect();
    for (server_threshold, compress_players) in [(-1, false), (-1, true), (64, false), (64, true), (1000, true)] {
        let lobby = Server::start(ServerKind { threshold: server_threshold, ..kind("lobby") }).await;
        let (addr, _) = proxy_with(&[("lobby", &lobby)], |config| {
            config.compress_local = compress_players;
            config.compression_threshold = 256;
        })
        .await;
        let (mut game, ids) = join(addr, "Squeezed").await;
        assert_eq!(game.inbound.compressed, compress_players);
        let what = format!("server threshold {server_threshold}, players compressed: {compress_players}");
        for size in [1, 100, 300, 2000, big.len()] {
            lobby.send(PLAIN, &big[..size]);
            assert_eq!(game.recv().await, (PLAIN, big[..size].to_vec()), "{what}, {size} bytes to the game");
            game.send(PLAIN, &big[..size]).await;
            let got = loop {
                let got = lobby.got(false, PLAIN).await;
                if got.len() == size {
                    break got;
                }
                tokio::time::sleep(Duration::from_millis(5)).await;
            };
            assert_eq!(got, &big[..size], "{what}, {size} bytes to the server");
        }
        // Packets the proxy reads are found whether or not they were compressed.
        let mut reason = vec![8u8, 1, 44];
        reason.extend(std::iter::repeat_n(b'x', 300));
        lobby.send(ids.c_disconnect, &reason);
        let last = game.recv_until(ids.c_disconnect).await;
        assert_eq!(last.last().unwrap().1, reason, "{what}");
    }
}

#[tokio::test]
async fn the_oldest_version_is_spoken_in_its_own_numbers_and_text() {
    let lobby = Server::start(kind("lobby")).await;
    let other = Server::start(kind("other")).await;
    let (addr, _) = proxy(&[("lobby", &lobby), ("other", &other)]).await;
    let (mut game, ids) = join_as(addr, 764, "Oldie", "h").await;
    assert_eq!((ids.cc_finish, ids.c_start_configuration, ids.s_chat_command_signed), (2, 101, -1));
    into_play(&mut game, ids, true).await;
    assert_eq!(game.recv().await.0, PLAIN);
    assert_eq!(lobby.logins()[0].protocol, 764, "the server is spoken to in the player's version");

    // 1.20.2 has only the signed kind of command, which also counts chat seen: the
    // server must still be told the count when the proxy keeps the command.
    let mut line = string("server other");
    line.write_i64(1);
    line.write_i64(2);
    line.write_varint(0);
    line.write_varint(5);
    line.extend_from_slice(&[0, 0, 0]);
    game.send(ids.s_chat_command, &line).await;
    assert_eq!(lobby.got(false, ids.s_chat_ack).await, [5]);
    let before = game.recv_until(ids.c_start_configuration).await;
    let chat = before.iter().find(|(id, _)| *id == ids.c_system_chat).expect("a line of chat");
    assert!(chat.1.starts_with(&string(r#"{"text":"","extra":[{"text":"Connecting you to other...","color":"gray"}]}"#)), "JSON text for 1.20.2");
    game.send(ids.s_configuration_acknowledged, &[]).await;
    into_play(&mut game, ids, false).await;
    assert_eq!(game.recv().await, (PLAIN, b"world of other".to_vec()));
}

/// A server's join packet in a version before 1.20.2, in the overworld.
fn join_packet(protocol: i32, entity: i32) -> Vec<u8> {
    let mut out = Vec::new();
    out.write_i32(entity);
    match protocol {
        ..735 => {
            out.push(1); // creative
            if protocol >= 108 {
                out.write_i32(0);
            } else {
                out.push(0);
            }
            out.push(2); // difficulty
            out.push(20);
            out.write_string("default");
            out.push(0);
        }
        _ => {
            out.extend([0, 1, 255]); // not hardcore, creative, no previous mode
            out.write_varint(1);
            out.write_string("minecraft:overworld");
            out.extend([10, 0, 0, 0]); // the registries: an empty compound
            if protocol < 759 {
                out.extend([10, 0, 0, 0]);
            } else {
                out.write_string("minecraft:overworld");
            }
            out.write_string("minecraft:overworld");
            out.write_i64(42);
            out.write_varint(20);
            out.write_varint(10);
            if protocol >= 757 {
                out.write_varint(10);
            }
            out.extend([0, 1, 0, 0]);
            if protocol >= 759 {
                out.push(0); // never died
            }
            if protocol >= 763 {
                out.write_varint(0);
            }
        }
    }
    out
}

#[tokio::test]
async fn games_from_1_8_to_1_20_1_play_and_are_moved_with_a_join_and_a_respawn() {
    for protocol in [47, 340, 754, 763] {
        let lobby = Server::start(kind("lobby")).await;
        let survival = Server::start(kind("survival")).await;
        let (addr, proxy) = proxy(&[("lobby", &lobby), ("survival", &survival)]).await;
        let mut game = Conn::new(TcpStream::connect(addr).await.unwrap());
        game.send(0, &handshake(protocol, "h", 2)).await;
        game.send(login::S_START, &crate::backend::login_start(protocol, "Retro", uuid::Uuid::nil())).await;
        let success = finish_login(&mut game, protocol).await;
        if protocol < 735 {
            let offline = uuid::Uuid::from_u128(titan_multiversion::proto::buf::offline_uuid("Retro"));
            assert_eq!(Reader::new(&success).read_string(36).unwrap(), offline.hyphenated().to_string(), "the UUID as text before 1.16");
        }
        let ids = ids::for_protocol(protocol).unwrap();
        assert_eq!(game.recv().await, (ids.c_join, join_packet(protocol, 7)), "{protocol}: the first join goes through as it is");
        assert_eq!(game.recv().await, (PLAIN, b"world of lobby".to_vec()));
        assert_eq!(lobby.logins()[0].protocol, protocol);

        // The game says its settings and brand once, in play.
        game.send(ids.s_client_information, b"my settings").await;
        let mut brand = string(if protocol < 393 { "MC|Brand" } else { "minecraft:brand" });
        brand.extend_from_slice(&string("vanilla"));
        game.send(ids.s_payload, &brand).await;
        // The lobby's keep-alive is answered.
        let ping = if protocol < 340 { vec![5] } else { 5i64.to_be_bytes().to_vec() };
        lobby.send(ids.c_keep_alive, &ping);
        assert_eq!(game.recv().await.0, ids.c_keep_alive);
        game.send(ids.s_keep_alive, &ping).await;
        assert_eq!(lobby.got(false, ids.s_keep_alive).await, ping);
        // It puts someone on the player list, and shows a boss bar.
        let someone = uuid::Uuid::from_u128(77);
        let mut add = Vec::new();
        if ids.c_player_info >= 0 {
            add.write_varint(0);
            add.write_varint(1);
            add.write_uuid(someone);
            add.write_string("Someone");
            add.write_varint(0);
            add.write_varint(0);
            add.write_varint(0);
            add.write_bool(false);
            lobby.send(ids.c_player_info, &add);
            assert_eq!(game.recv().await.0, ids.c_player_info);
        } else {
            add.push(1);
            add.write_varint(1);
            add.write_uuid(someone);
            add.write_string("Someone");
            add.write_varint(0);
            lobby.send(ids.c_player_info_update, &add);
            assert_eq!(game.recv().await.0, ids.c_player_info_update);
        }
        if ids.c_boss_event >= 0 {
            let mut bar = vec![9u8; 16];
            bar.push(0);
            lobby.send(ids.c_boss_event, &bar);
            assert_eq!(game.recv().await.0, ids.c_boss_event);
        }

        // /server survival: chat with a slash up to 1.18.2, the command packet after.
        let mut line = string(if protocol < 759 { "/server survival" } else { "server survival" });
        if protocol >= 761 {
            line.write_i64(1);
            line.write_i64(2);
            line.write_varint(0);
            line.write_varint(3);
            line.extend_from_slice(&[0, 0, 0]);
        }
        game.send(ids.s_chat_command, &line).await;
        if protocol >= 761 {
            assert_eq!(lobby.got(false, ids.s_chat_ack).await, [3], "the chat seen is still counted");
        }
        let seen = game.recv_until(ids.c_respawn).await;
        let order: Vec<i32> = seen.iter().map(|(id, _)| *id).collect();
        let mut expected = vec![ids.c_system_chat];
        if ids.c_boss_event >= 0 {
            expected.push(ids.c_boss_event);
        }
        expected.extend([if ids.c_player_info >= 0 { ids.c_player_info } else { ids.c_player_info_remove }, if ids.c_title >= 0 { ids.c_title } else { ids.c_clear_titles }, ids.c_join, ids.c_respawn]);
        assert_eq!(order, expected, "{protocol}: told, the old server's things taken away, then the new world");
        let join = &seen[seen.len() - 2].1;
        if protocol < 735 {
            assert_ne!(join, &join_packet(protocol, 7), "{protocol}: the join names another dimension");
        } else {
            assert_eq!(join, &join_packet(protocol, 7));
        }
        assert_eq!(game.recv().await, (PLAIN, b"world of survival".to_vec()));
        lobby.closed(1).await;
        assert_eq!(proxy.names_on("survival"), ["Retro"]);
        assert!(!lobby.seen.lock().unwrap().packets.iter().any(|(_, _, body)| body.ends_with(b"server survival")), "the command was the proxy's");

        // The new server hears the settings and brand; a late answer to the old
        // server's keep-alive does not reach it, an answer to its own does.
        assert_eq!(survival.got(false, ids.s_client_information).await, b"my settings");
        assert!(survival.got(false, ids.s_payload).await.ends_with(b"vanilla"));
        game.send(ids.s_keep_alive, &ping).await;
        let ping2 = if protocol < 340 { vec![6] } else { 6i64.to_be_bytes().to_vec() };
        survival.send(ids.c_keep_alive, &ping2);
        assert_eq!(game.recv().await, (ids.c_keep_alive, ping2.clone()));
        game.send(ids.s_keep_alive, &ping2).await;
        assert_eq!(survival.got(false, ids.s_keep_alive).await, ping2);
        assert!(!survival.seen.lock().unwrap().packets.iter().any(|(_, id, body)| *id == ids.s_keep_alive && body == &ping), "{protocol}");

        // Chat from the proxy is in the version's own form.
        game.send(ids.s_chat_command, &string(if protocol < 759 { "/server" } else { "server" })).await;
        let (id, body) = game.recv().await;
        assert_eq!(id, ids.c_system_chat);
        let mut r = Reader::new(&body);
        assert!(r.read_string(32767).unwrap().contains("You are on"));
        assert_eq!(r.remaining(), match protocol { ..735 => 1, 735..759 => 17, 759 => 1, _ => 1 });
    }
}

#[tokio::test]
async fn versions_the_proxy_does_not_take_are_told_so() {
    let lobby = Server::start(kind("lobby")).await;
    let (addr, _) = proxy(&[("lobby", &lobby)]).await;
    let mut game = Conn::new(TcpStream::connect(addr).await.unwrap());
    game.send(0, &handshake(5, "h", 2)).await;
    game.send(login::S_START, &string("TooOld")).await;
    let (id, body) = game.recv().await;
    assert_eq!(id, login::C_DISCONNECT);
    assert!(String::from_utf8_lossy(&body).contains("1.8 to 26.4.1"));
    assert!(lobby.logins().is_empty());
}

#[tokio::test]
async fn plugins_on_a_server_can_ask_things_of_the_proxy() {
    let lobby = Server::start(kind("lobby")).await;
    let games = Server::start(kind("games")).await;
    let (addr, _) = proxy(&[("lobby", &lobby), ("games", &games)]).await;
    let (mut game, ids) = join(addr, "Plugged").await;
    let message = |parts: &[&str]| {
        let mut out = string("bungeecord:main");
        parts.iter().for_each(|p| crate::text::write_utf(&mut out, p));
        out
    };

    lobby.send(ids.c_payload, &message(&["GetServer"]));
    assert_eq!(lobby.got(false, ids.s_payload).await, message(&["GetServer", "lobby"]));
    lobby.send(ids.c_payload, &message(&["PlayerList", "lobby"]));
    for _ in 0..200 {
        if lobby.got(false, ids.s_payload).await == message(&["PlayerList", "lobby", "Plugged"]) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(lobby.got(false, ids.s_payload).await, message(&["PlayerList", "lobby", "Plugged"]));

    // A game cannot speak to the server in the proxy's name.
    game.send(ids.s_payload, &message(&["GetServer", "forged"])).await;
    game.send(PLAIN, b"after").await;
    lobby.got(false, PLAIN).await;
    assert!(!lobby.seen.lock().unwrap().packets.iter().any(|(_, _, body)| body == &message(&["GetServer", "forged"])));

    // Other plugin channels pass through.
    let mut other = string("example:channel");
    other.extend_from_slice(b"data");
    lobby.send(ids.c_payload, &other);
    assert_eq!(game.recv().await, (ids.c_payload, other));

    // "Connect" is how a lobby plugin sends a player to a game.
    lobby.send(ids.c_payload, &message(&["Connect", "games"]));
    game.recv_until(ids.c_start_configuration).await;
    game.send(ids.s_configuration_acknowledged, &[]).await;
    into_play(&mut game, ids, false).await;
    assert_eq!(game.recv().await, (PLAIN, b"world of games".to_vec()));
}

#[tokio::test]
async fn older_servers_are_told_who_a_player_is_in_the_handshake() {
    let spigot = Server::start(ServerKind { modern: false, ..kind("spigot") }).await;
    let (addr, _) = proxy_with(&[("spigot", &spigot)], |config| {
        config.server_forwarding.insert("spigot".to_owned(), Forwarding::Legacy);
    })
    .await;
    join(addr, "Legacy").await;
    let host = spigot.logins()[0].host.clone();
    let parts: Vec<&str> = host.split('\0').collect();
    assert_eq!(parts.len(), 4, "host, address, UUID, properties: {host:?}");
    assert_eq!((parts[1], parts[2].len(), parts[3]), ("127.0.0.1", 32, "[]"));

    // A server set up for modern forwarding that does not ask is not trusted with the player.
    let silent = Server::start(ServerKind { modern: false, ..kind("silent") }).await;
    let (addr, _) = proxy(&[("silent", &silent)]).await;
    let (mut game, ids) = join_as(addr, 779, "Careful", "h").await;
    assert_eq!(game.recv().await.0, ids.cc_disconnect);
    assert!(silent.logins().is_empty());
}

#[tokio::test]
async fn players_who_typed_a_given_address_go_to_its_servers() {
    let lobby = Server::start(kind("lobby")).await;
    let creative = Server::start(kind("creative")).await;
    let (addr, _) = proxy_with(&[("lobby", &lobby), ("creative", &creative)], |config| {
        config.forced_hosts.insert("creative.example.com".to_owned(), vec!["creative".to_owned()]);
    })
    .await;
    let (mut game, ids) = join_as(addr, 779, "Builder", "Creative.Example.com\0FML3\0").await;
    into_play(&mut game, ids, true).await;
    assert_eq!(game.recv().await, (PLAIN, b"world of creative".to_vec()));
    // /hub takes them to the first server for the address they came by, which is where they are.
    let (id, body) = command(ids, "hub");
    game.send(id, &body).await;
    assert_eq!(game.recv().await.0, ids.c_system_chat);
}

#[tokio::test]
async fn the_server_list_shows_the_proxy_or_a_server() {
    let lobby = Server::start(kind("lobby")).await;
    for passthrough in [false, true] {
        let (addr, _) = proxy_with(&[("lobby", &lobby)], |config| {
            config.ping_passthrough = passthrough;
            config.motd = "Hello".to_owned();
        })
        .await;
        let mut game = Conn::new(TcpStream::connect(addr).await.unwrap());
        game.send(0, &handshake(770, "h", 1)).await;
        game.send(0, &[]).await;
        let (_, body) = game.recv().await;
        let json = Reader::new(&body).read_string(32767).unwrap();
        if passthrough {
            assert_eq!(json, "{\"description\":\"lobby\"}");
        } else {
            let value: serde_json::Value = serde_json::from_str(&json).unwrap();
            assert_eq!(value["description"]["text"], "Hello");
            assert_eq!(value["version"]["protocol"], 770, "a version that is taken is shown as current");
            assert_eq!(value["players"]["online"], 0);
        }
        game.send(1, &7i64.to_be_bytes()).await;
        assert_eq!(game.recv().await, (1, 7i64.to_be_bytes().to_vec()));
    }
}

/// A pretend session server: says yes with this profile, or no.
async fn session_server(reply: Option<&'static str>) -> (String, Arc<Mutex<Vec<String>>>) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = seen.clone();
    tokio::spawn(async move {
        loop {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut buf = vec![0u8; 4096];
            let n = socket.read(&mut buf).await.unwrap_or(0);
            log.lock().unwrap().push(String::from_utf8_lossy(&buf[..n]).lines().next().unwrap_or("").to_owned());
            let response = match reply {
                Some(body) => format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()),
                None => "HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n".to_owned(),
            };
            let _ = socket.write_all(response.as_bytes()).await;
        }
    });
    (url, seen)
}

const NOTCH: &str = r#"{"id":"069a79f444e94726a5befca90e38aaf5","name":"Notch","properties":[{"name":"textures","value":"VEVYVFVSRVM=","signature":"c2ln"}]}"#;

/// The game's side of an encrypted login, in the way its version does it.
/// Returns what Mojang would be asked about, with the connection encrypted.
async fn encrypted_login(conn: &mut Conn, protocol: i32, name: &str) -> String {
    use titan_protocol::crypto::ciphers;
    conn.send(0, &handshake(protocol, "h", 2)).await;
    let mut start = string(name);
    start.write_uuid(uuid::Uuid::nil());
    conn.send(login::S_START, &start).await;
    let (id, body) = conn.recv().await;
    assert_eq!(id, login::C_ENCRYPTION);
    let mut r = Reader::new(&body);
    if protocol >= 778 {
        use titan_protocol::session::{Common, Exchange, decode_public_key, encode_public_key, stream_ivs};
        let salt = r.read_i64().unwrap();
        assert_eq!(r.read_string(20).unwrap(), "server");
        let len = r.read_varint().unwrap() as usize;
        let server_key = decode_public_key(r.read_bytes(len).unwrap()).unwrap();
        let exchange = Exchange::new([0x42; 32], name, false, Common { protocol, salt, authentication_requested: true });
        let keys = exchange.derive(&server_key, "server");
        let key = encode_public_key(&exchange.public_key());
        let mut answer = Vec::new();
        answer.write_varint(key.len() as i32);
        answer.extend_from_slice(&key);
        answer.extend_from_slice(&keys.integrity_digest());
        conn.send(login::S_ENCRYPTION, &answer).await;
        let (id, body) = conn.recv().await;
        if id != login::C_APPLY_OPTIONS {
            panic!("turned away: {}", String::from_utf8_lossy(&body));
        }
        assert_eq!(body, [1]);
        conn.send(login::S_OPTIONS_APPLIED, &[]).await;
        let (to_client, to_server) = stream_ivs(&keys.integrity_digest());
        let (encrypt, decrypt) = ciphers(&keys.b_to_a, &to_server, &keys.a_to_b, &to_client);
        conn.outbound.enable_encryption(encrypt);
        conn.inbound.enable_encryption(decrypt);
        keys.authentication_digest()
    } else {
        use rsa::pkcs8::DecodePublicKey;
        assert_eq!(r.read_string(20).unwrap(), "", "no server id");
        let len = r.read_varint().unwrap() as usize;
        let der = r.read_bytes(len).unwrap().to_vec();
        let len = r.read_varint().unwrap() as usize;
        let token = r.read_bytes(len).unwrap().to_vec();
        assert_eq!(r.read_bool().ok(), (protocol >= 766).then_some(true), "1.20.5 and later are told to authenticate");
        let public = rsa::RsaPublicKey::from_public_key_der(&der).unwrap();
        let secret = [0x24u8; 16];
        let mut answer = Vec::new();
        for part in [&secret[..], &token[..]] {
            let sealed = public.encrypt(&mut rand_core::OsRng, rsa::Pkcs1v15Encrypt, part).unwrap();
            answer.write_varint(sealed.len() as i32);
            answer.extend_from_slice(&sealed);
        }
        conn.send(login::S_ENCRYPTION, &answer).await;
        let (encrypt, decrypt) = ciphers(&secret, &secret, &secret, &secret);
        conn.outbound.enable_encryption(encrypt);
        conn.inbound.enable_encryption(decrypt);
        titan_multiversion::crypto::server_hash("", &secret, &der)
    }
}

#[tokio::test]
async fn accounts_are_checked_and_connections_encrypted_in_each_versions_way() {
    let lobby = Server::start(ServerKind { threshold: 128, ..kind("lobby") }).await;
    let (url, asked) = session_server(Some(NOTCH)).await;
    let (addr, _) = proxy_with(&[("lobby", &lobby)], |config| {
        config.online_mode = true;
        config.session_server = url;
        config.compress_local = true;
    })
    .await;
    // 1.20.3, 1.21 and 26.3 swap a key under the proxy's public key; 26.4 derives one.
    for (n, protocol) in [765, 767, 777, 779].into_iter().enumerate() {
        let mut game = Conn::new(TcpStream::connect(addr).await.unwrap());
        let digest = encrypted_login(&mut game, protocol, "notch").await;
        let success = finish_login(&mut game, protocol).await;
        let mut r = Reader::new(&success);
        assert_eq!(r.read_uuid().unwrap().to_string(), "069a79f4-44e9-4726-a5be-fca90e38aaf5", "protocol {protocol}");
        assert_eq!(r.read_string(16).unwrap(), "Notch", "the name Mojang knows, not the one typed");
        let line = asked.lock().unwrap()[n].clone();
        assert!(line.contains(&format!("username=notch&serverId={digest} ")), "{line} should ask about {digest}");

        let ids = ids::for_protocol(protocol).unwrap();
        into_play(&mut game, ids, true).await;
        assert_eq!(game.recv().await.0, PLAIN);
        let big = vec![5u8; 5000];
        lobby.send(PLAIN, &big);
        assert_eq!(game.recv().await, (PLAIN, big), "through the cipher and compression, protocol {protocol}");
        // The server is told the real account, skin included.
        let forwarded = lobby.logins()[n].forwarded.clone().unwrap();
        assert_eq!((forwarded.name.as_str(), forwarded.uuid.to_string().as_str()), ("Notch", "069a79f4-44e9-4726-a5be-fca90e38aaf5"));
        assert_eq!(forwarded.properties[0].signature.as_deref(), Some("c2ln"));
        drop(game);
        lobby.closed(n + 1).await;
    }
    // Older games, which go straight into play: 1.8, 1.16.5 and 1.20.1.
    for (n, protocol) in [47, 754, 763].into_iter().enumerate() {
        let n = n + 4;
        let mut game = Conn::new(TcpStream::connect(addr).await.unwrap());
        let digest = encrypted_login(&mut game, protocol, "notch").await;
        let success = finish_login(&mut game, protocol).await;
        let mut r = Reader::new(&success);
        let uuid = if protocol < 735 { r.read_string(36).unwrap() } else { r.read_uuid().unwrap().to_string() };
        assert_eq!(uuid, "069a79f4-44e9-4726-a5be-fca90e38aaf5", "protocol {protocol}");
        assert!(asked.lock().unwrap()[n].contains(&format!("serverId={digest} ")));
        let ids = ids::for_protocol(protocol).unwrap();
        assert_eq!(game.recv().await.0, ids.c_join);
        assert_eq!(game.recv().await.0, PLAIN);
        let big = vec![5u8; 5000];
        lobby.send(PLAIN, &big);
        assert_eq!(game.recv().await, (PLAIN, big), "through the cipher and compression, protocol {protocol}");
        drop(game);
        lobby.closed(n + 1).await;
    }
}

#[tokio::test]
async fn players_mojang_does_not_vouch_for_are_turned_away() {
    let lobby = Server::start(kind("lobby")).await;
    let (url, _) = session_server(None).await;
    let (addr, _) = proxy_with(&[("lobby", &lobby)], |config| {
        config.online_mode = true;
        config.session_server = url;
    })
    .await;
    let mut game = Conn::new(TcpStream::connect(addr).await.unwrap());
    encrypted_login(&mut game, 767, "Impostor").await;
    let (id, body) = game.recv().await;
    assert_eq!(id, login::C_DISCONNECT);
    assert!(String::from_utf8_lossy(&body).contains("verify"));
    assert!(lobby.logins().is_empty(), "no server ever hears of them");
}

#[tokio::test]
async fn a_second_login_under_the_same_account_replaces_the_first() {
    let lobby = Server::start(kind("lobby")).await;
    let (addr, proxy) = proxy(&[("lobby", &lobby)]).await;
    let (mut first, ids) = join(addr, "Twice").await;
    let (_second, _) = join(addr, "Twice").await;
    let last = first.recv_until(ids.c_disconnect).await;
    assert_eq!(last.len(), 1);
    assert!(first.try_recv().await.is_none());
    assert_eq!(proxy.online(), 1);
}

#[tokio::test]
async fn the_proxys_commands_are_added_to_what_the_game_completes() {
    // A small list, and one large enough to be compressed beyond where the proxy usually looks.
    for (threshold, padding) in [(-1, 0usize), (64, 0), (64, 60_000)] {
        let lobby = Server::start(ServerKind { threshold, ..kind("lobby") }).await;
        let (addr, _) = proxy(&[("lobby", &lobby)]).await;
        let (mut game, ids) = join(addr, "Typist").await;
        // The root with one command; the command's name is the padding.
        let name: String = (0..padding.max(4)).map(|i| char::from(b'a' + (i * 7 % 26) as u8)).collect();
        let mut tree = vec![2, 0, 1, 1, 0b101, 0];
        tree.write_string(&name);
        tree.push(0);
        lobby.send(ids.c_commands, &tree);
        let (id, got) = game.recv().await;
        assert_eq!(id, ids.c_commands);
        assert_eq!(got[..8], [7, 0, 5, 1, 2, 4, 5, 6], "four commands more under the root (threshold {threshold}, {padding} bytes)");
        let tail = String::from_utf8_lossy(&got[got.len() - 40..]).into_owned();
        assert!(tail.contains("server") && tail.contains("lobby") && tail.contains("hub"), "{tail:?}");
    }
}

#[tokio::test]
async fn admins_have_their_own_commands_and_their_own_servers() {
    let lobby = Server::start(kind("lobby")).await;
    let staff = Server::start(kind("staff")).await;
    let (addr, _) = proxy_with(&[("lobby", &lobby), ("staff", &staff)], |config| {
        config.admins = vec!["Boss".to_owned()];
        config.restricted_servers = vec!["staff".to_owned()];
    })
    .await;
    let (mut player, ids) = join(addr, "Player").await;
    let (mut boss, _) = join(addr, "Boss").await;

    // Someone who is not an admin cannot go to the staff server, and their admin
    // commands are not the proxy's: they go on to the server like any other.
    let (id, body) = command(ids, "server staff");
    player.send(id, &body).await;
    let (id, said) = player.recv().await;
    assert_eq!(id, ids.c_system_chat);
    assert!(String::from_utf8_lossy(&said).contains("no server called staff"), "it is not even admitted to exist");
    let (id, body) = command(ids, "send Boss staff");
    player.send(id, &body).await;
    for _ in 0..300 {
        if lobby.seen.lock().unwrap().packets.iter().any(|(_, _, b)| b == &string("send Boss staff")) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(lobby.seen.lock().unwrap().packets.iter().any(|(_, _, b)| b == &string("send Boss staff")));

    // The admin's list of commands has the admin ones and the staff server in it.
    lobby.send(ids.c_commands, &[1, 0, 0, 0]);
    let (id, got) = boss.recv().await;
    assert_eq!(id, ids.c_commands);
    let text = String::from_utf8_lossy(&got).into_owned();
    assert!(["glist", "find", "alert", "send", "staff"].iter().all(|word| text.contains(word)), "{text:?}");

    // /find, /alert and /send work for the admin.
    let (id, body) = command(ids, "find player");
    boss.send(id, &body).await;
    assert!(String::from_utf8_lossy(&boss.recv().await.1).contains("lobby"));
    let (id, body) = command(ids, "alert back in five minutes");
    boss.send(id, &body).await;
    assert!(String::from_utf8_lossy(&player.recv().await.1).contains("back in five minutes"), "everyone is told");
    boss.recv().await;
    let (id, body) = command(ids, "send Player staff");
    boss.send(id, &body).await;
    player.recv_until(ids.c_start_configuration).await;
    player.send(ids.s_configuration_acknowledged, &[]).await;
    into_play(&mut player, ids, false).await;
    assert_eq!(player.recv().await, (PLAIN, b"world of staff".to_vec()), "an admin may send anyone anywhere");
}

#[tokio::test]
async fn the_settings_can_be_read_again_while_players_are_on() {
    let lobby = Server::start(kind("lobby")).await;
    let fresh = Server::start(kind("fresh")).await;
    let dir = std::env::temp_dir().join(format!("titan-proxy-reload-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("titan-proxy.toml");
    let settings = |servers: &str| format!("online_mode = false\nforwarding_secret_file = \"secret\"\ntry = [\"lobby\"]\n[servers]\n{servers}");
    std::fs::write(dir.join("secret"), SECRET).unwrap();
    std::fs::write(&path, settings(&format!("lobby = \"{}\"\n", lobby.addr))).unwrap();

    let proxy = Arc::new(Proxy::new(Config::load(&path).unwrap(), path.clone()));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let serving = proxy.clone();
    tokio::spawn(async move {
        loop {
            let (stream, peer) = listener.accept().await.unwrap();
            crate::connection(stream, peer, serving.clone());
        }
    });
    let (mut game, ids) = join(addr, "Stayer").await;
    let (id, body) = command(ids, "server fresh");
    game.send(id, &body).await;
    assert!(String::from_utf8_lossy(&game.recv().await.1).contains("no server called fresh"));

    // A server is added to the file and the settings are read again: the player is
    // still on, and can go to it.
    std::fs::write(&path, settings(&format!("lobby = \"{}\"\nfresh = \"{}\"\n", lobby.addr, fresh.addr))).unwrap();
    assert_eq!(proxy.reload().unwrap(), Vec::<&str>::new());
    game.send(id, &body).await;
    game.recv_until(ids.c_start_configuration).await;
    game.send(ids.s_configuration_acknowledged, &[]).await;
    into_play(&mut game, ids, false).await;
    assert_eq!(game.recv().await, (PLAIN, b"world of fresh".to_vec()));

    // A mistake in the file changes nothing, and is said; what needs a restart is named.
    std::fs::write(&path, "try = [\"nowhere\"]\n").unwrap();
    assert!(proxy.reload().unwrap_err().contains("nowhere"));
    assert_eq!(proxy.config().servers.len(), 2, "the settings in use are kept");
    std::fs::write(&path, format!("bind = \"0.0.0.0:1\"\n{}", settings(&format!("lobby = \"{}\"\n", lobby.addr)))).unwrap();
    assert_eq!(proxy.reload().unwrap(), ["bind"]);
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn commands_and_plugin_requests_that_are_switched_off_are_not_the_proxys() {
    let lobby = Server::start(kind("lobby")).await;
    let games = Server::start(kind("games")).await;
    let (addr, _) = proxy_with(&[("lobby", &lobby), ("games", &games)], |config| {
        config.disabled_commands = vec!["hub".to_owned()];
        config.disabled_plugin_requests = vec!["Connect".to_owned()];
    })
    .await;
    let (mut game, ids) = join(addr, "Plain").await;
    // /hub is off: it goes to the server, where a plugin may have its own.
    let (id, body) = command(ids, "hub");
    game.send(id, &body).await;
    assert_eq!(lobby.got(false, ids.s_chat_command).await, string("hub"));
    // A plugin's request to move the player is ignored, and still not shown to the game.
    let mut connect = string("bungeecord:main");
    crate::text::write_utf(&mut connect, "Connect");
    crate::text::write_utf(&mut connect, "games");
    lobby.send(ids.c_payload, &connect);
    lobby.send(PLAIN, b"still here");
    assert_eq!(game.recv().await, (PLAIN, b"still here".to_vec()));
    assert!(games.logins().is_empty());
    // What is not switched off still works.
    let (id, body) = command(ids, "lobby");
    game.send(id, &body).await;
    assert_eq!(game.recv().await.0, ids.c_system_chat, "already on the first server, and told so");
}

/// The server list entry the proxy gives a game that typed `host`.
async fn server_list(addr: SocketAddr, host: &str) -> serde_json::Value {
    let mut game = Conn::new(TcpStream::connect(addr).await.unwrap());
    game.send(0, &handshake(779, host, 1)).await;
    game.send(0, &[]).await;
    let (_, body) = game.recv().await;
    serde_json::from_str(&Reader::new(&body).read_string(262_144).unwrap()).unwrap()
}

/// What a game is told when it is turned away at login.
async fn turned_away(addr: SocketAddr, name: &str) -> String {
    let mut game = Conn::new(TcpStream::connect(addr).await.unwrap());
    game.send(0, &handshake(779, "h", 2)).await;
    let mut start = string(name);
    start.write_uuid(uuid::Uuid::nil());
    game.send(login::S_START, &start).await;
    let (id, body) = game.recv().await;
    assert_eq!(id, login::C_DISCONNECT, "{name} should have been turned away");
    String::from_utf8_lossy(&body).into_owned()
}

#[tokio::test]
async fn maintenance_closes_the_network_to_everyone_but_admins() {
    let lobby = Server::start(kind("lobby")).await;
    let (addr, proxy) = proxy_with(&[("lobby", &lobby)], |config| {
        config.admins = vec!["Boss".to_owned()];
        config.maintenance_motd = "§cDown for maintenance.\n§7Back soon!".to_owned();
    })
    .await;

    let (_someone, ids) = join(addr, "Someone").await;
    let (mut boss, _) = join(addr, "Boss").await;

    // Maintenance: only admins get in, the server list says so, and "kick" clears the rest out.
    let (mut player, _) = join(addr, "Player").await;
    let before = server_list(addr, "h").await;
    assert_eq!(before["players"]["online"], 3);
    let names: Vec<&str> = before["players"]["sample"].as_array().unwrap().iter().map(|p| p["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["Boss", "Player", "Someone"], "who is online, for the mouse over the count");
    crate::command(&proxy, "maintenance on kick");
    let last = player.recv_until(ids.c_disconnect).await;
    assert!(String::from_utf8_lossy(&last.last().unwrap().1).contains("maintenance"));
    // The disconnect screen has the message's colours and its two lines.
    let screen = turned_away(addr, "Latecomer").await;
    assert!(screen.ends_with(r#"{"text":"","extra":[{"text":"The network is down for maintenance.\n","color":"red"},{"text":"Please come back later.","color":"gray"}]}"#), "{screen}");
    let during = server_list(addr, "h").await;
    assert_eq!((during["version"]["name"].as_str(), during["version"]["protocol"].as_i64()), (Some("Maintenance"), Some(-1)));
    assert_eq!(during["description"]["extra"][0], serde_json::json!({ "text": "Down for maintenance.\n", "color": "red" }), "two lines, each in its colour");
    assert_eq!(during["description"]["extra"][1]["color"], "gray");
    // The admin was left alone and can still play.
    boss.send(PLAIN, b"still on").await;
    assert_eq!(lobby.got(false, PLAIN).await, b"still on");
    crate::command(&proxy, "maintenance off");
    let (_again, _) = join(addr, "Latecomer").await;
    assert_eq!(lobby.logins().iter().filter(|l| l.name == "Latecomer").count(), 1, "turned away, they never reached a server; let in, once");
}

#[tokio::test]
async fn a_group_spreads_players_over_its_servers_and_skips_one_that_is_down() {
    let one = Server::start(kind("one")).await;
    let two = Server::start(kind("two")).await;
    let other = Server::start(kind("other")).await;
    let (addr, proxy) = proxy_with(&[("one", &one), ("two", &two), ("other", &other)], |config| {
        config.groups.insert("lobbies".to_owned(), vec!["one".to_owned(), "two".to_owned()]);
        config.try_order = vec!["lobbies".to_owned()];
        config.health_check_seconds = 1;
    })
    .await;
    // Each player goes to whichever lobby has fewer on it.
    let mut games = Vec::new();
    for name in ["A", "B", "C", "D"] {
        games.push(join(addr, name).await);
    }
    assert_eq!((proxy.names_on("one").len(), proxy.names_on("two").len()), (2, 2));

    // /server takes a group's name too; from another server it picks the emptier lobby.
    drop(games.pop());
    for _ in 0..200 {
        if proxy.online() == 3 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let (mut mover, ids) = join_on(addr, "Mover", "other.example.com", &proxy).await;
    let (id, body) = command(ids, "server LOBBIES");
    mover.send(id, &body).await;
    mover.recv_until(ids.c_start_configuration).await;
    mover.send(ids.s_configuration_acknowledged, &[]).await;
    into_play(&mut mover, ids, false).await;
    assert_eq!(mover.recv().await, (PLAIN, b"world of two".to_vec()), "the lobby with one player, not the one with two");
    // Already in the group: said so, not moved between its servers.
    mover.send(id, &body).await;
    assert!(String::from_utf8_lossy(&mover.recv().await.1).contains("already on two"));

    // A lobby stops answering: the proxy notices, and puts nobody else there.
    proxy.set_down("one", true);
    assert!(proxy.is_down("one"));
    let (_next, _) = join(addr, "E").await;
    assert_eq!((proxy.names_on("one").len(), proxy.names_on("two").len()), (2, 3), "the newcomer goes to the lobby that is up, though it is the fuller");
    // (It was only marked down here; the check finds it answering and clears the mark.)
    tokio::spawn(crate::backend::watch_servers(proxy.clone()));
    for _ in 0..400 {
        if !proxy.is_down("one") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(!proxy.is_down("one"), "the check clears the mark of a server that answers");

    // One that really is gone is found out.
    let gone = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let gone_addr = gone.local_addr().unwrap().to_string();
    drop(gone);
    let lobby = Server::start(kind("lobby")).await;
    let (addr, proxy) = proxy_with(&[("lobby", &lobby)], |config| {
        config.servers.insert("gone".to_owned(), gone_addr);
        config.try_order.insert(0, "gone".to_owned());
        config.health_check_seconds = 1;
    })
    .await;
    tokio::spawn(crate::backend::watch_servers(proxy.clone()));
    for _ in 0..400 {
        if proxy.is_down("gone") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(proxy.is_down("gone") && !proxy.is_down("lobby"));
    let (mut game, ids) = join(addr, "Quick").await;
    let (id, body) = command(ids, "server");
    game.send(id, &body).await;
    assert!(String::from_utf8_lossy(&game.recv().await.1).contains("(offline)"), "and /server shows it");
}

/// Joins by a given address, for proxies that send addresses to different servers.
async fn join_on(addr: SocketAddr, name: &str, host: &str, proxy: &Arc<Proxy>) -> (Conn, &'static Ids) {
    assert!(proxy.config().forced_hosts.contains_key(host) || proxy.reroute(host, "other"));
    let (mut conn, ids) = join_as(addr, 779, name, host).await;
    into_play(&mut conn, ids, true).await;
    assert_eq!(conn.recv().await.0, PLAIN);
    (conn, ids)
}

#[tokio::test]
async fn the_server_list_has_a_picture_and_a_message_for_each_address() {
    let lobby = Server::start(kind("lobby")).await;
    let dir = std::env::temp_dir().join(format!("titan-proxy-icon-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("titan-proxy.toml");
    std::fs::write(dir.join("secret"), SECRET).unwrap();
    std::fs::write(dir.join("server-icon.png"), b"\x89PNG\r\n\x1a\nnot really a picture").unwrap();
    std::fs::write(&path, format!("online_mode = false\nmotd = \"Everything\"\nlog_to_file = false\nforwarding_secret_file = \"secret\"\ntry = [\"lobby\"]\n[servers]\nlobby = \"{}\"\n[host_motd]\n\"survival.example.com\" = \"Survival\"\n", lobby.addr)).unwrap();
    let proxy = Arc::new(Proxy::new(Config::load(&path).unwrap(), path.clone()));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let serving = proxy.clone();
    tokio::spawn(async move {
        loop {
            let (stream, peer) = listener.accept().await.unwrap();
            crate::connection(stream, peer, serving.clone());
        }
    });
    let plain = server_list(addr, "play.example.com").await;
    assert_eq!(plain["description"]["text"], "Everything");
    assert_eq!(plain["favicon"], "data:image/png;base64,iVBORw0KGgpub3QgcmVhbGx5IGEgcGljdHVyZQ==");
    assert_eq!(plain["players"]["sample"].as_array().map(Vec::len), Some(0));
    assert_eq!(server_list(addr, "Survival.Example.com").await["description"]["text"], "Survival");
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn messages_can_be_reworded_with_colours_values_and_several_lines() {
    let lobby = Server::start(kind("lobby")).await;
    let (addr, proxy) = proxy_with(&[("lobby", &lobby)], |config| {
        config.messages.unknown_server = "&#ff8800&lOops, {player}!\\n&7Nothing called &f{server}&7 here ({online}/{max}).".replace("\\n", "\n");
        config.messages.kicked = "&cBye {player}".to_owned();
        config.motd = "&#00ffccHello\n&7{online} of {max} on".to_owned();
        config.read_codes();
    })
    .await;
    let (mut game, ids) = join(addr, "Steve").await;
    let (id, body) = command(ids, "server nowhere");
    game.send(id, &body).await;
    let (_, said) = game.recv().await;
    // As NBT: the pieces with their styles, and the values filled in.
    let text = String::from_utf8_lossy(&said).into_owned();
    for piece in ["#ff8800", "bold", "Oops, Steve!\n", "Nothing called ", "nowhere", " here (1/100)."] {
        assert!(text.contains(piece), "{piece:?} in {text:?}");
    }
    // The server list entry is coloured the same way.
    let list = server_list(addr, "h").await;
    assert_eq!(list["description"]["extra"], serde_json::json!([{ "text": "Hello\n", "color": "#00ffcc" }, { "text": "1 of 100 on", "color": "gray" }]));
    // A kick from the console: the message set for it, or a reason typed with codes.
    crate::command(&proxy, "kick Steve");
    let last = game.recv_until(ids.c_disconnect).await;
    assert!(String::from_utf8_lossy(&last.last().unwrap().1).contains("Bye Steve"));
    let (mut game, ids) = join(addr, "Steve").await;
    crate::command(&proxy, "kick Steve &#123456see you");
    let last = game.recv_until(ids.c_disconnect).await;
    let text = String::from_utf8_lossy(&last.last().unwrap().1).into_owned();
    assert!(text.contains("#123456") && text.contains("see you"), "{text:?}");
}

#[tokio::test]
async fn players_on_other_versions_are_translated_when_multiversion_is_on() {
    let lobby = Server::start(kind("lobby")).await;
    let games = Server::start(kind("games")).await;
    let (addr, _) = proxy_with(&[("lobby", &lobby), ("games", &games)], |config| {
        config.multiversion = true;
        config.forced_hosts.insert("play.example.net".to_owned(), vec!["games".to_owned()]);
    })
    .await;
    // 1.21: the translator answers in 1.21's own layout and logs in to the proxy as 26.4.1.
    let mut game = Conn::new(TcpStream::connect(addr).await.unwrap());
    game.send(0, &handshake(767, "play.example.net", 2)).await;
    let mut start = string("Oldie");
    start.write_uuid(uuid::Uuid::nil());
    game.send(login::S_START, &start).await;
    let success = finish_login(&mut game, 767).await;
    let mut r = Reader::new(&success);
    r.read_uuid().unwrap();
    assert_eq!(r.read_string(16).unwrap(), "Oldie");
    // The server behind sees a 26.4.1 player, on the server for the address they typed.
    for _ in 0..100 {
        if !games.logins().is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let seen = games.logins();
    assert_eq!((seen[0].protocol, seen[0].name.as_str()), (779, "Oldie"));
    assert!(lobby.logins().is_empty());

    // Switched off, the same player is passed on as they are, for the server to take.
    let other = Server::start(kind("other")).await;
    let (addr, _) = proxy(&[("other", &other)]).await;
    let (mut game, ids) = join_as(addr, 767, "Oldie", "localhost").await;
    into_play(&mut game, ids, true).await;
    for _ in 0..100 {
        if !other.logins().is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(other.logins()[0].protocol, 767);
}

#[tokio::test]
async fn players_on_other_versions_are_translated_behind_a_proxy_header() {
    let games = Server::start(kind("games")).await;
    let (addr, _) = proxy_with(&[("games", &games)], |config| {
        config.multiversion = true;
        config.proxy_protocol = true;
    })
    .await;
    for (protocol, name) in [(767, "Oldie"), (779, "Newer")] {
        let mut stream = TcpStream::connect(addr).await.unwrap();
        tokio::io::AsyncWriteExt::write_all(&mut stream, b"PROXY TCP4 203.0.113.7 127.0.0.1 51000 25565\r\n").await.unwrap();
        let mut game = Conn::new(stream);
        game.send(0, &handshake(protocol, "localhost", 2)).await;
        let mut start = string(name);
        start.write_uuid(uuid::Uuid::nil());
        game.send(login::S_START, &start).await;
        let success = finish_login(&mut game, protocol).await;
        let mut r = Reader::new(&success);
        r.read_uuid().unwrap();
        assert_eq!(r.read_string(16).unwrap(), name);
        for _ in 0..100 {
            if games.logins().iter().any(|l| l.name == name) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        let logins = games.logins();
        let seen = logins.iter().find(|l| l.name == name).expect("logged in behind the header");
        // translated or not, the server behind sees 26.4.1, and the address the header gave
        assert_eq!(seen.protocol, 779);
        assert_eq!(seen.forwarded.as_ref().map(|f| f.address.as_str()), Some("203.0.113.7"));
        // The server is told which version a translated player's game is; a player on the
        // server's own version needs no such note.
        let told = seen.forwarded.as_ref().and_then(|f| f.properties.iter().find(|p| p.name == "titan:protocol")).map(|p| p.value.clone());
        assert_eq!(told, (protocol != 779).then(|| protocol.to_string()), "protocol {protocol}");
    }
}

#[tokio::test]
async fn a_proxy_plugin_can_choose_where_a_player_lands_first() {
    let one = Server::start(kind("one")).await;
    let two = Server::start(kind("two")).await;
    let wat = r#"
        (module
          (import "titan" "send_to_server" (func $send (param i32 i32 i32 i32)))
          (memory (export "memory") 1)
          (global $next (mut i32) (i32.const 1024))
          (data (i32.const 0) "two")
          (func (export "titan_alloc") (param i32) (result i32) (local $p i32)
            (local.set $p (global.get $next))
            (global.set $next (i32.add (global.get $next) (local.get 0)))
            (local.get $p))
          (func (export "on_join") (param i32 i32)
            (call $send (local.get 0) (local.get 1) (i32.const 0) (i32.const 3))))
    "#;
    let (addr, _, dir) = proxy_with_plugin(wat, &[("one", &one), ("two", &two)], |_| {}).await;
    let (_game, _) = join(addr, "Chooser").await;
    for _ in 0..200 {
        if !two.logins().is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(two.logins()[0].name, "Chooser", "the plugin chose the first server");
    assert!(one.logins().is_empty(), "the default route was not used");
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn a_proxy_plugin_can_stop_a_plugin_message_and_reply_to_the_server() {
    let lobby = Server::start(kind("lobby")).await;
    let wat = r#"
        (module
          (import "titan" "plugin_message" (func $send (param i32 i32 i32 i32 i32 i32)))
          (memory (export "memory") 1)
          (global $next (mut i32) (i32.const 1024))
          (data (i32.const 0) "Amy")
          (data (i32.const 8) "example:reply")
          (data (i32.const 24) "pong")
          (func (export "titan_alloc") (param i32) (result i32) (local $p i32)
            (local.set $p (global.get $next))
            (global.set $next (i32.add (global.get $next) (local.get 0)))
            (local.get $p))
          (func (export "on_plugin_message") (param i32 i32 i32 i32 i32 i32) (result i32)
            (call $send (local.get 0) (local.get 1) (i32.const 8) (i32.const 13) (i32.const 24) (i32.const 4))
            (i32.const 1)))
    "#;
    let (addr, _, dir) = proxy_with_plugin(wat, &[("lobby", &lobby)], |_| {}).await;
    let (mut game, ids) = join(addr, "Amy").await;
    let mut incoming = string("example:channel");
    incoming.extend_from_slice(b"ping");
    lobby.send(ids.c_payload, &incoming);
    lobby.send(PLAIN, b"after");
    assert_eq!(game.recv().await, (PLAIN, b"after".to_vec()), "the plugin stopped the message");
    let mut reply = string("example:reply");
    reply.extend_from_slice(b"pong");
    assert_eq!(lobby.got(false, ids.s_payload).await, reply, "the plugin sent back to the server");
    let _ = std::fs::remove_dir_all(dir);
}

/// A plugin that keeps the network's door as one for bans and ranks would: asks its database
/// when somebody logs in, and turns away those whose name begins with B. See the tests below
/// for the rest of what it does.
const DOOR: &str = r#"
    (module
      (import "titan" "sql_open" (func $open (param i32 i32) (result i32)))
      (import "titan" "sql_query" (func $query (param i32 i32 i32 i32 i32) (result i32)))
      (import "titan" "login_allow" (func $allow (param i32)))
      (import "titan" "login_deny" (func $deny (param i32 i32 i32)))
      (import "titan" "set_permissions" (func $set (param i32 i32 i32 i32) (result i32)))
      (import "titan" "register_command_with" (func $register (param i32 i32 i32 i32 i32 i32 i32 i32)))
      (import "titan" "answer" (func $answer (param i32 i32)))
      (import "titan" "network_message" (func $across (param i32 i32 i32 i32 i32 i32) (result i32)))
      (import "titan" "show_title" (func $title (param i32 i32 i32 i32 i32 i32 i32 i32 i32)))
      (import "titan" "send_action_bar" (func $bar (param i32 i32 i32 i32)))
      (import "titan" "play_sound" (func $sound (param i32 i32 i32 i32 f32 f32)))
      (memory (export "memory") 2)
      (data (i32.const 0) "sqlite::memory:")
      (data (i32.const 32) "SELECT 1")
      (data (i32.const 48) "\u{a7}cBanned\nuntil Monday")
      (data (i32.const 80) "staff.*\n-titanproxy.command.server\ntitanproxy.command.glist")
      (data (i32.const 160) "warn")
      (data (i32.const 176) "warns a player")
      (data (i32.const 192) "staff.warn")
      (data (i32.const 208) "w2\n/caution")
      (data (i32.const 224) "1d\n1w\nforever")
      (data (i32.const 240) "Amy")
      (data (i32.const 256) "lobby")
      (data (i32.const 272) "mutes")
      (global $next (mut i32) (i32.const 4096))
      (global $db (mut i32) (i32.const 0))
      (global $login (mut i32) (i32.const 0))
      (global $first (mut i32) (i32.const 0))
      (func (export "titan_alloc") (param i32) (result i32) (local $p i32)
        (local.set $p (global.get $next))
        (global.set $next (i32.add (global.get $next) (local.get 0)))
        (local.get $p))
      (func (export "on_load")
        (global.set $db (call $open (i32.const 0) (i32.const 15)))
        (call $register (i32.const 160) (i32.const 4) (i32.const 176) (i32.const 14) (i32.const 192) (i32.const 10) (i32.const 208) (i32.const 11)))
      (func (export "on_login") (param i32 i32 i32 i32 i32 i32 i32)
        (global.set $login (local.get 6))
        (global.set $first (i32.load8_u (local.get 0)))
        (memory.copy (i32.const 1024) (local.get 2) (local.get 3))
        (drop (call $query (global.get $db) (i32.const 32) (i32.const 8) (i32.const 0) (i32.const 0))))
      (func (export "on_sql") (param i32 i32 i32)
        (if (i32.ne (i32.load8_u (local.get 0)) (i32.const 1)) (then (return)))
        (drop (call $set (i32.const 1024) (i32.const 36) (i32.const 80) (i32.const 59)))
        (if (i32.eq (global.get $first) (i32.const 66))
          (then (call $deny (global.get $login) (i32.const 48) (i32.const 22)))
          (else (call $allow (global.get $login)))))
      (func (export "on_tab_complete") (param i32 i32 i32 i32) (call $answer (i32.const 224) (i32.const 13)))
      (func (export "on_command") (param i32 i32 i32 i32)
        (drop (call $across (i32.const 256) (i32.const 5) (i32.const 272) (i32.const 5) (local.get 2) (local.get 3)))
        (drop (call $set (i32.const 1024) (i32.const 36) (i32.const 0) (i32.const 0))))
      (func (export "on_network_message") (param i32 i32 i32 i32 i32 i32)
        (call $bar (i32.const 240) (i32.const 3) (local.get 0) (local.get 1))
        (call $title (i32.const 240) (i32.const 3) (local.get 4) (local.get 5) (i32.const 0) (i32.const 0) (i32.const 1) (i32.const 2) (i32.const 3))
        (call $sound (i32.const 240) (i32.const 3) (local.get 2) (local.get 3) (f32.const 1) (f32.const 1))))
"#;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_proxy_plugin_checks_logins_says_who_may_do_what_and_speaks_with_the_servers() {
    use titan_plugins::relay::{self, Way};
    let lobby = Server::start(kind("lobby")).await;
    let (addr, proxy, dir) = proxy_with_plugin(DOOR, &[("lobby", &lobby)], |c| c.plugin_sql = vec!["*".to_owned()]).await;
    let ticking = proxy.clone();
    tokio::spawn(async move {
        loop {
            ticking.plugins.tick(&ticking);
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    });
    assert!(turned_away(addr, "Ben").await.contains("until Monday"), "told why, before any server heard of them");
    assert!(lobby.logins().is_empty());

    let (mut game, ids) = join(addr, "Amy").await;
    let tree_text = |body: &[u8]| String::from_utf8_lossy(body).into_owned();
    lobby.send(ids.c_commands, &[1, 0, 0, 0]);
    let (id, body) = game.recv().await;
    let text = tree_text(&body);
    assert_eq!(id, ids.c_commands);
    assert!(text.contains("warn") && text.contains("caution") && text.contains("glist") && !text.contains("server"), "{text:?}");

    // One of the proxy's own commands, denied; one for admins, given; and what a plugin suggests.
    let (id, body) = command(ids, "server lobby");
    game.send(id, &body).await;
    assert!(tree_text(&game.recv().await.1).contains("may not use /server"));
    let (id, body) = command(ids, "glist");
    game.send(id, &body).await;
    assert!(tree_text(&game.recv().await.1).contains("1 players on the proxy"));
    game.recv().await;
    let mut asked = vec![7];
    asked.extend(string("/caution Ben 1"));
    game.send(0x0F, &asked).await;
    let mut fit = vec![7, 13, 1, 2];
    for word in ["1d", "1w"] {
        fit.extend(string(word));
        fit.push(0);
    }
    assert_eq!(game.recv().await, (0x10, fit));

    // The plugins on the server are told something, signed, and the plugin takes her permissions away.
    let (id, body) = command(ids, "w2 Ben");
    game.send(id, &body).await;
    let got = lobby.got(false, ids.s_payload).await;
    let sealed = got.strip_prefix(string(relay::CHANNEL).as_slice()).expect("on the plugins' channel");
    assert_eq!(relay::open(SECRET, Way::ToServer, sealed), Some(("mutes", b"warn Ben".as_slice())), "by the command's own name");
    let (id, body) = game.recv().await;
    let text = tree_text(&body);
    assert!(id == ids.c_commands && !text.contains("warn") && !text.contains("glist") && text.contains("server"), "{text:?}");

    // From the server: only what is signed is heard, and none of it goes on to the game.
    let mut login = 41i32.to_be_bytes().to_vec();
    login.push(0);
    lobby.send(0x33, &login);
    assert_eq!(game.recv().await, (0x33, login));
    let on_channel = |data: &[u8]| [string(relay::CHANNEL), data.to_vec()].concat();
    lobby.send(ids.c_payload, &on_channel(&relay::seal(b"another", Way::ToProxy, "a:b", b"no").unwrap()));
    lobby.send(ids.c_payload, &on_channel(&relay::seal(SECRET, Way::ToServer, "a:b", b"no").unwrap()));
    lobby.send(ids.c_payload, &on_channel(&relay::seal(SECRET, Way::ToProxy, "a:b", b"Hi").unwrap()));
    let (id, body) = game.recv().await;
    assert!(id == ids.c_system_chat && tree_text(&body).contains("lobby") && body.last() == Some(&1), "above the hotbar");
    assert_eq!(game.recv().await, (118, vec![0, 0, 0, 1, 0, 0, 0, 2, 0, 0, 0, 3]));
    let (id, body) = game.recv().await;
    assert!(id == 117 && tree_text(&body).contains("Hi"));
    let mut sound = vec![0];
    sound.extend(string("a:b"));
    sound.extend([0, 0, 41]);
    let (id, body) = game.recv().await;
    assert!(id == 119 && body.starts_with(&sound) && body.len() == sound.len() + 16, "{body:?}");

    // A game cannot speak on that channel itself.
    game.send(ids.s_payload, &on_channel(b"made up")).await;
    game.send(ids.s_payload, &[string("other:channel"), b"fine".to_vec()].concat()).await;
    for _ in 0..200 {
        if lobby.seen.lock().unwrap().packets.iter().any(|(_, _, b)| b.ends_with(b"fine")) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let seen = lobby.seen.lock().unwrap();
    assert!(seen.packets.iter().any(|(_, _, b)| b.ends_with(b"fine")) && !seen.packets.iter().any(|(_, _, b)| b.ends_with(b"made up")));
    let _ = std::fs::remove_dir_all(dir);
}

/// How a connection ends for a game that goes on sending for a while, as games do. (A reset
/// shows here in what is sent: Windows loses what was not read yet to it as well.)
async fn ending(game: &mut Conn) -> std::io::ErrorKind {
    for _ in 0..10 {
        if let Err(e) = game.outbound.send(DATA, b"still here").await {
            return e.kind();
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    loop {
        if let Err(e) = tokio::time::timeout(Duration::from_secs(5), game.inbound.next_packet()).await.expect("an end in time") {
            return e.kind();
        }
    }
}

#[tokio::test]
async fn a_player_sent_away_hears_why_and_is_not_just_cut_off() {
    let lobby = Server::start(kind("lobby")).await;
    let (addr, proxy) = proxy(&[("lobby", &lobby)]).await;
    // A socket dropped with something unread in it is reset, and the reason may be lost with it.
    let (mut game, _) = join(addr, "Steve").await;
    crate::command(&proxy, "kick Steve");
    assert_eq!(ending(&mut game).await, std::io::ErrorKind::UnexpectedEof);
    // So is one turned away at login.
    let mut game = Conn::new(TcpStream::connect(addr).await.unwrap());
    game.send(0, &handshake(1, "h", 2)).await;
    assert_eq!(ending(&mut game).await, std::io::ErrorKind::UnexpectedEof);
    // A game that sends what cannot be read is told so.
    let (mut game, ids) = join(addr, "Alex").await;
    game.outbound.write_raw(&mut [0xFF, 0xFF, 0xFF, 0xFF]).await.unwrap();
    let last = game.recv_until(ids.c_disconnect).await;
    let text = String::from_utf8_lossy(&last.last().unwrap().1).into_owned();
    assert!(text.contains("could not be read"), "{text:?}");
}
