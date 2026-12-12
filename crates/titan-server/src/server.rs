//! The TCP accept loop.

use std::net::SocketAddr;
use std::sync::Arc;

use tokio::net::TcpListener;
use tracing::{info, warn};

use crate::config::Config;
use crate::connection;
use crate::state::{PlayTiming, Shared};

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
    async fn join_world(s: &mut TcpStream, chunks: usize) {
        use titan_protocol::packets::play::{
            ChunkBatchFinished, ChunkBatchStart, LEVEL_CHUNK_WITH_LIGHT_ID, LoginPlay,
            SetCenterChunk,
        };

        assert_eq!(read_packet(s).await.unwrap().id, LoginPlay::ID);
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
                SetCenterChunk::ID => {}
                _ => {} // abilities, spawn position, position sync, game event
            }
        }
        assert_eq!(seen, chunks);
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
        join_world(&mut s, 25).await;
        s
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
