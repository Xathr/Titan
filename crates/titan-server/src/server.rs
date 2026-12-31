//! The TCP accept loop.

use std::net::SocketAddr;
use std::sync::Arc;

use tokio::net::TcpListener;
use std::time::Duration;

use tracing::{error, info, warn};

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
        // (A world with no level.dat yet is a new one.)
        let fresh = !config.world_dir.as_os_str().is_empty() && !config.world_dir.join("level.dat").exists();
        let shared = Shared::new(config, timing)?.with_nether()?;
        // The address `/publish` announces is what the socket actually bound to.
        *shared.published.lock().unwrap_or_else(|e| e.into_inner()) = listener.local_addr().ok();
        if fresh && shared.config.bonus_chest {
            crate::building::bonus_chest(&shared);
        }
        // Starting up reads and builds a lot that is then let go of: give it back.
        crate::stats::give_back_memory();
        Ok(Self { shared, listener })
    }

    pub fn local_addr(&self) -> std::io::Result<SocketAddr> {
        self.listener.local_addr()
    }

    /// Accepts connections until `shutdown` resolves.
    #[cfg(test)]
    pub async fn run(self, shutdown: impl Future<Output = ()>) {
        self.run_with_console(shutdown, None).await;
    }

    /// Like [`run`](Self::run), also running each line typed in the console as a command.
    pub async fn run_with_console(self, shutdown: impl Future<Output = ()>, mut console: Option<tokio::sync::mpsc::UnboundedReceiver<String>>) {
        let config = &self.shared.config;
        let world = if config.world_dir.as_os_str().is_empty() {
            "in memory only".to_owned()
        } else {
            format!("saved in \"{}\", {} saved regions (read when needed)", config.world_dir.display(), self.shared.world.unloaded_regions())
        };
        let world = format!("{} (seed {}), {world}", self.shared.world.kind().shown(), self.shared.world.seed() as i64);
        match self.local_addr() {
            Ok(addr) => info!("§aReady§r on §f{addr}§r - up to §f{}§r players, view distance §f{}", config.max_players, config.view_distance),
            Err(_) => info!("Ready"),
        }
        info!("§7World:§r {world}");
        tracing::debug!("{} registries loaded", self.shared.config_data.registry_count);
        if config.compression_threshold >= 0 {
            info!("Compression on above {} bytes", config.compression_threshold);
        }
        // "Done (...)" is printed in main.rs once the listener and remote ports answer.
        info!("§7Press Ctrl+C to stop and save");
        self.shared.plugins.start(&self.shared);
        let ticker = match tick::Ticker::start(self.shared.clone()) {
            Ok(ticker) => ticker,
            Err(err) => {
                tracing::error!(%err, "could not start the tick's thread");
                return;
            }
        };
        let autosave = match self.shared.config.autosave_seconds {
            0 => None,
            seconds => Some(tokio::spawn(autosave(self.shared.clone(), Duration::from_secs(seconds)))),
        };
        // The remote console and the query port, where they are asked for.
        let config = &self.shared.config;
        // Signed chat needs the account service's keys: they are asked for now, not when the
        // first player speaks.
        if config.signed_chat {
            crate::signed::service_keys();
        }
        let rcon = (config.rcon_port != 0).then(|| tokio::spawn(crate::remote::rcon(self.shared.clone(), config.rcon_port, config.rcon_password.clone())));
        let query = (config.query_port != 0).then(|| tokio::spawn(crate::remote::query(self.shared.clone(), config.query_port)));
        let manage = config.management_enabled.then(|| tokio::spawn(crate::manage::listen(self.shared.clone())));
        crate::manage::tell("server/started", || None);
        let _ = RUNNING.set(Arc::downgrade(&self.shared));
        tokio::pin!(shutdown);
        loop {
            tokio::select! {
                () = &mut shutdown => break,
                () = self.shared.stop_requested.notified() => break,
                () = self.shared.save_requested.notified() => {
                    info!("Saving the game...");
                    save_world(&self.shared, true).await;
                    crate::happen::later(crate::happen::Of::Saved, String::new);
                    info!("Saved the game");
                }
                line = async { match console.as_mut() { Some(lines) => lines.recv().await, None => std::future::pending().await } } => match line {
                    Some(line) => {
                        if let Some(line) = crate::java::heard::typed(&line) {
                            run_console_command(&self.shared, &line);
                        }
                    }
                    // The console was closed (the server runs without one): carry on without it.
                    None => console = None,
                },
                accepted = self.listener.accept() => match accepted {
                    Ok((stream, peer)) => {
                        tokio::spawn(connection::handle(stream, peer, self.shared.clone()));
                    }
                    // (Out of file handles, most likely: the others have a moment to finish.)
                    Err(err) => {
                        warn!(%err, "failed to accept connection");
                        tokio::time::sleep(Duration::from_millis(200)).await;
                    }
                },
            }
        }
        // What was built is written before anything else is waited for: Windows gives a program
        // whose window was closed five seconds, and plugins may take longer than that to stop.
        save_first(&self.shared).await;
        ticker.stop().await;
        for side in [rcon, query, manage].into_iter().flatten() {
            side.abort();
        }
        if let Some(autosave) = autosave {
            autosave.abort();
        }
        info!("Stopping the server");
        crate::manage::tell("server/stopping", || None);
        self.shared.plugins.on_server_stop(&self.shared);
        // Everyone is told why they are leaving.
        for name in self.shared.players.names() {
            self.shared.players.kick(&name, "Server closed");
        }
        info!("Saving players and worlds");
        save_world(&self.shared, true).await;
        self.shared.plugins.finish();
        info!("Shutting down...");
    }
}

/// Runs one line typed in the console, as an operator, and writes the answer there.
pub(crate) fn run_console_command(shared: &Shared, line: &str) {
    let command = line.trim().trim_start_matches('/');
    if command.is_empty() {
        return;
    }
    let ctx = crate::commands::Context {
        players: &shared.players,
        name: crate::commands::CONSOLE,
        world: &shared.world,
        position: shared.world.spawn(),
        stats: Some(&shared.stats),
        latency: None,
        server: Some(shared),
        op: true,
        source: None,
    };
    let answers = crate::commands::run(command, &ctx);
    crate::commands::told(shared, crate::commands::CONSOLE, command, &answers, shared.config.broadcast_console_to_ops);
    for answer in answers {
        match (answer.strip_prefix("# "), answer.strip_prefix("! ")) {
            (Some(heading), _) => info!("§6{heading}"),
            (_, Some(problem)) => info!("§c{problem}"),
            _ => info!("{answer}"),
        }
    }
}

/// Reads the console line by line on a thread of its own (reading it would
/// otherwise hold up the server), for [`Server::run_with_console`].
pub fn console_lines() -> tokio::sync::mpsc::UnboundedReceiver<String> {
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
    let _ = std::thread::Builder::new().name("console".to_owned()).spawn(move || {
        let mut line = String::new();
        loop {
            line.clear();
            match std::io::stdin().read_line(&mut line) {
                Ok(0) | Err(_) => break,
                Ok(_) => {
                    if tx.send(line.trim_end().to_owned()).is_err() {
                        break;
                    }
                }
            }
        }
    });
    rx
}

/// Whether the world is saved by itself now and then (`/save-off` stops that).
static SAVING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

/// Turns saving by itself on or off. Returns whether it was on.
pub fn set_saving(on: bool) -> bool {
    SAVING.swap(on, std::sync::atomic::Ordering::Relaxed)
}

/// Whether it is on.
pub fn saving() -> bool {
    SAVING.load(std::sync::atomic::Ordering::Relaxed)
}

/// Saves the world every `every`, when anything has changed.
async fn autosave(shared: Arc<Shared>, every: Duration) {
    let mut ticker = tokio::time::interval(every);
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    ticker.tick().await; // the first tick is immediate
    loop {
        ticker.tick().await;
        if saving() {
            save_world(&shared, false).await;
        }
    }
}

/// The server that is running, for what is to be saved should it crash.
static RUNNING: std::sync::OnceLock<std::sync::Weak<Shared>> = std::sync::OnceLock::new();

/// Saves the land and the players when the server is about to die of a bug. The thread that
/// found it may hold what the save needs, so it is given only so long: whether it was done.
pub fn last_save(shared: Arc<Shared>, within: Duration) -> bool {
    let (said, saved) = std::sync::mpsc::channel();
    let _ = std::thread::Builder::new().name(LAST_SAVE.to_owned()).spawn(move || {
        for dim in shared.dimensions() {
            if let Err(err) = dim.world.save() {
                error!(%err, "could not save the land of {}", dim.dimension_name());
            }
        }
        shared.players.save_all();
        let _ = said.send(());
    });
    saved.recv_timeout(within).is_ok()
}

const LAST_SAVE: &str = "last save";

/// Called as a panic ends the server, before it does: what can still be saved is.
pub fn save_after_panic() {
    static SAVING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    let Some(shared) = RUNNING.get().and_then(std::sync::Weak::upgrade) else { return };
    // The save itself failing ends it at once.
    if std::thread::current().name() == Some(LAST_SAVE) {
        return;
    }
    if SAVING.swap(true, std::sync::atomic::Ordering::SeqCst) {
        // Another thread's panic is being seen to: this one must not end the server meanwhile.
        std::thread::sleep(Duration::from_secs(20));
        return;
    }
    if last_save(shared, Duration::from_secs(10)) {
        info!("The land and the players were saved");
    } else {
        error!("The land could not be saved in time: what changed since the last save may be lost");
    }
}

/// Writes the land and the players as they are, at the start of stopping.
async fn save_first(shared: &Arc<Shared>) {
    let all = shared.clone();
    let _ = tokio::task::spawn_blocking(move || {
        for dim in all.dimensions() {
            // (Anything that fails is told of, and tried again, by the save that ends it.)
            let _ = dim.world.save();
        }
        all.players.save_all();
    })
    .await;
}

/// Saves a world: when it is to be saved whole, a few times over if a file cannot be written
/// (another program, such as a backup or a virus scanner, may have it open for a moment).
fn save_land(world: &crate::world::World, all: bool) -> std::io::Result<crate::world::SaveStats> {
    if !all {
        return world.save_now_and_then();
    }
    let mut saved = world.save();
    for _ in 0..4 {
        if saved.is_ok() {
            break;
        }
        std::thread::sleep(Duration::from_millis(250));
        saved = world.save();
    }
    saved
}

/// Writes changed chunks to disk without holding up the async threads: `all` of them, or those
/// that need it now.
pub async fn save_world(shared: &Arc<Shared>, all: bool) {
    // (Nothing is written as on its way to somewhere: what pistons are moving is put down first.)
    if all {
        crate::manage::tell("server/saving", || None);
        for dim in shared.dimensions() {
            crate::redstone::settle_moves(&dim);
            crate::farming::see_beds(&dim);
        }
    }
    for dim in shared.dimensions() {
        if let Err(err) = dim.portals.save() {
            error!(%err, "could not save the list of portals");
        }
    }
    for dim in shared.dimensions().into_iter().skip(1) {
        let world = dim.clone();
        match tokio::task::spawn_blocking(move || {
            crate::stats::background_thread();
            save_land(&world.world, all)
        })
        .await
        {
            Ok(Ok(stats)) if stats.chunks > 0 || stats.regions > 0 => {
                info!("The land of {} saved ({} chunks in {} regions)", dim.dimension_name().trim_start_matches("minecraft:"), stats.chunks, stats.regions);
            }
            Ok(Ok(_)) => {}
            Ok(Err(err)) => error!(%err, "could not save the land of {}; will try again", dim.dimension_name()),
            Err(err) => error!(%err, "the save task failed"),
        }
    }
    let players = shared.clone();
    let _ = tokio::task::spawn_blocking(move || players.players.save_all()).await;
    for dim in shared.dimensions() {
        dim.keep.save(&dim);
        dim.props.save();
    }
    shared.maps.save();
    shared.script.save();
    shared.scoreboard.save();
    shared.skies.save();
    shared.clocks.save(shared.world_ticks());
    shared.border.save_now(shared.world_ticks());
    for dim in shared.dimensions() {
        dim.raids.save();
    }
    shared.statistics.save();
    shared.advancements.save();
    // The creatures each dimension keeps, in its own folder.
    for dim in shared.dimensions() {
        let Some(folder) = dim.folder() else { continue };
        let others = dim.props.for_the_game().into_iter().chain(crate::things::for_the_game(&dim)).chain(dim.fight.for_the_game(&dim)).collect();
        if let Ok(Err(err)) = tokio::task::spawn_blocking(move || dim.fight.save_bodies(&dim, &folder).and_then(|()| dim.mobs.save(&folder)).and_then(|()| dim.mobs.save_for_the_game(&folder, others))).await {
            error!(%err, "could not save the creatures of structures");
        }
    }
    if !shared.config.world_dir.as_os_str().is_empty() && crate::stats::disk_free(&shared.config.world_dir).is_some_and(|left| left < 64 << 20) {
        tracing::warn!("Low disk space! Might not be able to save the world.");
        for name in shared.players.names().into_iter().filter(|n| crate::access::op_level(n) >= 3) {
            if let Some((id, _)) = shared.players.entity_of(&name) {
                shared.players.send_to(id, crate::players::frame(&titan_protocol::packets::play::LowDiskSpace));
            }
        }
    }
    let world = shared.clone();
    let mut wrote = false;
    match tokio::task::spawn_blocking(move || save_land(&world.world, all)).await {
        Ok(Ok(stats)) if stats.chunks > 0 || stats.regions > 0 => {
            info!("World saved ({} chunks in {} regions)", stats.chunks, stats.regions);
            wrote = true;
        }
        Ok(Ok(_)) => {}
        Ok(Err(err)) => error!(%err, "could not save the world; will try again"),
        Err(err) => error!(%err, "the save task failed"),
    }
    if all {
        crate::manage::tell("server/saved", || None);
    }
    // With nobody here, what was only kept until it was saved can go now, and with it what
    // the save itself brought into memory (it asks the generator what the land came with).
    if wrote && shared.players.is_empty() {
        let world = shared.clone();
        let _ = tokio::task::spawn_blocking(move || {
            for dim in world.dimensions() {
                dim.world.unload_far(&[], 0);
                dim.world.trim_caches();
            }
        })
        .await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::time::Duration;
    use titan_protocol::packets::handshake::{Handshake, Intent};
    use titan_protocol::packets::status::{PingRequest, PongResponse, StatusRequest, StatusResponse};
    use titan_protocol::packets::play::PlayDisconnect;
    use titan_protocol::{Encode, PROTOCOL_VERSION, Packet, read_packet, write_packet};
    use tokio::net::TcpStream;
    use tokio::sync::oneshot;

    /// A server on a random local port that keeps its world in memory.
    fn test_config() -> Config {
        Config {
            address: [127, 0, 0, 1].into(),
            port: 0,
            view_distance: 2,
            multiversion: true,
            world_dir: std::path::PathBuf::new(),
            autosave_seconds: 0,
            online_mode: false,
            world_type: "flat".to_owned(),
            // The players of these tests build and fly freely unless a test says otherwise.
            default_gamemode: "creative".to_owned(),
            plugins: false,
            // The players of these tests may use every command.
            public_commands: crate::commands::NAMES.iter().map(|c| (*c).to_owned()).collect(),
            // These tests are about players; creatures coming and going would only get in the way.
            spawn_monsters: false,
            spawn_animals: false,
            ..Config::default()
        }
    }

    async fn start() -> (SocketAddr, oneshot::Sender<()>) {
        start_with(PlayTiming::default()).await
    }

    async fn start_with(timing: PlayTiming) -> (SocketAddr, oneshot::Sender<()>) {
        let config = Config { motd: "test server".into(), ..test_config() };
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
        assert_eq!(r.read_u8().unwrap(), 0, "no options without compression or encryption");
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
        assert_eq!(registries, 34);
        assert_eq!(tags, 1);

        send(&mut s, &FinishConfigurationAck).await;
        join_world(&mut s, 49).await;
    }

    /// Reads the join burst: Login (play) first, then a batch of `chunks` chunks.
    /// Returns every packet of the burst other than the chunks themselves.
    #[tokio::test]
    async fn compression_is_negotiated_and_works_in_both_directions() {
        use titan_protocol::packets::configuration::{FinishConfiguration, KnownPacksRequest, KnownPacksResponse};
        use titan_protocol::packets::login::{LoginAcknowledged, LoginStart, LoginSuccess, SetCompression};
        use titan_protocol::{FrameReader, FrameWriter};
        use tokio::io::AsyncWriteExt;

        let config = Config { compression_threshold: 64, compress_local: true, ..test_config() };
        let server = Server::bind_with_timing(config, PlayTiming::default()).await.unwrap();
        let addr = server.local_addr().unwrap();
        let (_stop, rx) = oneshot::channel::<()>();
        tokio::spawn(server.run(async {
            let _ = rx.await;
        }));

        let stream = TcpStream::connect(addr).await.unwrap();
        let (read, write) = stream.into_split();
        let mut reader = FrameReader::new(read);
        let mut writer = FrameWriter::new(write);
        let mut plain = Vec::new();
        titan_protocol::encode_typed(
            &mut plain,
            &Handshake { protocol_version: PROTOCOL_VERSION, server_address: "localhost".into(), server_port: addr.port(), intent: Intent::Login },
        )
        .unwrap();
        titan_protocol::encode_typed(&mut plain, &LoginStart { name: "Zip".into(), uuid: uuid::Uuid::nil() }).unwrap();
        writer.write_all(&plain).await.unwrap();

        let set = reader.next_packet().await.unwrap();
        assert_eq!(set.id, SetCompression::ID);
        assert_eq!(set.body, vec![64]);
        // The threshold only takes effect once the login is acknowledged.
        let success = reader.next_packet().await.unwrap();
        assert_eq!(success.id, LoginSuccess::ID);
        assert_eq!(*success.body.last().unwrap(), 2, "the options ask for compression");

        let mut ack = Vec::new();
        titan_protocol::encode_typed(&mut ack, &LoginAcknowledged).unwrap();
        writer.write_all(&ack).await.unwrap();
        writer.flush().await.unwrap();
        reader.enable_compression(64);
        writer.enable(64);
        // The registry data is far above the threshold, so this inflates real data.
        let mut big = 0;
        loop {
            let packet = reader.next_packet().await.unwrap();
            if packet.id == KnownPacksRequest::ID {
                let packs = packet.decode::<KnownPacksRequest>().unwrap().packs;
                let mut reply = Vec::new();
                titan_protocol::encode_typed(&mut reply, &KnownPacksResponse { packs }).unwrap();
                writer.write_all(&reply).await.unwrap();
            }
            big += usize::from(packet.body.len() > 1000);
            if packet.id == FinishConfiguration::ID {
                break;
            }
        }
        assert!(big > 0, "large configuration packets arrived intact");
    }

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
                    // Chunks stream in groups, so a join may span several batches.
                    r.read_varint().unwrap();
                    started = false;
                    if seen >= chunks {
                        break;
                    }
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
        // On the grass of the flat world.
        body.write_f64(-60.0);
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
        login_and_join_with_settings(addr, name, None).await
    }

    /// Joins after sending client settings during configuration, as a real client does.
    async fn login_and_join_with_settings(
        addr: SocketAddr,
        name: &str,
        settings: Option<titan_protocol::packets::configuration::ClientInformation>,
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
        if let Some(settings) = settings {
            let mut body = Vec::new();
            titan_protocol::Encode::encode(&settings, &mut body);
            write_packet(&mut s, 0, &body).await.unwrap(); // Client Information (configuration)
        }
        loop {
            let raw = read_packet(&mut s).await.unwrap();
            if raw.id == KnownPacksRequest::ID {
                send(&mut s, &KnownPacksResponse { packs: raw.decode::<KnownPacksRequest>().unwrap().packs }).await;
                break;
            }
        }
        while read_packet(&mut s).await.unwrap().id != FinishConfiguration::ID {}
        send(&mut s, &FinishConfigurationAck).await;
        let burst = join_world(&mut s, 49).await;
        (s, burst)
    }

    #[tokio::test]
    async fn moving_to_a_new_chunk_streams_the_next_row() {
        use titan_protocol::packets::play::{ChunkBatchFinished, SetCenterChunk};

        let (addr, _shutdown) = start().await;
        let mut s = login_and_join(addr, "Walker").await;

        // One chunk east (walked, not jumped: too far at once is refused): the centre
        // moves and the 7 chunks now in sight arrive.
        for x in [6.0, 12.0, 17.0] {
            let (id, body) = move_packet(x, 0.5);
            write_packet(&mut s, id, &body).await.unwrap();
        }
        let raw = loop {
            let raw = read_packet(&mut s).await.unwrap();
            if raw.id == SetCenterChunk::ID {
                break raw;
            }
        };
        let mut r = titan_protocol::Reader::new(&raw.body);
        assert_eq!((r.read_varint().unwrap(), r.read_varint().unwrap()), (1, 0));
        let mut got = 0;
        while got < 7 {
            let raw = read_packet(&mut s).await.unwrap();
            if raw.id == ChunkBatchFinished::ID {
                got += titan_protocol::Reader::new(&raw.body).read_varint().unwrap();
            }
        }
        assert_eq!(got, 7);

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
            // Answered as a real client does, so a long wait is not taken for a dead connection.
            if raw.id == <titan_protocol::packets::play::KeepAlive as Packet>::ID {
                let id = titan_protocol::Reader::new(&raw.body).read_i64().unwrap();
                send(s, &titan_protocol::packets::play::KeepAliveResponse { id }).await;
            }
            assert_ne!(raw.id, PlayDisconnect::ID, "kicked: {}", String::from_utf8_lossy(&raw.body));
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

    /// Reads on until the server tells of a player's chat key.
    async fn next_key(s: &mut TcpStream) -> (uuid::Uuid, titan_protocol::packets::play::ChatSession) {
        loop {
            let body = next_with_id(s, <titan_protocol::packets::play::PlayerChatSessions as Packet>::ID).await;
            if let Some(key) = keys_in(&body).pop() {
                return key;
            }
        }
    }

    /// The chat keys in a Player Info Update, if that is what it holds.
    fn keys_in(body: &[u8]) -> Vec<(uuid::Uuid, titan_protocol::packets::play::ChatSession)> {
        let mut r = titan_protocol::Reader::new(body);
        if r.read_u8().unwrap() != 0b10 {
            return Vec::new();
        }
        (0..r.read_varint().unwrap())
            .map(|_| {
                let player = r.read_uuid().unwrap();
                assert!(r.read_bool().unwrap());
                let id = r.read_uuid().unwrap();
                let expires_millis = r.read_i64().unwrap();
                let long = r.read_varint().unwrap() as usize;
                let key = r.read_bytes(long).unwrap().to_vec();
                let long = r.read_varint().unwrap() as usize;
                let key_signature = r.read_bytes(long).unwrap().to_vec();
                (player, titan_protocol::packets::play::ChatSession { id, expires_millis, key, key_signature })
            })
            .collect()
    }

    #[tokio::test]
    async fn signed_chat_goes_on_as_the_games_signed_it() {
        use crate::signed::tests::Game;
        use titan_protocol::packets::play::{serverbound, PlayerChat, PlayerChatSessions};
        use titan_protocol::WriteExt;

        let server = Server::bind_with_timing(Config { signed_chat: true, ..test_config() }, PlayTiming::default()).await.unwrap();
        let addr = server.local_addr().unwrap();
        let (_shutdown, rx) = oneshot::channel::<()>();
        tokio::spawn(server.run(async {
            let _ = rx.await;
        }));
        let chat = <PlayerChat as Packet>::ID;
        let mut keys = std::collections::HashMap::new();
        let session = |game: &Game| {
            let mut out = Vec::new();
            out.write_uuid(game.session.id);
            out.write_i64(game.session.expires_millis);
            out.write_varint(game.session.key.len() as i32);
            out.write_bytes(&game.session.key);
            out.write_varint(game.session.key_signature.len() as i32);
            out.write_bytes(&game.session.key_signature);
            out
        };

        // Alice and Bob's games each say what key they sign with, and everyone is told.
        let mut alice = login_and_join(addr, "Alice").await;
        let mut bob = login_and_join(addr, "Bob").await;
        let mut a = Game::new(crate::login::offline_uuid("Alice"));
        let mut b = Game::new(crate::login::offline_uuid("Bob"));
        write_packet(&mut alice, serverbound::CHAT_SESSION_UPDATE, &session(&a)).await.unwrap();
        let (who, key) = next_key(&mut bob).await;
        assert_eq!((who, &key), (a.player, &a.session));
        keys.insert(who, key);
        next_key(&mut alice).await;
        write_packet(&mut bob, serverbound::CHAT_SESSION_UPDATE, &session(&b)).await.unwrap();
        let (who, key) = next_key(&mut alice).await;
        keys.insert(who, key);
        next_key(&mut bob).await;

        // What each says reaches both, signed, and holds by the game's own checks: the
        // first in full, and later ones naming those before by their place.
        write_packet(&mut alice, serverbound::CHAT, &a.say("hello")).await.unwrap();
        a.hear(&next_with_id(&mut alice, chat).await, &|u| keys.get(&u).cloned()).unwrap();
        b.hear(&next_with_id(&mut bob, chat).await, &|u| keys.get(&u).cloned()).unwrap();
        write_packet(&mut bob, serverbound::CHAT, &b.say("hi Alice")).await.unwrap();
        a.hear(&next_with_id(&mut alice, chat).await, &|u| keys.get(&u).cloned()).unwrap();
        b.hear(&next_with_id(&mut bob, chat).await, &|u| keys.get(&u).cloned()).unwrap();
        write_packet(&mut alice, serverbound::CHAT, &a.say("a third")).await.unwrap();
        let third = next_with_id(&mut alice, chat).await;
        assert!(third.len() < 256 + 120, "the two before are named by place, not sent again: {} bytes", third.len());
        a.hear(&third, &|u| keys.get(&u).cloned()).unwrap();
        b.hear(&next_with_id(&mut bob, chat).await, &|u| keys.get(&u).cloned()).unwrap();

        // Carol joins later and is told both keys as she does. Her game has no key: what
        // she says goes out plainly, and what the others sign reaches her and holds.
        let (mut carol, burst) = login_and_join_with_burst(addr, "Carol").await;
        let told: Vec<_> = burst.iter().filter(|p| p.id == <PlayerChatSessions as Packet>::ID).flat_map(|p| keys_in(&p.body)).collect();
        assert_eq!(told.len(), 2, "both keys in the join burst");
        let mut c = Game::new(crate::login::offline_uuid("Carol"));
        write_packet(&mut carol, serverbound::CHAT, &c.say_unsigned("no key here")).await.unwrap();
        for s in [&mut alice, &mut bob, &mut carol] {
            wait_for_chat(s, "<Carol> no key here").await;
        }
        // A crowd, each saying a few lines in turn (nobody may flood): long enough for the
        // window of twenty to roll over in every game.
        let mut crowd = Vec::new();
        for n in 0..6 {
            let name = format!("Extra{n}");
            let mut stream = login_and_join(addr, &name).await;
            let game = Game::new(crate::login::offline_uuid(&name));
            write_packet(&mut stream, serverbound::CHAT_SESSION_UPDATE, &session(&game)).await.unwrap();
            let (who, key) = next_key(&mut alice).await;
            keys.insert(who, key);
            crowd.push((stream, game));
        }
        for round in 0..5 {
            for n in 0..crowd.len() {
                let said = crowd[n].1.say(&format!("line {round} of {n}"));
                write_packet(&mut crowd[n].0, serverbound::CHAT, &said).await.unwrap();
                a.hear(&next_with_id(&mut alice, chat).await, &|u| keys.get(&u).cloned()).unwrap();
                b.hear(&next_with_id(&mut bob, chat).await, &|u| keys.get(&u).cloned()).unwrap();
                c.hear(&next_with_id(&mut carol, chat).await, &|u| keys.get(&u).cloned()).unwrap();
                for (stream, game) in &mut crowd {
                    game.hear(&next_with_id(stream, chat).await, &|u| keys.get(&u).cloned()).unwrap();
                }
            }
        }
        assert_eq!(c.read.len(), 30);
        assert_eq!(a.read.len(), 33);
        assert_eq!(a.read[32], (crowd[5].1.player, "line 4 of 5".to_owned()));
        // Carol's game, which has only listened, says how far it has read, then speaks.
        let mut ack = Vec::new();
        ack.write_varint(c.ack());
        write_packet(&mut carol, serverbound::CHAT_ACK, &ack).await.unwrap();
        write_packet(&mut carol, serverbound::CHAT, &c.say_unsigned("still here")).await.unwrap();
        wait_for_chat(&mut carol, "<Carol> still here").await;

        // Other words under Alice's signature are not passed on, and she is told. Her chain
        // is broken from then on.
        write_packet(&mut alice, serverbound::CHAT, &a.forge("what I signed", "what was sent")).await.unwrap();
        wait_for_chat(&mut alice, "invalid signature").await;
        write_packet(&mut alice, serverbound::CHAT, &a.say("after")).await.unwrap();
        wait_for_chat(&mut alice, "broken chain").await;
        // Bob is still heard by everyone, Alice too.
        write_packet(&mut bob, serverbound::CHAT, &b.say("only me now")).await.unwrap();
        a.hear(&next_with_id(&mut alice, chat).await, &|u| keys.get(&u).cloned()).unwrap();
        c.hear(&next_with_id(&mut carol, chat).await, &|u| keys.get(&u).cloned()).unwrap();
        assert_eq!(c.read.last().unwrap().1, "only me now");

        // A whisper and a /say come signed too: the whisper to the two of them only.
        write_packet(&mut bob, serverbound::CHAT_COMMAND_SIGNED, &b.command("msg Carol psst")).await.unwrap();
        b.hear(&next_with_id(&mut bob, chat).await, &|u| keys.get(&u).cloned()).unwrap();
        c.hear(&next_with_id(&mut carol, chat).await, &|u| keys.get(&u).cloned()).unwrap();
        assert_eq!(c.read.last().unwrap().1, "psst");
        write_packet(&mut bob, serverbound::CHAT_COMMAND_SIGNED, &b.command("say to all of you")).await.unwrap();
        a.hear(&next_with_id(&mut alice, chat).await, &|u| keys.get(&u).cloned()).unwrap();
        b.hear(&next_with_id(&mut bob, chat).await, &|u| keys.get(&u).cloned()).unwrap();
        c.hear(&next_with_id(&mut carol, chat).await, &|u| keys.get(&u).cloned()).unwrap();
        assert_eq!(a.read.last().unwrap(), &(b.player, "to all of you".to_owned()), "Alice was not sent the whisper");
        assert_eq!(c.read.last().unwrap().1, "to all of you");

        // A game that says it has seen a message it was never sent is taken off.
        let mut lie = Vec::new();
        lie.write_string("x");
        lie.write_i64(0);
        lie.write_i64(0);
        lie.write_bool(false);
        lie.write_varint(0);
        lie.write_bytes(&[0, 0, 0b1000]);
        lie.write_u8(0);
        let mut dave = login_and_join(addr, "Dave").await;
        write_packet(&mut dave, serverbound::CHAT, &lie).await.unwrap();
        let kicked = tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                match read_packet(&mut dave).await {
                    Ok(p) if p.id == PlayDisconnect::ID => return String::from_utf8_lossy(&p.body).into_owned(),
                    Ok(_) => {}
                    Err(_) => return String::new(),
                }
            }
        })
        .await
        .unwrap();
        assert!(kicked.contains("validation failure"), "{kicked}");
    }

    #[tokio::test]
    async fn players_see_each_other_and_chat() {
        use titan_protocol::packets::play::{PlayerInfoRemove, PlayerInfoUpdate};

        let (addr, _shutdown) = start().await;
        // Alice is announced to herself, either inside the chunk stream or just after it.
        let (mut alice, first) = login_and_join_with_burst(addr, "Alice").await;
        if !first.iter().any(|p| p.id == PlayerInfoUpdate::ID) {
            next_with_id(&mut alice, PlayerInfoUpdate::ID).await;
        }
        if !first.iter().any(|p| String::from_utf8_lossy(&p.body).contains("Alice joined the game")) {
            wait_for_chat(&mut alice, "Alice joined the game").await;
        }

        // Bob joins: Alice gets his list entry and the message...
        let (mut bob, burst) = login_and_join_with_burst(addr, "Bob").await;
        let info = next_with_id(&mut alice, PlayerInfoUpdate::ID).await;
        assert!(String::from_utf8_lossy(&info).contains("Bob"));
        wait_for_chat(&mut alice, "Bob joined the game").await;
        // ...and Bob's join burst already lists Alice.
        let listed = burst.iter().find(|p| p.id == PlayerInfoUpdate::ID).expect("tab list in burst");
        assert!(String::from_utf8_lossy(&listed.body).contains("Alice"));
        if !burst.iter().any(|p| String::from_utf8_lossy(&p.body).contains("Bob joined the game")) {
            wait_for_chat(&mut bob, "Bob joined the game").await;
        }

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

    /// Reads packets until one has an ID in `ids`, returning that ID and body.
    async fn next_of(s: &mut TcpStream, ids: &[i32]) -> (i32, Vec<u8>) {
        loop {
            let raw = tokio::time::timeout(Duration::from_secs(5), read_packet(s))
                .await
                .expect("timed out waiting for a packet")
                .unwrap();
            if ids.contains(&raw.id) {
                return (raw.id, raw.body);
            }
        }
    }

    /// Decodes a Block Update body into `(position, state)`.
    fn block_update(body: &[u8]) -> ((i32, i32, i32), i32) {
        let mut r = titan_protocol::Reader::new(body);
        let pos = titan_protocol::packets::play::unpack_position(r.read_i64().unwrap());
        (pos, r.read_varint().unwrap())
    }

    async fn pick_item(s: &mut TcpStream, slot: i16, item: i32) {
        use titan_protocol::WriteExt;
        use titan_protocol::packets::play::serverbound::SET_CREATIVE_MODE_SLOT;
        let mut body = Vec::new();
        body.write_i16(slot);
        body.write_varint(1); // count
        body.write_varint(item);
        body.write_varint(0); // components added
        body.write_varint(0); // components removed
        write_packet(s, SET_CREATIVE_MODE_SLOT, &body).await.unwrap();
    }

    async fn select_slot(s: &mut TcpStream, slot: i16) {
        use titan_protocol::WriteExt;
        let mut body = Vec::new();
        body.write_i16(slot);
        write_packet(s, titan_protocol::packets::play::serverbound::SET_CARRIED_ITEM, &body)
            .await
            .unwrap();
    }

    async fn sneak(s: &mut TcpStream, on: bool) {
        write_packet(s, titan_protocol::packets::play::serverbound::PLAYER_INPUT, &[if on { 0x20 } else { 0 }]).await.unwrap();
    }

    async fn right_click(s: &mut TcpStream, pos: (i32, i32, i32), face: i32, sequence: i32) {
        use titan_protocol::WriteExt;
        use titan_protocol::packets::play::{pack_position, serverbound::USE_ITEM_ON};
        let mut body = Vec::new();
        body.write_varint(0); // main hand
        body.write_i64(pack_position(pos.0, pos.1, pos.2));
        body.write_varint(face);
        for c in [0.5f32, 1.0, 0.5] {
            body.write_f32(c);
        }
        body.write_bool(false);
        body.write_bool(false);
        body.write_varint(sequence);
        write_packet(s, USE_ITEM_ON, &body).await.unwrap();
    }

    async fn dig(s: &mut TcpStream, action: i32, pos: (i32, i32, i32), sequence: i32) {
        use titan_protocol::WriteExt;
        use titan_protocol::packets::play::{pack_position, serverbound::PLAYER_ACTION};
        let mut body = Vec::new();
        body.write_varint(action);
        body.write_i64(pack_position(pos.0, pos.1, pos.2));
        body.write_u8(1); // face: up
        body.write_varint(sequence);
        write_packet(s, PLAYER_ACTION, &body).await.unwrap();
    }

    /// A container click as the client writes it: the slots it changed (with a
    /// plain item and count, or nothing) and what the cursor holds afterwards.
    async fn click(s: &mut TcpStream, window: i32, slot: i16, changed: &[(i16, Option<(i32, i32)>)], carried: Option<(i32, i32)>) {
        use titan_protocol::WriteExt;
        fn hashed(body: &mut Vec<u8>, stack: Option<(i32, i32)>) {
            body.write_bool(stack.is_some());
            if let Some((item, count)) = stack {
                body.write_varint(item);
                body.write_varint(count);
                body.write_varint(0);
                body.write_varint(0);
            }
        }
        let mut body = Vec::new();
        body.write_varint(window);
        body.write_varint(0);
        body.write_i16(slot);
        body.write_u8(0);
        body.write_varint(0);
        body.write_varint(changed.len() as i32);
        for (index, stack) in changed {
            body.write_i16(*index);
            hashed(&mut body, *stack);
        }
        hashed(&mut body, carried);
        write_packet(s, titan_protocol::packets::play::serverbound::CONTAINER_CLICK, &body).await.unwrap();
    }

    /// The stacks of a Set Container Content body, as `(item, count)` or `None`.
    fn window_contents(body: &[u8]) -> (i32, Vec<Option<(i32, i32)>>) {
        let mut r = titan_protocol::Reader::new(body);
        let window = r.read_varint().unwrap();
        r.read_varint().unwrap();
        let n = r.read_varint().unwrap();
        let stacks = (0..n)
            .map(|_| {
                let count = r.read_varint().unwrap();
                (count > 0).then(|| {
                    let item = r.read_varint().unwrap();
                    assert_eq!((r.read_varint().unwrap(), r.read_varint().unwrap()), (0, 0), "plain stacks only");
                    (item, count)
                })
            })
            .collect();
        (window, stacks)
    }

    #[tokio::test]
    async fn a_chest_is_placed_opened_filled_and_remembers_what_was_put_in() {
        use titan_protocol::packets::play::{ContainerSetContent, OpenScreen};
        let (addr, _shutdown) = start().await;
        let mut s = login_and_join(addr, "Alice").await;
        let chest = crate::drops::item_named("chest").unwrap();
        // A chest in the first hotbar slot, stone in the second; the chest goes on the grass.
        pick_item(&mut s, 36, chest).await;
        pick_item(&mut s, 37, 1).await;
        select_slot(&mut s, 0).await;
        right_click(&mut s, (3, -61, 0), 1, 1).await;
        // Holding stone and right-clicking the chest opens it instead of placing.
        select_slot(&mut s, 1).await;
        right_click(&mut s, (3, -60, 0), 1, 2).await;
        let (_, body) = next_of(&mut s, &[OpenScreen::ID]).await;
        let mut r = titan_protocol::Reader::new(&body);
        let (window, menu) = (r.read_varint().unwrap(), r.read_varint().unwrap());
        assert_eq!(menu, 2, "a three-row chest");
        let (_, body) = next_of(&mut s, &[ContainerSetContent::ID]).await;
        let (shown, stacks) = window_contents(&body);
        assert_eq!((shown, stacks.len()), (window, 27 + 36));
        assert_eq!(stacks[55], Some((1, 1)), "the stone shows in the second hotbar slot");
        // Pick the stone up, then put it in the chest's fourth slot, and close.
        click(&mut s, window, 55, &[(55, None)], Some((1, 1))).await;
        click(&mut s, window, 3, &[(3, Some((1, 1)))], None).await;
        write_packet(&mut s, titan_protocol::packets::play::serverbound::CONTAINER_CLOSE, &[window as u8]).await.unwrap();
        // Opening it again shows the stone where it was left, and no longer in the hotbar.
        right_click(&mut s, (3, -60, 0), 1, 3).await;
        let (_, body) = next_of(&mut s, &[ContainerSetContent::ID]).await;
        let (_, stacks) = window_contents(&body);
        assert_eq!(stacks[3], Some((1, 1)));
        assert_eq!(stacks[55], None);
        assert_eq!(stacks.iter().flatten().count(), 2, "the stone and the chest item, nothing copied");
    }

    /// Every block with a window opens the right one, with the right number of slots.
    #[tokio::test]
    async fn every_block_with_a_window_opens_it() {
        use titan_protocol::packets::play::{ContainerSetContent, OpenScreen};
        let (addr, _shutdown) = start().await;
        let mut s = login_and_join(addr, "Alice").await;
        let blocks = [
            ("barrel", 2, 27), ("shulker_box", 21, 27), ("dispenser", 6, 9), ("dropper", 6, 9), ("hopper", 17, 5), ("brewing_stand", 12, 5),
            ("ender_chest", 2, 27), ("trapped_chest", 2, 27), ("blast_furnace", 11, 3), ("smoker", 23, 3), ("anvil", 9, 3), ("grindstone", 16, 3),
            ("stonecutter", 25, 2), ("loom", 19, 4), ("cartography_table", 24, 3), ("smithing_table", 22, 4), ("enchanting_table", 14, 2), ("crafter", 7, 9),
        ];
        pick_item(&mut s, 37, 1).await;
        let mut sequence = 0;
        for (i, (name, menu, slots)) in blocks.into_iter().enumerate() {
            let at = (2 + (i as i32 % 3), -61, i as i32 / 3 - 3);
            pick_item(&mut s, 36, crate::drops::item_named(name).unwrap_or_else(|| panic!("no item {name}"))).await;
            select_slot(&mut s, 0).await;
            sequence += 1;
            right_click(&mut s, at, 1, sequence).await;
            select_slot(&mut s, 1).await;
            sequence += 1;
            right_click(&mut s, (at.0, at.1 + 1, at.2), 1, sequence).await;
            let (_, body) = tokio::time::timeout(Duration::from_secs(5), next_of(&mut s, &[OpenScreen::ID])).await.unwrap_or_else(|_| panic!("{name} did not open"));
            let mut r = titan_protocol::Reader::new(&body);
            let (window, got) = (r.read_varint().unwrap(), r.read_varint().unwrap());
            assert_eq!(got, menu, "the window of {name}");
            let (_, body) = next_of(&mut s, &[ContainerSetContent::ID]).await;
            let (shown, stacks) = window_contents(&body);
            assert_eq!((shown, stacks.len()), (window, slots + 36), "the slots of {name}");
            write_packet(&mut s, titan_protocol::packets::play::serverbound::CONTAINER_CLOSE, &[window as u8]).await.unwrap();
        }
    }

    /// A stonecutter cuts: stone in, an option chosen, slabs out, one stone used.
    #[tokio::test]
    async fn a_stonecutter_cuts_what_is_chosen() {
        use titan_protocol::WriteExt;
        use titan_protocol::packets::play::{ContainerSetContent, ContainerSetSlot, OpenScreen, serverbound};
        let (addr, _shutdown) = start().await;
        let mut s = login_and_join(addr, "Alice").await;
        let (stone, slab) = (1, crate::drops::item_named("stone_slab").unwrap());
        pick_item(&mut s, 36, crate::drops::item_named("stonecutter").unwrap()).await;
        pick_item(&mut s, 37, stone).await;
        select_slot(&mut s, 0).await;
        right_click(&mut s, (3, -61, 0), 1, 1).await;
        select_slot(&mut s, 1).await;
        right_click(&mut s, (3, -60, 0), 1, 2).await;
        let (_, body) = next_of(&mut s, &[OpenScreen::ID]).await;
        let window = titan_protocol::Reader::new(&body).read_varint().unwrap();
        next_of(&mut s, &[ContainerSetContent::ID]).await;
        // The stone is in the second hotbar slot: 2 station slots, 27 of the bag, then the hotbar.
        click(&mut s, window, 30, &[(30, None)], Some((stone, 1))).await;
        next_of(&mut s, &[ContainerSetSlot::ID]).await;
        click(&mut s, window, 0, &[(0, Some((stone, 1)))], None).await;
        next_of(&mut s, &[ContainerSetSlot::ID]).await;
        // Choose slabs.
        let pick = crate::station::cuts(stone).iter().position(|r| r.made.item == Some(slab)).unwrap() as i32;
        let mut body = Vec::new();
        body.write_varint(window);
        body.write_varint(pick);
        write_packet(&mut s, serverbound::CONTAINER_BUTTON_CLICK, &body).await.unwrap();
        let (_, body) = next_of(&mut s, &[ContainerSetSlot::ID]).await;
        let mut r = titan_protocol::Reader::new(&body);
        assert_eq!((r.read_varint().unwrap(), r.read_varint().unwrap(), r.read_i16().unwrap()), (window, 0, 1), "the result slot");
        assert_eq!((r.read_varint().unwrap(), r.read_varint().unwrap()), (2, slab), "two slabs from one stone");
        // Take them: the stone is used up and the result empties.
        click(&mut s, window, 1, &[(0, None), (1, None)], Some((slab, 2))).await;
        let (_, body) = next_of(&mut s, &[ContainerSetSlot::ID]).await;
        assert_eq!(body.last(), Some(&0), "nothing left to cut");
    }

    /// A block changing far away is not sent to a player who cannot see it.
    #[tokio::test]
    async fn block_changes_out_of_sight_are_not_sent() {
        use titan_protocol::packets::play::BlockUpdate;
        let server = Server::bind_with_timing(test_config(), PlayTiming::default()).await.unwrap();
        let shared = server.shared.clone();
        let addr = server.local_addr().unwrap();
        let (_stop, rx) = oneshot::channel::<()>();
        tokio::spawn(server.run(async {
            let _ = rx.await;
        }));
        let mut s = login_and_join(addr, "Alice").await;
        // One far beyond the view distance (2 chunks in tests), then one close by.
        shared.edit_block((2000, -50, 2000), 1).unwrap();
        shared.edit_block((5, -50, 5), 1).unwrap();
        let body = next_with_id(&mut s, BlockUpdate::ID).await;
        let mut near = Vec::new();
        titan_protocol::Encode::encode(&BlockUpdate { pos: (5, -50, 5), state: 1 }, &mut near);
        assert_eq!(body, near, "the first block change heard of is the near one");
    }

    /// A hopper takes items from the chest above it and passes them to the chest below.
    #[tokio::test]
    async fn a_hopper_moves_items_from_the_chest_above_to_the_one_below() {
        let server = Server::bind_with_timing(test_config(), PlayTiming::default()).await.unwrap();
        let shared = server.shared.clone();
        let addr = server.local_addr().unwrap();
        let (_stop, rx) = oneshot::channel::<()>();
        tokio::spawn(server.run(async {
            let _ = rx.await;
        }));
        let _s = login_and_join(addr, "Alice").await;
        let blocks = shared.world.blocks();
        let state = |name: &str| blocks.state_for_item(crate::drops::item_named(name).unwrap()).unwrap();
        let entities = shared.world.entities();
        let (top, middle, bottom) = ((6, -55, 6), (6, -56, 6), (6, -57, 6));
        shared.edit_block(bottom, state("chest")).unwrap();
        shared.edit_block(middle, state("hopper")).unwrap();
        shared.edit_block(top, state("chest")).unwrap();
        entities.create_chest(bottom);
        entities.create_box(middle, 5);
        entities.create_chest(top);
        let mut items = entities.chest(top).unwrap();
        items[0] = crate::drops::stack_of(1, 3);
        entities.set_chest(top, items);
        let count = |pos| entities.chest(pos).unwrap().iter().filter_map(|s| crate::menu::Stack::from_raw(s).count.checked_add(0)).sum::<i32>();
        for _ in 0..100 {
            if count(bottom) == 3 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert_eq!((count(top), count(middle), count(bottom)), (0, 0, 3), "all three stones went down through the hopper");
    }

    /// Leaves wither once their log is gone; leaves near another log stay.
    #[tokio::test]
    async fn leaves_wither_when_their_log_is_gone() {
        let server = Server::bind_with_timing(test_config(), PlayTiming::default()).await.unwrap();
        let shared = server.shared.clone();
        let addr = server.local_addr().unwrap();
        let (_stop, rx) = oneshot::channel::<()>();
        tokio::spawn(server.run(async {
            let _ = rx.await;
        }));
        let _s = login_and_join(addr, "Alice").await;
        let blocks = shared.world.blocks();
        let state = |name: &str| blocks.state_for_item(crate::drops::item_named(name).unwrap()).unwrap();
        let (log, leaf) = (state("oak_log"), state("oak_leaves"));
        // Two small trees ten blocks apart: a log with leaves on top and beside it.
        for x in [10, 20] {
            shared.edit_block((x, -60, 10), log).unwrap();
            for at in [(x, -59, 10), (x + 1, -60, 10), (x + 1, -59, 10)] {
                shared.edit_block(at, leaf).unwrap();
            }
        }
        shared.edit_block((10, -60, 10), 0).unwrap();
        let leaves_at = |x: i32| [(x, -59, 10), (x + 1, -60, 10), (x + 1, -59, 10)].iter().filter(|p| shared.world.block_at(p.0, p.1, p.2).is_some_and(|s| blocks.name_of(s) == "oak_leaves")).count();
        for _ in 0..300 {
            if leaves_at(10) == 0 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert_eq!((leaves_at(10), leaves_at(20)), (0, 3), "the felled tree's leaves went, the other tree kept its own");
    }

    /// Lit TNT goes off after its fuse: the ground around it is gone, and TNT caught in the blast goes off too.
    #[tokio::test]
    async fn tnt_blows_a_hole_and_sets_off_its_neighbour() {
        let server = Server::bind_with_timing(test_config(), PlayTiming::default()).await.unwrap();
        let shared = server.shared.clone();
        let addr = server.local_addr().unwrap();
        let (_stop, rx) = oneshot::channel::<()>();
        tokio::spawn(server.run(async {
            let _ = rx.await;
        }));
        let _s = login_and_join(addr, "Alice").await;
        let blocks = shared.world.blocks();
        let tnt = blocks.state_for_item(crate::drops::item_named("tnt").unwrap()).unwrap();
        // One lit on the grass, another unlit two blocks along.
        shared.edit_block((30, -60, 30), tnt).unwrap();
        shared.edit_block((32, -60, 30), tnt).unwrap();
        assert!(crate::explosion::ignite(&shared, "flint_and_steel", (30, -60, 30)));
        let air = |pos: (i32, i32, i32)| shared.world.block_at(pos.0, pos.1, pos.2).is_some_and(|s| blocks.is_air(s));
        assert!(air((30, -60, 30)), "the lit block is gone at once");
        for _ in 0..200 {
            if air((30, -61, 30)) && air((32, -60, 30)) && shared.primed.is_empty() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert!(air((30, -61, 30)), "the grass under it was blown away");
        assert!(air((32, -60, 30)), "the second TNT was set off");
        assert!(shared.primed.is_empty(), "and has gone off too");
    }

    /// A hoe tills grass, seeds go in, bone meal makes them grow, and ripe wheat gives wheat.
    #[tokio::test]
    async fn a_field_is_tilled_planted_and_fed() {
        let server = Server::bind_with_timing(test_config(), PlayTiming::default()).await.unwrap();
        let shared = server.shared.clone();
        let addr = server.local_addr().unwrap();
        let (_stop, rx) = oneshot::channel::<()>();
        tokio::spawn(server.run(async {
            let _ = rx.await;
        }));
        let mut s = login_and_join(addr, "Alice").await;
        let blocks = shared.world.blocks();
        let at = |pos: (i32, i32, i32)| shared.world.block_at(pos.0, pos.1, pos.2).unwrap();
        let item = |name: &str| crate::drops::item_named(name).unwrap();
        pick_item(&mut s, 36, item("iron_hoe")).await;
        pick_item(&mut s, 37, item("wheat_seeds")).await;
        pick_item(&mut s, 38, item("bone_meal")).await;
        let settle = || tokio::time::sleep(Duration::from_millis(150));
        select_slot(&mut s, 0).await;
        right_click(&mut s, (3, -61, 3), 1, 1).await;
        settle().await;
        assert_eq!(blocks.name_of(at((3, -61, 3))), "farmland");
        select_slot(&mut s, 1).await;
        right_click(&mut s, (3, -61, 3), 1, 2).await;
        settle().await;
        assert_eq!((blocks.name_of(at((3, -60, 3))), blocks.property(at((3, -60, 3)), "age")), ("wheat", Some("0")));
        select_slot(&mut s, 2).await;
        for sequence in 3..12 {
            right_click(&mut s, (3, -60, 3), 1, sequence).await;
        }
        settle().await;
        let ripe = at((3, -60, 3));
        assert_eq!(blocks.property(ripe, "age"), Some("7"), "bone meal brought it all the way");
        // Ripe wheat gives wheat (and seeds); young wheat would give only a seed.
        let loot = crate::script::loot::block(&shared, (3, -60, 3), ripe, None, None, None);
        assert!(loot.iter().any(|s| crate::container::item_of(s) == Some(item("wheat"))), "{loot:?}");
        // Grass on grass and wheat on farmland go when the ground under them is broken.
        let grass = blocks.parse_state("short_grass").unwrap();
        shared.edit_block((2, -60, 1), grass).unwrap();
        dig(&mut s, 0, (2, -61, 1), 20).await;
        dig(&mut s, 0, (3, -61, 3), 21).await;
        settle().await;
        assert!(blocks.is_air(at((2, -61, 1))), "ground broken: {}", blocks.name_of(at((2, -61, 1))));
        assert!(blocks.is_air(at((2, -60, 1))), "the grass went with its ground: {}", blocks.name_of(at((2, -60, 1))));
        assert!(blocks.is_air(at((3, -60, 3))), "the wheat went with its farmland: {}", blocks.name_of(at((3, -60, 3))));
    }

    /// Books, shelves, candles, wax, signs and lodestones are used as in the game, from
    /// either hand, and sneaking with something in hand uses that instead of the block.
    #[tokio::test]
    async fn blocks_take_what_is_used_on_them() {
        let server = Server::bind_with_timing(test_config(), PlayTiming::default()).await.unwrap();
        let shared = server.shared.clone();
        let addr = server.local_addr().unwrap();
        let (_stop, rx) = oneshot::channel::<()>();
        tokio::spawn(server.run(async {
            let _ = rx.await;
        }));
        let mut s = login_and_join(addr, "Alice").await;
        let blocks = shared.world.blocks();
        let at = |pos: (i32, i32, i32)| shared.world.block_at(pos.0, pos.1, pos.2).unwrap();
        let has = |pos, key: &str| blocks.property(at(pos), key).unwrap_or("").to_owned();
        let settle = || tokio::time::sleep(Duration::from_millis(150));
        let put = |pos, what: &str| {
            let state = blocks.parse_state(what).unwrap();
            shared.edit_block(pos, state).unwrap();
            crate::building::furnish(&shared, pos, state);
        };
        let mut sequence = 0;
        // Puts a thing in the hand and clicks a block with it.
        macro_rules! used {
            ($item:expr, $pos:expr, $face:expr) => {{
                pick_item(&mut s, 36, crate::drops::item_named($item).unwrap()).await;
                select_slot(&mut s, 0).await;
                sequence += 1;
                right_click(&mut s, $pos, $face, sequence).await;
                settle().await;
            }};
        }
        put((2, -60, 0), "lectern[facing=north]");
        used!("writable_book", (2, -60, 0), 2);
        assert_eq!(has((2, -60, 0), "has_book"), "true");
        put((3, -60, 0), "chiseled_bookshelf[facing=north]");
        used!("book", (3, -60, 0), 2);
        assert!((0..6).any(|i| has((3, -60, 0), &format!("slot_{i}_occupied")) == "true"));
        put((2, -60, 2), "cake");
        used!("red_candle", (2, -60, 2), 1);
        assert_eq!(blocks.name_of(at((2, -60, 2))), "red_candle_cake");
        put((0, -60, 3), "copper_block");
        used!("honeycomb", (0, -60, 3), 1);
        assert_eq!(blocks.name_of(at((0, -60, 3))), "waxed_copper_block");
        put((3, -60, 2), "flower_pot");
        used!("poppy", (3, -60, 2), 1);
        assert_eq!(blocks.name_of(at((3, -60, 2))), "potted_poppy");
        // Out again in adventure mode, once: the second click finds it empty.
        let poppies = || (9..46).filter_map(|key| shared.players.slot_of(shared.players.uuid_of("Alice").unwrap().0, key)).map(|s| crate::menu::Stack::from_raw(&s)).filter(|s| crate::drops::item_name(s.item) == Some("poppy")).map(|s| s.count).sum::<i32>();
        shared.players.set_game_mode("Alice", 2);
        select_slot(&mut s, 5).await;
        let had = poppies();
        for _ in 0..2 {
            sequence += 1;
            right_click(&mut s, (3, -60, 2), 1, sequence).await;
            settle().await;
            assert_eq!((blocks.name_of(at((3, -60, 2))), poppies()), ("flower_pot", had + 1));
        }
        shared.players.set_game_mode("Alice", 1);
        put((-2, -60, 0), "lodestone");
        used!("compass", (-2, -60, 0), 1);
        // (In creative the plain compass stays, and the other goes beside it.)
        let (uuid, _) = shared.players.uuid_of("Alice").unwrap();
        let follows = |raw: Vec<u8>| crate::components::to_nbt(&crate::menu::Stack::from_raw(&raw).data).iter().any(|(k, _)| k.ends_with("lodestone_tracker"));
        assert!((9..45).any(|key| shared.players.slot_of(uuid, key).is_some_and(follows)));
        // A chest opens, but not to somebody sneaking with a block in hand: that is put down.
        put((-2, -60, 2), "chest[facing=north]");
        sneak(&mut s, true).await;
        used!("stone", (-2, -60, 2), 1);
        assert_eq!(blocks.name_of(at((-2, -59, 2))), "stone");
        sneak(&mut s, false).await;
    }

    /// A sapling gets ready, then becomes a tree: a trunk with leaves round its top.
    #[tokio::test]
    async fn a_sapling_grows_into_a_tree() {
        let server = Server::bind_with_timing(test_config(), PlayTiming::default()).await.unwrap();
        let shared = server.shared.clone();
        let addr = server.local_addr().unwrap();
        let (_stop, rx) = oneshot::channel::<()>();
        tokio::spawn(server.run(async {
            let _ = rx.await;
        }));
        let _s = login_and_join(addr, "Alice").await;
        let blocks = shared.world.blocks();
        let name = |pos: (i32, i32, i32)| blocks.name_of(shared.world.block_at(pos.0, pos.1, pos.2).unwrap()).to_owned();
        for (i, kind) in ["oak", "spruce"].into_iter().enumerate() {
            let at = (40 + 12 * i as i32, -60, 40);
            shared.edit_block(at, blocks.state_of(&format!("{kind}_sapling")).unwrap()).unwrap();
            assert!(crate::nature::advance_sapling(&shared, at), "first it gets ready");
            assert_eq!(name(at), format!("{kind}_sapling"));
            assert!(crate::nature::advance_sapling(&shared, at), "then it grows");
            let trunk = (0..12).take_while(|dy| name((at.0, at.1 + dy, at.2)) == format!("{kind}_log")).count();
            assert!((4..=8).contains(&trunk), "{kind} trunk of {trunk}");
            let leaves = (-3..=3).flat_map(|dx| (-3..=3).flat_map(move |dz| (0..12).map(move |dy| (dx, dy, dz)))).filter(|(dx, dy, dz)| name((at.0 + dx, at.1 + dy, at.2 + dz)) == format!("{kind}_leaves")).count();
            assert!(leaves > 15, "{kind} has {leaves} leaves");
        }
        // A sapling with a roof over it stays a sapling.
        let at = (40, -60, 60);
        shared.edit_block(at, blocks.state_of("oak_sapling").unwrap()).unwrap();
        shared.edit_block((at.0, at.1 + 2, at.2), 1).unwrap();
        crate::nature::advance_sapling(&shared, at);
        assert!(!crate::nature::advance_sapling(&shared, at));
        assert_eq!(name(at), "oak_sapling");
    }

    /// A ring of twelve end portal frames, filled with eyes of ender, opens the
    /// portal; going through puts you on the obsidian platform of the end, with
    /// the way back built on the main island.
    #[tokio::test]
    async fn eyes_of_ender_open_the_way_to_the_end() {
        let server = Server::bind_with_timing(test_config(), PlayTiming::default()).await.unwrap();
        let shared = server.shared.clone();
        let end = shared.dimension(2);
        assert_eq!(end.dim, 2);
        let blocks = shared.world.blocks();
        let name = |pos: (i32, i32, i32)| blocks.name_of(shared.world.block_at(pos.0, pos.1, pos.2).unwrap()).to_owned();
        // The ring round (30, -60, 30), each frame facing in.
        let mut frames = Vec::new();
        for k in -1..=1 {
            for (x, z, facing) in [(30 + k, 28, "south"), (30 + k, 32, "north"), (28, 30 + k, "east"), (32, 30 + k, "west")] {
                frames.push(((x, -60, z), blocks.parse_state(&format!("end_portal_frame[eye=false,facing={facing}]")).unwrap()));
            }
        }
        shared.edit_many(&frames);
        for (i, (pos, _)) in frames.iter().enumerate() {
            assert!(crate::portal::insert_eye(&shared, "ender_eye", *pos));
            let opened = name((30, -60, 30)) == "end_portal";
            assert_eq!(opened, i == frames.len() - 1, "after eye {i}");
        }
        assert!(!crate::portal::insert_eye(&shared, "ender_eye", frames[0].0), "a frame holds one eye");
        assert!(crate::portal::in_end_portal(&shared, (29.5, -60.0, 31.5)));
        let to = tokio::task::spawn_blocking(move || crate::portal::end_arrival(&end)).await.unwrap();
        assert_eq!(to, (100.5, 49.0, 0.5));
        let end = shared.dimension(2);
        let end_name = |pos: (i32, i32, i32)| end.world.blocks().name_of(end.world.block_at(pos.0, pos.1, pos.2).unwrap()).to_owned();
        assert_eq!(end_name((100, 48, 0)), "obsidian");
        assert_eq!(end_name((102, 48, 2)), "obsidian");
        assert_eq!(end_name((100, 49, 0)), "air");
        // The way home, in the middle of the main island.
        // The way home is shut until the dragon is beaten.
        assert!((1..128).all(|y| end_name((1, y, 0)) != "end_portal"), "no open exit portal yet");
    }

    /// A frame of obsidian lit with flint and steel opens a portal, which goes
    /// when its frame is broken; going through it builds one in the nether,
    /// and the next trip finds that one again.
    #[tokio::test]
    async fn portals_light_break_and_lead_to_the_nether() {
        let server = Server::bind_with_timing(test_config(), PlayTiming::default()).await.unwrap();
        let shared = server.shared.clone();
        let nether = shared.other().expect("the nether");
        assert_eq!(nether.dim, 1);
        let blocks = shared.world.blocks();
        let obsidian = blocks.state_of("obsidian").unwrap();
        let name = |pos: (i32, i32, i32)| blocks.name_of(shared.world.block_at(pos.0, pos.1, pos.2).unwrap()).to_owned();
        // Inside 2 wide and 3 tall, at x 11 and 12, from y -60 to -58.
        let mut frame = Vec::new();
        for x in 10..=13 {
            for y in -61..=-57 {
                if x == 10 || x == 13 || y == -61 || y == -57 {
                    frame.push(((x, y, 20), obsidian));
                }
            }
        }
        shared.edit_many(&frame);
        assert!(crate::fire::ignite(&shared, "flint_and_steel", (11, -61, 20), 1, None));
        let inside = [(11, -60, 20), (12, -60, 20), (11, -58, 20), (12, -58, 20)];
        for p in inside {
            assert_eq!(name(p), "nether_portal", "{p:?}");
        }
        assert!(crate::portal::inside(&shared, (11.5, -60.0, 20.5)));
        // Breaking the frame puts the portal out.
        shared.edit_block((10, -59, 20), 0).unwrap();
        for p in inside {
            assert_eq!(name(p), "air", "{p:?}");
        }
        shared.edit_block((10, -59, 20), obsidian).unwrap();
        assert!(crate::fire::ignite(&shared, "flint_and_steel", (12, -61, 20), 1, None));
        assert_eq!(name((12, -59, 20)), "nether_portal");
        // Through it: a portal is made in the nether near x/8, z/8.
        let (a, b) = (shared.clone(), nether.clone());
        let there = tokio::task::spawn_blocking(move || crate::portal::destination(&a, &b, (12.0, -60.0, 20.5))).await.unwrap();
        assert!((there.0 - 1.5).abs() <= 17.0 && (there.2 - 2.5).abs() <= 17.0, "{there:?}");
        assert!(crate::portal::inside(&nether, there), "standing in the new portal at {there:?}");
        // Back again: the overworld's portal is found, not a new one built.
        let (a, b) = (nether.clone(), shared.clone());
        let back = tokio::task::spawn_blocking(move || crate::portal::destination(&a, &b, there)).await.unwrap();
        assert!(crate::portal::inside(&shared, back), "{back:?}");
        assert!((back.0 - 12.0).abs() < 2.0 && (back.2 - 20.5).abs() < 2.0, "{back:?}");
        // And into the nether once more: the same portal.
        let (a, b) = (shared.clone(), nether.clone());
        let again = tokio::task::spawn_blocking(move || crate::portal::destination(&a, &b, back)).await.unwrap();
        assert_eq!(again, there);
    }

    /// The game's checks on moves: a jump too far and a step into a wall put the player
    /// back, and hovering in the air gets them disconnected.
    #[tokio::test]
    async fn moves_too_far_into_walls_or_hovering_are_refused() {
        use titan_protocol::packets::play::{PlayDisconnect, SyncPlayerPosition};
        use titan_protocol::{Reader, WriteExt};
        let config = Config { default_gamemode: "survival".into(), ..test_config() };
        let timing = PlayTiming { tick_interval: Duration::from_millis(5), ..PlayTiming::default() };
        let server = Server::bind_with_timing(config, timing).await.unwrap();
        let shared = server.shared.clone();
        let addr = server.local_addr().unwrap();
        let (_tx, rx) = oneshot::channel::<()>();
        tokio::spawn(server.run(async {
            let _ = rx.await;
        }));
        let mut s = login_and_join(addr, "Cheater").await;
        async fn step(s: &mut TcpStream, at: (f64, f64, f64)) {
            let mut body = Vec::new();
            body.write_f64(at.0);
            body.write_f64(at.1);
            body.write_f64(at.2);
            body.write_u8(0);
            write_packet(s, titan_protocol::packets::play::serverbound::MOVE_PLAYER_POS, &body).await.unwrap();
        }
        // Waits to be put back; takes it in, and says where to.
        async fn put_back(s: &mut TcpStream) -> (f64, f64, f64) {
            let body = loop {
                let raw = tokio::time::timeout(Duration::from_secs(5), read_packet(s)).await.expect("put back").unwrap();
                if raw.id == SyncPlayerPosition::ID {
                    break raw.body;
                }
            };
            let mut r = Reader::new(&body);
            let id = r.read_varint().unwrap();
            let at = (r.read_f64().unwrap(), r.read_f64().unwrap(), r.read_f64().unwrap());
            let mut accept = Vec::new();
            accept.write_varint(id);
            write_packet(s, titan_protocol::packets::play::serverbound::ACCEPT_TELEPORTATION, &accept).await.unwrap();
            at
        }
        let home = (0.5, -60.0, 0.5);
        step(&mut s, home).await;
        // Twenty blocks in one move.
        step(&mut s, (20.5, -60.0, 0.5)).await;
        assert_eq!(put_back(&mut s).await, home);
        // Through a wall of stone two blocks high.
        let stone = shared.world.blocks().state_of("stone").unwrap();
        shared.edit_many(&[((2, -60, 0), stone), ((2, -59, 0), stone)]);
        step(&mut s, home).await;
        step(&mut s, (2.5, -60.0, 0.5)).await;
        assert_eq!(put_back(&mut s).await, home);
        // Past it, in one hop: the end is clear, but the way there goes through the wall.
        step(&mut s, home).await;
        step(&mut s, (4.5, -60.0, 0.5)).await;
        assert_eq!(put_back(&mut s).await, home, "moved wrongly");
        // Up in the air and staying there: after 80 ticks, out.
        step(&mut s, home).await;
        let air = (0.5, -55.0, 0.5);
        let reason = loop {
            step(&mut s, air).await;
            let raw = match tokio::time::timeout(Duration::from_millis(5), read_packet(&mut s)).await {
                Ok(raw) => raw.unwrap(),
                Err(_) => continue,
            };
            if raw.id == PlayDisconnect::ID {
                break String::from_utf8_lossy(&raw.body).into_owned();
            }
        };
        assert!(reason.contains("Flying is not enabled"), "{reason}");
    }

    /// A client going through portals as a real one does: it keeps sending its
    /// old place for a moment, then takes the new one and stands in the portal
    /// it arrived by. It is not sent back until it steps out and in again, and
    /// that holds for a second portal built elsewhere in the nether too.
    #[tokio::test]
    async fn portal_trips_do_not_bounce_back() {
        use titan_protocol::packets::play::Respawn;
        use titan_protocol::{Reader, WriteExt};
        let server = Server::bind_with_timing(test_config(), PlayTiming::default()).await.unwrap();
        let shared = server.shared.clone();
        let addr = server.local_addr().unwrap();
        let (_tx, rx) = oneshot::channel::<()>();
        tokio::spawn(server.run(async {
            let _ = rx.await;
        }));
        let nether = shared.other().unwrap();
        // A lit portal in `dim` with its inside at x, x+1 and y..y+2.
        let build = |dim: &Shared, x: i32, y: i32, z: i32| {
            let obsidian = dim.world.blocks().state_of("obsidian").unwrap();
            let mut frame = Vec::new();
            for fx in x - 1..=x + 2 {
                for fy in y - 1..=y + 3 {
                    let edge = fx == x - 1 || fx == x + 2 || fy == y - 1 || fy == y + 3;
                    frame.push(((fx, fy, z), if edge { obsidian } else { 0 }));
                }
            }
            dim.edit_many(&frame);
            assert!(crate::fire::ignite(dim, "flint_and_steel", (x, y - 1, z), 1, None));
        };
        build(&shared, 11, -60, 20);
        let s = login_and_join(addr, "Traveller").await;
        // Packets are read on their own task and handed over, so waiting for
        // one can be cut short without losing the rest of the stream.
        let (mut read, mut s) = s.into_split();
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        tokio::spawn(async move {
            while let Ok(raw) = read_packet(&mut read).await {
                if tx.send(raw).is_err() {
                    break;
                }
            }
        });
        type Out = tokio::net::tcp::OwnedWriteHalf;
        type In = tokio::sync::mpsc::UnboundedReceiver<titan_protocol::RawPacket>;
        async fn step(s: &mut Out, at: (f64, f64, f64)) {
            let mut body = Vec::new();
            body.write_f64(at.0);
            body.write_f64(at.1);
            body.write_f64(at.2);
            body.write_u8(1);
            write_packet(s, titan_protocol::packets::play::serverbound::MOVE_PLAYER_POS, &body).await.unwrap();
        }
        // The next packet, if one comes within `wait`; keep-alives are answered on the way.
        async fn next(s: &mut Out, rx: &mut In, wait: Duration) -> Option<titan_protocol::RawPacket> {
            let raw = tokio::time::timeout(wait, rx.recv()).await.ok()?.expect("still connected");
            assert_ne!(raw.id, PlayDisconnect::ID, "kicked: {}", String::from_utf8_lossy(&raw.body));
            if raw.id == <titan_protocol::packets::play::KeepAlive as Packet>::ID {
                let id = Reader::new(&raw.body).read_i64().unwrap();
                let mut body = Vec::new();
                titan_protocol::Encode::encode(&titan_protocol::packets::play::KeepAliveResponse { id }, &mut body);
                write_packet(s, <titan_protocol::packets::play::KeepAliveResponse as Packet>::ID, &body).await.unwrap();
            }
            Some(raw)
        }
        async fn expect(s: &mut Out, rx: &mut In, id: i32) -> Vec<u8> {
            let until = tokio::time::Instant::now() + Duration::from_secs(20);
            loop {
                let raw = next(s, rx, until.saturating_duration_since(tokio::time::Instant::now())).await.expect("timed out waiting for a packet");
                if raw.id == id {
                    return raw.body;
                }
            }
        }
        // Waits for a trip, playing the client's part; returns where it landed.
        async fn trip(s: &mut Out, rx: &mut In, from: (f64, f64, f64)) -> (f64, f64, f64) {
            expect(s, rx, Respawn::ID).await;
            // Still where it was, until the new place is taken in.
            step(s, from).await;
            let body = expect(s, rx, SYNC_POSITION).await;
            let mut r = Reader::new(&body);
            let id = r.read_varint().unwrap();
            let to = (r.read_f64().unwrap(), r.read_f64().unwrap(), r.read_f64().unwrap());
            // They look the way they did (turned a quarter, if the portal is).
            r.read_bytes(24).unwrap();
            assert_eq!(r.read_f32().unwrap().rem_euclid(90.0), 30.0);
            // A real client takes a while to load the new world.
            for _ in 0..4 {
                step(s, from).await;
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            let mut accept = Vec::new();
            accept.write_varint(id);
            write_packet(s, titan_protocol::packets::play::serverbound::ACCEPT_TELEPORTATION, &accept).await.unwrap();
            to
        }
        // Stands at `at` for a while: no trip may come.
        async fn stay(s: &mut Out, rx: &mut In, at: (f64, f64, f64)) {
            for _ in 0..30 {
                step(s, at).await;
                let until = tokio::time::Instant::now() + Duration::from_millis(50);
                while let Some(raw) = next(s, rx, until.saturating_duration_since(tokio::time::Instant::now())).await {
                    assert_ne!(raw.id, Respawn::ID, "sent through again while standing in the portal it came by");
                }
            }
        }
        const SYNC_POSITION: i32 = <titan_protocol::packets::play::SyncPlayerPosition as Packet>::ID;
        // Puts the player somewhere far (a move that long would be refused), as `/tp` does.
        async fn put(shared: &Shared, s: &mut Out, rx: &mut In, at: (f64, f64, f64)) {
            shared.players.teleport("Traveller", at).expect("online");
            let body = expect(s, rx, SYNC_POSITION).await;
            let mut accept = Vec::new();
            accept.write_varint(Reader::new(&body).read_varint().unwrap());
            write_packet(s, titan_protocol::packets::play::serverbound::ACCEPT_TELEPORTATION, &accept).await.unwrap();
            step(s, at).await;
        }
        write_packet(&mut s, titan_protocol::packets::play::serverbound::MOVE_PLAYER_ROT, &[30f32.to_be_bytes(), 10f32.to_be_bytes()].concat().into_iter().chain([1]).collect::<Vec<_>>()).await.unwrap();
        let start = (12.0, -60.0, 20.5);
        put(&shared, &mut s, &mut rx, start).await;
        let there = trip(&mut s, &mut rx, start).await;
        assert!(crate::portal::inside(&nether, there), "{there:?}");
        stay(&mut s, &mut rx, there).await;
        // A second portal in the nether, well away from the first.
        let (bx, by, bz) = (there.0.floor() as i32 + 40, there.1.floor() as i32, there.2.floor() as i32 + 40);
        build(&nether, bx, by, bz);
        let second = (f64::from(bx) + 1.0, f64::from(by), f64::from(bz) + 0.5);
        // Out of the first for long enough (half a second, checked four times a second), and into the second.
        put(&shared, &mut s, &mut rx, (there.0, there.1 + 10.0, there.2 + 5.0)).await;
        stay(&mut s, &mut rx, (there.0, there.1 + 10.0, there.2 + 5.0)).await;
        step(&mut s, (there.0, there.1 + 10.0, there.2 + 5.0)).await;
        tokio::time::sleep(Duration::from_millis(100)).await;
        put(&shared, &mut s, &mut rx, second).await;
        let home = trip(&mut s, &mut rx, second).await;
        assert!(crate::portal::inside(&shared, home), "{home:?}");
        stay(&mut s, &mut rx, home).await;
    }

    /// What a changed game says is held to what is so: only who may flies, only a move the server
    /// made is taken in, and what is far off is out of reach. And what is thrown out of the
    /// creative inventory lies on the ground.
    #[tokio::test]
    async fn a_game_is_not_taken_at_its_word() {
        use titan_protocol::WriteExt;
        use titan_protocol::packets::play::SystemChat;
        use titan_protocol::packets::play::serverbound;
        let server = Server::bind_with_timing(test_config(), PlayTiming::default()).await.unwrap();
        let shared = server.shared.clone();
        let addr = server.local_addr().unwrap();
        let (_stop, rx) = oneshot::channel::<()>();
        tokio::spawn(server.run(async {
            let _ = rx.await;
        }));
        // Long enough for what was sent to be taken in: a ping is answered after it.
        async fn heard(s: &mut TcpStream) {
            write_packet(s, serverbound::PING_REQUEST, &7i64.to_be_bytes()).await.unwrap();
            next_with_id(s, <titan_protocol::packets::play::PongResponse as Packet>::ID).await;
        }
        let mut s = login_and_join(addr, "Alice").await;
        let me = || crate::script::select::everyone(&shared).remove(0);
        // Out of the creative inventory: once, and not more than a stack holds.
        for count in [3u8, 200] {
            let mut body = (-1i16).to_be_bytes().to_vec();
            body.write_varint(i32::from(count));
            body.write_varint(crate::drops::item_named("stone").unwrap());
            body.extend([0, 0]);
            write_packet(&mut s, serverbound::SET_CREATIVE_MODE_SLOT, &body).await.unwrap();
        }
        heard(&mut s).await;
        let lying = crate::things::seen(&shared);
        assert_eq!(lying.len(), 1, "three stones lie there");
        // They want no chat but what the server says, and not to be named in the server list.
        let mut quiet = settings(0x7F, 1);
        (quiet.chat_visibility, quiet.allow_listing) = (1, false);
        let mut body = Vec::new();
        titan_protocol::Encode::encode(&quiet, &mut body);
        write_packet(&mut s, serverbound::CLIENT_INFORMATION, &body).await.unwrap();
        heard(&mut s).await;
        assert_eq!(shared.players.sample(5), [("Anonymous Player".to_owned(), uuid::Uuid::nil())]);
        let line = |text: &str| crate::players::frame(&SystemChat::new(text));
        shared.players.say(None, line("<Bob> hello"));
        shared.players.broadcast_everywhere(line("The server speaks"));
        let mut told = Vec::new();
        titan_protocol::Encode::encode(&SystemChat::new("The server speaks"), &mut told);
        assert_eq!(next_with_id(&mut s, SystemChat::ID).await, told);
        // Flying is for those who may.
        for (mode, flies) in [("creative", true), ("survival", false)] {
            shared.players.set_game_mode("Alice", if mode == "creative" { 1 } else { 0 });
            write_packet(&mut s, serverbound::PLAYER_ABILITIES, &[2]).await.unwrap();
            heard(&mut s).await;
            assert_eq!(me().goes.flying, flies, "{mode}");
        }
        // Put elsewhere, their moves count again once they name that very move.
        shared.players.teleport("Alice", (40.5, -60.0, 0.5)).unwrap();
        let body = next_with_id(&mut s, <titan_protocol::packets::play::SyncPlayerPosition as Packet>::ID).await;
        let id = titan_protocol::Reader::new(&body).read_varint().unwrap();
        for (said, x) in [(id - 1, 40.5), (id, 41.0)] {
            let mut accept = Vec::new();
            accept.write_varint(said);
            write_packet(&mut s, serverbound::ACCEPT_TELEPORTATION, &accept).await.unwrap();
            let (move_id, body) = move_packet(41.0, 0.5);
            write_packet(&mut s, move_id, &body).await.unwrap();
            heard(&mut s).await;
            assert_eq!(me().pos.0, x);
        }
        // In a cart they are where it is, and one far off opens for nobody.
        let cart_at = |x: f64| {
            crate::script::tests::say(&shared, &format!("summon minecart {x} -60 0.5")).unwrap();
            crate::script::select::others(&shared, Some("minecart")).into_iter().find(|c| (c.pos.0 - x).abs() < 0.1).unwrap().id
        };
        let (cart, far) = (cart_at(41.5), cart_at(60.5));
        for (cart, rides) in [(far, false), (cart, true)] {
            let mut body = Vec::new();
            body.write_varint(cart);
            body.extend([0; 8]);
            write_packet(&mut s, serverbound::INTERACT, &body).await.unwrap();
            heard(&mut s).await;
            assert_eq!(shared.mount_of(me().uuid).is_some(), rides);
        }
        let (move_id, body) = move_packet(44.0, 0.5);
        write_packet(&mut s, move_id, &body).await.unwrap();
        heard(&mut s).await;
        // (The next tick would do it too.)
        shared.carry_riders();
        assert!((me().pos.0 - 41.5).abs() < 0.1, "{}", me().pos.0);
    }

    /// Fire lit on the ground burns for a while and goes out; next to wood it may take the wood with it.
    #[tokio::test]
    async fn fire_burns_out() {
        let server = Server::bind_with_timing(test_config(), PlayTiming::default()).await.unwrap();
        let shared = server.shared.clone();
        let addr = server.local_addr().unwrap();
        let (_stop, rx) = oneshot::channel::<()>();
        tokio::spawn(server.run(async {
            let _ = rx.await;
        }));
        let _s = login_and_join(addr, "Alice").await;
        let blocks = shared.world.blocks();
        let name = |pos: (i32, i32, i32)| blocks.name_of(shared.world.block_at(pos.0, pos.1, pos.2).unwrap()).to_owned();
        // On the top face of the grass at (50, -61, 50).
        assert!(crate::fire::ignite(&shared, "flint_and_steel", (50, -61, 50), 1, None));
        assert_eq!(name((50, -60, 50)), "fire");
        assert_eq!(crate::fire::heat(&shared, (50, -60, 50)), 1.0);
        // On grass it goes out once it is old enough, which its turns decide by chance: far
        // more of them than it needs, without waiting for the clock.
        for _ in 0..500 {
            if name((50, -60, 50)) == "air" {
                break;
            }
            let fire = shared.world.block_at(50, -60, 50).unwrap();
            crate::fire::tick(&shared, (50, -60, 50), fire);
        }
        assert_eq!(name((50, -60, 50)), "air", "it went out");
        assert!(!crate::fire::ignite(&shared, "stick", (50, -61, 50), 1, None), "a stick lights nothing");
    }

    /// Sand put in mid-air falls to the ground, and sand above it follows.
    #[tokio::test]
    async fn sand_falls_until_something_holds_it() {
        let server = Server::bind_with_timing(test_config(), PlayTiming::default()).await.unwrap();
        let shared = server.shared.clone();
        let addr = server.local_addr().unwrap();
        let (_stop, rx) = oneshot::channel::<()>();
        tokio::spawn(server.run(async {
            let _ = rx.await;
        }));
        let _s = login_and_join(addr, "Alice").await;
        let blocks = shared.world.blocks();
        let sand = blocks.state_for_item(crate::drops::item_named("sand").unwrap()).unwrap();
        // The flat world's grass is at -61; these hang five and six blocks above it.
        shared.edit_block((4, -55, 4), sand).unwrap();
        shared.edit_block((4, -54, 4), sand).unwrap();
        let name = |y: i32| shared.world.block_at(4, y, 4).map(|s| blocks.name_of(s).to_owned()).unwrap_or_default();
        for _ in 0..100 {
            if name(-60) == "sand" && name(-59) == "sand" {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert_eq!((name(-60), name(-59), name(-55), name(-54)), ("sand".to_owned(), "sand".to_owned(), "air".to_owned(), "air".to_owned()));
    }

    /// A barrel and an ender chest keep what is put in them.
    #[tokio::test]
    async fn a_barrel_and_an_ender_chest_remember_what_was_put_in() {
        use titan_protocol::packets::play::{ContainerSetContent, OpenScreen};
        let (addr, _shutdown) = start().await;
        let mut s = login_and_join(addr, "Alice").await;
        let mut sequence = 0;
        for (i, name) in ["barrel", "ender_chest"].into_iter().enumerate() {
            let at = (3, -61, i as i32);
            pick_item(&mut s, 36, crate::drops::item_named(name).unwrap()).await;
            pick_item(&mut s, 37, 1).await;
            select_slot(&mut s, 0).await;
            sequence += 1;
            right_click(&mut s, at, 1, sequence).await;
            select_slot(&mut s, 1).await;
            sequence += 1;
            right_click(&mut s, (at.0, at.1 + 1, at.2), 1, sequence).await;
            let (_, body) = next_of(&mut s, &[OpenScreen::ID]).await;
            let window = titan_protocol::Reader::new(&body).read_varint().unwrap();
            next_of(&mut s, &[ContainerSetContent::ID]).await;
            click(&mut s, window, 55, &[(55, None)], Some((1, 1))).await;
            click(&mut s, window, 3, &[(3, Some((1, 1)))], None).await;
            write_packet(&mut s, titan_protocol::packets::play::serverbound::CONTAINER_CLOSE, &[window as u8]).await.unwrap();
            sequence += 1;
            right_click(&mut s, (at.0, at.1 + 1, at.2), 1, sequence).await;
            let (_, body) = next_of(&mut s, &[ContainerSetContent::ID]).await;
            let (_, stacks) = window_contents(&body);
            assert_eq!(stacks[3], Some((1, 1)), "the stone stayed in the {name}");
            assert_eq!(stacks[55], None);
            let window = window + 1;
            write_packet(&mut s, titan_protocol::packets::play::serverbound::CONTAINER_CLOSE, &[window as u8]).await.unwrap();
        }
    }

    #[tokio::test]
    async fn the_inventory_grid_crafts_and_the_result_follows_the_grid() {
        use titan_protocol::packets::play::ContainerSetSlot;
        let (addr, _shutdown) = start().await;
        let mut s = login_and_join(addr, "Alice").await;
        let (log, planks) = (crate::drops::item_named("oak_log").unwrap(), crate::drops::item_named("oak_planks").unwrap());
        pick_item(&mut s, 36, log).await;
        // Pick the log up from the hotbar and put it in the first crafting slot of the player's own window.
        click(&mut s, 0, 36, &[(36, None)], Some((log, 1))).await;
        let (_, body) = next_of(&mut s, &[ContainerSetSlot::ID]).await;
        assert_eq!(body.last(), Some(&0), "nothing to craft yet");
        click(&mut s, 0, 1, &[(1, Some((log, 1)))], None).await;
        let (_, body) = next_of(&mut s, &[ContainerSetSlot::ID]).await;
        let mut r = titan_protocol::Reader::new(&body);
        assert_eq!((r.read_varint().unwrap(), r.read_varint().unwrap(), r.read_i16().unwrap()), (0, 0, 0), "window 0, result slot");
        assert_eq!((r.read_varint().unwrap(), r.read_varint().unwrap()), (4, planks), "one log makes four planks");
        // Taking the result empties the grid; the server then shows an empty result.
        click(&mut s, 0, 0, &[(1, None)], Some((planks, 4))).await;
        let (_, body) = next_of(&mut s, &[ContainerSetSlot::ID]).await;
        assert_eq!(body.last(), Some(&0));
    }

    #[tokio::test]
    async fn the_recipe_book_learns_and_fills_the_grid() {
        use titan_protocol::WriteExt;
        use titan_protocol::packets::play::{ContainerSetContent, serverbound};
        let (addr, _shutdown) = start().await;
        let mut s = login_and_join(addr, "Alice").await;
        let (log, planks) = (crate::drops::item_named("oak_log").unwrap(), crate::drops::item_named("oak_planks").unwrap());
        pick_item(&mut s, 36, log).await;
        // Having a log teaches planks (76 adds to the book).
        let table = crate::crafting::table();
        let shown = table.first_show[table.named("oak_planks").unwrap()] as i32;
        let mut entry = Vec::new();
        entry.write_varint(shown);
        crate::recipebook::write_display(&mut entry, &table.list[table.named("oak_planks").unwrap()], 0);
        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        while !next_of(&mut s, &[76]).await.1.windows(entry.len()).any(|w| w == entry) {
            assert!(tokio::time::Instant::now() < deadline, "planks were not learnt");
        }
        // Clicking it moves the log to the grid, and planks can be taken.
        let mut body = Vec::new();
        body.write_varint(0);
        body.write_varint(shown);
        body.write_u8(0);
        write_packet(&mut s, serverbound::PLACE_RECIPE, &body).await.unwrap();
        let (_, body) = next_of(&mut s, &[ContainerSetContent::ID]).await;
        let slots = window_contents(&body).1;
        assert_eq!(slots[0], Some((planks, 4)));
        assert!(slots[1..5].contains(&Some((log, 1))) && slots[36].is_none());
    }

    async fn command(s: &mut TcpStream, text: &str) {
        use titan_protocol::WriteExt;
        let mut body = Vec::new();
        body.write_string(text);
        write_packet(s, titan_protocol::packets::play::serverbound::CHAT_COMMAND, &body).await.unwrap();
    }

    #[tokio::test]
    async fn survival_digging_takes_time_drops_the_block_and_the_item_is_picked_up() {
        use titan_protocol::packets::play::{BlockUpdate, SetPlayerInventory, SpawnItem, TakeItemEntity};
        let (addr, _shutdown) = start().await;
        let mut s = login_and_join(addr, "Alice").await;
        command(&mut s, "gamemode survival").await;
        wait_for_chat(&mut s, "Survival").await;
        // Grass takes 0.9 s by hand. Finished at once, it breaks all the same, but only when its
        // time has come.
        let grass = (0, -61, 1);
        let started = std::time::Instant::now();
        dig(&mut s, 0, grass, 1).await;
        dig(&mut s, 3, grass, 2).await;
        let (_, body) = next_of(&mut s, &[BlockUpdate::ID]).await;
        assert_eq!(block_update(&body), (grass, 0));
        assert!(started.elapsed() >= Duration::from_millis(850), "{:?}", started.elapsed());
        // Dirt lies where the grass was, and walking up to it puts it in the hotbar.
        let (id, _) = next_of(&mut s, &[SpawnItem::ID]).await;
        assert_eq!(id, SpawnItem::ID);
        let (id, body) = move_packet_with(titan_protocol::packets::play::serverbound::MOVE_PLAYER_POS, |b| {
            use titan_protocol::WriteExt;
            b.write_f64(0.5);
            b.write_f64(-60.0);
            b.write_f64(1.5);
            b.write_u8(1);
        });
        write_packet(&mut s, id, &body).await.unwrap();
        let (_, body) = next_of(&mut s, &[SetPlayerInventory::ID]).await;
        let dirt = crate::drops::item_named("dirt").unwrap();
        let mut r = titan_protocol::Reader::new(&body);
        assert_eq!((r.read_varint().unwrap(), r.read_varint().unwrap(), r.read_varint().unwrap()), (0, 1, dirt), "first hotbar slot: one dirt");
        next_of(&mut s, &[TakeItemEntity::ID]).await;
    }

    #[tokio::test]
    async fn a_furnace_smelts_what_is_put_in_and_shows_the_result() {
        use titan_protocol::packets::play::{ContainerSetContent, ContainerSetSlot, OpenScreen};
        // Fast ticks: the 200 ticks of smelting pass in about a second.
        let timing = PlayTiming { tick_interval: Duration::from_millis(5), ..PlayTiming::default() };
        let (addr, _shutdown) = start_with(timing).await;
        let mut s = login_and_join(addr, "Alice").await;
        let item = |n: &str| crate::drops::item_named(n).unwrap();
        pick_item(&mut s, 36, item("furnace")).await;
        pick_item(&mut s, 37, item("raw_iron")).await;
        pick_item(&mut s, 38, item("coal")).await;
        select_slot(&mut s, 0).await;
        right_click(&mut s, (3, -61, 0), 1, 1).await;
        select_slot(&mut s, 1).await;
        right_click(&mut s, (3, -60, 0), 1, 2).await;
        let (_, body) = next_of(&mut s, &[OpenScreen::ID]).await;
        let mut r = titan_protocol::Reader::new(&body);
        let (window, menu) = (r.read_varint().unwrap(), r.read_varint().unwrap());
        assert_eq!(menu, 15, "the furnace menu");
        let (_, body) = next_of(&mut s, &[ContainerSetContent::ID]).await;
        assert_eq!(window_contents(&body).1.len(), 3 + 36);
        // Ore on top (slot 0), coal below (slot 1); the hotbar starts at window slot 30.
        click(&mut s, window, 31, &[(31, None)], Some((item("raw_iron"), 1))).await;
        click(&mut s, window, 0, &[(0, Some((item("raw_iron"), 1)))], None).await;
        click(&mut s, window, 32, &[(32, None)], Some((item("coal"), 1))).await;
        click(&mut s, window, 1, &[(1, Some((item("coal"), 1)))], None).await;
        // The ingot turns up in the result slot.
        let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
        loop {
            assert!(tokio::time::Instant::now() < deadline, "no ingot after ten seconds");
            let (_, body) = next_of(&mut s, &[ContainerSetSlot::ID]).await;
            let mut r = titan_protocol::Reader::new(&body);
            let (_, _, slot, count) = (r.read_varint().unwrap(), r.read_varint().unwrap(), r.read_i16().unwrap(), r.read_varint().unwrap());
            if slot == 2 && count == 1 {
                assert_eq!(r.read_varint().unwrap(), item("iron_ingot"));
                break;
            }
        }
    }

    #[tokio::test]
    async fn dying_shows_the_death_screen_and_respawning_brings_the_player_back_whole() {
        use titan_protocol::packets::play::{PlayerDied, Respawn, SetHealth};
        let (addr, _shutdown) = start().await;
        let mut s = login_and_join(addr, "Alice").await;
        command(&mut s, "gamemode survival").await;
        wait_for_chat(&mut s, "Survival").await;
        command(&mut s, "kill").await;
        let (_, body) = next_of(&mut s, &[SetHealth::ID]).await;
        assert_eq!(titan_protocol::Reader::new(&body).read_f32().unwrap(), 0.0);
        let (_, body) = next_of(&mut s, &[PlayerDied::ID]).await;
        // The game's own message for /kill, with the player's name in it.
        let text = String::from_utf8_lossy(&body);
        assert!(text.contains("death.attack.genericKill") && text.contains("Alice"), "{text}");
        // The Respawn button.
        write_packet(&mut s, titan_protocol::packets::play::serverbound::CLIENT_COMMAND, &[0]).await.unwrap();
        next_of(&mut s, &[Respawn::ID]).await;
        let (_, body) = next_of(&mut s, &[SetHealth::ID]).await;
        let mut r = titan_protocol::Reader::new(&body);
        assert_eq!((r.read_f32().unwrap(), r.read_varint().unwrap()), (20.0, 20), "full health and food");
        // The world is sent again.
        next_of(&mut s, &[titan_protocol::packets::play::ChunkBatchStart::ID]).await;
    }

    #[tokio::test]
    async fn the_death_screen_tells_the_score_and_says_nothing_when_told_not_to() {
        use titan_protocol::packets::play::{PlayerDied, SetEntityData, SetExperience};
        let (addr, _shutdown) = start().await;
        let mut s = login_and_join(addr, "Alice").await;
        command(&mut s, "gamemode survival").await;
        wait_for_chat(&mut s, "Survival").await;
        command(&mut s, "gamerule show_death_messages false").await;
        command(&mut s, "xp add Alice 100").await;
        // Among what their game knows of them, number 18, a whole number: the score.
        loop {
            let (_, body) = next_of(&mut s, &[SetEntityData::ID]).await;
            if body.windows(3).any(|w| w == [18, 1, 100]) {
                break;
            }
        }
        command(&mut s, "kill").await;
        let (_, body) = next_of(&mut s, &[PlayerDied::ID]).await;
        assert!(!String::from_utf8_lossy(&body).contains("death.attack"));
        write_packet(&mut s, titan_protocol::packets::play::serverbound::CLIENT_COMMAND, &[0]).await.unwrap();
        next_of(&mut s, &[titan_protocol::packets::play::Respawn::ID]).await;
        let (_, body) = next_of(&mut s, &[SetExperience::ID]).await;
        let mut r = titan_protocol::Reader::new(&body);
        assert_eq!((r.read_f32().unwrap(), r.read_varint().unwrap(), r.read_varint().unwrap()), (0.0, 0, 0));
    }

    #[tokio::test]
    async fn another_dimension_has_the_border_and_the_hand_it_had() {
        use titan_protocol::packets::play::{EntityEvent, InitializeBorder, Respawn, SetHeldSlot};
        let (addr, _shutdown) = start().await;
        let mut s = login_and_join(addr, "Alice").await;
        select_slot(&mut s, 4).await;
        command(&mut s, "execute in the_nether run tp Alice 0 100 0").await;
        next_of(&mut s, &[Respawn::ID]).await;
        next_of(&mut s, &[EntityEvent::ID]).await;
        next_of(&mut s, &[InitializeBorder::ID]).await;
        let (_, body) = next_of(&mut s, &[SetHeldSlot::ID]).await;
        assert_eq!(body, [4]);
    }

    #[tokio::test]
    async fn a_sign_is_placed_written_on_and_everyone_sees_the_text() {
        use titan_protocol::WriteExt;
        use titan_protocol::packets::play::{BlockEntityData, OpenSignEditor, pack_position};
        let (addr, _shutdown) = start().await;
        let mut alice = login_and_join(addr, "Alice").await;
        let mut bob = login_and_join(addr, "Bob").await;
        pick_item(&mut alice, 36, crate::drops::item_named("oak_sign").unwrap()).await;
        select_slot(&mut alice, 0).await;
        right_click(&mut alice, (3, -61, 0), 1, 1).await;
        next_of(&mut alice, &[OpenSignEditor::ID]).await;
        // As the game writes it: the position, four lines, then which side.
        let mut body = Vec::new();
        body.write_i64(pack_position(3, -60, 0));
        for line in ["Hello", "from", "Titan", ""] {
            body.write_string(line);
        }
        body.write_bool(true);
        write_packet(&mut alice, titan_protocol::packets::play::serverbound::SIGN_UPDATE, &body).await.unwrap();
        let (_, body) = next_of(&mut bob, &[BlockEntityData::ID]).await;
        let text = String::from_utf8_lossy(&body).into_owned();
        assert!(text.contains("Hello") && text.contains("from") && text.contains("Titan"), "{text}");
    }

    #[tokio::test]
    async fn survival_placing_uses_the_block_up_and_dropping_throws_the_rest() {
        use titan_protocol::packets::play::{BlockUpdate, ItemEntityData, SetPlayerInventory};
        let (addr, _shutdown) = start().await;
        let mut s = login_and_join(addr, "Alice").await;
        command(&mut s, "gamemode survival").await;
        wait_for_chat(&mut s, "Survival").await;
        command(&mut s, "give Alice stone 3").await;
        // The three stones arrive in the first hotbar slot.
        let (_, body) = next_of(&mut s, &[SetPlayerInventory::ID]).await;
        let mut r = titan_protocol::Reader::new(&body);
        assert_eq!((r.read_varint().unwrap(), r.read_varint().unwrap(), r.read_varint().unwrap()), (0, 3, 1));
        // One is placed...
        select_slot(&mut s, 0).await;
        right_click(&mut s, (3, -61, 0), 1, 1).await;
        let (_, body) = next_of(&mut s, &[BlockUpdate::ID]).await;
        assert_eq!(block_update(&body), ((3, -60, 0), 1));
        // ...so dropping the whole stack (Ctrl+Q) throws two, not three.
        dig(&mut s, 4, (0, 0, 0), 0).await;
        let (_, body) = next_of(&mut s, &[ItemEntityData::ID]).await;
        let mut r = titan_protocol::Reader::new(&body);
        r.read_varint().unwrap(); // entity
        assert_eq!((r.read_u8().unwrap(), r.read_varint().unwrap()), (8, 7), "the item slot of the entity's data");
        assert_eq!((r.read_varint().unwrap(), r.read_varint().unwrap()), (2, 1), "two stones");
    }

    #[tokio::test]
    async fn a_click_that_claims_items_from_nowhere_is_corrected() {
        use titan_protocol::packets::play::{ContainerSetContent, OpenScreen, SetCursorItem};
        let (addr, _shutdown) = start().await;
        let mut s = login_and_join(addr, "Alice").await;
        pick_item(&mut s, 36, crate::drops::item_named("chest").unwrap()).await;
        select_slot(&mut s, 0).await;
        right_click(&mut s, (3, -61, 0), 1, 1).await;
        select_slot(&mut s, 1).await;
        right_click(&mut s, (3, -60, 0), 1, 2).await;
        let (_, body) = next_of(&mut s, &[OpenScreen::ID]).await;
        let window = titan_protocol::Reader::new(&body).read_varint().unwrap();
        next_of(&mut s, &[ContainerSetContent::ID]).await;
        // A dishonest client clicks an empty chest slot and says 64 diamonds are now on its cursor.
        let diamond = crate::drops::item_named("diamond").unwrap();
        click(&mut s, window, 0, &[], Some((diamond, 64))).await;
        let (_, body) = next_of(&mut s, &[SetCursorItem::ID]).await;
        assert_eq!(body, [0], "the server shows the cursor as it is: no diamonds");
    }

    #[tokio::test]
    async fn players_can_fight_and_a_hit_hurts_and_pushes() {
        use titan_protocol::WriteExt;
        use titan_protocol::packets::play::{DamageEvent, SetEntityMotion, SetHealth, SpawnPlayer};
        let (addr, _shutdown) = start().await;
        let mut alice = login_and_join(addr, "Alice").await;
        let mut bob = login_and_join(addr, "Bob").await;
        let (_, body) = next_of(&mut alice, &[SpawnPlayer::ID]).await;
        let bob_id = titan_protocol::Reader::new(&body).read_varint().unwrap();
        write_packet(&mut bob, titan_protocol::packets::play::serverbound::PLAYER_LOADED, &[]).await.unwrap();
        for s in [&mut alice, &mut bob] {
            command(s, "gamemode survival").await;
            wait_for_chat(s, "Survival").await;
        }
        // Let the weapon recover fully, then punch: one point of damage by hand.
        tokio::time::sleep(Duration::from_millis(300)).await;
        let mut body = Vec::new();
        body.write_varint(bob_id);
        write_packet(&mut alice, titan_protocol::packets::play::serverbound::ATTACK, &body).await.unwrap();
        let (_, body) = next_of(&mut bob, &[SetHealth::ID]).await;
        assert_eq!(titan_protocol::Reader::new(&body).read_f32().unwrap(), 19.0);
        // Everyone sees the hit, and Bob is pushed.
        let (_, body) = next_of(&mut alice, &[DamageEvent::ID]).await;
        assert_eq!(titan_protocol::Reader::new(&body).read_varint().unwrap(), bob_id);
        next_of(&mut bob, &[SetEntityMotion::ID]).await;
    }

    /// A player who walks under a ceiling one block high crawls, and others see them lying
    /// down; out again, they stand.
    #[tokio::test]
    async fn a_player_under_a_low_ceiling_is_seen_crawling() {
        use titan_protocol::WriteExt;
        use titan_protocol::packets::play::{DataEntry, SetEntityData, entity_data};
        let server = Server::bind_with_timing(test_config(), PlayTiming::default()).await.unwrap();
        let shared = server.shared.clone();
        let addr = server.local_addr().unwrap();
        let (_stop, rx) = oneshot::channel::<()>();
        tokio::spawn(server.run(async {
            let _ = rx.await;
        }));
        let mut crawler = login_and_join(addr, "Crawler").await;
        let mut watcher = login_and_join(addr, "Watcher").await;
        let stone = shared.world.blocks().state_of("stone").unwrap();
        shared.edit_many(&[((3, -59, 0), stone)]);
        let step = |x: f64| {
            let mut body = Vec::new();
            body.write_f64(x);
            body.write_f64(-60.0);
            body.write_f64(0.5);
            body.write_u8(1);
            body
        };
        // Waits for a Set Entity Data that gives this pose.
        async fn wait_for(watcher: &mut TcpStream, want: i32) {
            let mut wanted = Vec::new();
            titan_protocol::Encode::encode(&SetEntityData { entity_id: 0, entries: vec![DataEntry::Pose(want)] }, &mut wanted);
            let wanted = &wanted[1..wanted.len() - 1];
            loop {
                let (_, body) = next_of(watcher, &[SetEntityData::ID]).await;
                if body.windows(wanted.len()).any(|w| w == wanted) {
                    return;
                }
            }
        }
        write_packet(&mut crawler, titan_protocol::packets::play::serverbound::MOVE_PLAYER_POS, &step(1.5)).await.unwrap();
        write_packet(&mut crawler, titan_protocol::packets::play::serverbound::MOVE_PLAYER_POS, &step(3.5)).await.unwrap();
        wait_for(&mut watcher, entity_data::POSE_SWIMMING).await;
        write_packet(&mut crawler, titan_protocol::packets::play::serverbound::MOVE_PLAYER_POS, &step(5.5)).await.unwrap();
        wait_for(&mut watcher, entity_data::POSE_STANDING).await;
    }

    /// With `old_combat` on, a hit is by 1.8's rules: an iron sword deals 1.8's seven, and
    /// a second swing straight after hits as hard as the first.
    #[tokio::test]
    async fn old_combat_hits_by_1_8_rules() {
        use titan_protocol::WriteExt;
        use titan_protocol::packets::play::{SetHealth, SpawnPlayer};
        let server = Server::bind_with_timing(Config { old_combat: "everyone".into(), ..test_config() }, PlayTiming::default()).await.unwrap();
        let addr = server.local_addr().unwrap();
        let (_stop, rx) = oneshot::channel::<()>();
        tokio::spawn(server.run(async {
            let _ = rx.await;
        }));
        let mut alice = login_and_join(addr, "Alice").await;
        let mut bob = login_and_join(addr, "Bob").await;
        let (_, body) = next_of(&mut alice, &[SpawnPlayer::ID]).await;
        let bob_id = titan_protocol::Reader::new(&body).read_varint().unwrap();
        write_packet(&mut bob, titan_protocol::packets::play::serverbound::PLAYER_LOADED, &[]).await.unwrap();
        pick_item(&mut alice, 36, crate::drops::item_named("iron_sword").unwrap()).await;
        select_slot(&mut alice, 0).await;
        // Bob heals nothing back meanwhile.
        command(&mut alice, "gamerule natural_health_regeneration false").await;
        for s in [&mut alice, &mut bob] {
            command(s, "gamemode survival").await;
            wait_for_chat(s, "Survival").await;
        }
        let mut body = Vec::new();
        body.write_varint(bob_id);
        write_packet(&mut alice, titan_protocol::packets::play::serverbound::ATTACK, &body).await.unwrap();
        let (_, health) = next_of(&mut bob, &[SetHealth::ID]).await;
        assert_eq!(titan_protocol::Reader::new(&health).read_f32().unwrap(), 13.0, "seven, not the current game's six");
        // Once Bob can be hurt again, a swing with no wait at all still hits for seven.
        tokio::time::sleep(Duration::from_millis(600)).await;
        write_packet(&mut alice, titan_protocol::packets::play::serverbound::ATTACK, &body).await.unwrap();
        let (_, health) = next_of(&mut bob, &[SetHealth::ID]).await;
        assert_eq!(titan_protocol::Reader::new(&health).read_f32().unwrap(), 6.0);
    }

    #[tokio::test]
    async fn plain_blocks_break_in_survival_and_a_crafting_table_opens() {
        use titan_protocol::packets::play::{BlockUpdate, ContainerSetContent, OpenScreen, SpawnItem};
        let (addr, _shutdown) = start().await;
        let mut s = login_and_join(addr, "Alice").await;
        let item = |n: &str| crate::drops::item_named(n).unwrap();
        // Dirt and a crafting table are plain blocks: no facing, no other properties.
        pick_item(&mut s, 36, item("dirt")).await;
        pick_item(&mut s, 37, item("crafting_table")).await;
        select_slot(&mut s, 0).await;
        right_click(&mut s, (3, -61, 0), 1, 1).await;
        select_slot(&mut s, 1).await;
        right_click(&mut s, (5, -61, 0), 1, 2).await;
        // Right-clicking the table opens the crafting window.
        right_click(&mut s, (5, -60, 0), 1, 3).await;
        let (_, body) = next_of(&mut s, &[OpenScreen::ID]).await;
        let mut r = titan_protocol::Reader::new(&body);
        let (_, menu) = (r.read_varint().unwrap(), r.read_varint().unwrap());
        assert_eq!(menu, 13, "the crafting table menu");
        let (_, body) = next_of(&mut s, &[ContainerSetContent::ID]).await;
        assert_eq!(window_contents(&body).1.len(), 46);
        // In survival the dirt takes 0.75 s by hand, breaks, and drops itself.
        command(&mut s, "gamemode survival").await;
        wait_for_chat(&mut s, "Survival").await;
        dig(&mut s, 0, (3, -60, 0), 4).await;
        tokio::time::sleep(Duration::from_millis(650)).await;
        dig(&mut s, 3, (3, -60, 0), 5).await;
        loop {
            let (_, body) = next_of(&mut s, &[BlockUpdate::ID]).await;
            if block_update(&body) == ((3, -60, 0), 0) {
                break;
            }
        }
        next_of(&mut s, &[SpawnItem::ID]).await;
    }

    #[tokio::test]
    async fn a_client_on_an_older_version_logs_in_through_the_translator() {
        use titan_protocol::WriteExt;
        let (addr, _shutdown) = start().await;
        let mut s = TcpStream::connect(addr).await.unwrap();
        // Minecraft 1.21 is protocol 767: its login start is the name and a UUID.
        handshake(&mut s, addr, 767, Intent::Login).await;
        let mut body = Vec::new();
        body.write_string("Oldie");
        body.write_uuid(uuid::Uuid::from_u128(5));
        write_packet(&mut s, 0x00, &body).await.unwrap();
        // Login success in 1.21's own layout: UUID, name, properties, and its "strict errors" flag.
        let raw = tokio::time::timeout(Duration::from_secs(5), read_packet(&mut s)).await.expect("an answer").unwrap();
        assert_eq!(raw.id, 0x02, "login success, not a disconnect: {:?}", String::from_utf8_lossy(&raw.body));
        let mut r = titan_protocol::Reader::new(&raw.body);
        r.read_uuid().unwrap();
        assert_eq!(r.read_string(16).unwrap(), "Oldie");
        // Acknowledge, and the configuration phase begins: packets keep coming.
        write_packet(&mut s, 0x03, &[]).await.unwrap();
        for _ in 0..3 {
            tokio::time::timeout(Duration::from_secs(5), read_packet(&mut s)).await.expect("configuration packets").unwrap();
        }
    }

    /// A player's own game must be told their skin layers, or they see
    /// their own skin without its outer layer.
    #[tokio::test]
    async fn a_player_is_told_their_own_skin_layers() {
        use titan_protocol::packets::configuration::ClientInformation;
        use titan_protocol::packets::play::{SetEntityData, serverbound};
        let (addr, _shutdown) = start().await;
        let mut s = login_and_join(addr, "Layers").await;
        let info = ClientInformation { language: "en_gb".into(), view_distance: 8, chat_visibility: 0, chat_colors: true, skin_parts: 0x7F, main_hand: 1, text_filtering: false, allow_listing: true, particles: 0 };
        let mut body = Vec::new();
        titan_protocol::Encode::encode(&info, &mut body);
        write_packet(&mut s, serverbound::CLIENT_INFORMATION, &body).await.unwrap();
        loop {
            let raw = tokio::time::timeout(Duration::from_secs(5), read_packet(&mut s)).await.expect("their own entity data").unwrap();
            if raw.id == SetEntityData::ID && raw.body.windows(3).any(|w| w == [16, 0, 0x7F]) {
                break;
            }
        }
    }

    /// A 1.21.4 client does not have 26.4's built-in data, so it must be sent
    /// every registry in full and then make it into the world.
    #[tokio::test]
    async fn a_1_21_4_client_gets_through_configuration_into_the_world() {
        use titan_protocol::WriteExt;
        let (addr, _shutdown) = start().await;
        let mut s = TcpStream::connect(addr).await.unwrap();
        handshake(&mut s, addr, 769, Intent::Login).await;
        let mut body = Vec::new();
        body.write_string("Oldie");
        body.write_uuid(uuid::Uuid::from_u128(5));
        write_packet(&mut s, 0x00, &body).await.unwrap();
        async fn next(s: &mut TcpStream) -> titan_protocol::RawPacket {
            tokio::time::timeout(Duration::from_secs(10), read_packet(s)).await.expect("a packet").expect("the connection stays open")
        }
        assert_eq!(next(&mut s).await.id, 0x02, "login success");
        write_packet(&mut s, 0x03, &[]).await.unwrap();
        // Configuration, with 1.21.4's packet numbers.
        let (mut registries, mut biggest) = (0, 0);
        loop {
            let raw = next(&mut s).await;
            match raw.id {
                0x02 => panic!("disconnected: {}", String::from_utf8_lossy(&raw.body)),
                0x0E => {
                    // "Which packs do you know?" Its own, not the server's.
                    let mut known = Vec::new();
                    known.write_varint(1);
                    known.write_string("minecraft");
                    known.write_string("core");
                    known.write_string("1.21.4");
                    write_packet(&mut s, 0x07, &known).await.unwrap();
                }
                0x07 => {
                    registries += 1;
                    biggest = biggest.max(raw.body.len());
                }
                0x03 => break,
                _ => {}
            }
        }
        assert!(registries >= 10, "{registries} registries");
        assert!(biggest > 5_000, "registries carry their entries in full");
        write_packet(&mut s, 0x03, &[]).await.unwrap();
        // Play: the login packet (0x2C in 1.21.4) and then chunks (0x28).
        let (mut login, mut chunks) = (false, 0);
        while chunks < 9 {
            let raw = next(&mut s).await;
            match raw.id {
                0x1D => panic!("disconnected: {}", String::from_utf8_lossy(&raw.body)),
                0x2C => login = true,
                0x28 => chunks += 1,
                _ => {}
            }
        }
        assert!(login);
    }

    /// A 1.21.4 client does not have 26.4's built-in data, so it must be sent
    /// every registry in full and then make it into the world.
    #[tokio::test]
    async fn a_1_21_4_client_stays_connected() {
        use titan_protocol::WriteExt;
        let (addr, _shutdown) = start().await;
        let mut s = TcpStream::connect(addr).await.unwrap();
        handshake(&mut s, addr, 769, Intent::Login).await;
        let mut body = Vec::new();
        body.write_string("Oldie");
        body.write_uuid(uuid::Uuid::from_u128(5));
        write_packet(&mut s, 0x00, &body).await.unwrap();
        async fn next(s: &mut TcpStream) -> titan_protocol::RawPacket {
            tokio::time::timeout(Duration::from_secs(10), read_packet(s)).await.expect("a packet").expect("the connection stays open")
        }
        assert_eq!(next(&mut s).await.id, 0x02, "login success");
        write_packet(&mut s, 0x03, &[]).await.unwrap();
        // A real game opens configuration with its brand and its settings.
        let mut brand = Vec::new();
        brand.write_string("minecraft:brand");
        brand.write_string("vanilla");
        write_packet(&mut s, 0x02, &brand).await.unwrap();
        let mut info = Vec::new();
        info.write_string("en_gb");
        info.push(12);
        info.write_varint(0);
        info.push(1);
        info.push(0x7F);
        info.write_varint(1);
        info.push(0);
        info.push(1);
        info.write_varint(0);
        write_packet(&mut s, 0x00, &info).await.unwrap();
        // Configuration, with 1.21.4's packet numbers.
        let (mut registries, mut biggest) = (0, 0);
        loop {
            let raw = next(&mut s).await;
            match raw.id {
                0x02 => panic!("disconnected: {}", String::from_utf8_lossy(&raw.body)),
                0x0E => {
                    // "Which packs do you know?" Its own, not the server's.
                    let mut known = Vec::new();
                    known.write_varint(1);
                    known.write_string("minecraft");
                    known.write_string("core");
                    known.write_string("1.21.4");
                    write_packet(&mut s, 0x07, &known).await.unwrap();
                }
                0x07 => {
                    registries += 1;
                    biggest = biggest.max(raw.body.len());
                }
                0x03 => break,
                _ => {}
            }
        }
        assert!(registries >= 10, "{registries} registries");
        assert!(biggest > 5_000, "registries carry their entries in full");
        write_packet(&mut s, 0x03, &[]).await.unwrap();
        // Play: the login packet (0x2C in 1.21.4) and then chunks (0x28).
        let (mut login, mut chunks) = (false, 0);
        // What a real game sends once it is in: its teleport confirmation, where
        // it is, that it has loaded, the end of a tick, chunk speed, inputs, session.
        let mut pos = Vec::new();
        for v in [0.5f64, -60.0, 0.5] { pos.extend_from_slice(&v.to_be_bytes()); }
        pos.extend_from_slice(&0f32.to_be_bytes());
        pos.extend_from_slice(&0f32.to_be_bytes());
        pos.push(1);
        let mut session = Vec::new();
        session.extend_from_slice(&[7u8; 16]);
        session.extend_from_slice(&0i64.to_be_bytes());
        session.write_varint(4);
        session.extend_from_slice(&[1, 2, 3, 4]);
        session.write_varint(4);
        session.extend_from_slice(&[1, 2, 3, 4]);
        for (id, body) in [(0x00, vec![1u8]), (0x1D, pos.clone()), (0x2A, vec![]), (0x0B, vec![]), (0x09, 9f32.to_be_bytes().to_vec()), (0x29, vec![0]), (0x08, session), (0x1D, pos), (0x0B, vec![]), (0x28, vec![1, 0, 0]), (0x26, vec![0])] {
            write_packet(&mut s, id, &body).await.unwrap();
        }
        let started = std::time::Instant::now();
        let mut seen = Vec::new();
        loop {
            let Ok(got) = tokio::time::timeout(Duration::from_secs(3), read_packet(&mut s)).await else { break };
            let raw = match got {
                Ok(raw) => raw,
                Err(e) => panic!("the server closed the connection ({e:?}) after {chunks} chunks; last packets {:02x?}", &seen[seen.len().saturating_sub(12)..]),
            };
            if raw.id == 0x5D { eprintln!("ENTITY DATA after {:02x?}", seen); }
            if started.elapsed() > Duration::from_secs(4) { break; }
            seen.push(raw.id);
            match raw.id {
                0x1D => panic!("disconnected: {}", String::from_utf8_lossy(&raw.body)),
                0x2C => login = true,
                0x28 => chunks += 1,
                _ => {}
            }
        }
        assert!(login);
    }

    /// What a 1.21.4 game says about where it is has to reach the server.
    #[tokio::test]
    async fn a_1_21_4_clients_moves_reach_the_server() {
        use titan_protocol::WriteExt;
        let server = Server::bind_with_timing(test_config(), PlayTiming::default()).await.unwrap();
        let shared = server.shared.clone();
        let addr = server.local_addr().unwrap();
        let (_stop, rx) = oneshot::channel::<()>();
        tokio::spawn(server.run(async {
            let _ = rx.await;
        }));
        let mut s = TcpStream::connect(addr).await.unwrap();
        handshake(&mut s, addr, 769, Intent::Login).await;
        let mut body = Vec::new();
        body.write_string("Oldie");
        body.write_uuid(uuid::Uuid::from_u128(5));
        write_packet(&mut s, 0x00, &body).await.unwrap();
        async fn next(s: &mut TcpStream) -> titan_protocol::RawPacket {
            tokio::time::timeout(Duration::from_secs(10), read_packet(s)).await.expect("a packet").expect("the connection stays open")
        }
        assert_eq!(next(&mut s).await.id, 0x02, "login success");
        write_packet(&mut s, 0x03, &[]).await.unwrap();
        // A real game opens configuration with its brand and its settings.
        let mut brand = Vec::new();
        brand.write_string("minecraft:brand");
        brand.write_string("vanilla");
        write_packet(&mut s, 0x02, &brand).await.unwrap();
        let mut info = Vec::new();
        info.write_string("en_gb");
        info.push(12);
        info.write_varint(0);
        info.push(1);
        info.push(0x7F);
        info.write_varint(1);
        info.push(0);
        info.push(1);
        info.write_varint(0);
        write_packet(&mut s, 0x00, &info).await.unwrap();
        // Configuration, with 1.21.4's packet numbers.
        let (mut registries, mut biggest) = (0, 0);
        loop {
            let raw = next(&mut s).await;
            match raw.id {
                0x02 => panic!("disconnected: {}", String::from_utf8_lossy(&raw.body)),
                0x0E => {
                    // "Which packs do you know?" Its own, not the server's.
                    let mut known = Vec::new();
                    known.write_varint(1);
                    known.write_string("minecraft");
                    known.write_string("core");
                    known.write_string("1.21.4");
                    write_packet(&mut s, 0x07, &known).await.unwrap();
                }
                0x07 => {
                    registries += 1;
                    biggest = biggest.max(raw.body.len());
                }
                0x03 => break,
                _ => {}
            }
        }
        assert!(registries >= 10, "{registries} registries");
        assert!(biggest > 5_000, "registries carry their entries in full");
        write_packet(&mut s, 0x03, &[]).await.unwrap();
        // Play: the login packet (0x2C in 1.21.4) and then chunks (0x28).
        let (mut login, mut chunks) = (false, 0);
        // What a real game sends once it is in: its teleport confirmation, where
        // it is, that it has loaded, the end of a tick, chunk speed, inputs, session.
        let mut pos = Vec::new();
        for v in [2.5f64, -60.0, 0.5] { pos.extend_from_slice(&v.to_be_bytes()); }
        pos.extend_from_slice(&0f32.to_be_bytes());
        pos.extend_from_slice(&0f32.to_be_bytes());
        pos.push(1);
        let mut session = Vec::new();
        session.extend_from_slice(&[7u8; 16]);
        session.extend_from_slice(&0i64.to_be_bytes());
        session.write_varint(4);
        session.extend_from_slice(&[1, 2, 3, 4]);
        session.write_varint(4);
        session.extend_from_slice(&[1, 2, 3, 4]);
        for (id, body) in [(0x00, vec![1u8]), (0x1D, pos.clone()), (0x2A, vec![]), (0x0B, vec![]), (0x09, 9f32.to_be_bytes().to_vec()), (0x29, vec![0]), (0x08, session), (0x1D, pos), (0x0B, vec![]), (0x28, vec![1, 0, 0]), (0x26, vec![0])] {
            write_packet(&mut s, id, &body).await.unwrap();
        }
        let started = std::time::Instant::now();
        let mut seen = Vec::new();
        loop {
            let Ok(got) = tokio::time::timeout(Duration::from_secs(3), read_packet(&mut s)).await else { break };
            let raw = match got {
                Ok(raw) => raw,
                Err(e) => panic!("the server closed the connection ({e:?}) after {chunks} chunks; last packets {:02x?}", &seen[seen.len().saturating_sub(12)..]),
            };
            if raw.id == 0x5D { eprintln!("ENTITY DATA after {:02x?}", seen); }
            if started.elapsed() > Duration::from_secs(4) { break; }
            seen.push(raw.id);
            match raw.id {
                0x1D => panic!("disconnected: {}", String::from_utf8_lossy(&raw.body)),
                0x2C => login = true,
                0x28 => chunks += 1,
                _ => {}
            }
        }
        assert!(login);
        let at = shared.players.positions();
        assert_eq!(at.len(), 1);
        assert!((at[0].0 - 2.5).abs() < 0.01, "the server knows where the player walked to: {:?}", at[0]);
    }

    /// What a client is sent at the spawn point is what the server has there.
    #[tokio::test]
    #[ignore = "slow: several vanilla worlds"]
    async fn the_chunk_a_client_gets_matches_the_servers_blocks() {
        use titan_protocol::WriteExt;
        let mut bad = Vec::new();
        for seed in [3i64, 7, 11, 23, 99, 1234, -5] {
            let server = Server::bind_with_timing(Config { world_type: "vanilla".into(), seed, view_distance: 2, ..test_config() }, PlayTiming::default()).await.unwrap();
            let shared = server.shared.clone();
            let addr = server.local_addr().unwrap();
            let (_stop, rx) = oneshot::channel::<()>();
            tokio::spawn(server.run(async {
                let _ = rx.await;
            }));
            let spawn = shared.world.spawn();
            let (sx, sz) = (spawn.0.floor() as i32, spawn.2.floor() as i32);
            let (lx, lz) = ((sx & 15) as usize, (sz & 15) as usize);
            let mut s = TcpStream::connect(addr).await.unwrap();
            handshake(&mut s, addr, 769, Intent::Login).await;
            let mut body = Vec::new();
            body.write_string("Oldie");
            body.write_uuid(uuid::Uuid::from_u128(5));
            write_packet(&mut s, 0x00, &body).await.unwrap();
            read_packet(&mut s).await.unwrap();
            write_packet(&mut s, 0x03, &[]).await.unwrap();
            loop {
                let raw = tokio::time::timeout(Duration::from_secs(60), read_packet(&mut s)).await.unwrap().unwrap();
                if raw.id == 0x0E {
                    let mut known = Vec::new();
                    known.write_varint(0);
                    write_packet(&mut s, 0x07, &known).await.unwrap();
                }
                if raw.id == 0x03 {
                    break;
                }
            }
            write_packet(&mut s, 0x03, &[]).await.unwrap();
            let mut position = None;
            loop {
                let raw = tokio::time::timeout(Duration::from_secs(60), read_packet(&mut s)).await.unwrap().unwrap();
                if raw.id == 0x42 {
                    let mut r = titan_protocol::Reader::new(&raw.body);
                    r.read_varint().unwrap();
                    position = Some((r.read_f64().unwrap(), r.read_f64().unwrap(), r.read_f64().unwrap()));
                }
                if raw.id != 0x28 {
                    continue;
                }
                let mut r = titan_protocol::Reader::new(&raw.body);
                if (r.read_i32().unwrap(), r.read_i32().unwrap()) != (sx >> 4, sz >> 4) {
                    continue;
                }
                assert_eq!(r.read_u8().unwrap(), 10);
                loop {
                    let ty = r.read_u8().unwrap();
                    if ty == 0 { break; }
                    let n = r.read_u16().unwrap();
                    for _ in 0..n { r.read_u8().unwrap(); }
                    let longs = r.read_i32().unwrap();
                    for _ in 0..longs { r.read_i64().unwrap(); }
                }
                r.read_varint().unwrap();
                let mut column = Vec::new();
                for _ in 0..24 {
                    r.read_u16().unwrap();
                    let bits = r.read_u8().unwrap() as usize;
                    let mut palette = Vec::new();
                    if bits == 0 { palette.push(r.read_varint().unwrap()); } else if bits <= 8 { let n = r.read_varint().unwrap(); for _ in 0..n { palette.push(r.read_varint().unwrap()); } }
                    let n = r.read_varint().unwrap();
                    let longs: Vec<u64> = (0..n).map(|_| r.read_i64().unwrap() as u64).collect();
                    for y in 0..16usize {
                        let i = y * 256 + lz * 16 + lx;
                        column.push(match 64usize.checked_div(bits) {
                            None => palette[0],
                            Some(per) => {
                                let v = (longs[i / per] >> ((i % per) * bits)) & ((1u64 << bits) - 1);
                                if bits <= 8 { palette[v as usize] } else { v as i32 }
                            }
                        });
                    }
                    let bb = r.read_u8().unwrap();
                    if bb == 0 { r.read_varint().unwrap(); } else if bb <= 3 { let n = r.read_varint().unwrap(); for _ in 0..n { r.read_varint().unwrap(); } }
                    let n = r.read_varint().unwrap();
                    for _ in 0..n { r.read_i64().unwrap(); }
                }
                let top_client = column.iter().rposition(|v| *v != 0).map_or(-64, |i| i as i32 - 64);
                let top_server = (-64..320).rev().find(|y| shared.world.block_at(sx, *y, sz).is_some_and(|b| b != 0)).unwrap_or(-64);
                let line = format!("seed {seed}: spawn {spawn:?} sent position {position:?} top block: client {top_client}, server {top_server}");
                eprintln!("{line}");
                if top_client != top_server || position.map(|p| p.1 as i32) != Some(spawn.1 as i32) || !(0..=1).contains(&(spawn.1 as i32 - top_client)) {
                    bad.push(line);
                }
                break;
            }
        }
        assert!(bad.is_empty(), "{}", bad.join("\n"));
    }

    #[tokio::test]
    async fn an_unknown_version_is_refused_and_an_allow_list_is_obeyed() {
        // Protocol 5 (1.7) has no translator.
        let (addr, _shutdown) = start().await;
        let mut s = TcpStream::connect(addr).await.unwrap();
        handshake(&mut s, addr, 5, Intent::Login).await;
        let raw = tokio::time::timeout(Duration::from_secs(5), read_packet(&mut s)).await.expect("an answer").unwrap();
        assert_eq!(raw.id, 0x00, "a login disconnect");
        // Only 26.x allowed: 1.21 is turned away.
        let server = Server::bind_with_timing(Config { allowed_versions: vec!["26.1-26.4".into()], ..test_config() }, PlayTiming::default()).await.unwrap();
        let addr = server.local_addr().unwrap();
        let (_stop, rx) = oneshot::channel::<()>();
        tokio::spawn(server.run(async {
            let _ = rx.await;
        }));
        let mut s = TcpStream::connect(addr).await.unwrap();
        handshake(&mut s, addr, 767, Intent::Login).await;
        use titan_protocol::WriteExt;
        let mut body = Vec::new();
        body.write_string("Oldie");
        body.write_uuid(uuid::Uuid::from_u128(5));
        write_packet(&mut s, 0x00, &body).await.unwrap();
        let raw = tokio::time::timeout(Duration::from_secs(5), read_packet(&mut s)).await.expect("an answer").unwrap();
        assert_eq!(raw.id, 0x00, "a login disconnect");
    }

    /// Measures how long the server takes to answer a block placement.
    /// Run with `cargo test --release -- --ignored --nocapture build_speed`.
    #[tokio::test]
    #[ignore = "measurement"]
    async fn build_speed() {
        use titan_protocol::packets::play::{BlockChangedAck, BlockUpdate};
        let (addr, _shutdown) = start().await;
        let mut s = login_and_join(addr, "Builder").await;
        pick_item(&mut s, 36, 1).await;
        select_slot(&mut s, 0).await;
        let n = 2000;
        let mut worst = Duration::ZERO;
        let started = std::time::Instant::now();
        for i in 0..n {
            let t = std::time::Instant::now();
            // Stone on grass, then dig it out again, in a row of cells away from the player.
            let x = 3 + (i % 4);
            right_click(&mut s, (x, -61, 0), 1, i).await;
            next_of(&mut s, &[BlockChangedAck::ID]).await;
            dig(&mut s, 0, (x, -60, 0), i).await;
            next_of(&mut s, &[BlockChangedAck::ID]).await;
            worst = worst.max(t.elapsed());
        }
        let _ = BlockUpdate::ID;
        println!("{} place+break pairs in {:?} ({:?} each), worst {:?}", n, started.elapsed(), started.elapsed() / n as u32, worst);
    }

    #[tokio::test]
    async fn players_place_and_break_blocks_that_everyone_sees() {
        use titan_protocol::packets::play::{BlockChangedAck, BlockUpdate};
        let (update, ack) = (BlockUpdate::ID, BlockChangedAck::ID);

        let (addr, _shutdown) = start().await;
        let mut alice = login_and_join(addr, "Alice").await;
        let mut bob = login_and_join(addr, "Bob").await;

        // Alice picks stone (item 1) into her first hotbar slot and places it on the grass.
        pick_item(&mut alice, 36, 1).await;
        select_slot(&mut alice, 0).await;
        right_click(&mut alice, (3, -61, 0), 1, 7).await;

        // Alice hears the new block first and then the acknowledgement; Bob hears the block.
        let (id, body) = next_of(&mut alice, &[update, ack]).await;
        assert_eq!(id, update);
        assert_eq!(block_update(&body), ((3, -60, 0), 1));
        // The server then says what the clicked block and its neighbour are, and acknowledges.
        let body = loop {
            let (id, body) = next_of(&mut alice, &[update, ack]).await;
            if id == ack {
                break body;
            }
        };
        assert_eq!(titan_protocol::Reader::new(&body).read_varint().unwrap(), 7);
        let (_, body) = next_of(&mut bob, &[update]).await;
        assert_eq!(block_update(&body), ((3, -60, 0), 1));

        // She breaks it again.
        dig(&mut alice, 0, (3, -60, 0), 8).await;
        let (id, body) = next_of(&mut alice, &[update, ack]).await;
        assert_eq!((id, block_update(&body)), (update, ((3, -60, 0), 0)));
        let (id, body) = next_of(&mut alice, &[update, ack]).await;
        assert_eq!(id, ack);
        assert_eq!(titan_protocol::Reader::new(&body).read_varint().unwrap(), 8);
        let (_, body) = next_of(&mut bob, &[update]).await;
        assert_eq!(block_update(&body), ((3, -60, 0), 0));

        // A click far out of reach is refused: Alice is sent the truth and an ack, Bob nothing.
        right_click(&mut alice, (60, -61, 60), 1, 9).await;
        let (id, body) = next_of(&mut alice, &[update, ack]).await;
        assert_eq!((id, block_update(&body)), (update, ((60, -61, 60), 9)), "the real grass block");
        let (id, _) = next_of(&mut alice, &[update, ack]).await;
        assert_eq!(id, update, "and the empty spot above it");
        let (id, body) = next_of(&mut alice, &[update, ack]).await;
        assert_eq!(id, ack);
        assert_eq!(titan_protocol::Reader::new(&body).read_varint().unwrap(), 9);

        // So is placing with an empty hand (slot 1 holds nothing).
        select_slot(&mut alice, 1).await;
        right_click(&mut alice, (1, -61, 0), 1, 10).await;
        next_of(&mut alice, &[ack]).await;

        // Bob saw none of the refused attempts.
        let mut extra = 0;
        while let Ok(Ok(raw)) = tokio::time::timeout(Duration::from_millis(300), read_packet(&mut bob)).await {
            if raw.id == update {
                extra += 1;
            }
        }
        assert_eq!(extra, 0);
    }

    /// Collects the block updates sent before the next acknowledgement, and the
    /// acknowledged sequence number.
    async fn updates_until_ack(s: &mut TcpStream) -> (Vec<((i32, i32, i32), i32)>, i32) {
        use titan_protocol::packets::play::{BlockChangedAck, BlockUpdate};
        let mut updates = Vec::new();
        loop {
            let (id, body) = next_of(s, &[BlockUpdate::ID, BlockChangedAck::ID]).await;
            if id == BlockChangedAck::ID {
                return (updates, titan_protocol::Reader::new(&body).read_varint().unwrap());
            }
            updates.push(block_update(&body));
        }
    }

    #[tokio::test]
    async fn breaking_and_placing_obey_the_rules() {
        let (addr, _shutdown) = start().await;
        let mut s = login_and_join(addr, "Builder").await;
        pick_item(&mut s, 36, 1).await;
        select_slot(&mut s, 0).await;

        // Placing into an occupied spot changes nothing: the client is told what
        // is really at both the clicked block and the target.
        right_click(&mut s, (0, -62, 0), 1, 1).await; // would target (0,-61,0), already grass
        let (updates, seq) = updates_until_ack(&mut s).await;
        assert_eq!((updates, seq), (vec![((0, -62, 0), 10), ((0, -61, 0), 9)], 1));

        // Clicking on air cannot place against it.
        right_click(&mut s, (0, -50, 0), 1, 2).await;
        let (updates, seq) = updates_until_ack(&mut s).await;
        assert_eq!((updates, seq), (vec![((0, -50, 0), 0), ((0, -49, 0), 0)], 2));

        // Breaking air is refused with a correction.
        dig(&mut s, 0, (0, -50, 0), 3).await;
        assert_eq!(updates_until_ack(&mut s).await, (vec![((0, -50, 0), 0)], 3));

        // Bedrock can be broken in creative.
        dig(&mut s, 0, (0, -64, 0), 4).await;
        assert_eq!(updates_until_ack(&mut s).await, (vec![((0, -64, 0), 0)], 4));

        // Nothing can be placed below the world: only the real clicked block is restated.
        right_click(&mut s, (0, -64, 0), 0, 5).await;
        assert_eq!(updates_until_ack(&mut s).await, (vec![((0, -64, 0), 0)], 5));

        // Aborting and finishing a dig are just acknowledged (with the block restated).
        dig(&mut s, 2, (0, -63, 0), 6).await;
        assert_eq!(updates_until_ack(&mut s).await, (vec![((0, -63, 0), 10)], 6));
        dig(&mut s, 3, (0, -63, 0), 7).await;
        assert_eq!(updates_until_ack(&mut s).await, (vec![((0, -63, 0), 10)], 7));

        // A hotbar selection outside 0..=8 is a protocol violation.
        select_slot(&mut s, 12).await;
        assert!(!next_with_id(&mut s, PlayDisconnect::ID).await.is_empty());
    }

    fn temp_world(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("titan-e2e-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    /// Starts a server that saves into `dir`, returning what is needed to stop it.
    async fn start_saving(
        dir: &std::path::Path,
        autosave_seconds: u64,
    ) -> (SocketAddr, Arc<Shared>, oneshot::Sender<()>, tokio::task::JoinHandle<()>) {
        let config = Config { world_dir: dir.to_owned(), autosave_seconds, ..test_config() };
        let server = Server::bind(config).await.unwrap();
        let addr = server.local_addr().unwrap();
        let shared = server.shared.clone();
        let (tx, rx) = oneshot::channel();
        let handle = tokio::spawn(server.run(async {
            let _ = rx.await;
        }));
        (addr, shared, tx, handle)
    }

    #[tokio::test]
    async fn builds_survive_a_restart() {
        let dir = temp_world("restart");

        // First run: place a stone block, break the grass beside it, then stop.
        let (addr, shared, stop, finished) = start_saving(&dir, 0).await;
        let mut s = login_and_join(addr, "Builder").await;
        pick_item(&mut s, 36, 1).await;
        select_slot(&mut s, 0).await;
        right_click(&mut s, (3, -61, 0), 1, 1).await;
        updates_until_ack(&mut s).await;
        dig(&mut s, 0, (1, -61, 0), 2).await;
        updates_until_ack(&mut s).await;
        assert_eq!(shared.world.block_at(3, -60, 0), Some(1));
        assert!(!crate::layout::land(&dir).join("region").join("r.0.0.mca").exists(), "nothing is written until a save");
        stop.send(()).unwrap();
        finished.await.unwrap(); // shutting down saves
        assert!(crate::layout::land(&dir).join("region").join("r.0.0.mca").exists());

        // Second run, same directory: the changes are still there.
        let (addr, shared, stop, finished) = start_saving(&dir, 0).await;
        assert_eq!(shared.world.edited_chunks(), 0, "saved chunks are read when needed, not at startup");
        assert_eq!(shared.world.block_at(3, -60, 0), Some(1), "the placed stone");
        assert_eq!(shared.world.edited_chunks(), 1);
        assert_eq!(shared.world.block_at(1, -61, 0), Some(0), "the broken grass");
        assert_eq!(shared.world.block_at(5, -61, 5), Some(9), "everything else is the flat world");

        // A player can join the reloaded world as usual.
        let _visitor = login_and_join(addr, "Visitor").await;
        stop.send(()).unwrap();
        finished.await.unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// The window may be gone seconds after it was closed: what was built is on disk by then.
    #[tokio::test]
    async fn what_was_built_is_saved_before_plugins_are_waited_for() {
        let dir = temp_world("first");
        let (_addr, shared, _stop, _finished) = start_saving(&dir, 0).await;
        let sign = shared.world.blocks().state_of("oak_sign").unwrap();
        shared.edit_block((3, -60, 0), sign).unwrap();
        shared.world.entities().create((3, -60, 0), false);
        shared.world.entities().edit((3, -60, 0), true, ["hello", "", "", ""].map(str::to_owned));
        save_first(&shared).await;
        let (_addr, again, stop, finished) = start_saving(&dir, 0).await;
        assert_eq!(again.world.block_at(3, -60, 0), Some(sign));
        assert_eq!(again.world.entities().get((3, -60, 0)).unwrap().front[0], "hello");
        stop.send(()).unwrap();
        finished.await.unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[tokio::test]
    async fn the_world_is_saved_automatically_while_the_server_runs() {
        let dir = temp_world("autosave");
        let (addr, shared, stop, finished) = start_saving(&dir, 1).await;
        let mut s = login_and_join(addr, "Builder").await;
        pick_item(&mut s, 36, 1).await;
        select_slot(&mut s, 0).await;
        right_click(&mut s, (3, -61, 0), 1, 1).await;
        updates_until_ack(&mut s).await;
        assert_eq!(shared.world.edited_chunks(), 1);

        // Within a couple of seconds the autosave has written it, with the server still running.
        let region = crate::layout::land(&dir).join("region").join("r.0.0.mca");
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while !region.exists() && std::time::Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        assert!(region.exists(), "autosave wrote the region while the server was running");

        stop.send(()).unwrap();
        finished.await.unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[tokio::test]
    async fn a_world_that_will_not_load_does_not_stop_the_server() {
        let dir = temp_world("damaged");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("titan.game"), titan_protocol::GAME_VERSION).unwrap();
        std::fs::create_dir_all(crate::layout::land(&dir).join("region")).unwrap();
        std::fs::write(crate::layout::land(&dir).join("region").join("r.0.0.mca"), b"this is not a region file").unwrap();
        let (_addr, shared, stop, finished) = start_saving(&dir, 0).await;
        assert_eq!(shared.world.block_at(0, -61, 0), Some(9), "the damaged file is ignored");
        assert_eq!(shared.world.edited_chunks(), 0);
        assert!(crate::layout::land(&dir).join("region").join("r.0.0.mca.corrupt").exists(), "and kept aside for inspection");
        stop.send(()).unwrap();
        finished.await.unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
    }

    fn settings(skin_parts: u8, main_hand: i32) -> titan_protocol::packets::configuration::ClientInformation {
        titan_protocol::packets::configuration::ClientInformation {
            language: "en_us".into(),
            view_distance: 8,
            chat_visibility: 0,
            chat_colors: true,
            skin_parts,
            main_hand,
            text_filtering: false,
            allow_listing: true,
            particles: 0,
        }
    }

    /// Decodes the entries of a Set Entity Metadata body into `(index, value)` pairs,
    /// where the value is the raw byte or varint.
    fn entity_data(body: &[u8]) -> (i32, Vec<(u8, i32)>) {
        let mut r = titan_protocol::Reader::new(body);
        let entity = r.read_varint().unwrap();
        let mut entries = Vec::new();
        loop {
            let index = r.read_u8().unwrap();
            if index == 0xFF {
                break;
            }
            let serializer = r.read_varint().unwrap();
            let value = if serializer == 0 { i32::from(r.read_u8().unwrap()) } else { r.read_varint().unwrap() };
            entries.push((index, value));
        }
        r.finish().unwrap();
        (entity, entries)
    }

    #[tokio::test]
    async fn players_see_each_others_poses_animations_and_skin_layers() {
        use titan_protocol::WriteExt;
        use titan_protocol::packets::play::{PlayerInput, SetEntityData, SpawnPlayer, SwingAnimation, serverbound};

        let (addr, _shutdown) = start().await;
        // Alice joins with the cape and jacket shown, and is left-handed.
        let (mut alice, _) = login_and_join_with_settings(addr, "Alice", Some(settings(0x03, 0))).await;
        let (mut bob, bob_burst) = login_and_join_with_settings(addr, "Bob", Some(settings(0x7F, 1))).await;

        // Bob's burst already shows Alice as she is: skin layers 0x03 and left-handed.
        let at = bob_burst.iter().position(|p| p.id == SpawnPlayer::ID).expect("alice spawns");
        assert_eq!(bob_burst[at + 1].id, SetEntityData::ID, "her look follows her spawn");
        let (alice_entity, entries) = entity_data(&bob_burst[at + 1].body);
        assert_eq!(entries, [(0, 0), (6, 0), (15, 0), (16, 3)]);

        // Alice is told how Bob looks when he arrives.
        // What a player sees next of Bob (creatures about may send theirs in between).
        async fn data_of(stream: &mut tokio::net::TcpStream, entity: i32) -> (i32, Vec<(u8, i32)>) {
            loop {
                let found = entity_data(&next_with_id(stream, titan_protocol::packets::play::SetEntityData::ID).await);
                if found.0 == entity {
                    return found;
                }
            }
        }
        let spawn = next_with_id(&mut alice, SpawnPlayer::ID).await;
        let bob_entity = titan_protocol::Reader::new(&spawn).read_varint().unwrap();
        let (_, entries) = data_of(&mut alice, bob_entity).await;
        assert_eq!(entries, [(0, 0), (6, 0), (15, 1), (16, 0x7F)]);
        assert_ne!(alice_entity, bob_entity);

        // Bob sneaks: Alice sees the flag and the crouching pose.
        write_packet(&mut bob, serverbound::PLAYER_INPUT, &[PlayerInput::SHIFT]).await.unwrap();
        let (entity, entries) = data_of(&mut alice, bob_entity).await;
        assert_eq!((entity, entries), (bob_entity, vec![(0, 0b10), (6, 5)]));
        // Holding the key down again is not news.
        write_packet(&mut bob, serverbound::PLAYER_INPUT, &[PlayerInput::SHIFT | PlayerInput::FORWARD]).await.unwrap();
        // He lets go and starts sprinting.
        write_packet(&mut bob, serverbound::PLAYER_INPUT, &[PlayerInput::FORWARD]).await.unwrap();
        let (_, entries) = data_of(&mut alice, bob_entity).await;
        assert_eq!(entries, [(0, 0), (6, 0)], "standing up again");
        let mut command = Vec::new();
        command.write_varint(bob_entity);
        command.write_varint(1); // start sprinting
        command.write_varint(0);
        write_packet(&mut bob, serverbound::PLAYER_COMMAND, &command).await.unwrap();
        let (_, entries) = data_of(&mut alice, bob_entity).await;
        assert_eq!(entries, [(0, 0b1000)], "sprinting sets a flag but not the pose");

        // A sprint command for someone else's entity is ignored.
        let mut forged = Vec::new();
        forged.write_varint(alice_entity);
        forged.write_varint(2);
        forged.write_varint(0);
        write_packet(&mut bob, serverbound::PLAYER_COMMAND, &forged).await.unwrap();

        // Bob swings his arm: Alice sees it, Bob is not told about his own swing.
        write_packet(&mut bob, serverbound::PUNCH, &[]).await.unwrap();
        let swing = next_with_id(&mut alice, SwingAnimation::ID).await;
        assert_eq!(swing, [bob_entity as u8, 0, 1, 6], "main hand, ordinary swing");

        // Bob changes his settings in game: he hides his jacket and switches hands.
        let mut change = Vec::new();
        titan_protocol::Encode::encode(&settings(0x40, 0), &mut change);
        write_packet(&mut bob, serverbound::CLIENT_INFORMATION, &change).await.unwrap();
        let (_, entries) = data_of(&mut alice, bob_entity).await;
        assert_eq!(entries, [(15, 0), (16, 0x40)]);

        // About himself Bob hears only his own skin layers and hand; the forged command did nothing to Alice.
        let mut about_bob = 0;
        while let Ok(Ok(raw)) = tokio::time::timeout(Duration::from_millis(200), read_packet(&mut bob)).await {
            // (Creatures about send their own; only what is said about Bob counts.)
            let about = titan_protocol::Reader::new(&raw.body).read_varint().ok() == Some(bob_entity);
            if about && (raw.id == SwingAnimation::ID || raw.id == SetEntityData::ID && entity_data(&raw.body).1.iter().any(|(index, _)| !matches!(index, 15 | 16))) {
                about_bob += 1;
            }
        }
        assert_eq!(about_bob, 0);
    }

    #[tokio::test]
    async fn a_player_who_arrives_later_sees_the_current_pose() {
        use titan_protocol::packets::play::{PlayerInput, SetEntityData, SpawnPlayer, serverbound};

        let (addr, _shutdown) = start().await;
        let (mut alice, _) = login_and_join_with_settings(addr, "Alice", Some(settings(0x7F, 1))).await;
        // Alice crouches before anyone else is there.
        write_packet(&mut alice, serverbound::PLAYER_INPUT, &[PlayerInput::SHIFT]).await.unwrap();
        tokio::time::sleep(Duration::from_millis(100)).await;

        let (_bob, burst) = login_and_join_with_settings(addr, "Bob", None).await;
        let at = burst.iter().position(|p| p.id == SpawnPlayer::ID).unwrap();
        assert_eq!(burst[at + 1].id, SetEntityData::ID);
        let (_, entries) = entity_data(&burst[at + 1].body);
        assert_eq!(entries, [(0, 0b10), (6, 5), (15, 1), (16, 0x7F)], "already crouching when Bob arrives");
    }

    /// A stand-in for Mojang's session server: answers every request with `reply`
    /// (200 and that body, or 204 for `None`) and records the request lines.
    #[cfg(feature = "online")]
    async fn fake_session_server(reply: Option<&'static str>) -> (String, std::sync::Arc<std::sync::Mutex<Vec<String>>>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let log = seen.clone();
        tokio::spawn(async move {
            loop {
                let (mut socket, _) = listener.accept().await.unwrap();
                let log = log.clone();
                tokio::spawn(async move {
                    let mut buf = vec![0u8; 4096];
                    let n = socket.read(&mut buf).await.unwrap_or(0);
                    let text = String::from_utf8_lossy(&buf[..n]).into_owned();
                    log.lock().unwrap().push(text.lines().next().unwrap_or("").to_owned());
                    let response = match reply {
                        Some(body) => format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()),
                        None => "HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n".to_owned(),
                    };
                    let _ = socket.write_all(response.as_bytes()).await;
                });
            }
        });
        (url, seen)
    }

    /// Plays the client's side of online login up to the server's answer.
    /// Returns the digest Mojang is asked about and the first packet read after
    /// the exchange (encrypted when the server accepted the player).
    #[cfg(feature = "online")]
    async fn online_client(addr: SocketAddr, name: &str, tamper: bool) -> (String, titan_protocol::RawPacket) {
        use titan_protocol::crypto::ciphers;
        use titan_protocol::packets::login::{EncryptionResponse, LoginStart, OptionsApplied};
        use titan_protocol::session::{Common, Exchange, decode_public_key, encode_public_key, stream_ivs};
        use titan_protocol::{FrameReader, FrameWriter};
        use tokio::io::AsyncWriteExt;

        let stream = TcpStream::connect(addr).await.unwrap();
        let (read, write) = stream.into_split();
        let (mut reader, mut writer) = (FrameReader::new(read), FrameWriter::new(write));
        let mut out = Vec::new();
        titan_protocol::encode_typed(
            &mut out,
            &Handshake { protocol_version: PROTOCOL_VERSION, server_address: "localhost".into(), server_port: addr.port(), intent: Intent::Login },
        )
        .unwrap();
        titan_protocol::encode_typed(&mut out, &LoginStart { name: name.into(), uuid: uuid::Uuid::nil() }).unwrap();
        writer.write_all(&out).await.unwrap();

        let request = reader.next_packet().await.unwrap();
        assert_eq!(request.id, 1, "a key request");
        let mut r = titan_protocol::Reader::new(&request.body);
        let salt = r.read_i64().unwrap();
        assert_eq!(r.read_string(20).unwrap(), "server");
        let key_len = r.read_varint().unwrap() as usize;
        let server_key = decode_public_key(r.read_bytes(key_len).unwrap()).expect("an X25519 key");
        assert!(r.read_bool().unwrap(), "the client is asked to authenticate");

        let common = Common { protocol: PROTOCOL_VERSION, salt, authentication_requested: true };
        let exchange = Exchange::new([0x42; 32], name, false, common);
        let keys = exchange.derive(&server_key, "server");
        let mut signature = keys.integrity_digest();
        if tamper {
            signature[0] ^= 1;
        }
        let response = EncryptionResponse { public_key: encode_public_key(&exchange.public_key()), signature };
        let mut out = Vec::new();
        titan_protocol::encode_typed(&mut out, &response).unwrap();
        writer.write_all(&out).await.unwrap();
        writer.flush().await.unwrap();

        let next = reader.next_packet().await.unwrap();
        if next.id != 6 {
            return (keys.authentication_digest(), next);
        }
        assert_eq!(next.body, [1], "encryption is to be switched on");
        let mut out = Vec::new();
        titan_protocol::encode_typed(&mut out, &OptionsApplied).unwrap();
        writer.write_all(&out).await.unwrap();
        writer.flush().await.unwrap();
        let (to_client, to_server) = stream_ivs(&keys.integrity_digest());
        let (encrypt, decrypt) = ciphers(&keys.b_to_a, &to_server, &keys.a_to_b, &to_client);
        writer.enable_encryption(encrypt);
        reader.enable_encryption(decrypt);
        let answer = reader.next_packet().await.unwrap();
        (keys.authentication_digest(), answer)
    }

    /// Logs in to a server that sits behind a proxy, answering its question
    /// about who the player is with `answer` (the data of a login plugin answer).
    async fn forwarded_login(answer: Option<Vec<u8>>) -> titan_protocol::RawPacket {
        let config = Config { forwarding_secret: "s3cret".to_owned(), ..test_config() };
        let server = Server::bind_with_timing(config, PlayTiming::default()).await.unwrap();
        let addr = server.local_addr().unwrap();
        tokio::spawn(server.run(std::future::pending()));
        let mut s = TcpStream::connect(addr).await.unwrap();
        send(&mut s, &Handshake { protocol_version: PROTOCOL_VERSION, server_address: "localhost".into(), server_port: addr.port(), intent: Intent::Login }).await;
        send(&mut s, &titan_protocol::packets::login::LoginStart { name: "Typed".into(), uuid: uuid::Uuid::nil() }).await;
        let ask = read_packet(&mut s).await.unwrap();
        assert_eq!(ask.id, 4, "a login plugin request");
        let mut r = titan_protocol::Reader::new(&ask.body);
        let message = r.read_varint().unwrap();
        assert_eq!(r.read_string(64).unwrap(), "velocity:player_info");
        let mut body = Vec::new();
        titan_protocol::WriteExt::write_varint(&mut body, message);
        body.push(u8::from(answer.is_some()));
        body.extend_from_slice(&answer.unwrap_or_default());
        write_packet(&mut s, 2, &body).await.unwrap();
        // A player from outside the local network is compressed: that is said first.
        let mut next = read_packet(&mut s).await.unwrap();
        if next.id == 3 {
            next = read_packet(&mut s).await.unwrap();
        }
        next
    }

    #[tokio::test]
    async fn behind_a_proxy_players_are_who_the_proxy_says() {
        use titan_protocol::forwarding::{Forwarded, answer};
        let player = Forwarded {
            address: "203.0.113.7".to_owned(),
            uuid: uuid::Uuid::from_u128(0x069a79f444e94726a5befca90e38aaf5),
            name: "Notch".to_owned(),
            properties: vec![titan_protocol::packets::login::Property { name: "textures".into(), value: "abc".into(), signature: Some("sig".into()) }],
        };
        // Signed with the shared secret: let in as the player the proxy vouches for.
        let success = forwarded_login(Some(answer(b"s3cret", &[4], &player))).await;
        assert_eq!(success.id, 2, "login success");
        let mut r = titan_protocol::Reader::new(&success.body);
        assert_eq!(r.read_uuid().unwrap(), player.uuid);
        assert_eq!(r.read_string(16).unwrap(), "Notch", "not the name typed at login");
        assert_eq!(r.read_varint().unwrap(), 1, "with the skin the proxy passed on");
        // Signed with another secret, or not answered at all: turned away.
        for wrong in [Some(answer(b"guess", &[4], &player)), None] {
            let refused = forwarded_login(wrong).await;
            assert_eq!(refused.id, 0, "a login disconnect");
            assert!(String::from_utf8_lossy(&refused.body).contains("through its proxy"));
        }
    }

    #[cfg(feature = "online")]
    async fn start_online(session_server: String) -> SocketAddr {
        let config = Config { online_mode: true, session_server, ..test_config() };
        let server = Server::bind_with_timing(config, PlayTiming::default()).await.unwrap();
        let addr = server.local_addr().unwrap();
        tokio::spawn(server.run(std::future::pending()));
        addr
    }

    #[cfg(feature = "online")]
    #[tokio::test]
    async fn online_login_encrypts_verifies_and_uses_the_real_profile() {
        let (url, seen) = fake_session_server(Some(
            r#"{"id":"069a79f444e94726a5befca90e38aaf5","name":"Notch","properties":[{"name":"textures","value":"VEVYVFVSRVM=","signature":"c2ln"}]}"#,
        ))
        .await;
        let addr = start_online(url).await;
        let (digest, answer) = online_client(addr, "notch", false).await;
        assert_eq!(answer.id, 2, "login success, readable only through the cipher");
        let mut r = titan_protocol::Reader::new(&answer.body);
        assert_eq!(r.read_uuid().unwrap().to_string(), "069a79f4-44e9-4726-a5be-fca90e38aaf5");
        assert_eq!(r.read_string(16).unwrap(), "Notch", "the name Mojang knows, not the one typed");
        assert_eq!(r.read_varint().unwrap(), 1, "one profile property");
        assert_eq!(r.read_string(64).unwrap(), "textures");
        assert_eq!(r.read_string(32767).unwrap(), "VEVYVFVSRVM=");
        assert!(r.read_bool().unwrap());
        assert_eq!(r.read_string(1024).unwrap(), "c2ln");
        r.read_uuid().unwrap();
        assert_eq!(r.read_u8().unwrap(), 0, "compression is off in this test server");

        let line = seen.lock().unwrap()[0].clone();
        assert!(line.starts_with("GET /session/minecraft/hasJoined?username=notch&serverId="), "{line}");
        assert!(line.contains(&format!("serverId={digest} ")), "{line} should carry {digest}");
    }

    #[cfg(feature = "online")]
    #[tokio::test]
    async fn online_login_refuses_players_mojang_does_not_know() {
        let (url, _) = fake_session_server(None).await;
        let addr = start_online(url).await;
        let (_, answer) = online_client(addr, "Impostor", false).await;
        assert_eq!(answer.id, 0, "a login disconnect");
        let text = String::from_utf8_lossy(&answer.body).into_owned();
        assert!(text.contains("verify"), "{text}");
    }

    #[cfg(feature = "online")]
    #[tokio::test]
    async fn online_login_refuses_a_bad_signature() {
        let (url, seen) = fake_session_server(None).await;
        let addr = start_online(url).await;
        let (_, answer) = online_client(addr, "Cheat", true).await;
        assert_eq!(answer.id, 0, "refused before Mojang is even asked");
        assert!(seen.lock().unwrap().is_empty());
    }

    #[cfg(not(feature = "online"))]
    #[tokio::test]
    async fn online_mode_needs_a_build_that_includes_it() {
        let config = Config { online_mode: true, ..test_config() };
        let err = Server::bind_with_timing(config, PlayTiming::default()).await.err().expect("refused");
        assert!(err.to_string().contains("no-default-features"), "{err}");
    }

    #[tokio::test]
    async fn a_water_bucket_pours_where_the_player_looks_and_the_water_flows() {
        use titan_protocol::WriteExt;
        use titan_protocol::packets::play::serverbound::USE_ITEM;
        use titan_protocol::packets::play::BlockUpdate;

        let (addr, _shutdown) = start().await;
        let mut alice = login_and_join(addr, "Alice").await;
        pick_item(&mut alice, 36, 1152).await; // water bucket
        select_slot(&mut alice, 0).await;
        // Straight down from the spawn point: the water lands in the player's own cell.
        let mut body = Vec::new();
        body.write_varint(0); // main hand
        body.write_varint(5); // sequence
        body.write_f32(0.0);
        body.write_f32(90.0);
        write_packet(&mut alice, USE_ITEM, &body).await.unwrap();
        let (_, update) = next_of(&mut alice, &[BlockUpdate::ID]).await;
        assert_eq!(block_update(&update), ((0, -60, 0), 89), "a water source");
        // The tick loop spreads it: a neighbouring cell becomes flowing water (level 1).
        let mut flowing = false;
        for _ in 0..40 {
            let (_, body) = tokio::time::timeout(
                Duration::from_secs(3),
                next_of(&mut alice, &[titan_protocol::packets::play::SectionBlocksUpdate::ID]),
            )
            .await
            .expect("the water keeps flowing");
            let mut r = titan_protocol::Reader::new(&body);
            r.read_i64().unwrap();
            for _ in 0..r.read_varint().unwrap() {
                let (mut value, mut shift) = (0i64, 0);
                loop {
                    let byte = r.read_u8().unwrap();
                    value |= i64::from(byte & 0x7F) << shift;
                    shift += 7;
                    if byte & 0x80 == 0 {
                        break;
                    }
                }
                flowing |= value >> 12 == 90; // flowing water, level 1
            }
            if flowing {
                break;
            }
        }
        assert!(flowing, "flowing water level 1 appeared");
    }

    #[tokio::test]
    async fn server_health_commands_answer() {
        use titan_protocol::WriteExt;
        use titan_protocol::packets::play::serverbound::CHAT_COMMAND;

        let (addr, _shutdown) = start().await;
        let mut alice = login_and_join(addr, "Alice").await;
        for (command, expect) in [("tps", "Last 1m, 5m, 15m"), ("mspt", "Last 5s"), ("lag", "Server health"), ("version", "Titan"), ("ping", "ping")] {
            let mut body = Vec::new();
            body.write_string(command);
            write_packet(&mut alice, CHAT_COMMAND, &body).await.unwrap();
            let reply = wait_for_chat(&mut alice, expect).await;
            assert!(reply.contains(expect), "/{command}: {reply}");
        }
    }

    #[tokio::test]
    async fn fill_reaches_everyone_as_one_packet_per_section() {
        use titan_protocol::WriteExt;
        use titan_protocol::packets::play::SectionBlocksUpdate;
        use titan_protocol::packets::play::serverbound::CHAT_COMMAND;

        let (addr, _shutdown) = start().await;
        let mut alice = login_and_join(addr, "Alice").await;
        let mut bob = login_and_join(addr, "Bob").await;
        let mut body = Vec::new();
        body.write_string("fill 5 -60 5 7 -58 7 stone");
        write_packet(&mut alice, CHAT_COMMAND, &body).await.unwrap();
        let (_, update) = next_of(&mut bob, &[SectionBlocksUpdate::ID]).await;
        let mut r = titan_protocol::Reader::new(&update);
        let packed = r.read_i64().unwrap();
        assert_eq!((packed >> 42, (packed >> 20) & 0x3F_FFFF, (packed << 44) >> 44), (0, 0, -4));
        assert_eq!(r.read_varint().unwrap(), 27, "a 3x3x3 box in one section");
        let reply = wait_for_chat(&mut alice, "Changed").await;
        assert!(reply.contains("27"), "{reply}");
    }

    #[tokio::test]
    async fn players_show_on_each_others_locator_bars_and_advancements_are_told() {
        use titan_protocol::packets::play::TrackedWaypoint;
        let (addr, _shutdown) = start().await;
        let mut alice = login_and_join(addr, "Alice").await;
        let _bob = login_and_join(addr, "Bob").await;
        let shown = next_with_id(&mut alice, TrackedWaypoint::ID).await;
        // Added, by an id, in the default style, no colour, by the block.
        assert_eq!((shown[0], shown[1]), (0, 1));
        assert_eq!(&shown[18..18 + 18], b"\x11minecraft:default");
        assert_eq!(&shown[36..38], [0, 1]);
        drop(_bob);
        let gone = next_with_id(&mut alice, TrackedWaypoint::ID).await;
        assert_eq!(gone[0], 1);
    }

    #[tokio::test]
    async fn commands_reply_only_to_the_sender() {
        use titan_protocol::WriteExt;
        use titan_protocol::packets::play::serverbound::CHAT_COMMAND;

        let (addr, _shutdown) = start().await;
        let mut alice = login_and_join(addr, "Alice").await;
        let mut bob = login_and_join(addr, "Bob").await;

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
    async fn a_server_may_keep_out_of_lists_refuse_transfers_and_force_a_game_mode() {
        let config = Config { server_list: false, accept_transfers: false, force_gamemode: true, default_gamemode: "adventure".into(), rate_limit: 30, ..test_config() };
        let server = Server::bind_with_timing(config, PlayTiming::default()).await.unwrap();
        let (addr, shared) = (server.local_addr().unwrap(), server.shared.clone());
        tokio::spawn(server.run(std::future::pending()));
        // Neither list gets a word.
        let mut s = TcpStream::connect(addr).await.unwrap();
        handshake(&mut s, addr, PROTOCOL_VERSION, Intent::Status).await;
        assert!(read_packet(&mut s).await.is_err());
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let mut old = TcpStream::connect(addr).await.unwrap();
        let _ = old.write_all(&[0xFE, 0x01]).await;
        let mut heard = Vec::new();
        let _ = tokio::time::timeout(Duration::from_secs(1), old.read_to_end(&mut heard)).await;
        assert!(heard.is_empty());
        let mut s = TcpStream::connect(addr).await.unwrap();
        handshake(&mut s, addr, PROTOCOL_VERSION, Intent::Transfer).await;
        assert!(String::from_utf8_lossy(&read_packet(&mut s).await.unwrap().body).contains("does not accept transfers"));
        let mut amy = login_and_join(addr, "Amy").await;
        let mode = || shared.players.game_mode_of(shared.players.uuid_of("Amy").unwrap().0);
        assert_eq!(mode(), Some(2));
        // `/defaultgamemode` puts those who are on in it too.
        run_console_command(&shared, "defaultgamemode creative");
        assert_eq!(mode(), Some(1));
        // More packets than are allowed.
        for i in 0..400 {
            if write_packet(&mut amy, titan_protocol::packets::play::serverbound::CHUNK_BATCH_RECEIVED, &1.0f32.to_be_bytes()).await.is_err() {
                break;
            }
            if i % 20 == 0 {
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        }
        assert!(!next_with_id(&mut amy, PlayDisconnect::ID).await.is_empty());
    }

    #[tokio::test]
    async fn spam_is_dropped_then_punished_and_others_never_see_it() {
        let (addr, _shutdown) = start().await;
        let mut spammer = login_and_join(addr, "Spammer").await;
        let mut witness = login_and_join(addr, "Witness").await;

        // Fire 40 messages as fast as possible: the tenth is one too many.
        for i in 0..40 {
            let (id, body) = chat_packet(&format!("spam{i}"));
            if write_packet(&mut spammer, id, &body).await.is_err() {
                break;
            }
        }

        // The spammer is disconnected.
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
        assert_eq!(seen, 9, "exactly the burst allowance reaches other players");
    }

    #[tokio::test]
    async fn duplicate_names_and_full_servers_are_refused() {
        use titan_protocol::packets::login::{LoginDisconnect, LoginStart};

        let config = Config { max_players: 1, ..test_config() };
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
        // (A second of twenty ticks, here of five milliseconds.)
        let config = Config { pause_when_empty_seconds: 1, ..test_config() };
        let server = Server::bind_with_timing(config, timing).await.unwrap();
        let addr = server.local_addr().unwrap();
        let shared = server.shared.clone();
        let (_tx, rx) = oneshot::channel::<()>();
        tokio::spawn(server.run(async {
            let _ = rx.await;
        }));

        tokio::time::sleep(Duration::from_millis(600)).await;
        assert_eq!(shared.world_ticks(), 20, "it rests a second after the last player");

        let s = login_and_join(addr, "Waker").await;
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert!(shared.world_ticks() > 25, "ticking with a player: {}", shared.world_ticks());

        drop(s);
        tokio::time::sleep(Duration::from_millis(600)).await;
        let parked = shared.world_ticks();
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!(shared.world_ticks(), parked, "parked again after the player left");
    }

    #[tokio::test]
    async fn client_without_the_core_pack_is_sent_the_registries_in_full() {
        use titan_protocol::packets::configuration::{KnownPack, KnownPacksRequest, KnownPacksResponse, REGISTRY_DATA_ID};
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
        let first = read_packet(&mut s).await.unwrap();
        assert_eq!(first.id, REGISTRY_DATA_ID);
        assert!(first.body.len() > 5_000, "biomes, written out");
    }

    #[tokio::test]
    async fn wrong_protocol_version_is_told_why() {
        use titan_protocol::packets::login::LoginDisconnect;

        // With other versions switched off in the config.
        let server = Server::bind_with_timing(Config { multiversion: false, ..test_config() }, PlayTiming::default()).await.unwrap();
        let addr = server.local_addr().unwrap();
        let (_shutdown, rx) = oneshot::channel::<()>();
        tokio::spawn(server.run(async {
            let _ = rx.await;
        }));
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
