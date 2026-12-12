//! The TCP accept loop.

use std::net::SocketAddr;
use std::sync::Arc;

use tokio::net::TcpListener;
use tracing::{info, warn};

use crate::config::Config;
use crate::connection;
use crate::state::{PlayTiming, Shared};
use crate::tick;

pub struct Server {
    shared: Arc<Shared>,
    listener: TcpListener,
}

impl Server {
    /// Binds the listening socket described by `config`.
    pub async fn bind(config: Config) -> std::io::Result<Self> {
        Self::bind_with_timing(config, PlayTiming::default()).await
    }

    pub async fn bind_with_timing(config: Config, timing: PlayTiming) -> std::io::Result<Self> {
        let addr = SocketAddr::new(config.address, config.port);
        let listener = TcpListener::bind(addr).await?;
        Ok(Self { shared: Arc::new(Shared::new(config, timing)), listener })
    }

    pub fn local_addr(&self) -> std::io::Result<SocketAddr> {
        self.listener.local_addr()
    }

    /// Accepts connections until `shutdown` resolves.
    pub async fn run(self, shutdown: impl Future<Output = ()>) {
        info!(
            addr = ?self.local_addr().ok(),
            motd = %self.shared.config.motd,
            registries = self.shared.config_data.registry_count,
            "listening"
        );
        let ticker = tokio::spawn(tick::run(self.shared.clone()));
        tokio::pin!(shutdown);
        loop {
            tokio::select! {
                () = &mut shutdown => break,
                accepted = self.listener.accept() => match accepted {
                    Ok((stream, peer)) => {
                        tokio::spawn(connection::handle(stream, peer, self.shared.clone()));
                    }
                    Err(err) => warn!(%err, "failed to accept connection"),
                },
            }
        }
        ticker.abort();
        info!("shutting down");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    use titan_protocol::packets::handshake::{Handshake, Intent};
    use titan_protocol::packets::status::{PingRequest, PongResponse, StatusRequest, StatusResponse};
    use titan_protocol::packets::play::PlayDisconnect;
    use titan_protocol::{Encode, PROTOCOL_VERSION, Packet, read_packet, write_packet};
    use tokio::net::TcpStream;
    use tokio::sync::oneshot;

    async fn start() -> (SocketAddr, oneshot::Sender<()>) {
        start_with(PlayTiming::default()).await
    }

    async fn start_with(timing: PlayTiming) -> (SocketAddr, oneshot::Sender<()>) {
        let config = Config {
            address: [127, 0, 0, 1].into(),
            port: 0,
            motd: "test server".into(),
            view_distance: 2,
            ..Config::default()
        };
        let server = Server::bind_with_timing(config, timing).await.unwrap();
        let addr = server.local_addr().unwrap();
        let (tx, rx) = oneshot::channel();
        tokio::spawn(server.run(async {
            let _ = rx.await;
        }));
        (addr, tx)
    }

    async fn send<P: Packet + Encode>(stream: &mut TcpStream, p: &P) {
        let mut body = Vec::new();
        p.encode(&mut body);
        write_packet(stream, P::ID, &body).await.unwrap();
    }

    #[tokio::test]
    async fn answers_server_list_ping() {
        let (addr, _shutdown) = start().await;
        let mut s = TcpStream::connect(addr).await.unwrap();

        send(&mut s, &Handshake {
            protocol_version: PROTOCOL_VERSION,
            server_address: "localhost".into(),
            server_port: addr.port(),
            intent: Intent::Status,
        })
        .await;
        send(&mut s, &StatusRequest).await;

        let raw = read_packet(&mut s).await.unwrap();
        assert_eq!(raw.id, StatusResponse::ID);
        let mut r = titan_protocol::Reader::new(&raw.body);
        let json: serde_json::Value = serde_json::from_str(&r.read_string(32767).unwrap()).unwrap();
        assert_eq!(json["description"]["text"], "test server");
        assert_eq!(json["version"]["protocol"], PROTOCOL_VERSION);

        send(&mut s, &PingRequest { payload: 0x1234_5678_9abc }).await;
        let raw = read_packet(&mut s).await.unwrap();
        assert_eq!(raw.id, PongResponse::ID);
        let mut r = titan_protocol::Reader::new(&raw.body);
        assert_eq!(r.read_i64().unwrap(), 0x1234_5678_9abc);
    }

    #[tokio::test]
    async fn garbage_closes_connection_without_killing_server() {
        let (addr, _shutdown) = start().await;
        {
            use tokio::io::AsyncWriteExt;
            let mut bad = TcpStream::connect(addr).await.unwrap();
            bad.write_all(&[0xff; 16]).await.unwrap();
        }
        // The server must still answer afterwards.
        let mut s = TcpStream::connect(addr).await.unwrap();
        send(&mut s, &Handshake {
            protocol_version: PROTOCOL_VERSION,
            server_address: "localhost".into(),
            server_port: addr.port(),
            intent: Intent::Status,
        })
        .await;
        send(&mut s, &StatusRequest).await;
        assert_eq!(read_packet(&mut s).await.unwrap().id, StatusResponse::ID);
    }

    async fn handshake(stream: &mut TcpStream, addr: SocketAddr, version: i32, intent: Intent) {
        send(stream, &Handshake {
            protocol_version: version,
            server_address: "localhost".into(),
            server_port: addr.port(),
            intent,
        })
        .await;
    }

    #[tokio::test]
    async fn full_login_and_configuration_reaches_play() {
        use titan_protocol::packets::configuration::{
            FinishConfiguration, FinishConfigurationAck, KnownPack, KnownPacksRequest,
            KnownPacksResponse, REGISTRY_DATA_ID, UPDATE_TAGS_ID,
        };
        use titan_protocol::packets::login::{LoginAcknowledged, LoginStart, LoginSuccess};
        let (addr, _shutdown) = start().await;
        let mut s = TcpStream::connect(addr).await.unwrap();
        handshake(&mut s, addr, PROTOCOL_VERSION, Intent::Login).await;
        send(&mut s, &LoginStart { name: "Notch".into(), uuid: uuid::Uuid::nil() }).await;

        let raw = read_packet(&mut s).await.unwrap();
        assert_eq!(raw.id, LoginSuccess::ID);
        let mut r = titan_protocol::Reader::new(&raw.body);
        assert_eq!(r.read_uuid().unwrap().to_string(), "b50ad385-829d-3141-a216-7e7d7539ba7f");
        assert_eq!(r.read_string(16).unwrap(), "Notch");
        assert_eq!(r.read_varint().unwrap(), 0);
        r.read_uuid().unwrap();
        r.finish().unwrap();

        send(&mut s, &LoginAcknowledged).await;

        // The server announces itself, then asks which data packs we know.
        let request = loop {
            let raw = read_packet(&mut s).await.unwrap();
            if raw.id == KnownPacksRequest::ID {
                break raw.decode::<KnownPacksRequest>().unwrap();
            }
        };
        assert_eq!(request.packs, vec![KnownPack::core(titan_protocol::GAME_VERSION)]);
        send(&mut s, &KnownPacksResponse { packs: request.packs }).await;

        // Registries and tags arrive, terminated by Finish Configuration.
        let (mut registries, mut tags) = (0, 0);
        loop {
            let raw = read_packet(&mut s).await.unwrap();
            match raw.id {
                REGISTRY_DATA_ID => registries += 1,
                UPDATE_TAGS_ID => tags += 1,
                id if id == FinishConfiguration::ID => break,
                other => panic!("unexpected packet {other:#x}"),
            }
        }
        assert_eq!(registries, 32);
        assert_eq!(tags, 1);

        send(&mut s, &FinishConfigurationAck).await;
        join_world(&mut s, 25).await;
    }

    /// Reads the join burst: Login (play) first, then a batch of `chunks` chunks.
    /// Returns every packet of the burst other than the chunks themselves.
    async fn join_world(s: &mut TcpStream, chunks: usize) -> Vec<titan_protocol::RawPacket> {
        use titan_protocol::packets::play::{
            ChunkBatchFinished, ChunkBatchStart, LEVEL_CHUNK_WITH_LIGHT_ID, LoginPlay,
        };

        let first = read_packet(s).await.unwrap();
        assert_eq!(first.id, LoginPlay::ID);
        let mut burst = vec![first];
        let (mut started, mut seen) = (false, 0);
        loop {
            let raw = read_packet(s).await.unwrap();
            match raw.id {
                ChunkBatchStart::ID => started = true,
                LEVEL_CHUNK_WITH_LIGHT_ID => {
                    assert!(started, "chunks must be inside a batch");
                    seen += 1;
                }
                ChunkBatchFinished::ID => {
                    let mut r = titan_protocol::Reader::new(&raw.body);
                    assert_eq!(r.read_varint().unwrap() as usize, chunks);
                    break;
                }
                _ => burst.push(raw),
            }
        }
        assert_eq!(seen, chunks);
        burst
    }

    fn move_packet(x: f64, z: f64) -> (i32, Vec<u8>) {
        use titan_protocol::WriteExt;
        let mut body = Vec::new();
        body.write_f64(x);
        body.write_f64(64.0);
        body.write_f64(z);
        body.write_u8(1);
        (titan_protocol::packets::play::serverbound::MOVE_PLAYER_POS, body)
    }

    async fn login_and_join(addr: SocketAddr, name: &str) -> TcpStream {
        login_and_join_with_burst(addr, name).await.0
    }

    /// Like `login_and_join`, also returning the non-chunk packets of the join burst.
    async fn login_and_join_with_burst(
        addr: SocketAddr,
        name: &str,
    ) -> (TcpStream, Vec<titan_protocol::RawPacket>) {
        use titan_protocol::packets::configuration::{
            FinishConfiguration, FinishConfigurationAck, KnownPacksRequest, KnownPacksResponse,
        };
        use titan_protocol::packets::login::{LoginAcknowledged, LoginStart};

        let mut s = TcpStream::connect(addr).await.unwrap();
        handshake(&mut s, addr, PROTOCOL_VERSION, Intent::Login).await;
        send(&mut s, &LoginStart { name: name.into(), uuid: uuid::Uuid::nil() }).await;
        read_packet(&mut s).await.unwrap(); // login success
        send(&mut s, &LoginAcknowledged).await;
        loop {
            let raw = read_packet(&mut s).await.unwrap();
            if raw.id == KnownPacksRequest::ID {
                send(&mut s, &KnownPacksResponse { packs: raw.decode::<KnownPacksRequest>().unwrap().packs }).await;
                break;
            }
        }
        while read_packet(&mut s).await.unwrap().id != FinishConfiguration::ID {}
        send(&mut s, &FinishConfigurationAck).await;
        let burst = join_world(&mut s, 25).await;
        (s, burst)
    }

    #[tokio::test]
    async fn moving_to_a_new_chunk_streams_the_next_row() {
        use titan_protocol::packets::play::{ChunkBatchFinished, SetCenterChunk};

        let (addr, _shutdown) = start().await;
        let mut s = login_and_join(addr, "Walker").await;

        // One chunk east: the centre moves and a new column of 5 chunks arrives.
        let (id, body) = move_packet(17.0, 0.5);
        write_packet(&mut s, id, &body).await.unwrap();
        let raw = loop {
            let raw = read_packet(&mut s).await.unwrap();
            if raw.id == SetCenterChunk::ID {
                break raw;
            }
        };
        let mut r = titan_protocol::Reader::new(&raw.body);
        assert_eq!((r.read_varint().unwrap(), r.read_varint().unwrap()), (1, 0));
        loop {
            let raw = read_packet(&mut s).await.unwrap();
            if raw.id == ChunkBatchFinished::ID {
                assert_eq!(titan_protocol::Reader::new(&raw.body).read_varint().unwrap(), 5);
                break;
            }
        }

        // Staying inside the same chunk sends nothing new.
        let (id, body) = move_packet(18.0, 1.0);
        write_packet(&mut s, id, &body).await.unwrap();

        // A nonsense coordinate gets the player kicked.
        let (id, body) = move_packet(f64::NAN, 0.0);
        write_packet(&mut s, id, &body).await.unwrap();
        assert_eq!(read_packet(&mut s).await.unwrap().id, PlayDisconnect::ID);
    }

    #[tokio::test]
    async fn online_count_follows_players_in_the_world() {
        let (addr, _shutdown) = start().await;
        let s = login_and_join(addr, "Counted").await;

        let status = || async {
            let mut c = TcpStream::connect(addr).await.unwrap();
            handshake(&mut c, addr, PROTOCOL_VERSION, Intent::Status).await;
            send(&mut c, &StatusRequest).await;
            let raw = read_packet(&mut c).await.unwrap();
            let json = titan_protocol::Reader::new(&raw.body).read_string(32767).unwrap();
            serde_json::from_str::<serde_json::Value>(&json).unwrap()["players"]["online"]
                .as_u64()
                .unwrap()
        };
        assert_eq!(status().await, 1);
        drop(s);
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!(status().await, 0);
    }

    #[tokio::test]
    async fn keep_alive_is_sent_echoed_and_enforced() {
        use titan_protocol::packets::play::{KeepAlive, KeepAliveResponse};

        let timing = PlayTiming {
            keep_alive_interval: Duration::from_millis(50),
            keep_alive_timeout: Duration::from_millis(200),
            ..PlayTiming::default()
        };
        let (addr, _shutdown) = start_with(timing).await;
        let mut s = login_and_join(addr, "Pinger").await;

        // Answered keep-alives keep the player connected across several rounds.
        for _ in 0..3 {
            let raw = loop {
                let raw = read_packet(&mut s).await.unwrap();
                if raw.id == KeepAlive::ID {
                    break raw;
                }
            };
            let id = titan_protocol::Reader::new(&raw.body).read_i64().unwrap();
            send(&mut s, &KeepAliveResponse { id }).await;
        }

        // Ignoring them gets the player kicked with "Timed out".
        let kicked = tokio::time::timeout(Duration::from_secs(3), async {
            loop {
                if read_packet(&mut s).await.unwrap().id == PlayDisconnect::ID {
                    return;
                }
            }
        })
        .await;
        assert!(kicked.is_ok(), "an unresponsive player must be kicked");
    }

    /// Reads packets until one has `id`, returning its body.
    async fn next_with_id(s: &mut TcpStream, id: i32) -> Vec<u8> {
        loop {
            let raw = tokio::time::timeout(Duration::from_secs(5), read_packet(s))
                .await
                .expect("timed out waiting for a packet")
                .unwrap();
            if raw.id == id {
                return raw.body;
            }
        }
    }

    /// Reads system chat messages until one contains `needle`.
    async fn wait_for_chat(s: &mut TcpStream, needle: &str) -> String {
        use titan_protocol::packets::play::SystemChat;
        loop {
            let body = next_with_id(s, SystemChat::ID).await;
            // A plain or coloured component: all text is valid UTF-8 here.
            let text = String::from_utf8_lossy(&body).into_owned();
            if text.contains(needle) {
                return text;
            }
        }
    }

    fn chat_packet(message: &str) -> (i32, Vec<u8>) {
        use titan_protocol::WriteExt;
        let mut body = Vec::new();
        body.write_string(message);
        body.write_i64(0); // timestamp
        body.write_i64(0); // salt
        body.write_bool(false); // unsigned
        body.write_varint(0); // last seen: offset
        body.write_bytes(&[0, 0, 0]); // last seen: acknowledged bits
        body.write_u8(0); // last seen: checksum
        (titan_protocol::packets::play::serverbound::CHAT, body)
    }

    #[tokio::test]
    async fn players_see_each_other_and_chat() {
        use titan_protocol::packets::play::{PlayerInfoRemove, PlayerInfoUpdate};

        let (addr, _shutdown) = start().await;
        let mut alice = login_and_join(addr, "Alice").await;
        // Alice is announced to herself: her list entry, then the join message.
        next_with_id(&mut alice, PlayerInfoUpdate::ID).await;
        wait_for_chat(&mut alice, "Alice joined the game").await;

        // Bob joins: Alice gets his list entry and the message...
        let (mut bob, burst) = login_and_join_with_burst(addr, "Bob").await;
        let info = next_with_id(&mut alice, PlayerInfoUpdate::ID).await;
        assert!(String::from_utf8_lossy(&info).contains("Bob"));
        wait_for_chat(&mut alice, "Bob joined the game").await;
        // ...and Bob's join burst already lists Alice.
        let listed = burst.iter().find(|p| p.id == PlayerInfoUpdate::ID).expect("tab list in burst");
        assert!(String::from_utf8_lossy(&listed.body).contains("Alice"));
        wait_for_chat(&mut bob, "Bob joined the game").await;

        // Chat reaches everyone, including the sender.
        let (id, body) = chat_packet("hello world");
        write_packet(&mut bob, id, &body).await.unwrap();
        wait_for_chat(&mut alice, "<Bob> hello world").await;
        wait_for_chat(&mut bob, "<Bob> hello world").await;

        // Leaving removes the player and announces it.
        drop(bob);
        let remove = next_with_id(&mut alice, PlayerInfoRemove::ID).await;
        assert_eq!(remove[0], 1, "one player removed");
        wait_for_chat(&mut alice, "Bob left the game").await;
    }

    fn move_packet_with(id: i32, f: impl FnOnce(&mut Vec<u8>)) -> (i32, Vec<u8>) {
        let mut body = Vec::new();
        f(&mut body);
        (id, body)
    }

    #[tokio::test]
    async fn players_appear_move_and_disappear_for_each_other() {
        use titan_protocol::WriteExt;
        use titan_protocol::packets::play::{
            MoveEntityPos, MoveEntityPosRot, RemoveEntities, RotateHead, SpawnPlayer, serverbound,
        };

        let (addr, _shutdown) = start().await;
        let (mut alice, alice_burst) = login_and_join_with_burst(addr, "Alice").await;
        assert!(
            alice_burst.iter().all(|p| p.id != SpawnPlayer::ID),
            "nobody else is here to spawn"
        );

        // Bob joins; his burst spawns Alice, and Alice is told to spawn Bob.
        let (mut bob, bob_burst) = login_and_join_with_burst(addr, "Bob").await;
        let spawned_for_bob = bob_burst.iter().find(|p| p.id == SpawnPlayer::ID).expect("alice spawns");
        let mut r = titan_protocol::Reader::new(&spawned_for_bob.body);
        let alice_entity = r.read_varint().unwrap();
        assert_eq!(r.read_uuid().unwrap(), crate::login::offline_uuid("Alice"));
        let spawn_for_alice = next_with_id(&mut alice, SpawnPlayer::ID).await;
        let bob_entity = titan_protocol::Reader::new(&spawn_for_alice).read_varint().unwrap();
        assert_ne!(alice_entity, bob_entity);

        // Bob walks half a block east: Alice gets a delta of 2048/4096 for that entity.
        let (id, body) = move_packet_with(serverbound::MOVE_PLAYER_POS, |b| {
            b.write_f64(1.0);
            b.write_f64(f64::from(crate::world::SURFACE_Y));
            b.write_f64(0.5);
            b.write_u8(1);
        });
        write_packet(&mut bob, id, &body).await.unwrap();
        let moved = next_with_id(&mut alice, MoveEntityPos::ID).await;
        let mut r = titan_protocol::Reader::new(&moved);
        assert_eq!(r.read_varint().unwrap(), bob_entity);
        assert_eq!(r.read_varint().unwrap(), 1, "on ground, no interpolation steps");
        assert_eq!(i16::from_be_bytes(r.read_bytes(2).unwrap().try_into().unwrap()), 2048);

        // Turning and moving: a combined update plus a head rotation.
        let (id, body) = move_packet_with(serverbound::MOVE_PLAYER_POS_ROT, |b| {
            b.write_f64(1.5);
            b.write_f64(f64::from(crate::world::SURFACE_Y));
            b.write_f64(0.5);
            b.write_f32(90.0);
            b.write_f32(0.0);
            b.write_u8(1);
        });
        write_packet(&mut bob, id, &body).await.unwrap();
        next_with_id(&mut alice, MoveEntityPosRot::ID).await;
        let head = next_with_id(&mut alice, RotateHead::ID).await;
        let mut r = titan_protocol::Reader::new(&head);
        assert_eq!(r.read_varint().unwrap(), bob_entity);
        assert_eq!(r.read_u8().unwrap(), 64, "90 degrees is a quarter turn of 256");

        // Bob never receives packets about himself.
        let mut about_bob = 0;
        while let Ok(Ok(raw)) =
            tokio::time::timeout(Duration::from_millis(200), read_packet(&mut bob)).await
        {
            if [MoveEntityPos::ID, MoveEntityPosRot::ID, RotateHead::ID].contains(&raw.id) {
                about_bob += 1;
            }
        }
        assert_eq!(about_bob, 0);

        // Leaving removes Bob's entity.
        drop(bob);
        let removed = next_with_id(&mut alice, RemoveEntities::ID).await;
        let mut r = titan_protocol::Reader::new(&removed);
        assert_eq!((r.read_varint().unwrap(), r.read_varint().unwrap()), (1, bob_entity));
    }

    #[tokio::test]
    async fn commands_reply_only_to_the_sender() {
        use titan_protocol::WriteExt;
        use titan_protocol::packets::play::serverbound::CHAT_COMMAND;

        let (addr, _shutdown) = start().await;
        let mut alice = login_and_join(addr, "Alice").await;
        let mut bob = login_and_join(addr, "Bob").await;
        wait_for_chat(&mut bob, "Bob joined").await;

        let mut body = Vec::new();
        body.write_string("list");
        write_packet(&mut alice, CHAT_COMMAND, &body).await.unwrap();
        let reply = wait_for_chat(&mut alice, "players online").await;
        assert!(reply.contains("Alice") && reply.contains("Bob"), "{reply}");

        // Bob saw nothing of it: his next chat is Alice's later message.
        let (id, body) = chat_packet("after");
        write_packet(&mut alice, id, &body).await.unwrap();
        let seen = wait_for_chat(&mut bob, "<Alice>").await;
        assert!(seen.contains("after") && !seen.contains("players online"));
    }

    #[tokio::test]
    async fn spam_is_dropped_then_punished_and_others_never_see_it() {
        let (addr, _shutdown) = start().await;
        let mut spammer = login_and_join(addr, "Spammer").await;
        let mut witness = login_and_join(addr, "Witness").await;
        wait_for_chat(&mut witness, "Witness joined").await;

        // Fire 40 messages as fast as possible.
        for i in 0..40 {
            let (id, body) = chat_packet(&format!("spam{i}"));
            if write_packet(&mut spammer, id, &body).await.is_err() {
                break;
            }
        }

        // The spammer is warned, then disconnected.
        wait_for_chat(&mut spammer, "too quickly").await;
        assert!(!next_with_id(&mut spammer, PlayDisconnect::ID).await.is_empty());

        // The witness saw only the allowed burst, never the flood.
        use titan_protocol::packets::play::SystemChat;
        let mut seen = 0;
        while let Ok(Ok(raw)) =
            tokio::time::timeout(Duration::from_millis(300), read_packet(&mut witness)).await
        {
            if raw.id == SystemChat::ID && String::from_utf8_lossy(&raw.body).contains("<Spammer> spam") {
                seen += 1;
            }
        }
        assert_eq!(seen, 5, "exactly the burst allowance reaches other players");
    }

    #[tokio::test]
    async fn duplicate_names_and_full_servers_are_refused() {
        use titan_protocol::packets::login::{LoginDisconnect, LoginStart};

        let config = Config {
            address: [127, 0, 0, 1].into(),
            port: 0,
            max_players: 1,
            view_distance: 2,
            ..Config::default()
        };
        let server = Server::bind(config).await.unwrap();
        let addr = server.local_addr().unwrap();
        let (_tx, rx) = oneshot::channel::<()>();
        tokio::spawn(server.run(async {
            let _ = rx.await;
        }));

        let _first = login_and_join(addr, "Solo").await;

        for (name, expected) in [("Solo", "already online"), ("Other", "full")] {
            let mut s = TcpStream::connect(addr).await.unwrap();
            handshake(&mut s, addr, PROTOCOL_VERSION, Intent::Login).await;
            send(&mut s, &LoginStart { name: name.into(), uuid: uuid::Uuid::nil() }).await;
            let raw = read_packet(&mut s).await.unwrap();
            assert_eq!(raw.id, LoginDisconnect::ID, "{name}");
            let json = titan_protocol::Reader::new(&raw.body).read_string(262144).unwrap();
            assert!(json.contains(expected), "{name}: {json}");
        }
    }

    #[tokio::test]
    async fn the_clock_is_sent_on_join_and_then_every_second_of_ticks() {
        use titan_protocol::packets::play::SetTime;

        // Fast ticks keep the test short: 20 ticks of 5 ms.
        let timing = PlayTiming { tick_interval: Duration::from_millis(5), ..PlayTiming::default() };
        let (addr, _shutdown) = start_with(timing).await;
        let mut s = login_and_join(addr, "Clock").await;

        let mut last = None;
        for _ in 0..2 {
            let body = next_with_id(&mut s, SetTime::ID).await;
            let game_time = titan_protocol::Reader::new(&body).read_i64().unwrap();
            if let Some(previous) = last {
                assert_eq!(game_time - previous, 20, "one update per 20 ticks");
            }
            last = Some(game_time);
        }
    }

    #[tokio::test]
    async fn the_tick_loop_sleeps_without_players() {
        let timing = PlayTiming { tick_interval: Duration::from_millis(5), ..PlayTiming::default() };
        let config = Config {
            address: [127, 0, 0, 1].into(),
            port: 0,
            view_distance: 2,
            ..Config::default()
        };
        let server = Server::bind_with_timing(config, timing).await.unwrap();
        let addr = server.local_addr().unwrap();
        let shared = server.shared.clone();
        let (_tx, rx) = oneshot::channel::<()>();
        tokio::spawn(server.run(async {
            let _ = rx.await;
        }));

        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!(shared.world_ticks(), 0, "no players, no ticks");

        let s = login_and_join(addr, "Waker").await;
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(shared.world_ticks() > 5, "ticking with a player: {}", shared.world_ticks());

        drop(s);
        tokio::time::sleep(Duration::from_millis(100)).await;
        let parked = shared.world_ticks();
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!(shared.world_ticks(), parked, "parked again after the player left");
    }

    #[tokio::test]
    async fn client_without_the_core_pack_is_told_why() {
        use titan_protocol::packets::configuration::{
            ConfigDisconnect, KnownPack, KnownPacksRequest, KnownPacksResponse,
        };
        use titan_protocol::packets::login::{LoginAcknowledged, LoginStart};

        let (addr, _shutdown) = start().await;
        let mut s = TcpStream::connect(addr).await.unwrap();
        handshake(&mut s, addr, PROTOCOL_VERSION, Intent::Login).await;
        send(&mut s, &LoginStart { name: "Alex".into(), uuid: uuid::Uuid::nil() }).await;
        read_packet(&mut s).await.unwrap(); // login success
        send(&mut s, &LoginAcknowledged).await;
        loop {
            if read_packet(&mut s).await.unwrap().id == KnownPacksRequest::ID {
                break;
            }
        }
        send(&mut s, &KnownPacksResponse { packs: vec![KnownPack::core("1.0")] }).await;
        assert_eq!(read_packet(&mut s).await.unwrap().id, ConfigDisconnect::ID);
    }

    #[tokio::test]
    async fn wrong_protocol_version_is_told_why() {
        use titan_protocol::packets::login::LoginDisconnect;

        let (addr, _shutdown) = start().await;
        let mut s = TcpStream::connect(addr).await.unwrap();
        handshake(&mut s, addr, PROTOCOL_VERSION - 1, Intent::Login).await;
        let raw = read_packet(&mut s).await.unwrap();
        assert_eq!(raw.id, LoginDisconnect::ID);
        let json = titan_protocol::Reader::new(&raw.body).read_string(262144).unwrap();
        assert!(json.contains(titan_protocol::GAME_VERSION), "{json}");
    }

    #[tokio::test]
    async fn invalid_name_is_rejected() {
        use titan_protocol::packets::login::{LoginDisconnect, LoginStart};

        let (addr, _shutdown) = start().await;
        let mut s = TcpStream::connect(addr).await.unwrap();
        handshake(&mut s, addr, PROTOCOL_VERSION, Intent::Login).await;
        send(&mut s, &LoginStart { name: "bad name".into(), uuid: uuid::Uuid::nil() }).await;
        assert_eq!(read_packet(&mut s).await.unwrap().id, LoginDisconnect::ID);
    }
}
