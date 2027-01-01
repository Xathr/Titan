//! A player's time on the proxy: passing packets between their game and the
//! server they are on, and moving them from one server to another.
//!
//! Each player is one task. It waits on both connections at once and hands
//! whole frames from one to the other as they arrive, without decoding them.
//! A handful of packets are read on the way (see `ids`): those that change
//! the phase of the protocol, the ones a move between servers has to clean up
//! after, and the commands and plugin messages meant for the proxy itself.
//!
//! Moving a player works the way the game allows from 1.20.2: the proxy logs
//! in to the new server on the player's behalf, then tells their game to go
//! back to the configuration phase. Once the game says it has, the new
//! server configures it and sends it into its world as if it had just joined.
//! Older games have no configuration phase: see `legacy` for how they are moved.

use std::sync::Arc;
use std::time::{Duration, Instant};

use titan_protocol::{Reader, WriteExt};
use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};
use tokio::task::JoinHandle;

use crate::backend::{self, Backend, ConnectError};
use crate::client::Client;
use crate::ids::Ids;
use crate::state::{Control, Identity, Player, Proxy};
use crate::text;
use crate::wire::{Inbound, Outbound, passes_as_is};
use crate::{debug, info, warn};

/// In the newest version of the game: the question of what may be typed next, and its answer.
const S_SUGGEST: i32 = 0x0F;
const C_SUGGEST: i32 = 0x10;
/// And there: the packet that puts the game in a world, whose first number is the player's
/// entity id, and that of a sound that follows an entity.
const PLAY_LOGIN: i32 = 0x33;
const PLAY_ENTITY_SOUND: i32 = 0x77;

/// Tab-list and resource-pack packet numbers of the newest game (26.4.1), which
/// `Ids` does not carry. Only used when the player speaks that version.
const PLAY_TAB_REMOVE: i32 = 0x47;
const PLAY_TAB_UPDATE: i32 = 0x48;
const PLAY_PACK_PUSH: i32 = 0x53;
const PLAY_PACK_RESPONSE: i32 = 0x32;
const CONFIG_PACK_PUSH: i32 = 0x09;
const CONFIG_PACK_RESPONSE: i32 = 0x06;

/// Channels on which a proxy plugin may look at (and suppress) tab-list and
/// resource-pack packets before they reach the other side. The body is the
/// packet's own body, so `on_plugin_message` can decide whether to pass it on.
const TAB_CHANNEL: &str = "titan:tab_list";
const PACK_CHANNEL: &str = "titan:resource_pack";

/// How long a player may be between servers before they are let go.
const LIMBO: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    Configuration,
    Play,
}

/// The player's game has gone (or must go): the session is over.
struct Gone;

type Connecting = JoinHandle<Result<Backend, ConnectError>>;

struct Session {
    proxy: Arc<Proxy>,
    player: Arc<Player>,
    who: Arc<Identity>,
    ids: &'static Ids,
    client_in: Inbound,
    client_out: Outbound,
    control: UnboundedReceiver<Control>,
    /// The server the player is on.
    backend: Option<Backend>,
    /// A server the player is logged in to and will be on as soon as their
    /// game has gone back to the configuration phase.
    next: Option<Backend>,
    /// A server being connected to.
    pending: Option<(String, Connecting)>,
    /// The phase the player's game is in.
    phase: Phase,
    /// The game has been told to go back to configuration and has not yet said it has.
    reconfiguring: bool,
    /// What was wrong with what the player's game sent, if that is what ends the session.
    fault: Option<String>,
    /// Writing to the server failed; it is dealt with once the frames in hand are.
    broken: bool,
    /// Boss bars the current server is showing: they outlast a move unless removed.
    bars: Vec<[u8; 16]>,
    /// The game's settings and brand as it last sent them, for the next server.
    settings: Option<Vec<u8>>,
    brand: Option<Vec<u8>>,
    /// Servers that failed since the player was last on one.
    tried: Vec<String>,
    /// Since when the player has been on no server.
    limbo: Option<Instant>,
    /// How many more large packets from the server to look into for its list of
    /// commands, which comes early and can be large. Chunks, which follow, are not looked into.
    commands_watch: u32,
    /// The game is older than 1.20.2: always in play, moved with a join packet.
    legacy: bool,
    /// The game has been put in a world (by its first server's join packet).
    spawned: bool,
    /// Who the current server has put on the player list (games before 1.20.2).
    listed: Vec<uuid::Uuid>,
    /// The current server's last keep-alive (games before 1.20.2): the game's
    /// answer goes on only if it matches, so a late answer to the old server's
    /// does not get the player thrown off the new one.
    last_ping: Option<Vec<u8>>,
    /// The server the player was last on, for plugins' `on_switch`.
    previous: String,
    /// What the player was told before they could be shown it.
    held_chat: Vec<String>,
    /// The server's list of commands as it came, where plugins say who may use what: the
    /// proxy's are put in again when that changes.
    tree: Option<Vec<u8>>,
    /// The player's entity id on their server (newest games).
    entity: Option<i32>,
}

/// Serves a player who is through login until they leave.
pub async fn run(client: Client, proxy: Arc<Proxy>) {
    let Some(ids) = crate::ids::for_protocol(client.identity.protocol) else { return };
    let who = Arc::new(client.identity);
    let legacy = crate::ids::before_configuration(who.protocol);
    let (tx, control) = unbounded_channel();
    let player = Arc::new(Player::new(who.clone(), tx));
    proxy.join(player.clone());
    let version = match who.translated_from {
        Some(from) => format!("{}, translated", titan_multiversion::proto::version::Version { protocol: from }.name()),
        None => crate::ids::version_name(who.protocol).to_owned(),
    };
    info!("§a+ §f{}§r joined from {}§7 (Minecraft {version}, {} online)", who.name, who.addr.ip(), proxy.online());
    proxy.plugins.on_join(&proxy, &who.name);
    let _slot = client.slot;
    let _here = client.here;
    let mut session = Session {
        proxy: proxy.clone(),
        player: player.clone(),
        who,
        ids,
        client_in: client.inbound,
        client_out: client.outbound,
        control,
        backend: None,
        next: None,
        pending: None,
        phase: if legacy { Phase::Play } else { Phase::Configuration },
        reconfiguring: false,
        fault: None,
        broken: false,
        bars: Vec::new(),
        settings: None,
        brand: None,
        tried: Vec::new(),
        limbo: Some(Instant::now()),
        commands_watch: 0,
        legacy,
        spawned: false,
        listed: Vec::new(),
        last_ping: None,
        previous: String::new(),
        held_chat: Vec::new(),
        tree: None,
        entity: None,
    };
    session.serve().await;
    if let Some(fault) = session.fault.take() {
        warn!("§c! §f{}§r was disconnected: what their game sent could not be read ({fault})", session.who.name);
        let reason = text::component(session.who.protocol, &format!("What your game sent could not be read: {fault}"));
        session.disconnect(&reason).await;
    }
    if let Some((_, connecting)) = session.pending.take() {
        connecting.abort();
    }
    proxy.leave(&player);
    info!("§c- §f{}§r left§7 ({} online)", session.who.name, proxy.online());
    proxy.plugins.on_leave(&proxy, &session.who.name);
    crate::java::left(session.who.uuid);
    // (The server behind is let go of at once.)
    (session.backend, session.next) = (None, None);
    crate::wire::close(&mut session.client_in, &mut session.client_out).await;
}

async fn fill(backend: &mut Option<Backend>) -> std::io::Result<()> {
    backend.as_mut().expect("only polled while there is a server").inbound.fill().await
}

async fn joined(pending: &mut Option<(String, Connecting)>) -> Result<Backend, ConnectError> {
    match (&mut pending.as_mut().expect("only polled while connecting").1).await {
        Ok(done) => done,
        Err(e) => Err(ConnectError::Unreachable(e.to_string())),
    }
}

fn is_bungee_channel(channel: &str) -> bool {
    channel == "bungeecord:main" || channel == "BungeeCord"
}

fn in_list(wanted: &[i32], id: i32) -> bool {
    wanted.contains(&id)
}

/// True for a tab-list packet in a player's version: PlayerInfoUpdate /
/// PlayerInfoRemove (or the single player-info packet before 1.19.3).
fn is_tab_list(protocol: i32, ids: &Ids, id: i32) -> bool {
    id == ids.c_player_info
        || id == ids.c_player_info_remove
        || id == ids.c_player_info_update
        || (protocol == crate::ids::NEWEST && (id == PLAY_TAB_REMOVE || id == PLAY_TAB_UPDATE))
}

/// True for a resource-pack offer from the server in the player's version.
fn is_pack_push(protocol: i32, phase: Phase, id: i32) -> bool {
    protocol == crate::ids::NEWEST
        && (match phase {
            Phase::Play => id == PLAY_PACK_PUSH,
            Phase::Configuration => id == CONFIG_PACK_PUSH,
        })
}

/// True for the game's answer to a resource-pack offer in the player's version.
fn is_pack_response(protocol: i32, phase: Phase, id: i32) -> bool {
    protocol == crate::ids::NEWEST
        && (match phase {
            Phase::Play => id == PLAY_PACK_RESPONSE,
            Phase::Configuration => id == CONFIG_PACK_RESPONSE,
        })
}

/// Gives proxy plugins a look at a tab-list or resource-pack packet, so they may
/// stop it from going on (Velocity's tab list and resource pack strategies).
fn packet_allowed(session: &Session, channel: &str, body: &[u8]) -> bool {
    !session.proxy.plugins.plugin_message(&session.proxy, &session.who.name, channel, body)
}

impl Session {
    async fn serve(&mut self) {
        // A plugin (or the console) may have chosen the first server while the
        // player was still joining: honour that before picking one by the route.
        while let Ok(what) = self.control.try_recv() {
            if self.asked(what).await.is_err() {
                return;
            }
        }
        if self.pending.is_none() {
            match self.candidate() {
                Some(first) => self.begin(first),
                None => return,
            }
        }
        let mut clock = tokio::time::interval(Duration::from_secs(5));
        loop {
            let has_backend = self.backend.is_some();
            let connecting = self.pending.is_some();
            let outcome = tokio::select! {
                read = self.client_in.fill() => match read {
                    Ok(()) => self.client_data().await,
                    Err(_) => Err(Gone),
                },
                read = fill(&mut self.backend), if has_backend => match read {
                    Ok(()) => self.backend_data().await,
                    Err(_) => self.backend_lost(None).await,
                },
                done = joined(&mut self.pending), if connecting => self.connected(done).await,
                asked = self.control.recv() => match asked {
                    Some(what) => self.asked(what).await,
                    None => Err(Gone),
                },
                _ = clock.tick() => {
                    if self.limbo.is_some_and(|since| since.elapsed() > LIMBO) {
                        let message = self.msg(|m| &m.no_server, &[]);
                        self.disconnect(&text::component(self.who.protocol, &message)).await;
                        Err(Gone)
                    } else {
                        Ok(())
                    }
                }
            };
            if outcome.is_err() {
                return;
            }
        }
    }

    // ---- packets from the player's game ----

    fn client_packet_matters(&self, id: i32) -> bool {
        let ids = self.ids;
        match self.phase {
            // (And, from the newest games, a question of what may be typed after a Velocity plugin's command.)
            Phase::Play => in_list(&[ids.s_configuration_acknowledged, ids.s_chat_command, ids.s_chat_command_signed, ids.s_client_information, ids.s_payload, ids.s_keep_alive], id) || (id == S_SUGGEST && self.who.protocol == crate::ids::NEWEST && (crate::java::running() || self.proxy.plugins.completes())) || is_pack_response(self.who.protocol, Phase::Play, id),
            Phase::Configuration => in_list(&[ids.sc_finish, ids.sc_client_information, ids.sc_payload], id) || is_pack_response(self.who.protocol, Phase::Configuration, id),
        }
    }

    /// The player's game sent something that is no packet: the session ends, and they are told.
    fn unreadable(&mut self, e: &std::io::Error) -> Gone {
        self.fault = Some(e.to_string());
        Gone
    }

    async fn client_data(&mut self) -> Result<(), Gone> {
        // Frames that can go to the server as they are, as a stretch of the buffer.
        let mut run: Option<(usize, usize)> = None;
        loop {
            let frame = match self.client_in.next_frame() {
                Ok(Some(frame)) => frame,
                Ok(None) => break,
                Err(e) => return Err(self.unreadable(&e)),
            };
            let peek = match self.client_in.peek(frame, false) {
                Ok(peek) => peek,
                Err(e) => return Err(self.unreadable(&e)),
            };
            if peek.id.is_some_and(|id| self.client_packet_matters(id)) {
                // Whatever came before it goes first, so the order is kept.
                self.flush_to_backend(&mut run).await;
                let (id, body) = match self.client_in.packet(frame) {
                    Ok(packet) => packet,
                    Err(e) => return Err(self.unreadable(&e)),
                };
                if !self.client_packet(id, &body).await? {
                    continue;
                }
            }
            if self.next.is_some() || self.broken {
                // Between servers: there is nobody to tell.
                continue;
            }
            let Some(backend) = self.backend.as_mut() else { continue };
            if passes_as_is(self.client_in.compressed, &backend.outbound, peek.size, true) {
                // Frames made here earlier go out before the ones that follow them.
                if backend.outbound.has_queued() || run.is_some_and(|(_, end)| end != frame.start) {
                    self.flush_to_backend(&mut run).await;
                }
                run = Some((run.map_or(frame.start, |(start, _)| start), frame.end));
            } else {
                if run.is_some() {
                    self.flush_to_backend(&mut run).await;
                }
                if let Some(backend) = self.backend.as_mut() {
                    if let Err(e) = backend.outbound.queue_converted(&self.client_in.buf[frame.body..frame.end], self.client_in.compressed) {
                        return Err(self.unreadable(&e));
                    }
                }
            }
        }
        self.flush_to_backend(&mut run).await;
        self.client_in.release();
        self.flush_client().await?;
        if self.broken {
            return self.backend_lost(None).await;
        }
        Ok(())
    }

    /// Writes the stretch of the player's frames in hand, and anything queued, to the server.
    async fn flush_to_backend(&mut self, run: &mut Option<(usize, usize)>) {
        let stretch = run.take();
        let Some(backend) = self.backend.as_mut() else { return };
        if self.broken {
            return;
        }
        if let Some((start, end)) = stretch {
            if backend.outbound.write_raw(&mut self.client_in.buf[start..end]).await.is_err() {
                self.broken = true;
                return;
            }
        }
        if backend.outbound.flush().await.is_err() {
            self.broken = true;
        }
    }

    /// Deals with a packet from the game that the proxy reads. True if it
    /// should go on to the server as well.
    async fn client_packet(&mut self, id: i32, body: &[u8]) -> Result<bool, Gone> {
        let ids = self.ids;
        match self.phase {
            Phase::Play => {
                if id == ids.s_configuration_acknowledged {
                    if !self.reconfiguring {
                        return Ok(true);
                    }
                    self.reconfiguring = false;
                    self.phase = Phase::Configuration;
                    return match self.next.take() {
                        // The proxy asked for it: the old server is gone and the new one takes over.
                        Some(next) => self.install(next).await.map(|()| false),
                        None => Ok(true),
                    };
                }
                if self.next.is_some() {
                    return Ok(false);
                }
                // How the game answered a resource-pack offer: proxy plugins see
                // it and may stop it from reaching the server.
                if is_pack_response(self.who.protocol, Phase::Play, id) {
                    return Ok(packet_allowed(self, PACK_CHANNEL, body));
                }
                if id == ids.s_keep_alive {
                    return Ok(self.last_ping.as_deref() == Some(body));
                }
                if id == ids.s_client_information {
                    self.settings = Some(body.to_vec());
                    return Ok(true);
                }
                // What may be typed next: a Velocity plugin's command is the plugin's to answer, any other the server's.
                if id == S_SUGGEST && self.who.protocol == crate::ids::NEWEST && !in_list(&[ids.s_chat_command, ids.s_chat_command_signed, ids.s_payload, ids.s_keep_alive, ids.s_configuration_acknowledged], id) {
                    let mut r = Reader::new(body);
                    let (Ok(asked), Ok(typed)) = (r.read_varint(), r.read_string(32500)) else { return Ok(true) };
                    let line = typed.strip_prefix('/').unwrap_or(&typed);
                    if !line.contains(' ') {
                        return Ok(true);
                    }
                    let proxy = self.proxy.clone();
                    let java = crate::java::owns(line.split(' ').next().unwrap_or(""));
                    let admin = self.is_admin();
                    let Some(mut fit) = tokio::task::block_in_place(|| if java { Some(crate::java::complete(&proxy, &self.who.name, line)) } else { proxy.plugins.complete(&proxy, &self.who, line, admin) }) else { return Ok(true) };
                    fit.truncate(200);
                    let partial = line.rsplit(' ').next().unwrap_or("").len();
                    let mut out = Vec::new();
                    out.write_varint(asked);
                    out.write_varint((typed.len() - partial) as i32);
                    out.write_varint(partial as i32);
                    out.write_varint(fit.len() as i32);
                    for word in &fit {
                        out.write_string(word);
                        out.push(0); // nothing to say about it
                    }
                    self.client_out.queue(C_SUGGEST, &out);
                    return Ok(false);
                }
                if id == ids.s_payload {
                    let channel = Reader::new(body).read_string(32767).unwrap_or_default();
                    // Older games name their brand in play; each new server needs to hear it.
                    if self.legacy && crate::legacy::is_brand(&channel) {
                        self.brand = Some(body.to_vec());
                    }
                    // A game must not be able to speak to servers in the proxy's name.
                    return Ok(!is_bungee_channel(&channel) && channel != titan_plugins::relay::CHANNEL);
                }
                // A command: up to 1.18.2, a chat message starting with a slash.
                let mut r = Reader::new(body);
                let Ok(line) = r.read_string(32767) else { return Ok(true) };
                let line = match self.who.protocol < 759 {
                    true => match line.strip_prefix('/') {
                        Some(line) => line.to_owned(),
                        None => return Ok(true),
                    },
                    false => line,
                };
                if !self.command(&line).await? {
                    return Ok(true);
                }
                // The signed kind of command also says how many chat messages the game
                // has seen. The server still needs to hear that, or its count goes
                // wrong and it turns the player's later chat away.
                let signed = id == ids.s_chat_command_signed || (761..766).contains(&self.who.protocol);
                if signed {
                    let seen = (|| {
                        r.read_i64().ok()?;
                        r.read_i64().ok()?;
                        for _ in 0..r.read_varint().ok()? {
                            r.read_string(16).ok()?;
                            r.read_bytes(256).ok()?;
                        }
                        r.read_varint().ok()
                    })();
                    if let (Some(seen @ 1..), Some(backend)) = (seen, self.backend.as_mut()) {
                        let mut out = Vec::new();
                        out.write_varint(seen);
                        backend.outbound.queue(ids.s_chat_ack, &out);
                    }
                }
                Ok(false)
            }
            Phase::Configuration => {
                if is_pack_response(self.who.protocol, Phase::Configuration, id) {
                    return Ok(packet_allowed(self, PACK_CHANNEL, body));
                }
                if id == ids.sc_finish {
                    self.phase = Phase::Play;
                    self.player.settle(true);
                } else if id == ids.sc_client_information {
                    self.settings = Some(body.to_vec());
                } else if let Ok(channel) = Reader::new(body).read_string(32767) {
                    if is_bungee_channel(&channel) || channel == titan_plugins::relay::CHANNEL {
                        return Ok(false);
                    }
                    if channel == "minecraft:brand" {
                        self.brand = Some(body.to_vec());
                    }
                }
                Ok(true)
            }
        }
    }

    // ---- packets from the server ----

    async fn backend_data(&mut self) -> Result<(), Gone> {
        let mut run: Option<(usize, usize)> = None;
        loop {
            let (phase, ids, deep, protocol) = (self.phase, self.ids, self.commands_watch > 0, self.who.protocol);
            let Some(backend) = self.backend.as_mut() else { break };
            let found = backend.inbound.next_frame().and_then(|frame| match frame {
                Some(frame) => backend.inbound.peek(frame, deep).map(|peek| Some((frame, peek))),
                None => Ok(None),
            });
            let (frame, peek) = match found {
                Ok(Some(found)) => found,
                Ok(None) => break,
                Err(e) => {
                    debug!("{}: {} sent something unreadable: {e}", self.who.name, backend.name);
                    self.flush_to_client(&mut run).await?;
                    return self.backend_lost(None).await;
                }
            };
            if deep && peek.size > crate::wire::PEEK_LIMIT {
                self.commands_watch -= 1;
            }
            let matters = peek.id.is_some_and(|id| match phase {
                Phase::Play => in_list(&[ids.c_start_configuration, ids.c_boss_event, ids.c_disconnect, ids.c_payload, ids.c_commands, ids.c_join, ids.c_keep_alive], id) || (id == PLAY_LOGIN && protocol == crate::ids::NEWEST) || is_tab_list(protocol, ids, id) || is_pack_push(protocol, phase, id),
                Phase::Configuration => id == ids.cc_disconnect || is_pack_push(protocol, phase, id),
            });
            if matters {
                let Ok((id, body)) = backend.inbound.packet(frame) else {
                    self.flush_to_client(&mut run).await?;
                    return self.backend_lost(None).await;
                };
                self.flush_to_client(&mut run).await?;
                if !self.backend_packet(id, body).await? {
                    continue;
                }
            }
            let Some(backend) = self.backend.as_mut() else { break };
            if passes_as_is(backend.inbound.compressed, &self.client_out, peek.size, false) {
                // Frames made here earlier go out before the ones that follow them.
                if self.client_out.has_queued() || run.is_some_and(|(_, end)| end != frame.start) {
                    self.flush_to_client(&mut run).await?;
                }
                run = Some((run.map_or(frame.start, |(start, _)| start), frame.end));
            } else {
                if run.is_some() {
                    self.flush_to_client(&mut run).await?;
                }
                let Some(backend) = self.backend.as_mut() else { break };
                if self.client_out.queue_converted(&backend.inbound.buf[frame.body..frame.end], backend.inbound.compressed).is_err() {
                    return self.backend_lost(None).await;
                }
            }
        }
        self.flush_to_client(&mut run).await?;
        if let Some(backend) = self.backend.as_mut() {
            backend.inbound.release();
            // Anything the proxy itself had to say to the server (an answer on the plugin channel).
            if backend.outbound.flush().await.is_err() {
                return self.backend_lost(None).await;
            }
        }
        Ok(())
    }

    /// Writes the stretch of the server's frames in hand, and anything queued, to the game.
    async fn flush_to_client(&mut self, run: &mut Option<(usize, usize)>) -> Result<(), Gone> {
        if let (Some((start, end)), Some(backend)) = (run.take(), self.backend.as_mut()) {
            self.client_out.write_raw(&mut backend.inbound.buf[start..end]).await.map_err(|_| Gone)?;
        }
        self.flush_client().await
    }

    async fn flush_client(&mut self) -> Result<(), Gone> {
        self.client_out.flush().await.map_err(|_| Gone)
    }

    /// Deals with a packet from the server that the proxy reads. True if it
    /// should go on to the game as well.
    async fn backend_packet(&mut self, id: i32, body: Vec<u8>) -> Result<bool, Gone> {
        let ids = self.ids;
        if self.phase == Phase::Configuration {
            if is_pack_push(self.who.protocol, Phase::Configuration, id) {
                return Ok(packet_allowed(self, PACK_CHANNEL, &body));
            }
            // Turned out. The reason is already in the form the game reads.
            return self.backend_lost(Some(body)).await.map(|()| false);
        }
        if id == ids.c_disconnect {
            // Turned out. The reason is already in the form the game reads.
            return self.backend_lost(Some(body)).await.map(|()| false);
        }
        if id == ids.c_commands {
            // (The player is in a world now: what they were told before they could see it is shown.)
            for message in std::mem::take(&mut self.held_chat) {
                self.chat(&message);
            }
            // The proxy's own commands go into the list, so the game completes them too.
            self.commands_watch = 0;
            let merged = self.commands_with(&body);
            let passed_on = merged.is_none();
            if let Some(tree) = merged {
                self.client_out.queue(id, &tree);
            }
            self.tree = self.proxy.plugins.commands_change().then_some(body);
            return Ok(passed_on);
        }
        if id == PLAY_LOGIN && self.who.protocol == crate::ids::NEWEST {
            self.entity = Reader::new(&body).read_i32().ok();
            return Ok(true);
        }
        if id == ids.c_join {
            return Ok(self.joined(body));
        }
        if id == ids.c_keep_alive {
            self.last_ping = Some(body);
            return Ok(true);
        }
        if is_tab_list(self.who.protocol, self.ids, id) {
            let change = crate::legacy::list_change(ids, self.who.protocol, id, &body);
            self.listed.retain(|uuid| !change.removed.contains(uuid));
            for uuid in change.added {
                if !self.listed.contains(&uuid) {
                    self.listed.push(uuid);
                }
            }
            // Proxy plugins may keep a server's tab list from reaching the game.
            return Ok(packet_allowed(self, TAB_CHANNEL, &body));
        }
        if is_pack_push(self.who.protocol, Phase::Play, id) {
            // Proxy plugins may allow or suppress a server's resource-pack offer.
            return Ok(packet_allowed(self, PACK_CHANNEL, &body));
        }
        if id == ids.c_start_configuration {
            self.reconfiguring = true;
            self.player.settle(false);
        } else if id == ids.c_boss_event {
            if let Some((bar, rest)) = body.split_first_chunk::<16>() {
                match rest.first() {
                    Some(0) if !self.bars.contains(bar) => self.bars.push(*bar),
                    Some(1) => self.bars.retain(|b| b != bar),
                    _ => {}
                }
            }
        } else if id == ids.c_payload {
            let mut r = Reader::new(&body);
            if let Ok(channel) = r.read_string(32767) {
                let data = r.read_bytes(r.remaining()).unwrap_or_default();
                if channel == titan_plugins::relay::CHANNEL {
                    let server = self.backend.as_ref().map_or_else(String::new, |b| b.name.clone());
                    self.proxy.plugins.on_network_message(&self.proxy, &server, data);
                    return Ok(false);
                }
                if is_bungee_channel(&channel) {
                    self.plugin_request(&channel, data).await?;
                    return Ok(false);
                }
                // Velocity's PluginMessageEvent: a proxy plugin may read or stop
                // a plugin message coming from the server before the game sees it.
                if self.proxy.plugins.plugin_message(&self.proxy, &self.who.name, &channel, data) {
                    return Ok(false);
                }
            }
        }
        Ok(true)
    }

    /// A server's join packet, for a game before 1.20.2. The first is passed
    /// on; one from a server the player was moved to replaces the old
    /// server's world with the new one's. True if it should go on as it is.
    fn joined(&mut self, body: Vec<u8>) -> bool {
        if !self.spawned {
            self.spawned = true;
            return true;
        }
        let ids = self.ids;
        // What the game would keep from the old server.
        for bar in std::mem::take(&mut self.bars) {
            let mut body = bar.to_vec();
            body.push(1);
            self.client_out.queue(ids.c_boss_event, &body);
        }
        if !self.listed.is_empty() {
            let (id, clear) = crate::legacy::list_clear(ids, &std::mem::take(&mut self.listed));
            self.client_out.queue(id, &clear);
        }
        let (id, reset) = crate::legacy::title_reset(ids, self.who.protocol);
        self.client_out.queue(id, &reset);
        match crate::legacy::switch(self.who.protocol, &body) {
            Some((join, respawn)) => {
                self.client_out.queue(ids.c_join, &join);
                self.client_out.queue(ids.c_respawn, &respawn);
            }
            None => {
                debug!("{}: could not read {}'s join packet; passed on as it is", self.who.name, self.backend.as_ref().map_or("", |b| b.name.as_str()));
                self.client_out.queue(ids.c_join, &body);
            }
        }
        // The game said these once, to its first server; the new one needs to hear them.
        if let Some(backend) = self.backend.as_mut() {
            if let Some(settings) = &self.settings {
                backend.outbound.queue(ids.s_client_information, settings);
            }
            if let Some(brand) = &self.brand {
                backend.outbound.queue(ids.s_payload, brand);
            }
        }
        false
    }

    // ---- moving between servers ----

    /// The next server to try for this player, leaving out those that have failed.
    fn candidate(&self) -> Option<String> {
        self.proxy.route(&self.who.host, &self.tried)
    }

    /// Starts connecting to a server, apart from everything else that is going on.
    fn begin(&mut self, name: String) {
        debug!("{}: connecting to {name}", self.who.name);
        let connecting = tokio::spawn(backend::connect(self.proxy.clone(), self.who.clone(), name.clone()));
        self.pending = Some((name, connecting));
    }

    /// One of the proxy's messages, with its `{places}` filled in for this player.
    fn msg(&self, pick: impl Fn(&crate::config::Messages) -> &String, values: &[(&str, &str)]) -> String {
        self.proxy.say(pick, &self.who.name, values)
    }

    /// Chats one of the proxy's messages about a server.
    fn tell(&mut self, pick: impl Fn(&crate::config::Messages) -> &String, server: &str) {
        let message = self.msg(pick, &[("server", server)]);
        self.chat(&message);
    }

    /// Whether the game can be shown chat just now.
    fn can_chat(&self) -> bool {
        self.phase == Phase::Play && !self.reconfiguring
    }

    fn chat(&mut self, message: &str) {
        let component = text::component(self.who.protocol, message);
        self.chat_component(&component);
    }

    fn chat_component(&mut self, component: &[u8]) {
        if self.can_chat() {
            let body = crate::legacy::chat(self.who.protocol, component);
            self.client_out.queue(self.ids.c_system_chat, &body);
        }
    }

    /// Disconnects the game with a reason it will show.
    async fn disconnect(&mut self, component: &[u8]) {
        // Once the game has been told to reconfigure it reads configuration packets.
        let id = if self.phase == Phase::Play && !self.reconfiguring { self.ids.c_disconnect } else { self.ids.cc_disconnect };
        self.client_out.queue(id, component);
        let _ = self.client_out.flush().await;
    }

    fn is_admin(&self) -> bool {
        self.proxy.config().is_admin(&self.who.name, self.who.uuid)
    }

    /// Whether the player may use one of the proxy's own commands: as a plugin that manages
    /// permissions says of `titanproxy.command.<name>`, and otherwise by whether it is for admins.
    fn may_run(&self, name: &str) -> bool {
        self.said_of(name).unwrap_or_else(|| !crate::commands::ADMIN.contains(&name) || self.is_admin())
    }

    fn said_of(&self, name: &str) -> Option<bool> {
        self.proxy.plugins.permissions.has(self.who.uuid, &format!("titanproxy.command.{}", match name {
            "servers" => "server",
            "lobby" => "hub",
            _ => name,
        }))
    }

    /// The server's list of commands with the proxy's and its plugins' put in, if there are any.
    fn commands_with(&self, tree: &[u8]) -> Option<Vec<u8>> {
        let plugins = &self.proxy.plugins;
        let admin = self.is_admin();
        let asks = plugins.completes();
        let mine: Vec<(String, bool)> = plugins.commands().into_iter().filter(|c| plugins.may_use(c, self.who.uuid, admin)).map(|c| (crate::java::owns(&c.name) || asks, c.name)).map(|(asks, name)| (name, asks)).collect();
        crate::commands::with_commands(tree, &self.proxy.config(), admin, &|name| self.may_run(name), self.who.protocol, &mine)
    }

    /// Asks for a move to a server, by name as a person would type it.
    /// `chosen` is for a move the player asked for themselves, which servers
    /// kept for admins refuse; the console and plugins may send anyone anywhere.
    fn move_to(&mut self, wanted: &str, chosen: bool) {
        let config = self.proxy.config();
        // A server, or a group of them: then whichever is up and has the fewest players.
        let Some(place) = config.place_named(wanted).filter(|place| !chosen || config.may_choose(place, self.is_admin())) else {
            return self.tell(|m| &m.unknown_server, wanted);
        };
        if self.pending.is_some() || self.next.is_some() {
            return self.tell(|m| &m.already_moving, "");
        }
        if let Some(current) = self.backend.as_ref().map(|b| &b.name).filter(|current| config.members(place).contains(current)) {
            let current = current.clone();
            return self.tell(|m| &m.already_there, &current);
        }
        let Some(name) = self.proxy.pick(&config, place, &[], true) else {
            return self.tell(|m| &m.unknown_server, wanted);
        };
        self.tell(|m| &m.connecting, &name);
        self.begin(name);
    }

    /// The connection to a server came to something.
    async fn connected(&mut self, done: Result<Backend, ConnectError>) -> Result<(), Gone> {
        let Some((name, _)) = self.pending.take() else { return Ok(()) };
        match done {
            Ok(new) => {
                // The old server sees the player leave.
                self.backend = None;
                self.player.settle(false);
                self.broken = false;
                if self.phase == Phase::Configuration || self.legacy {
                    // An older game goes over at once: the new server's join packet moves it.
                    return self.install(new).await;
                }
                if !self.reconfiguring {
                    // The old server's boss bars would stay on screen for good.
                    for bar in std::mem::take(&mut self.bars) {
                        let mut body = bar.to_vec();
                        body.push(1);
                        self.client_out.queue(self.ids.c_boss_event, &body);
                    }
                    self.client_out.queue(self.ids.c_start_configuration, &[]);
                    self.reconfiguring = true;
                }
                self.next = Some(new);
                self.limbo = Some(Instant::now());
                self.flush_client().await
            }
            Err(error) => {
                info!("§c! §f{}§r could not be put on §b{name}§r: {}", self.who.name, error.plain());
                if self.backend.is_some() {
                    match &error {
                        ConnectError::Refused(json) => {
                            self.tell(|m| &m.connect_refused, &name);
                            let reason = text::component_from_json(self.who.protocol, json);
                            self.chat_component(&reason);
                        }
                        ConnectError::Unreachable(_) => self.tell(|m| &m.connect_failed, &name),
                    }
                    return self.flush_client().await;
                }
                if !self.tried.contains(&name) {
                    self.tried.push(name.clone());
                }
                if let Some(other) = self.candidate() {
                    self.begin(other);
                    return Ok(());
                }
                let reason = match &error {
                    ConnectError::Refused(json) => text::component_from_json(self.who.protocol, json),
                    ConnectError::Unreachable(_) => text::component(self.who.protocol, &self.msg(|m| &m.connect_failed, &[("server", &name)])),
                };
                self.disconnect(&reason).await;
                Err(Gone)
            }
        }
    }

    /// Puts the player on a server they have been logged in to. Their game is
    /// in the configuration phase, which is where the server expects it.
    async fn install(&mut self, mut new: Backend) -> Result<(), Gone> {
        info!("§f{}§r is on §b{}", self.who.name, new.name);
        self.player.set_server(&new.name);
        let from = std::mem::replace(&mut self.previous, new.name.clone());
        self.proxy.plugins.on_switch(&self.proxy, &self.who.name, &from, &new.name);
        self.tried.clear();
        self.limbo = None;
        self.commands_watch = 64;
        self.last_ping = None;
        self.tree = None;
        self.player.settle(self.legacy);
        if self.legacy {
            // The old server's boss bars and player list are taken down when the
            // new server's join packet comes, and its settings and brand go then.
            self.phase = Phase::Play;
        } else {
            self.phase = Phase::Configuration;
            self.bars.clear();
            // The game says these once, when it first logs in; each server needs to hear them.
            if let Some(settings) = &self.settings {
                new.outbound.queue(self.ids.sc_client_information, settings);
            }
            if let Some(brand) = &self.brand {
                new.outbound.queue(self.ids.sc_payload, brand);
            }
        }
        let sent = new.outbound.flush().await;
        self.backend = Some(new);
        if sent.is_err() {
            return self.backend_lost(None).await;
        }
        // What the server has sent already is waiting in its buffer.
        Box::pin(self.backend_data()).await
    }

    /// The server the player was on has gone, or has turned them out (with a
    /// reason, as a component in the form their game reads).
    async fn backend_lost(&mut self, reason: Option<Vec<u8>>) -> Result<(), Gone> {
        self.broken = false;
        let Some(old) = self.backend.take() else { return Ok(()) };
        let name = old.name.clone();
        drop(old);
        self.player.set_server("");
        self.player.settle(false);
        self.limbo = Some(Instant::now());
        info!("§c! §f{}§r {} §b{name}", self.who.name, if reason.is_some() { "was turned out of" } else { "lost the connection to" });
        if self.pending.is_some() {
            // Already on the way somewhere else.
            return Ok(());
        }
        if !self.tried.contains(&name) {
            self.tried.push(name.clone());
        }
        let may_move = reason.is_none() || self.proxy.config().fallback_on_kick;
        match self.candidate().filter(|_| may_move) {
            Some(other) => {
                match &reason {
                    Some(reason) => {
                        self.tell(|m| &m.kicked_from, &name);
                        self.chat_component(reason);
                    }
                    None => self.tell(|m| &m.lost, &name),
                }
                self.tell(|m| &m.moving, &other);
                self.begin(other);
                self.flush_client().await
            }
            None => {
                let reason = reason.unwrap_or_else(|| text::component(self.who.protocol, &self.msg(|m| &m.lost, &[("server", &name)])));
                self.disconnect(&reason).await;
                Err(Gone)
            }
        }
    }

    // ---- things asked of the proxy ----

    /// Something asked from outside: the console, or a plugin on some server.
    async fn asked(&mut self, what: Control) -> Result<(), Gone> {
        match what {
            Control::Connect(name) => self.move_to(&name, false),
            // (Said before the player is in a world, it is kept until they are: a plugin's welcome, say.)
            Control::Chat(message) if !self.can_chat() => {
                if self.held_chat.len() < 32 {
                    self.held_chat.push(message);
                }
            }
            Control::Chat(message) => self.chat(&message),
            Control::ActionBar(message) => {
                if self.can_chat() {
                    let body = crate::legacy::action_bar(self.who.protocol, &text::component(self.who.protocol, &message));
                    self.client_out.queue(self.ids.c_system_chat, &body);
                }
            }
            Control::Title { title, subtitle, times } => {
                if self.can_chat() {
                    let protocol = self.who.protocol;
                    let subtitle = (!subtitle.is_empty()).then(|| text::component(protocol, &subtitle));
                    for (id, body) in crate::legacy::title(self.ids, protocol, &text::component(protocol, &title), subtitle.as_deref(), times) {
                        self.client_out.queue(id, &body);
                    }
                }
            }
            Control::Sound { sound, volume, pitch } => {
                if let (true, Some(entity)) = (self.can_chat() && self.who.protocol == crate::ids::NEWEST, self.entity) {
                    // (By name, with no reach of its own, among the sounds the master volume is for.)
                    let mut out = vec![0];
                    out.write_string(&if sound.contains(':') { sound } else { format!("minecraft:{sound}") });
                    out.extend([0, 0]);
                    out.write_varint(entity);
                    out.write_f32(volume);
                    out.write_f32(pitch);
                    out.write_i64(0);
                    self.client_out.queue(PLAY_ENTITY_SOUND, &out);
                }
            }
            Control::Commands => {
                if let (true, Some(tree)) = (self.can_chat() && self.next.is_none(), &self.tree) {
                    let merged = self.commands_with(tree);
                    let tree = merged.as_deref().unwrap_or(tree);
                    self.client_out.queue(self.ids.c_commands, tree);
                }
            }
            Control::Kick(message) => {
                let reason = text::component(self.who.protocol, &message);
                self.disconnect(&reason).await;
                return Err(Gone);
            }
            Control::ToServer(channel, data) => {
                if let (true, Some(backend)) = (self.can_chat() && self.next.is_none(), self.backend.as_mut()) {
                    let mut body = Vec::with_capacity(channel.len() + data.len() + 2);
                    body.write_string(&channel);
                    body.extend_from_slice(&data);
                    if backend.outbound.send(self.ids.s_payload, &body).await.is_err() {
                        return self.backend_lost(None).await;
                    }
                }
            }
        }
        self.flush_client().await
    }

    /// A command the player typed. True if it was one of the proxy's own.
    async fn command(&mut self, line: &str) -> Result<bool, Gone> {
        // Plugins hear it first; one may stop it, or it may be a plugin's own command.
        let proxy = self.proxy.clone();
        let mut said = Vec::new();
        let taken = proxy.plugins.command(&proxy, self.who.uuid, &self.who.name, line, self.is_admin(), &mut |text| said.push(text));
        for text in said {
            self.chat(&text);
        }
        if taken {
            return Ok(true);
        }
        let mut words = line.split_ascii_whitespace();
        let config = self.proxy.config();
        match words.next().map(str::to_ascii_lowercase).as_deref() {
            // One of the proxy's own a plugin has said they may not use.
            Some(own) if (own == "servers" || crate::config::COMMANDS.contains(&own)) && config.command_on(if own == "servers" { "server" } else { own }) && self.said_of(own) == Some(false) => {
                let message = format!("§cYou may not use /{own}.");
                self.chat(&message);
            }
            Some("server" | "servers") if config.command_on("server") => match words.next() {
                Some(wanted) => {
                    let wanted = wanted.to_owned();
                    self.move_to(&wanted, true);
                }
                None => {
                    let current = self.backend.as_ref().map_or("", |b| b.name.as_str()).to_owned();
                    let admin = self.is_admin();
                    let shown = |name: &String| {
                        let colour = if *name == current { "§a" } else { "§f" };
                        match self.proxy.is_down(name) {
                            true => format!("{colour}{name} §c(offline)"),
                            false => format!("{colour}{name} §7({})", self.proxy.names_on(name).len()),
                        }
                    };
                    let list: Vec<String> = config.servers.keys().filter(|name| config.may_choose(name, admin)).map(shown).collect();
                    let list = list.join("§7, ");
                    self.chat(&format!("§eYou are on §a{current}§e. Servers: {list}"));
                    if !config.groups.is_empty() {
                        self.chat(&format!("§eGroups: §f{}", config.groups.keys().cloned().collect::<Vec<_>>().join("§7, §f")));
                    }
                    self.chat("§7Use /server <name> to move.");
                }
            },
            Some(home @ ("hub" | "lobby")) if config.command_on(home) => {
                let first = config.servers_for(&self.who.host).first().cloned().unwrap_or_default();
                self.move_to(&first, false);
            }
            Some(admin @ ("glist" | "find" | "alert" | "send")) if config.command_on(admin) && self.may_run(admin) => self.admin_command(admin, words.collect()),
            _ => return Ok(false),
        }
        Ok(true)
    }

    /// One of the commands only admins may use.
    fn admin_command(&mut self, command: &str, words: Vec<&str>) {
        let proxy = self.proxy.clone();
        let config = proxy.config();
        match (command, words.as_slice()) {
            ("glist", _) => {
                self.chat(&format!("§e{} players on the proxy", proxy.online()));
                for name in config.servers.keys() {
                    let names = proxy.names_on(name);
                    self.chat(&format!("§b{name} §7({})§f: {}", names.len(), names.join(", ")));
                }
            }
            ("find", [who]) => match proxy.find(who) {
                Some(player) => self.chat(&format!("§f{}§e is on §b{}", player.identity.name, player.server())),
                None => self.chat(&format!("§cNobody called {who} is online.")),
            },
            ("alert", [_, ..]) => {
                let message = words.join(" ");
                for player in proxy.everyone() {
                    player.ask(Control::Chat(proxy.say(|m| &m.alert, &player.identity.name, &[("message", &titan_protocol::text::ampersand(&message))])));
                }
                info!("§d[Proxy] §f{message}§7 (from {})", self.who.name);
            }
            ("send", [who, server]) => {
                let Some(server) = config.place_named(server) else {
                    return self.tell(|m| &m.unknown_server, server);
                };
                let targets = if who.eq_ignore_ascii_case("all") { proxy.everyone() } else { proxy.find(who).into_iter().collect() };
                if targets.is_empty() {
                    return self.chat(&format!("§cNobody called {who} is online."));
                }
                for player in &targets {
                    player.ask(Control::Connect(server.clone()));
                }
                self.chat(&format!("§eSending {} to §b{server}", if targets.len() == 1 { targets[0].identity.name.clone() } else { format!("{} players", targets.len()) }));
                info!("{} sent {} to §b{server}", self.who.name, if targets.len() == 1 { targets[0].identity.name.clone() } else { format!("{} players", targets.len()) });
            }
            ("find", _) => self.chat("§cUsage: /find <player>"),
            ("alert", _) => self.chat("§cUsage: /alert <message>"),
            _ => self.chat("§cUsage: /send <player|all> <server>"),
        }
    }

    /// A message on the BungeeCord plugin channel from the server: the way
    /// plugins there ask things of a proxy.
    async fn plugin_request(&mut self, channel: &str, mut data: &[u8]) -> Result<(), Gone> {
        let Some(sub) = text::read_utf(&mut data) else { return Ok(()) };
        let proxy = self.proxy.clone();
        if !proxy.config().plugin_request_on(&sub) {
            debug!("{}: the plugin request {sub} from {} is switched off", self.who.name, self.backend.as_ref().map_or("", |b| b.name.as_str()));
            return Ok(());
        }
        let mut reply = Vec::new();
        text::write_utf(&mut reply, &sub);
        let mut answer = false;
        match sub.as_str() {
            "Connect" => {
                if let Some(server) = text::read_utf(&mut data) {
                    self.move_to(&server, false);
                }
            }
            "ConnectOther" => {
                if let (Some(name), Some(server)) = (text::read_utf(&mut data), text::read_utf(&mut data)) {
                    if let Some(player) = proxy.find(&name) {
                        player.ask(Control::Connect(server));
                    }
                }
            }
            "IP" => {
                text::write_utf(&mut reply, &self.who.addr.ip().to_string());
                reply.write_i32(i32::from(self.who.addr.port()));
                answer = true;
            }
            "IPOther" => {
                if let Some(player) = text::read_utf(&mut data).and_then(|name| proxy.find(&name)) {
                    text::write_utf(&mut reply, &player.identity.name);
                    text::write_utf(&mut reply, &player.identity.addr.ip().to_string());
                    reply.write_i32(i32::from(player.identity.addr.port()));
                    answer = true;
                }
            }
            "PlayerCount" | "PlayerList" => {
                if let Some(server) = text::read_utf(&mut data) {
                    let names = if server == "ALL" { proxy.everyone().iter().map(|p| p.identity.name.clone()).collect() } else { proxy.names_on(&server) };
                    text::write_utf(&mut reply, &server);
                    if sub == "PlayerCount" {
                        reply.write_i32(names.len() as i32);
                    } else {
                        text::write_utf(&mut reply, &names.join(", "));
                    }
                    answer = true;
                }
            }
            "GetServers" => {
                text::write_utf(&mut reply, &proxy.config().servers.keys().cloned().collect::<Vec<_>>().join(", "));
                answer = true;
            }
            "GetServer" => {
                text::write_utf(&mut reply, self.backend.as_ref().map_or("", |b| b.name.as_str()));
                answer = true;
            }
            "GetPlayerServer" => {
                if let Some(player) = text::read_utf(&mut data).and_then(|name| proxy.find(&name)) {
                    text::write_utf(&mut reply, &player.identity.name);
                    text::write_utf(&mut reply, &player.server());
                    answer = true;
                }
            }
            "UUID" => {
                text::write_utf(&mut reply, &self.who.uuid.simple().to_string());
                answer = true;
            }
            "UUIDOther" => {
                if let Some(player) = text::read_utf(&mut data).and_then(|name| proxy.find(&name)) {
                    text::write_utf(&mut reply, &player.identity.name);
                    text::write_utf(&mut reply, &player.identity.uuid.simple().to_string());
                    answer = true;
                }
            }
            "ServerIP" => {
                let config = proxy.config();
                if let Some((server, address)) = text::read_utf(&mut data).and_then(|s| config.servers.get_key_value(&s)) {
                    let (host, port) = address.rsplit_once(':').unwrap_or((address, "25565"));
                    text::write_utf(&mut reply, server);
                    text::write_utf(&mut reply, host);
                    reply.write_u16(port.parse().unwrap_or(25565));
                    answer = true;
                }
            }
            "Message" => {
                if let (Some(name), Some(message)) = (text::read_utf(&mut data), text::read_utf(&mut data)) {
                    let to = if name == "ALL" { proxy.everyone() } else { proxy.find(&name).into_iter().collect() };
                    for player in to {
                        player.ask(Control::Chat(message.clone()));
                    }
                }
            }
            "KickPlayer" => {
                if let (Some(name), Some(reason)) = (text::read_utf(&mut data), text::read_utf(&mut data)) {
                    if let Some(player) = proxy.find(&name) {
                        player.ask(Control::Kick(reason));
                    }
                }
            }
            "Forward" => {
                // To one player on each of the servers named ("ALL" and "ONLINE" are every
                // server but this one): servers have no other way to reach one another.
                if let Some(target) = text::read_utf(&mut data) {
                    let own = self.backend.as_ref().map_or("", |b| b.name.as_str()).to_owned();
                    let mut reached: Vec<String> = Vec::new();
                    for player in proxy.everyone() {
                        let server = player.server();
                        let wanted = if target == "ALL" || target == "ONLINE" { server != own } else { server == target };
                        if wanted && !server.is_empty() && !reached.contains(&server) && player.ask(Control::ToServer(channel.to_owned(), data.to_vec())) {
                            reached.push(server);
                        }
                    }
                }
            }
            "ForwardToPlayer" => {
                if let Some(player) = text::read_utf(&mut data).and_then(|name| proxy.find(&name)) {
                    player.ask(Control::ToServer(channel.to_owned(), data.to_vec()));
                }
            }
            _ => {}
        }
        if let (true, Some(backend)) = (answer, self.backend.as_mut()) {
            let mut body = Vec::with_capacity(channel.len() + reply.len() + 2);
            body.write_string(channel);
            body.extend_from_slice(&reply);
            backend.outbound.queue(self.ids.s_payload, &body);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;
    use crate::state::{Identity, Player};

    fn session(protocol: i32) -> Session {
        let (a, b) = tokio::io::duplex(64);
        let (ar, aw) = tokio::io::split(a);
        let (_br, _bw) = tokio::io::split(b);
        let proxy = Arc::new(Proxy::new(Config::default(), std::path::PathBuf::new()));
        let who = Arc::new(Identity {
            uuid: uuid::Uuid::nil(),
            name: "Amy".into(),
            properties: Vec::new(),
            addr: "127.0.0.1:12345".parse().unwrap(),
            protocol,
            host: "lobby".into(),
            translated_from: None,
        });
        let (tx, control) = unbounded_channel();
        let player = Arc::new(Player::new(who.clone(), tx));
        let ids = crate::ids::for_protocol(protocol).unwrap();
        Session {
            proxy,
            player,
            who,
            ids,
            client_in: Inbound::new(ar),
            client_out: Outbound::new(aw, 4),
            control,
            backend: None,
            next: None,
            pending: None,
            phase: Phase::Play,
            reconfiguring: false,
            fault: None, broken: false,
            bars: Vec::new(),
            settings: None,
            brand: None,
            tried: Vec::new(),
            limbo: None,
            commands_watch: 0,
            legacy: crate::ids::before_configuration(protocol),
            spawned: false,
            listed: Vec::new(),
            last_ping: None,
            previous: String::new(),
            held_chat: Vec::new(),
            tree: None,
            entity: None,
        }
    }

    #[test]
    fn tab_list_and_resource_pack_ids_are_recognised_only_for_their_version() {
        let newest = session(crate::ids::NEWEST);
        assert!(is_tab_list(newest.who.protocol, newest.ids, PLAY_TAB_UPDATE));
        assert!(is_tab_list(newest.who.protocol, newest.ids, PLAY_TAB_REMOVE));
        assert!(is_pack_push(newest.who.protocol, Phase::Play, PLAY_PACK_PUSH));
        assert!(is_pack_push(newest.who.protocol, Phase::Configuration, CONFIG_PACK_PUSH));
        assert!(is_pack_response(newest.who.protocol, Phase::Play, PLAY_PACK_RESPONSE));
        assert!(is_pack_response(newest.who.protocol, Phase::Configuration, CONFIG_PACK_RESPONSE));
        assert!(!is_pack_push(newest.who.protocol, Phase::Configuration, PLAY_PACK_PUSH));
        assert!(!is_pack_response(newest.who.protocol, Phase::Play, CONFIG_PACK_RESPONSE));
        assert!(!is_tab_list(newest.who.protocol, newest.ids, 2));
        // Older games' tab list comes from `Ids`, and their pack IDs differ.
        let old = session(763);
        assert!(is_tab_list(old.who.protocol, old.ids, old.ids.c_player_info_update));
        assert!(is_tab_list(old.who.protocol, old.ids, old.ids.c_player_info_remove));
        assert!(!is_pack_push(old.who.protocol, Phase::Play, PLAY_PACK_PUSH));
        assert!(!is_pack_response(old.who.protocol, Phase::Play, PLAY_PACK_RESPONSE));
        assert!(packet_allowed(&newest, TAB_CHANNEL, b"body"));
        assert!(packet_allowed(&newest, PACK_CHANNEL, b"body"));
    }

    #[test]
    fn resource_pack_responses_are_inspected_in_both_phases() {
        let mut session = session(crate::ids::NEWEST);
        assert!(session.client_packet_matters(PLAY_PACK_RESPONSE));
        session.phase = Phase::Configuration;
        assert!(session.client_packet_matters(CONFIG_PACK_RESPONSE));
        assert!(!session.client_packet_matters(PLAY_PACK_RESPONSE));
    }
}
