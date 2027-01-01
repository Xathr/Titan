//! The play state: joining the flat world and staying connected.

use std::time::{Duration, Instant};

use titan_protocol::packets::configuration::ClientInformation;
use titan_protocol::packets::play::{
    ChatCommand, SignedChatCommand, CommandAction, PlayerCommand, PlayerInput, Punch, ChatMessage, ChunkBatchFinished, Commands, PlayerAction, SetCarriedItem,
    SetCreativeModeSlot, UseItem, UseItemOn, ChunkBatchStart, GameEvent, KeepAlive,
    KeepAliveResponse, LoginPlay, PlayDisconnect, PlayerAbilities, PlayerInfoUpdate, PlayerMove, ServerboundPluginMessage,
    ForgetLevelChunk, SetCenterChunk, SetDefaultSpawnPosition, SyncPlayerPosition, SystemChat, serverbound,
    CartStep, ChunkBiomes, JigsawGenerate, MerchantOffer, MerchantOffers, MoveMinecart, OpenMountScreen,
    SetBeacon, SetCommandBlock, SetCommandMinecart, SetEntityLink, SetJigsawBlock, SetStructureBlock,
    SetSubtitleNbt, SetTestBlock, SetTitleNbt, TestInstanceBlockAction, TestInstanceBlockStatus,
    TickingState, TickingStep,
};
use titan_protocol::{FrameReader, ProtocolError, encode_typed, write_typed};
use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt};
use tokio::sync::broadcast::error::{RecvError, TryRecvError};
use tokio::time::{MissedTickBehavior, interval_at};
use tracing::{info, trace};

use crate::commands;
use crate::container;
use crate::connection::ConnectionError;
use crate::net::write_all_vectored;
use crate::players::{Blow, PlayerSlot, frame};
use crate::state::Shared;
use crate::building::{self, Hotbar};
use crate::world::{World, frame_header};

/// Play-state IDs for messages whose body is shared with the Configuration
/// state or that carry no body at all.
pub(crate) mod play_id {
    pub const CONFIGURATION_ACKNOWLEDGED: i32 = 0x10;
    pub const COOKIE_RESPONSE: i32 = 0x15;
    pub const COOKIE_REQUEST: i32 = 0x16;
    pub const RESOURCE_PACK_RESPONSE: i32 = 0x32;
    pub const CUSTOM_CLICK_ACTION: i32 = 0x44;
    pub const RESOURCE_PACK_POP: i32 = 0x52;
    pub const RESOURCE_PACK_PUSH: i32 = 0x53;
    pub const START_CONFIGURATION: i32 = 0x79;
    pub const STORE_COOKIE: i32 = 0x7B;
    pub const CUSTOM_REPORT_DETAILS: i32 = 0x8C;
    pub const SERVER_LINKS: i32 = 0x8D;
}

/// Body of Resource Pack Pop (Play 0x52, Configuration 0x08): an optional pack
/// UUID; without one the game drops every pack it holds.
pub(crate) fn resource_pack_pop(id: Option<u128>) -> Vec<u8> {
    let mut out = Vec::new();
    out.push(u8::from(id.is_some()));
    if let Some(id) = id {
        out.extend_from_slice(&id.to_be_bytes());
    }
    out
}

/// Body of Server Links (Play 0x8D, Configuration 0x11): the links the game
/// puts on its pause menu and disconnect screen.
pub(crate) fn server_links(links: &titan_protocol::packets::configuration::ServerLinks) -> Vec<u8> {
    use titan_protocol::Encode;
    let mut out = Vec::new();
    links.encode(&mut out);
    out
}

/// Body of Custom Click Action (Play 0x44, Configuration 0x08): an action
/// identifier and its NBT payload.
pub(crate) fn custom_click_action(body: &[u8]) -> Result<(String, &[u8]), ProtocolError> {
    let mut r = titan_protocol::Reader::new(body);
    let id = r.read_string(32767)?;
    let size = r.read_varint()?;
    if !(0..=65536).contains(&size) {
        return Err(ProtocolError::InvalidValue { what: "click action payload", value: size });
    }
    let payload = r.read_bytes(size as usize)?;
    r.finish()?;
    Ok((id, payload))
}

/// The cookies stored/asked for when the game joins, plus the details it puts in
/// a bug report (Play 0x8C). Native games get them inside a bundle (Play 0x00)
/// so all three take effect at once; older games get the cookies on their own.
fn join_details_frame(native: bool) -> Vec<u8> {
    use titan_protocol::Encode;
    let write = |out: &mut Vec<u8>| -> titan_protocol::Result<()> {
        let mut body = Vec::new();
        titan_protocol::packets::configuration::StoreCookie { key: "titan:server".to_owned(), data: titan_protocol::GAME_VERSION.as_bytes().to_vec() }.encode(&mut body);
        titan_protocol::encode_frame(out, play_id::STORE_COOKIE, &body)?;
        body.clear();
        titan_protocol::packets::configuration::CookieRequest { key: "titan:server".to_owned() }.encode(&mut body);
        titan_protocol::encode_frame(out, play_id::COOKIE_REQUEST, &body)?;
        if native {
            let details = crate::connection::report_details(&[("Server", "Titan"), ("Version", titan_protocol::GAME_VERSION)]);
            titan_protocol::encode_frame(out, play_id::CUSTOM_REPORT_DETAILS, &details)?;
        }
        Ok(())
    };
    let mut out = Vec::new();
    if native {
        titan_protocol::packets::play::bundled(&mut out, write).expect("a small bundle of join details");
    } else {
        write(&mut out).expect("a small cookie frame");
    }
    out
}

/// Largest coordinate vanilla accepts from a client.
const MAX_COORDINATE: f64 = 3.0e7;
/// Arm swings closer together than this are not passed on.
const MIN_SWING_GAP: std::time::Duration = std::time::Duration::from_millis(45);
/// Chunks are written in groups of this many, one system call per group.
const WRITE_GROUP: usize = 4;
/// Chunks per batch while a view is still being sent.
const CHUNKS_PER_BATCH: usize = 8;
/// Largest Resource Pack Push body an operator may send through a plugin channel.
const MAX_PACK_PUSH: usize = 65_536;

/// How fast chunks go out: as many a tick as the player's game says it can take in, and no
/// more than a few batches it has not answered for (`PlayerChunkSender`). A game that never
/// says (an old one, or a program) gets them as fast as the line takes them.
struct Pace {
    /// Chunks a tick, once it has said.
    wanted: Option<f32>,
    unanswered: u32,
    last: Instant,
    next: Instant,
}

impl Default for Pace {
    fn default() -> Self {
        Self { wanted: None, unanswered: 0, last: Instant::now(), next: Instant::now() }
    }
}

impl Pace {
    const MOST_UNANSWERED: u32 = 10;

    fn may_send(&self) -> bool {
        self.wanted.is_none() || self.unanswered < Self::MOST_UNANSWERED
    }

    fn batch(&self) -> usize {
        self.wanted.map_or(CHUNKS_PER_BATCH, |n| (n as usize).max(1))
    }

    fn sent(&mut self, chunks: usize) {
        self.unanswered += 1;
        self.last = Instant::now();
        if let Some(wanted) = self.wanted {
            self.next = Instant::now() + std::time::Duration::from_secs_f32(chunks as f32 / wanted * 0.05);
        }
    }

    fn taken(&mut self, wanted: f32) {
        self.unanswered = self.unanswered.saturating_sub(1);
        self.wanted = Some(if wanted.is_nan() { 0.01 } else { wanted.clamp(0.01, 64.0) });
        // (Nothing left to answer for: the next may go a tick after the last one did.)
        if self.unanswered == 0 {
            self.next = self.next.min(self.last + std::time::Duration::from_millis(50));
        }
    }
}

/// The most chunks the background task makes at a time (side by side on all cores).
const GENERATE_AHEAD: usize = 16;

/// How many chunks are made at a time: one for each thread that makes them, so that a player
/// on the move never waits long before what they now need most is started on.
fn group_size() -> usize {
    crate::world::generation_threads().clamp(4, GENERATE_AHEAD)
}

/// Puts the chunks still to send in the order they are wanted now: those already made first,
/// then the nearest, with those ahead of the player a little before those behind. Returns how
/// many of them are made.
fn reorder(to_send: &mut std::collections::VecDeque<(i32, i32)>, made: &Made, center: (i32, i32), heading: (i32, i32)) -> usize {
    let mut all: Vec<(i32, i32)> = to_send.drain(..).collect();
    all.sort_by_key(|&(x, z)| {
        let (dx, dz) = (i64::from(x - center.0), i64::from(z - center.1));
        (!made.contains_key(&(x, z)), 4 * (dx * dx + dz * dz) - 3 * (dx * i64::from(heading.0) + dz * i64::from(heading.1)))
    });
    let ready = all.iter().take_while(|c| made.contains_key(c)).count();
    to_send.extend(all);
    ready
}
/// The game's guard against spam (`TickThrottler`): each message counts as a second, a second
/// passes every second, and whoever gets so many seconds ahead is sent away.
struct Throttle {
    /// Ticks ahead, as of the tick after `began` it was last counted at.
    ahead: u64,
    counted: u64,
    began: Instant,
    most: u64,
}

impl Throttle {
    fn new(seconds: u32, now: Instant) -> Self {
        Self { ahead: 0, counted: 0, began: now, most: u64::from(seconds) * 20 }
    }

    /// Counts one more. Whether that is too many.
    fn too_many(&mut self, now: Instant) -> bool {
        let tick = now.saturating_duration_since(self.began).as_millis() as u64 / 50;
        self.ahead = self.ahead.saturating_sub(tick - self.counted) + 20;
        self.counted = tick;
        self.most > 0 && self.ahead >= self.most
    }
}

/// How many packets a player's game sends a second, evened out as the game does it
/// (`Connection.tickSecond`).
struct Rate {
    average: f32,
    count: u32,
    since: Instant,
}

impl Rate {
    /// Counts one more. The packets a second, once each second.
    fn count(&mut self, now: Instant) -> Option<f32> {
        self.count += 1;
        let passed = now.saturating_duration_since(self.since);
        if passed < Duration::from_secs(1) {
            return None;
        }
        self.average = self.count as f32 / passed.as_secs_f32() * 0.25 + self.average * 0.75;
        (self.count, self.since) = (0, now);
        Some(self.average)
    }
}

/// Removes control and formatting characters, which vanilla refuses in chat.
fn clean_chat(message: &str) -> String {
    message.chars().filter(|c| !c.is_control() && *c != '\u{a7}').collect::<String>().trim().to_owned()
}

/// Rejects movement with non-finite or absurd values, as vanilla does.
fn is_sane(mv: &PlayerMove) -> bool {
    let position_ok = mv.position.is_none_or(|(x, y, z)| {
        [x, y, z].iter().all(|v| v.is_finite()) && x.abs() <= MAX_COORDINATE && z.abs() <= MAX_COORDINATE && y.abs() <= MAX_COORDINATE
    });
    let rotation_ok = mv.rotation.is_none_or(|(yaw, pitch)| yaw.is_finite() && pitch.is_finite());
    position_ok && rotation_ok
}

/// Chunk coordinates within `radius` of `center`, nearest first.
/// A move to another dimension (or a respawn): the dimension, where (or `None`
/// to go by a portal), and what the client keeps of the player.
type Trip = (u8, Option<(f64, f64, f64)>, u8);

/// The sea level the client is told of (it only colours the fog by it).
fn sea_level(shared: &Shared) -> i32 {
    crate::land::sea_level(shared.dim).unwrap_or(match shared.dim {
        1 => 32,
        2 => 0,
        _ => 63,
    })
}

/// How many chunks far a player sees: as far as they would have it, but no further than the server does.
fn sight_of(shared: &Shared, wanted: Option<u8>) -> i32 {
    let most = i32::from(shared.live.view_distance());
    wanted.map_or(most, |w| i32::from(w as i8).clamp(2, most.max(2)))
}

/// Chunks made for a player and not sent yet. (With many players the world's own cache may let
/// go of them before their turn comes.)
type Made = std::collections::HashMap<(i32, i32), std::sync::Arc<[u8]>>;

/// Makes what is missing of these chunks, on a thread for such work: never on one that serves
/// connections. No more than two groups are made at once (each on several cores); the others
/// wait in line.
async fn make(shared: std::sync::Arc<Shared>, group: Vec<(i32, i32)>) -> Vec<((i32, i32), std::sync::Arc<[u8]>)> {
    static AT_ONCE: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(2);
    let _turn = AT_ONCE.acquire().await;
    tokio::task::spawn_blocking(move || {
        crate::stats::background_thread();
        shared.world.generate_missing(&group);
        group.into_iter().map(|c| (c, shared.world.chunk_body(c.0, c.1))).collect()
    })
    .await
    .unwrap_or_default()
}

/// Sends `chunks` as one chunk batch.
///
/// The chunk bytes are shared, so they go to the socket straight from where
/// they are stored: each chunk costs a small header and no copy, and a player
/// joining does not need a megabyte of buffers.
async fn send_batch<W: AsyncWrite + Unpin>(
    w: &mut W,
    world: &World,
    chunks: &[(i32, i32)],
    made: &mut Made,
) -> Result<(), ConnectionError> {
    let mut start = Vec::new();
    encode_typed(&mut start, &ChunkBatchStart)?;
    let mut finish = Vec::new();
    encode_typed(&mut finish, &ChunkBatchFinished { batch_size: chunks.len() as i32 })?;

    let groups = chunks.chunks(WRITE_GROUP);
    let last = groups.len().saturating_sub(1);
    if chunks.is_empty() {
        start.extend_from_slice(&finish);
        w.write_all(&start).await.map_err(ProtocolError::from)?;
        return Ok(());
    }
    for (i, group) in groups.enumerate() {
        let bodies: Vec<_> = group.iter().map(|&c| world.chunk_body_or(c, made.remove(&c))).collect();
        let headers: Vec<_> = group
            .iter()
            .zip(&bodies)
            .map(|(&(x, z), body)| frame_header(x, z, body.len()))
            .collect();
        let mut parts: Vec<&[u8]> = Vec::with_capacity(2 * group.len() + 2);
        if i == 0 {
            parts.push(&start);
        }
        for (header, body) in headers.iter().zip(&bodies) {
            parts.push(header.as_slice());
            parts.push(body);
        }
        if i == last {
            parts.push(&finish);
        }
        write_all_vectored(w, &parts).await.map_err(ProtocolError::from)?;
    }
    Ok(())
}

pub async fn serve_play<R, W>(
    r: &mut FrameReader<R>,
    w: &mut W,
    home: &std::sync::Arc<Shared>,
    slot: &PlayerSlot<'_>,
    info: Option<ClientInformation>,
) -> Result<(), ConnectionError>
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
{
    let name = slot.name();
    // The dimension the player is in; it changes when they go through a portal.
    let mut shared = home.dimension(slot.dim());
    // However the connection ends, a player leaves any vehicle they were in.
    struct OutOfVehicles(std::sync::Arc<Shared>, uuid::Uuid);
    impl Drop for OutOfVehicles {
        fn drop(&mut self) {
            for dim in self.0.dimensions() {
                // What they ride alone goes with them.
                if let Some(mount) = crate::mounts::take_along(&dim, self.1) {
                    self.0.players.swap_mount(self.1, Some(mount));
                }
                dim.vehicles.dismount(&dim, self.1);
                dim.mobs.dismount(&dim, self.1);
                dim.props.dismount(&dim, self.1);
                dim.fishing.reel_away(&dim, self.1);
            }
            self.0.statistics.add(self.1, crate::statistics::kind::CUSTOM, crate::statistics::custom::LEAVE_GAME, 1);
        }
    }
    let _out_of_vehicles = OutOfVehicles(home.dimension(0), slot.uuid());
    let mut wanted_sight = info.as_ref().map(|i| i.view_distance);
    // Whose chat they want to see: everybody's (0), only commands' (1), or none (2).
    let mut hears = 0;
    if let Some(info) = info {
        hears = info.chat_visibility;
        slot.set_listed(info.allow_listing);
        slot.set_client_info(info.skin_parts, info.main_hand);
    }
    let mut radius = sight_of(&shared, wanted_sight);
    slot.set_sight(radius);
    // (And as the server has it, which their game is told.)
    let mut server_sight = shared.live.view_distance();
    let mut simulated = shared.live.simulation_distance();
    let (spawn_x, spawn_y, spawn_z) = home.world.spawn();
    // A returning player comes back where they left; a new one starts near the spawn.
    if slot.take_fresh() {
        slot.set_start(near_spawn(home).await);
    }
    let (start_x, mut start_y, start_z) = slot.position();
    // Nobody starts inside the ground: where the land has changed since they
    // left (or their saved place belongs to another world), they are lifted to
    // the first open spot above.
    if slot.game_mode() != 3 {
        let (bx, bz) = (start_x.floor() as i32, start_z.floor() as i32);
        let blocked = |y: i32| {
            shared.world.block_at(bx, y, bz).is_some_and(|state| {
                let blocks = shared.world.blocks();
                !blocks.is_air(state) && blocks.liquid_of(state).is_none() && !crate::mobs::walk_through(blocks.name_of(state))
            })
        };
        let feet = start_y.floor() as i32;
        if (crate::world::low_y()..crate::world::low_y() + crate::world::tall()).contains(&feet) && (blocked(feet) || blocked(feet + 1)) {
            let top = crate::world::low_y() + crate::world::tall();
            if let Some(free) = (feet + 1..top).find(|y| !blocked(*y) && !blocked(y + 1)) {
                start_y = f64::from(free);
                slot.set_start_height(start_y);
            }
        }
    }
    let (start_yaw, start_pitch) = slot.rotation();
    let game_mode = slot.game_mode();
    let mut center = ((start_x.floor() as i32) >> 4, (start_z.floor() as i32) >> 4);

    // The join burst: world info first, then the loading screen and chunks.
    let mut out = Vec::with_capacity(512);
    encode_typed(
        &mut out,
        &LoginPlay {
            entity_id: slot.entity_id(),
            hardcore: shared.config.hardcore,
            dimension_names: home.dimensions().iter().map(|d| d.dimension_name().to_owned()).collect(),
            max_players: shared.players.max() as i32,
            view_distance: i32::from(server_sight),
            simulation_distance: i32::from(server_sight.min(simulated)),
            reduced_debug_info: shared.rules.on(crate::gamerules::rule::REDUCED_DEBUG_INFO),
            show_death_screen: !shared.rules.on(crate::gamerules::rule::IMMEDIATE_RESPAWN),
            limited_crafting: shared.rules.on(crate::gamerules::rule::LIMITED_CRAFTING),
            dimension_type: shared.dimension_type(),
            dimension: shared.dimension_name().to_owned(),
            game_mode,
            is_flat: crate::land::is_flat(shared.world.kind()),
            sea_level: sea_level(&shared),
            last_death: slot.last_death(),
            online_mode: shared.config.online_mode,
            enforces_secure_chat: shared.config.needs_signatures(),
        },
    )?;
    encode_typed(
        &mut out,
        &PlayerAbilities::for_game_mode(game_mode),
    )?;
    encode_typed(&mut out, &titan_protocol::packets::play::SetHeldSlot { slot: i32::from(slot.selected_hotbar()) })?;
    // The commands this player may use, and their operator level (which the F3 debug keys go by).
    let op_level = crate::access::op_level(name);
    encode_typed(&mut out, &Commands { commands: commands::tree_for(&shared, op_level, name) })?;
    encode_typed(&mut out, &titan_protocol::packets::play::EntityEvent { entity_id: slot.entity_id(), event: 24 + op_level })?;
    encode_typed(&mut out, &crate::gamerules::difficulty_packet(&shared.rules))?;
    // What stonecutters cut and what fits in smithing and furnace slots.
    // With them, the recipes this player knows.
    for told in crate::recipebook::told(&shared, slot.uuid()) {
        out.extend_from_slice(&told);
    }
    encode_typed(
        &mut out,
        &SetDefaultSpawnPosition {
            dimension: "minecraft:overworld".to_owned(),
            x: spawn_x.floor() as i32,
            y: spawn_y as i32,
            z: spawn_z.floor() as i32,
            yaw: 0.0,
            pitch: 0.0,
        },
    )?;
    encode_typed(
        &mut out,
        &SyncPlayerPosition {
            teleport_id: 1,
            x: start_x,
            y: start_y,
            z: start_z,
            yaw: start_yaw,
            pitch: start_pitch,
            keep_look: false,
        },
    )?;
    if let Some(stacks) = slot.inventory() {
        encode_typed(&mut out, &titan_protocol::packets::play::ContainerSetContent { window: 0, state_id: 0, stacks, carried: vec![0] })?;
    }
    encode_typed(
        &mut out,
        &GameEvent { event: GameEvent::LEVEL_CHUNKS_LOAD_START, value: 0.0 },
    )?;
    encode_typed(&mut out, &SetCenterChunk { x: center.0, z: center.1 })?;
    out.extend_from_slice(&shared.time_frame());
    for weather in shared.weather_frames() {
        out.extend_from_slice(&weather);
    }

    // Signed chat (see `signed`): only this version's own game takes it. What this game has
    // been sent of it, and the chain of what its player signs.
    let signs = shared.config.signed_chat && slot.game_protocol() == titan_protocol::PROTOCOL_VERSION;
    let needs_signatures = shared.config.needs_signatures();
    let mut heard = crate::signed::Heard::default();
    let mut chain: Option<crate::signed::Chain> = None;
    if !shared.config.tab_header.is_empty() || !shared.config.tab_footer.is_empty() {
        let lines = |text: &str| text.replace("\\n", "\n").replace('&', "\u{a7}");
        encode_typed(&mut out, &titan_protocol::packets::play::TabList { header: lines(&shared.config.tab_header), footer: lines(&shared.config.tab_footer) })?;
    }
    // Listen before announcing, so our own join message reaches us too, then
    // learn who is already here.
    let mut broadcasts = shared.players.subscribe();
    let others = slot.announce();
    slot.send_own_look();
    if !others.is_empty() {
        let players = others.iter().map(|p| p.entry.clone()).collect();
        encode_typed(&mut out, &PlayerInfoUpdate { players })?;
        // The keys of those whose games sign what they say.
        let sessions = if signs { shared.players.chat_sessions() } else { Vec::new() };
        if !sessions.is_empty() {
            encode_typed(&mut out, &titan_protocol::packets::play::PlayerChatSessions { players: sessions })?;
        }
        for peer in others.iter().filter(|p| p.here) {
            peer.show(&mut out)?;
        }
    }
    if slot.xp() != Default::default() {
        encode_typed(&mut out, &experience(slot.xp()))?;
    }
    // What they rode when they left is there again, under them.
    if let Some(mount) = shared.players.swap_mount(slot.uuid(), None) {
        crate::mounts::bring_back(&shared, &mount, (slot.uuid(), slot.entity_id()));
    }
    shared.mobs.join_packets(&mut out)?;
    crate::things::join_packets(&shared, &mut out);
    out.extend_from_slice(&shared.advancements.join_packet(slot.uuid()));
    // (The server's message of the day and icon, for the game's own screens.)
    encode_typed(&mut out, &titan_protocol::packets::play::ServerData { motd: titan_protocol::text::ampersand(&shared.live.motd()).replace("{online}", &shared.players.online().to_string()).replace("{max}", &shared.players.max().to_string()), icon: Some(crate::status::icon_png()) })?;
    // Links on the pause menu and the disconnect screen (Play 0x8D), in case
    // the game opens them after configuration has ended.
    if !shared.config.bug_report_link.is_empty() {
        let links = titan_protocol::packets::configuration::ServerLinks {
            known: vec![(titan_protocol::packets::configuration::link_kind::REPORT_BUG, shared.config.bug_report_link.clone())],
        };
        titan_protocol::encode_frame(&mut out, play_id::SERVER_LINKS, &server_links(&links))?;
    }
    shared.fight.join_packets(&mut out)?;
    encode_typed(&mut out, &shared.border.join_packet(shared.world_ticks()))?;
    for bar in shared.bossbars.join_packets(name, slot.uuid()) {
        encode_typed(&mut out, &bar)?;
    }
    shared.scoreboard.join_packets(&mut out);
    if let Some(pace) = shared.script.rate.join_packet() {
        encode_typed(&mut out, &pace)?;
    }
    creature_attributes(&shared, &mut out);
    // Their health, hunger and effects are as they left them.
    let body = slot.body().unwrap_or_default();
    let mut vitals = slot.body().map(crate::vitals::Vitals::of).unwrap_or_default();
    vitals.begin_loading();
    let mut pace = Pace::default();
    let mut overlays = crate::overlays::Shown::default();
    vitals.hungry = shared.config.hunger;
    for e in vitals.effects.list() {
        out.extend(crate::effects::show(slot.entity_id(), e));
    }
    slot.lay_effects(vitals.effects.laid());
    slot.set_dig_speed(vitals.effects.dig_speed());
    slot.set_veiled(vitals.effects.list());
    crate::attributes::refresh(&shared, slot.uuid());
    vitals.set_most(slot.attribute("max_health") as f32);
    // Cookies go with the player across server transfers; ask back the one this
    // server stored so plugins can read it from the Cookie Response, and tell
    // this game what to put in a bug report.
    out.extend_from_slice(&join_details_frame(slot.game_protocol() == titan_protocol::PROTOCOL_VERSION));
    w.write_all(&out).await.map_err(ProtocolError::from)?;
    if vitals.absorption() > 0.0 {
        write_typed(w, &titan_protocol::packets::play::SetEntityData { entity_id: slot.entity_id(), entries: vec![titan_protocol::packets::play::DataEntry::Float(17, vitals.absorption())] }).await?;
    }
    if slot.body().is_some() {
        send_health(w, &shared, slot, &vitals).await?;
    }
    let shown = slot.address().filter(|_| shared.config.log_ips);
    let from = shown.map_or_else(String::new, |a| format!(" from {}", a.ip()));
    crate::manage::player("players/joined", name, slot.uuid());
    info!("§a+ §f{name}§r joined the game§7{from} ({}/{} online)", shared.players.online(), shared.players.max());
    let (x, y, z) = slot.position();
    let address = shown.map_or_else(|| "address hidden".to_owned(), |a| format!("/{a}"));
    let rank = if crate::access::is_op(name) { ", an operator" } else { "" };
    info!("§7{name}[{address}] logged in with entity id {} at ({x:.1}, {y:.1}, {z:.1}){rank}", slot.entity_id());
    shared.plugins.on_join(&shared, name);

    // Keep-alive bookkeeping. `next_packet` is cancel-safe, so it can share a
    // `select!` with the timer.
    let timing = shared.timing;
    let mut ticker = interval_at(
        tokio::time::Instant::now() + timing.keep_alive_interval,
        timing.keep_alive_interval,
    );
    ticker.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let started = Instant::now();
    let mut pending: Option<(i64, Instant)> = None;
    let mut chat_limit = Throttle::new(shared.config.chat_spam_seconds, Instant::now());
    let mut command_limit = Throttle::new(shared.config.command_spam_seconds, Instant::now());
    let mut rate = Rate { average: 0.0, count: 0, since: Instant::now() };
    let mut scratch: Vec<u8> = Vec::new();
    // Chunks still to send, nearest first. They go out a few at a time between
    // everything else the connection has to do, so that generating a big view
    // never holds up chat, movement or the join message.
    let mut to_send: std::collections::VecDeque<(i32, i32)> = crate::sight::chunks(center, radius).into();
    // Generation runs in the background, ahead of sending: `ready` counts the
    // chunks at the front of `to_send` that are made, `ahead` is the group being made.
    let mut ready = 0usize;
    let mut ahead: Option<tokio::task::JoinHandle<Vec<_>>> = None;
    // Which way the player last crossed into another chunk.
    let mut heading = (0, 0);
    let mut made = Made::new();
    // Chunks a spectator goes without, where the rules keep them from having new ones made.
    let mut withheld: Vec<(i32, i32)> = Vec::new();
    let mut hotbar = Hotbar::default();
    hotbar.whose = Some((shared.clone(), slot.uuid()));
    hotbar.select(i16::from(slot.selected_hotbar()));
    hotbar.enchant_seed.set(slot.enchant_seed());
    // What was come across that teaches recipes.
    let mut found = crate::recipebook::Found::default();
    let mut been_in_water = false;
    let mut heal_ticker = interval_at(tokio::time::Instant::now() + std::time::Duration::from_millis(250), std::time::Duration::from_millis(250));
    // Eating: when it began, which item, from which hotbar slot.
    let mut eating: Option<crate::uses::Eating> = None;
    // What rests after use, and what was worn a moment ago.
    let mut resting = crate::uses::Resting::default();
    let mut worn: Option<[Vec<u8>; 4]> = None;
    // A bow being drawn: since when, in which hotbar slot.
    // A shield held up: since when, and in which hand (45 the other hand, else the hotbar slot);
    // and when one knocked aside by an axe can be raised again.
    let mut blocking: Option<(Instant, u8)> = None;
    // A horn blown or a spyglass looked through: until when, what, and in which hand; and when
    // a horn can be blown again.
    let mut raised: Option<(Instant, &'static str, u8)> = None;
    // Maps this player has been sent in full, and when a held map was last drawn.
    let mut maps_seen: std::collections::HashSet<i32> = std::collections::HashSet::new();
    // The framed maps sent, each as it was then.
    let mut maps_hung: std::collections::HashMap<i32, u64> = std::collections::HashMap::new();
    let mut map_drawn = Instant::now();
    // What the player carried when advancements last looked, and whether this half second looks.
    let mut carried: Vec<&'static str> = Vec::new();
    let mut looking = false;
    // A suspicious block being brushed: where, since when, and the dust shown so far.
    // Which block is being brushed, on which side, since when, and the strokes made.
    type Brushing = (((i32, i32, i32), u8), Instant, u32);
    let mut brushing: Option<Brushing> = None;
    let mut last_move: Option<((f64, f64, f64), bool)> = None;
    // Where riding a vehicle in lava began (`ServerPlayer.trackEnteredOrExitedLavaOnVehicle`).
    let mut entered_lava_on_vehicle: Option<(f64, f64, f64)> = None;
    // Where a fall began (`ServerPlayer.trackStartFallingPosition`), while falling.
    let mut starting_fall: Option<(f64, f64, f64)> = None;
    // The latest step, in any game mode: where it ended, when, how far across, and whether on the ground.
    type Stride = ((f64, f64, f64), Instant, f64, bool);
    let mut stride: Option<Stride> = None;
    let mut steps = crate::steps::Stride::default();
    let mut last_block: Option<(i32, i32, i32)> = None;
    let mut last_attack = Instant::now();
    // Whether they were last said to crouch, and how full they were last known to be.
    let mut crouching = false;
    let mut keys = 0u8;
    let mut last_food = vitals.food();
    let mut last_level = slot.xp().level;
    // The score their game last heard, and when they last came to a level others hear of.
    let mut shown_score = 0;
    let mut last_ring: Option<Instant> = None;
    let mut scorch = false;
    // A raid omen on the player: when it runs out, where the raid comes, and how strong.
    let mut raid_omen: Option<(f64, f64, f64)> = None;
    // When the player may next throw an ender pearl (a second after the last).
    // How long the player has been in powder snow (in ticks, as the game counts it), and where they last stood.
    let mut frozen: i32 = body.frozen;
    if frozen > 0 {
        slot.set_frozen(f64::from(frozen.min(140)) / 140.0);
        write_typed(w, &titan_protocol::packets::play::SetEntityData { entity_id: slot.entity_id(), entries: vec![titan_protocol::packets::play::DataEntry::Int(7, frozen)] }).await?;
    }
    let mut stood: Option<(f64, f64, f64)> = None;
    // Ticks of gliding since the elytra last wore.
    let mut glide_ticks: u32 = 0;
    // Breath under water: 300 ticks, as the game counts it; what the client was last told.
    let mut air: i32 = body.air.clamp(-20, 300);
    // How fast they were gliding along the ground a move ago: a sudden stop is a wall.
    let mut glide_speed: Option<f64> = None;
    // For advancements: the effects they were last known to be under, where they began to
    // float up from, and where (in the overworld's measure) they went into the nether.
    let mut effects_known: Vec<u8> = Vec::new();
    let mut floating_from: Option<f64> = None;
    let mut nether_from: Option<(f64, f64)> = None;
    let mut shown_air: i32 = 300;
    // Their food, armour, points and level as objectives last heard.
    let mut told = [i32::MIN; 4];
    heal_ticker.set_missed_tick_behavior(MissedTickBehavior::Skip);
    // Until when the player burns, and whether others see the flames.
    let mut burning_until: Option<Instant> = (body.fire > 0).then(|| Instant::now() + std::time::Duration::from_millis(body.fire as u64 * 50));
    let mut shown_burning = false;
    let mut burn_beat = false;
    let mut last_swing = Instant::now().checked_sub(MIN_SWING_GAP).unwrap_or_else(Instant::now);
    // Since when the player has stood in a portal, and whether they have
    // stepped out of the one they arrived by.
    let mut in_portal_since: Option<Instant> = None;
    let mut out_of_portal = true;
    // Since when they have stood clear of any portal after arriving by one.
    let mut clear_since: Option<Instant> = None;
    // After a trip, the client's moves are from where it was until it has
    // taken in the new place, and are passed over as the game does.
    // (The number of the move they are to say they have taken in, and when it was last sent.)
    let mut awaiting_teleport: Option<(i32, Instant)> = None;
    // How high a player in creative mode was before coming down (one who can be hurt has `vitals` for it).
    let mut dropped_from: Option<f64> = None;
    // The game's checks on how the player moves, and the number for the next time they are put back.
    let mut moves = crate::movement::MoveCheck::default();
    // A move to another dimension (or a respawn), to make after this turn:
    // the dimension, where (or `None` to go by a portal), and what the client keeps.
    let mut travel: Option<Trip> = None;
    // The credits are rolling for them: they left the end for the first time.
    let mut won = false;
    // When they last did anything, and where they stood and looked when that was last asked.
    let mut last_active = Instant::now();
    // How much they threw out of the creative inventory of late.
    let mut thrown = (0.0f32, Instant::now());
    let mut idle_at = (slot.position(), slot.rotation());

    loop {
        tokio::select! {
            () = std::future::ready(()), if ahead.is_none() && ready < to_send.len() => {
                if slot.game_mode() == 3 && !shared.rules.on(crate::gamerules::rule::SPECTATORS_GENERATE) {
                    // Only what others have brought into memory; the rest is looked at again later.
                    let front = to_send.drain(..ready).collect::<Vec<_>>();
                    let (there, not): (Vec<_>, Vec<_>) = to_send.drain(..).partition(|c| shared.world.is_resident(c.0, c.1));
                    withheld.extend(not);
                    to_send = front.into_iter().chain(there).collect();
                    if ready == to_send.len() {
                        continue;
                    }
                }
                let group: Vec<(i32, i32)> = to_send.iter().skip(ready).take(group_size()).copied().collect();
                ahead = Some(tokio::spawn(make(shared.clone(), group)));
            }
            list = async { ahead.as_mut().expect("guarded").await }, if ahead.is_some() => {
                ahead = None;
                if let Ok(list) = list {
                    // (The player may have moved on since: only what is still wanted is kept.)
                    made.extend(list.into_iter().filter(|(c, _)| crate::sight::has(center, radius, *c) && to_send.contains(c)));
                    ready = reorder(&mut to_send, &made, center, heading);
                }
            }
            () = tokio::time::sleep_until(pace.next.into()), if ready > 0 && pace.may_send() => {
                let take = ready.min(pace.batch());
                pace.sent(take);
                let group: Vec<(i32, i32)> = to_send.drain(..take).collect();
                ready -= take;
                send_batch(w, &shared.world, &group, &mut made).await?;
                // What stands and hangs in those chunks: armor stands, frames, displays.
                let mut placed = Vec::new();
                shared.props.chunk_packets(&shared, &group, &mut placed);
                if !placed.is_empty() {
                    w.write_all(&placed).await.map_err(ProtocolError::from)?;
                }
            }
            message = broadcasts.recv() => {
                // Gather everything already queued and send it in one write:
                // a busy tick produces dozens of small updates per player.
                scratch.clear();
                let mut next = message;
                loop {
                    match next {
                        Ok(message) => {
                            // Entity packets about this very player are not for them.
                            let mine = slot.entity_id();
                            let in_sight = message.dim.is_none_or(|d| d == shared.dim) && match (message.near, message.not_near) {
                                    // (Come from where they do not have the land to where they do, or gone the other way.)
                                    (Some(near), Some(far)) => crate::sight::has(center, radius, near) && !crate::sight::has(center, radius, far),
                                    (Some(near), None) => (near.0 - center.0).abs().max((near.1 - center.1).abs()) <= radius + 2,
                                    _ => true,
                                };
                            if in_sight && message.except != Some(mine) && message.only.is_none_or(|e| e == mine) {
                                match message.chat.as_deref() {
                                    // (They want no chat, or only what the server and commands say.)
                                    Some(crate::signed::Said::Plain | crate::signed::Said::Line(_)) if hears != 0 => {}
                                    None => scratch.extend_from_slice(&message.frame),
                                    // A key, or signed words: for games that check them.
                                    Some(crate::signed::Said::Key) if !signs => {}
                                    Some(crate::signed::Said::Line(line)) if signs => {
                                        heard.hear(line, &mut scratch)?;
                                        if heard.seen.len() > crate::signed::MOST_UNSEEN {
                                            return kick(w, name, "Too many unacknowledged chat messages").await;
                                        }
                                    }
                                    Some(_) => scratch.extend_from_slice(&message.frame),
                                }
                            }
                        }
                        Err(RecvError::Lagged(_)) => {
                            return kick(w, name, &crate::lang::tr("kick_too_far_behind")).await;
                        }
                        Err(RecvError::Closed) => return Ok(()),
                    }
                    next = match broadcasts.try_recv() {
                        Ok(message) => Ok(message),
                        Err(TryRecvError::Lagged(n)) => Err(RecvError::Lagged(n)),
                        Err(TryRecvError::Closed) => Err(RecvError::Closed),
                        Err(TryRecvError::Empty) => break,
                    };
                }
                if !scratch.is_empty() {
                    w.write_all(&scratch).await.map_err(ProtocolError::from)?;
                }
            }
            packet = r.next_packet() => {
                let mut packet = packet?;
                if shared.config.rate_limit > 0 && let Some(seen) = rate.count(Instant::now()) && seen > shared.config.rate_limit as f32 {
                    info!("{name}'s game sent {seen:.0} packets a second, more than rate_limit allows");
                    return kick(w, name, &crate::lang::tr("kick_too_many_packets")).await;
                }
                // What shows somebody is there. (Moves are judged by where they lead, below; the
                // rest a game, or a mod in it, sends by itself.)
                if matches!(
                    packet.id,
                    serverbound::PLAYER_INPUT | serverbound::PLAYER_ACTION | serverbound::PLAYER_COMMAND | serverbound::USE_ITEM | serverbound::USE_ITEM_ON | serverbound::SET_CARRIED_ITEM | serverbound::PUNCH | serverbound::ATTACK | serverbound::INTERACT
                        | serverbound::SPECTATOR_ACTION | serverbound::CLIENT_COMMAND | serverbound::CHAT | serverbound::CHAT_COMMAND | serverbound::CHAT_COMMAND_SIGNED | serverbound::CONTAINER_CLICK | serverbound::CONTAINER_BUTTON_CLICK | serverbound::PLACE_RECIPE | serverbound::SIGN_UPDATE
                ) {
                    last_active = Instant::now();
                }
                // The dead do nothing but come back.
                if vitals.is_dead()
                    && matches!(
                        packet.id,
                        serverbound::PLAYER_ACTION | serverbound::PLAYER_COMMAND | serverbound::USE_ITEM | serverbound::USE_ITEM_ON | serverbound::ATTACK | serverbound::INTERACT | serverbound::SPECTATOR_ACTION | serverbound::CONTAINER_CLICK | serverbound::CONTAINER_BUTTON_CLICK | serverbound::PLACE_RECIPE
                    )
                {
                    continue;
                }
                let mut steered: Option<&str> = None;
                // A boat steered by its rider moves the rider too: from here on it
                // is handled as the player moving there (chunks follow them).
                if packet.id == serverbound::MOVE_VEHICLE {
                    let mut r = titan_protocol::Reader::new(&packet.body);
                    let (x, y, z) = (r.read_f64()?, r.read_f64()?, r.read_f64()?);
                    let yaw = r.read_f32()?;
                    if !is_sane(&PlayerMove { position: Some((x, y, z)), rotation: Some((yaw, 0.0)), on_ground: true }) {
                        return kick(w, name, &crate::lang::tr("kick_bad_move")).await;
                    }
                    let ridden = if shared.vehicles.steer(&shared, slot.uuid(), (x, y, z), yaw) { Some("boat_one_cm") } else { shared.mobs.steer(&shared, slot.uuid(), (x, y, z), yaw) };
                    if ridden.is_some() {
                        let mut body = Vec::with_capacity(25);
                        titan_protocol::WriteExt::write_f64(&mut body, x);
                        titan_protocol::WriteExt::write_f64(&mut body, y);
                        titan_protocol::WriteExt::write_f64(&mut body, z);
                        titan_protocol::WriteExt::write_u8(&mut body, 1);
                        packet = titan_protocol::RawPacket { id: serverbound::MOVE_PLAYER_POS, body };
                        steered = ridden;
                    }
                }
                // Moved by the server (`/tp`): their moves are from where they were until the game takes that in.
                if matches!(packet.id, serverbound::MOVE_PLAYER_POS | serverbound::MOVE_PLAYER_POS_ROT | serverbound::MOVE_PLAYER_ROT | serverbound::MOVE_PLAYER_STATUS_ONLY) && let Some(id) = slot.take_put() {
                    awaiting_teleport = Some((id, Instant::now()));
                }
                // Too far at once, into a block, or hovering: the game's checks (riders are moved by what they ride).
                let verdict = match packet.id {
                    serverbound::MOVE_PLAYER_POS | serverbound::MOVE_PLAYER_POS_ROT | serverbound::MOVE_PLAYER_ROT | serverbound::MOVE_PLAYER_STATUS_ONLY if awaiting_teleport.is_none() && steered.is_none() => match PlayerMove::decode(packet.id, &packet.body) {
                        // Who rides is where that is, whatever their game says: there is nothing to check.
                        Ok(mv) if is_sane(&mv) && mv.position.is_some() && shared.mount_of(slot.uuid()).is_some() => {
                            moves.reset();
                            crate::movement::Verdict::Fine
                        }
                        Ok(mv) if is_sane(&mv) => {
                            let mover = crate::movement::Mover {
                                at: slot.position(),
                                game_mode: if slot.flies_by_leave() { 1 } else { slot.game_mode() },
                                gliding: slot.is_gliding(),
                                height: slot.height(),
                                sleeping: slot.sleeping().is_some(),
                                levitating: vitals.effects.has(crate::effects::id::LEVITATION),
                            };
                            match moves.judge(&shared, &mover, mv.position, mv.on_ground, shared.world_ticks()) {
                                crate::movement::Verdict::Fine => crate::movement::Verdict::Fine,
                                // Another size or step than usual: the server's own replay of the move does not hold.
                                _ if slot.attribute("scale") != 1.0 || slot.attribute("step_height") != 0.6 => crate::movement::Verdict::Fine,
                                refused => refused,
                            }
                        }
                        _ => crate::movement::Verdict::Fine,
                    },
                    _ => crate::movement::Verdict::Fine,
                };
                slot.note_packet(packet.id);
                match packet.id {
                    serverbound::PLUGIN_MESSAGE => {
                        // Plugin channels: a plugin may take them. Anything it
                        // does not know is dropped, as a server would.
                        if let Ok(message) = packet.decode::<ServerboundPluginMessage>() {
                            // What the plugins on the proxy say to those here is nobody else's.
                            if message.0.channel == titan_plugins::relay::CHANNEL {
                                shared.plugins.on_network_message(&shared, name, &message.0.data);
                                continue;
                            }
                            // (Java plugins that listen on the channel hear it too.)
                            crate::java::plugin_message(name, &message.0.channel, &message.0.data);
                            if shared.plugins.wants("on_plugin_message") {
                                shared.plugins.on_plugin_message(&shared, name, &message.0.channel, &message.0.data);
                            }
                            // An operator can ask to go through the configuration
                            // phase again (the loading screen) to take in fresh data.
                            if message.0.channel == "titan:reconfigure" && crate::access::is_op(name) {
                                if !crate::connection::reconfigure(r, w, home, slot).await? {
                                    return kick(w, name, "This server requires its resource pack.").await;
                                }
                                shared = home.dimension(slot.dim());
                                continue;
                            }
                            // An operator can also give or take a pack in play
                            // (Play 0x53 / 0x52) without another configuration phase.
                            if crate::access::is_op(name) {
                                match message.0.channel.as_str() {
                                    // The body is the Resource Pack Push payload itself.
                                    "titan:resource_pack_push" if !message.0.data.is_empty() && message.0.data.len() <= MAX_PACK_PUSH => {
                                        titan_protocol::write_packet(w, play_id::RESOURCE_PACK_PUSH, &message.0.data).await?;
                                    }
                                    "titan:resource_pack_pop" => {
                                        let id = (message.0.data.len() == 16).then(|| {
                                            let mut bytes = [0u8; 16];
                                            bytes.copy_from_slice(&message.0.data);
                                            u128::from_be_bytes(bytes)
                                        });
                                        titan_protocol::write_packet(w, play_id::RESOURCE_PACK_POP, &resource_pack_pop(id)).await?;
                                    }
                                    // A URL string sets Server Links (Play 0x8D).
                                    "titan:server_links" if !message.0.data.is_empty() && message.0.data.len() <= 1024 => {
                                        if let Ok(url) = std::str::from_utf8(&message.0.data) {
                                            use titan_protocol::packets::configuration::{ServerLinks, link_kind::REPORT_BUG};
                                            let body = server_links(&ServerLinks { known: vec![(REPORT_BUG, url.to_owned())] });
                                            titan_protocol::write_packet(w, play_id::SERVER_LINKS, &body).await?;
                                        }
                                    }
                                    // `<key>\0<data>` stores a cookie (Play 0x7B).
                                    "titan:store_cookie" => {
                                        if let Some(split) = message.0.data.iter().position(|&b| b == 0) {
                                            let (key, value) = message.0.data.split_at(split);
                                            if !key.is_empty() && key.len() <= 256 && value.len() <= 5121 {
                                                if let Ok(key) = std::str::from_utf8(key) {
                                                    use titan_protocol::Encode;
                                                    let mut body = Vec::new();
                                                    titan_protocol::packets::configuration::StoreCookie {
                                                        key: key.to_owned(),
                                                        data: value[1..].to_vec(),
                                                    }.encode(&mut body);
                                                    titan_protocol::write_packet(w, play_id::STORE_COOKIE, &body).await?;
                                                }
                                            }
                                        }
                                    }
                                    // A key string asks the client for a cookie (Play 0x16).
                                    "titan:cookie_request" if !message.0.data.is_empty() && message.0.data.len() <= 256 => {
                                        if let Ok(key) = std::str::from_utf8(&message.0.data) {
                                            use titan_protocol::Encode;
                                            let mut body = Vec::new();
                                            titan_protocol::packets::configuration::CookieRequest { key: key.to_owned() }.encode(&mut body);
                                            titan_protocol::write_packet(w, play_id::COOKIE_REQUEST, &body).await?;
                                        }
                                    }
                                    // Clientbound Play structs that only an operator may send.
                                    // Bodies are plain little-endian numbers, with UTF-8 text and
                                    // sizes checked before anything is written to the client.
                                    "titan:nudge_player" => {
                                        use titan_protocol::packets::play::NudgePlayer;
                                        if message.0.data.len() == 12 {
                                            let teleport_id = i32::from_le_bytes(message.0.data[..4].try_into().unwrap());
                                            let up = f64::from_be_bytes(message.0.data[4..12].try_into().unwrap());
                                            if up.is_finite() && up.abs() <= 1000.0 {
                                                write_typed(w, &NudgePlayer { teleport_id, up }).await?;
                                            }
                                        }
                                    }
                                    "titan:open_book" => {
                                        use titan_protocol::packets::play::OpenBook;
                                        if message.0.data.is_empty() || (message.0.data.len() == 1 && message.0.data[0] <= 1) {
                                            write_typed(w, &OpenBook { off_hand: message.0.data.first() == Some(&1) }).await?;
                                        }
                                    }
                                    "titan:player_list_name" => {
                                        use titan_protocol::packets::play::PlayerListName;
                                        let data = &message.0.data;
                                        if data.len() >= 16 && data.len() <= 16 + 32767 && data[16..].iter().all(|&b| b != 0) {
                                            if let Ok(text) = std::str::from_utf8(&data[16..]) {
                                                let mut bytes = [0u8; 16];
                                                bytes.copy_from_slice(&data[..16]);
                                                let name = (!text.is_empty()).then(|| text.to_owned());
                                                write_typed(w, &PlayerListName { player: uuid::Uuid::from_bytes(bytes), name }).await?;
                                            }
                                        }
                                    }
                                    "titan:player_latency" => {
                                        use titan_protocol::packets::play::PlayerLatency;
                                        let data = &message.0.data;
                                        if !data.is_empty() && data.len() % 20 == 0 && data.len() <= 20 * 1000 {
                                            let players = data.chunks_exact(20).map(|entry| {
                                                let mut bytes = [0u8; 16];
                                                bytes.copy_from_slice(&entry[..16]);
                                                (uuid::Uuid::from_bytes(bytes), i32::from_le_bytes(entry[16..20].try_into().unwrap()))
                                            }).collect();
                                            write_typed(w, &PlayerLatency { players }).await?;
                                        }
                                    }
                                    "titan:stop_sound" => {
                                        use titan_protocol::packets::play::StopSound;
                                        let data = &message.0.data;
                                        if data.is_empty() {
                                            write_typed(w, &StopSound { source: None, name: None }).await?;
                                        } else if data.len() >= 4 && data.len() <= 4 + 32767 && data[4..].iter().all(|&b| b != 0) {
                                            if let Ok(text) = std::str::from_utf8(&data[4..]) {
                                                let source = i32::from_le_bytes(data[..4].try_into().unwrap());
                                                let source = (source >= 0).then_some(source);
                                                let name = (!text.is_empty()).then(|| text.to_owned());
                                                write_typed(w, &StopSound { source, name }).await?;
                                            }
                                        }
                                    }
                                    "titan:named_sound" => {
                                        use titan_protocol::packets::play::NamedSound;
                                        let data = &message.0.data;
                                        if let Some(split) = data.iter().position(|&b| b == 0) {
                                            let (id, tail) = data.split_at(split);
                                            if !id.is_empty() && id.len() <= 32767 && tail.len() == 36 {
                                                if let Ok(name) = std::str::from_utf8(id) {
                                                    let source = i32::from_le_bytes(tail[..4].try_into().unwrap());
                                                    let pos = (
                                                        f64::from_be_bytes(tail[4..12].try_into().unwrap()),
                                                        f64::from_be_bytes(tail[12..20].try_into().unwrap()),
                                                        f64::from_be_bytes(tail[20..28].try_into().unwrap()),
                                                    );
                                                    let volume = f32::from_be_bytes(tail[28..32].try_into().unwrap());
                                                    let pitch = f32::from_be_bytes(tail[32..36].try_into().unwrap());
                                                    if source >= 0 && pos.0.is_finite() && pos.1.is_finite() && pos.2.is_finite()
                                                        && volume.is_finite() && pitch.is_finite() && volume >= 0.0 && pitch > 0.0
                                                    {
                                                        write_typed(w, &NamedSound { name: name.to_owned(), source, pos, volume, pitch }).await?;
                                                    }
                                                }
                                            }
                                        }
                                    }
                                    "titan:set_camera" => {
                                        use titan_protocol::packets::play::SetCamera;
                                        if message.0.data.len() == 4 {
                                            let entity_id = i32::from_le_bytes(message.0.data.try_into().unwrap());
                                            write_typed(w, &SetCamera { entity_id }).await?;
                                        }
                                    }
                                    "titan:block_destruction" => {
                                        use titan_protocol::packets::play::BlockDestruction;
                                        let data = &message.0.data;
                                        if data.len() == 17 {
                                            let entity_id = i32::from_le_bytes(data[..4].try_into().unwrap());
                                            let pos = (
                                                i32::from_le_bytes(data[4..8].try_into().unwrap()),
                                                i32::from_le_bytes(data[8..12].try_into().unwrap()),
                                                i32::from_le_bytes(data[12..16].try_into().unwrap()),
                                            );
                                            write_typed(w, &BlockDestruction { entity_id, pos, stage: data[16] as i8 }).await?;
                                        }
                                    }
                                    "titan:show_dialog" => {
                                        use titan_protocol::packets::play::ShowDialog;
                                        let data = &message.0.data;
                                        if data.len() >= 4 && data.len() <= 4 + MAX_PACK_PUSH {
                                            let id = i32::from_le_bytes(data[..4].try_into().unwrap());
                                            let (known, written) = if id < 0 {
                                                (None, data[4..].to_vec())
                                            } else {
                                                (Some(id), Vec::new())
                                            };
                                            write_typed(w, &ShowDialog { known, written }).await?;
                                        }
                                    }
                                    "titan:clear_dialog" => {
                                        use titan_protocol::packets::play::ClearDialog;
                                        if message.0.data.is_empty() {
                                            write_typed(w, &ClearDialog).await?;
                                        }
                                    }
                                    // Minecart track motion, with up to 16 steps of 60 bytes:
                                    // entity id (4), count (1), then per step six f64 and three f32 BE.
                                    "titan:move_minecart" => {
                                        let data = &message.0.data;
                                        if data.len() >= 5 && (data.len() - 5) % 60 == 0 && (data.len() - 5) / 60 <= 16 {
                                            let entity_id = i32::from_le_bytes(data[..4].try_into().unwrap());
                                            let mut steps = Vec::with_capacity((data.len() - 5) / 60);
                                            let mut ok = entity_id >= 0;
                                            for step in data[5..].chunks_exact(60) {
                                                let mut vals = [0.0f64; 6];
                                                for (i, val) in vals.iter_mut().enumerate() {
                                                    *val = f64::from_be_bytes(step[i * 8..(i + 1) * 8].try_into().unwrap());
                                                }
                                                let mut floats = [0.0f32; 3];
                                                for (i, val) in floats.iter_mut().enumerate() {
                                                    *val = f32::from_be_bytes(step[48 + i * 4..52 + i * 4].try_into().unwrap());
                                                }
                                                ok &= vals.iter().all(|n| n.is_finite())
                                                    && vals[..3].iter().all(|n| n.abs() <= MAX_COORDINATE)
                                                    && vals[3..].iter().all(|n| n.abs() <= 1000.0)
                                                    && floats.iter().all(|n| n.is_finite())
                                                    && (0.0..=1.0).contains(&floats[2]);
                                                steps.push(CartStep {
                                                    pos: (vals[0], vals[1], vals[2]),
                                                    velocity: (vals[3], vals[4], vals[5]),
                                                    yaw: floats[0],
                                                    pitch: floats[1],
                                                    weight: floats[2],
                                                });
                                            }
                                            if ok {
                                                write_typed(w, &MoveMinecart { entity_id, steps }).await?;
                                            }
                                        }
                                    }
                                    // A merchant screen: window, level, xp (three little-endian i32)
                                    // and a flags byte (bit 0 progress, bit 1 restock). Offers are empty.
                                    "titan:merchant_offers" => {
                                        let data = &message.0.data;
                                        if data.len() == 13 {
                                            let window = i32::from_le_bytes(data[..4].try_into().unwrap());
                                            let level = i32::from_le_bytes(data[4..8].try_into().unwrap());
                                            let xp = i32::from_le_bytes(data[8..12].try_into().unwrap());
                                            if window >= 0 && level >= 0 && xp >= 0 && data[12] <= 3 {
                                                let offers: Vec<MerchantOffer> = Vec::new();
                                                write_typed(w, &MerchantOffers {
                                                    window, offers, level, xp,
                                                    show_progress: data[12] & 1 != 0,
                                                    can_restock: data[12] & 2 != 0,
                                                }).await?;
                                            }
                                        }
                                    }
                                    "titan:open_mount_screen" => {
                                        let data = &message.0.data;
                                        if data.len() == 12 {
                                            let window = i32::from_le_bytes(data[..4].try_into().unwrap());
                                            let columns = i32::from_le_bytes(data[4..8].try_into().unwrap());
                                            let entity = i32::from_le_bytes(data[8..12].try_into().unwrap());
                                            if window >= 0 && (0..=15).contains(&columns) && entity >= 0 {
                                                write_typed(w, &OpenMountScreen { window, columns, entity }).await?;
                                            }
                                        }
                                    }
                                    // Raw network NBT for the title/subtitle lines.
                                    "titan:set_title_nbt" if !message.0.data.is_empty() && message.0.data.len() <= MAX_PACK_PUSH => {
                                        write_typed(w, &SetTitleNbt(message.0.data.clone())).await?;
                                    }
                                    "titan:set_subtitle_nbt" if !message.0.data.is_empty() && message.0.data.len() <= MAX_PACK_PUSH => {
                                        write_typed(w, &SetSubtitleNbt(message.0.data.clone())).await?;
                                    }
                                    // Entity id and an optional holder (zero means unlinked).
                                    "titan:set_entity_link" => {
                                        let data = &message.0.data;
                                        if data.len() == 4 || data.len() == 8 {
                                            let entity = i32::from_le_bytes(data[..4].try_into().unwrap());
                                            let holder = (data.len() == 8).then(|| i32::from_le_bytes(data[4..8].try_into().unwrap())).filter(|&n| n > 0);
                                            if entity >= 0 {
                                                write_typed(w, &SetEntityLink { entity, holder }).await?;
                                            }
                                        }
                                    }
                                    "titan:ticking_state" => {
                                        let data = &message.0.data;
                                        if data.len() == 5 && data[4] <= 1 {
                                            let rate = f32::from_be_bytes(data[..4].try_into().unwrap());
                                            if rate.is_finite() && rate > 0.0 && rate <= 1000.0 {
                                                write_typed(w, &TickingState { rate, frozen: data[4] == 1 }).await?;
                                            }
                                        }
                                    }
                                    "titan:ticking_step" => {
                                        if message.0.data.len() == 4 {
                                            let steps = i32::from_le_bytes(message.0.data.try_into().unwrap());
                                            if (1..=72_000).contains(&steps) {
                                                write_typed(w, &TickingStep { steps }).await?;
                                            }
                                        }
                                    }
                                    // Chunk coordinates (two little-endian i32) followed by biome sections.
                                    "titan:chunk_biomes" => {
                                        let data = &message.0.data;
                                        if data.len() >= 8 && data.len() - 8 <= MAX_PACK_PUSH {
                                            let x = i32::from_le_bytes(data[..4].try_into().unwrap());
                                            let z = i32::from_le_bytes(data[4..8].try_into().unwrap());
                                            if i64::from(x).abs() <= 30_000_000 && i64::from(z).abs() <= 30_000_000 {
                                                write_typed(w, &ChunkBiomes { chunk: (x, z), sections: data[8..].to_vec() }).await?;
                                            }
                                        }
                                    }
                                    // Optional size flag (1), optional three little-endian i32,
                                    // then raw network NBT status.
                                    "titan:test_instance_block_status" => {
                                        let data = &message.0.data;
                                        if data.len() >= 1 && data.len() <= 13 + MAX_PACK_PUSH && data[0] <= 1 {
                                            let has_size = data[0] == 1;
                                            if !has_size || data.len() >= 13 {
                                                let (size, status) = if has_size {
                                                    let size = (
                                                        i32::from_le_bytes(data[1..5].try_into().unwrap()),
                                                        i32::from_le_bytes(data[5..9].try_into().unwrap()),
                                                        i32::from_le_bytes(data[9..13].try_into().unwrap()),
                                                    );
                                                    let ok = (0..=512).contains(&size.0) && (0..=512).contains(&size.1) && (0..=512).contains(&size.2);
                                                    (ok.then_some(size), &data[13..])
                                                } else {
                                                    (None, &data[1..])
                                                };
                                                if !has_size || size.is_some() {
                                                    write_typed(w, &TestInstanceBlockStatus { status: status.to_vec(), size }).await?;
                                                }
                                            }
                                        }
                                    }
                                    _ => {}
                                }
                            }
                        }
                    }
                    // It has taken a batch of chunks in, and says how many it can do with.
                    serverbound::CHUNK_BATCH_RECEIVED => pace.taken(titan_protocol::Reader::new(&packet.body).read_f32()?),
                    serverbound::PLAYER_LOADED => {
                        if vitals.loading.take().is_some() {
                            crate::happen::tell(crate::happen::Of::Loaded, || about![slot.uuid()]);
                        }
                    }
                    // The debug screen's ping graph: the number it sent comes straight back.
                    serverbound::PING_REQUEST => {
                        let time = titan_protocol::Reader::new(&packet.body).read_i64()?;
                        write_typed(w, &titan_protocol::packets::play::PongResponse { time }).await?;
                    }
                    // The debug screen's graph of the server's ticks: an operator who asks is told how long each takes.
                    serverbound::DEBUG_SUBSCRIPTION_REQUEST => {
                        let mut r = titan_protocol::Reader::new(&packet.body);
                        let mut asked = 0u32;
                        for _ in 0..r.read_varint()?.clamp(0, 32) {
                            asked |= 1 << r.read_varint()?.clamp(0, 31);
                        }
                        if !crate::access::is_op(slot.name()) {
                            asked = 0;
                        }
                        crate::stats::watch_ticks(slot.entity_id(), asked & 1 != 0);
                        crate::overlays::watch(slot.entity_id(), asked & !1);
                        overlays.ask(asked & !1);
                    }
                    // The advancements screen opened at a tab: it opens there again the next time.
                    serverbound::SEEN_ADVANCEMENTS => {
                        let mut r = titan_protocol::Reader::new(&packet.body);
                        if r.read_varint()? == 0 {
                            let tab = r.read_string(32767)?;
                            write_typed(w, &titan_protocol::packets::play::SelectAdvancementsTab { tab: Some(tab) }).await?;
                        }
                    }
                    serverbound::KEEP_ALIVE => {
                        let response: KeepAliveResponse = packet.decode()?;
                        if let Some((id, sent)) = pending {
                            if id == response.id {
                                slot.set_latency(sent.elapsed().as_millis().min(60_000) as u32);
                                pending = None;
                            }
                        }
                    }
                    serverbound::MOVE_PLAYER_POS
                    | serverbound::MOVE_PLAYER_POS_ROT
                    | serverbound::MOVE_PLAYER_ROT
                    | serverbound::MOVE_PLAYER_STATUS_ONLY
                        if verdict != crate::movement::Verdict::Fine =>
                    {
                        if verdict == crate::movement::Verdict::Floating {
                            tracing::warn!("{name} was kicked for floating too long!");
                            return kick(w, name, &crate::lang::tr("kick_flying")).await;
                        }
                        let (x, y, z) = slot.position();
                        match verdict {
                            crate::movement::Verdict::TooQuick => tracing::warn!("{name} moved too quickly!"),
                            crate::movement::Verdict::Wrongly => tracing::warn!("{name} moved wrongly!"),
                            _ => tracing::debug!("{name} moved into a block"),
                        }
                        // Put back where the server has them, and their moves passed over until the game has taken that in.
                        let teleport_id = crate::players::next_teleport();
                        write_typed(w, &SyncPlayerPosition { teleport_id, x, y, z, yaw: 0.0, pitch: 0.0, keep_look: true }).await?;
                        awaiting_teleport = Some((teleport_id, Instant::now()));
                    }
                    serverbound::MOVE_PLAYER_POS
                    | serverbound::MOVE_PLAYER_POS_ROT
                    | serverbound::MOVE_PLAYER_ROT
                    | serverbound::MOVE_PLAYER_STATUS_ONLY
                        if awaiting_teleport.is_some() =>
                    {
                        // They may look round meanwhile. A game that has gone on for a second as if nothing
                        // had happened is told again.
                        let mv = PlayerMove::decode(packet.id, &packet.body)?;
                        if !is_sane(&mv) {
                            return kick(w, name, &crate::lang::tr("kick_bad_move")).await;
                        }
                        if mv.rotation.is_some() {
                            slot.apply_move(&PlayerMove { position: None, rotation: mv.rotation, on_ground: slot.on_ground() });
                        }
                        if let Some((teleport_id, sent)) = awaiting_teleport.as_mut().filter(|(_, sent)| sent.elapsed() >= std::time::Duration::from_secs(1)) {
                            *sent = Instant::now();
                            let (x, y, z) = slot.position();
                            write_typed(w, &SyncPlayerPosition { teleport_id: *teleport_id, x, y, z, yaw: 0.0, pitch: 0.0, keep_look: true }).await?;
                        }
                    }
                    serverbound::MOVE_PLAYER_POS
                    | serverbound::MOVE_PLAYER_POS_ROT
                    | serverbound::MOVE_PLAYER_ROT
                    | serverbound::MOVE_PLAYER_STATUS_ONLY => {
                        let mut mv = PlayerMove::decode(packet.id, &packet.body)?;
                        if !is_sane(&mv) {
                            return kick(w, name, &crate::lang::tr("kick_bad_move")).await;
                        }
                        // Who rides goes where that goes, whatever their game says.
                        if steered.is_none() && mv.position.is_some() && shared.mount_of(slot.uuid()).is_some() {
                            mv.position = None;
                        }
                        slot.apply_move(&mv);
                        if let Some(at) = mv.position {
                            update_pose(&shared, slot, at);
                        }
                        // Plugins hear of each step into another block.
                        if let Some((x, y, z)) = mv.position.filter(|_| shared.plugins.wants("on_move")) {
                            let block = (x.floor() as i32, y.floor() as i32, z.floor() as i32);
                            if last_block != Some(block) {
                                last_block = Some(block);
                                shared.plugins.on_move(&shared, name, block);
                            }
                        }
                        if let Some((x, y, z)) = mv.position {
                            let across = stride.map_or(0.0, |((px, _, pz), _, _, _)| ((x - px).powi(2) + (z - pz).powi(2)).sqrt());
                            stride = Some(((x, y, z), Instant::now(), across, mv.on_ground));
                            // The others hear them walk (but not fly, nor go carefully over the ground).
                            if slot.game_mode() == 3 || slot.is_flying() || mv.on_ground && slot.is_sneaking() || shared.mobs.ridden_kind(slot.uuid()).is_some() {
                                steps.rest((x, y, z));
                            } else {
                                crate::steps::walked(&shared, &mut steps, slot.entity_id(), (x, y, z), crate::steps::Gait { on_ground: mv.on_ground, crouching: slot.is_sneaking(), swimming: slot.is_swimming(), half: 0.3 });
                            }
                            if crate::vitals::Vitals::vulnerable(slot.game_mode()) {
                                let (bx, by, bz) = (x.floor() as i32, y.floor() as i32, z.floor() as i32);
                                let blocks = shared.world.blocks();
                                let at_feet = shared.world.block_at(bx, by, bz);
                                // Riding a strider across overworld lava for fifty blocks (`ride_entity_in_lava`).
                                let riding = shared.mobs.ridden_kind(slot.uuid());
                                let riding_in_lava = riding.is_some() && at_feet.is_some_and(|s| blocks.liquid_of(s).is_some_and(|f| f.0 == crate::fluid::Fluid::Lava));
                                if riding_in_lava {
                                    if let Some((fx, _, fz)) = entered_lava_on_vehicle {
                                        if riding == Some("strider") && shared.dim == 0 {
                                            let across = ((x - fx).powi(2) + (z - fz).powi(2)).sqrt();
                                            let dimension = shared.dimension_name();
                                            let dimension = dimension.trim_start_matches("minecraft:");
                                            crate::advancements::award(&shared, slot.uuid(), "ride_entity_in_lava", &crate::advancements::Event { amount: Some(across), dimension: Some(dimension), entity: Some("strider"), ..Default::default() });
                                        }
                                    } else {
                                        entered_lava_on_vehicle = Some((x, y, z));
                                    }
                                } else {
                                    entered_lava_on_vehicle = None;
                                }
                                // Water and lava, ladders, vines and scaffolding, cobwebs and powder snow break a fall,
                                // as do slow falling and levitation.
                                let soft = at_feet.is_some_and(|s| {
                                    let name = blocks.name_of(s);
                                    blocks.fluid_of(s).is_some() || matches!(name, "ladder" | "vine" | "scaffolding" | "cobweb" | "powder_snow" | "twisting_vines" | "twisting_vines_plant" | "weeping_vines" | "weeping_vines_plant" | "cave_vines" | "cave_vines_plant" | "sweet_berry_bush" | "bubble_column")
                                }) || vitals.effects.has(crate::effects::id::SLOW_FALLING) || vitals.effects.has(crate::effects::id::LEVITATION);
                                if mv.on_ground || soft {
                                    starting_fall = None;
                                }
                                if let Some(((px, py, pz), was_on_ground)) = last_move {
                                    let (dx, dy, dz) = (x - px, y - py, z - pz);
                                    if was_on_ground && !mv.on_ground && dy > 0.2 {
                                        vitals.exhaust(if slot.is_sprinting() { 0.2 } else { 0.05 });
                                        let boost = vitals.effects.amplifier(crate::effects::id::JUMP_BOOST).map_or(0.0, |a| 0.1 * (f64::from(a) + 1.0));
                                        vitals.drift.jump(slot.attribute("jump_strength") + boost, slot.is_sprinting().then(|| slot.rotation().0));
                                        shared.statistics.add(slot.uuid(), crate::statistics::kind::CUSTOM, crate::statistics::custom::JUMP, 1);
                                        crate::happen::tell(crate::happen::Of::Jump, || about![slot.uuid()]);
                                    }
                                    // How far, and how, in centimetres, and what it tires them
                                    // (`ServerPlayer.checkMovementStatistics`).
                                    {
                                        use crate::statistics::{custom, kind};
                                        let cm = |d: f64| (d.min(10.0) * 100.0).round() as i32;
                                        let (flat, whole) = (cm((dx * dx + dz * dz).sqrt()), cm((dx * dx + dy * dy + dz * dz).sqrt()));
                                        let water = |y: f64| shared.world.block_at_resident(bx, y.floor() as i32, bz).and_then(|s| blocks.fluid_of(s)).is_some_and(|f| f.0 == crate::fluid::Fluid::Water);
                                        let in_water = water(y);
                                        been_in_water |= in_water;
                                        let swimming = in_water && slot.is_sprinting();
                                        let eye = if swimming || slot.is_gliding() { 0.4 } else if slot.is_sneaking() { 1.27 } else { 1.62 };
                                        let climbing = at_feet.is_some_and(|s| matches!(blocks.name_of(s), "ladder" | "vine" | "scaffolding" | "twisting_vines" | "twisting_vines_plant" | "weeping_vines" | "weeping_vines_plant" | "cave_vines" | "cave_vines_plant"));
                                        // (A fall is told as from what was last climbed, until they stand on the ground again.)
                                        if climbing {
                                            vitals.climbed = at_feet.map(|s| match blocks.name_of(s) {
                                                "ladder" => "ladder",
                                                "vine" => "vines",
                                                "scaffolding" => "scaffolding",
                                                "twisting_vines" | "twisting_vines_plant" => "twisting_vines",
                                                "weeping_vines" | "weeping_vines_plant" => "weeping_vines",
                                                _ => "other_climbable",
                                            });
                                        } else if was_on_ground && mv.on_ground {
                                            vitals.climbed = None;
                                        }
                                        // Gliding into a wall hurts, by how much speed is lost at once (`LivingEntity.travelFallFlying`).
                                        let along = (dx * dx + dz * dz).sqrt();
                                        if let Some(before) = glide_speed.filter(|_| slot.is_gliding()) {
                                            let lost = before - along;
                                            let hurts = (lost * 10.0 - 3.0) as f32;
                                            if hurts > 0.0 && along < before * 0.4 && crate::vitals::Vitals::vulnerable(slot.game_mode()) {
                                                shared.players.strike(slot.uuid(), crate::players::Blow { amount: hurts, cause: "fly_into_wall", ..Default::default() });
                                            }
                                        }
                                        glide_speed = slot.is_gliding().then_some(along);
                                        let (how, cm, tires) = if swimming {
                                            (custom::SWIM_ONE_CM, whole, 0.01)
                                        } else if water(y + eye) {
                                            (custom::WALK_UNDER_WATER_ONE_CM, whole, 0.01)
                                        } else if in_water {
                                            (custom::WALK_ON_WATER_ONE_CM, flat, 0.01)
                                        } else if climbing {
                                            (custom::CLIMB_ONE_CM, if dy > 0.0 { cm(dy) } else { 0 }, 0.0)
                                        } else if mv.on_ground {
                                            if slot.is_sprinting() {
                                                (custom::SPRINT_ONE_CM, flat, 0.1)
                                            } else if slot.is_sneaking() {
                                                (custom::CROUCH_ONE_CM, flat, 0.0)
                                            } else {
                                                (custom::WALK_ONE_CM, flat, 0.0)
                                            }
                                        } else if slot.is_gliding() {
                                            (custom::AVIATE_ONE_CM, whole, 0.0)
                                        } else {
                                            (custom::FLY_ONE_CM, if flat > 25 { flat } else { 0 }, 0.0)
                                        };
                                        // Riding is counted by what is ridden, and tires nobody.
                                        let (how, cm, tires) = match steered.and_then(crate::statistics::custom_id) {
                                            Some(ridden) => (ridden, whole, 0.0),
                                            None => (how, cm, tires),
                                        };
                                        if cm > 0 {
                                            shared.statistics.add(slot.uuid(), kind::CUSTOM, how, cm);
                                            vitals.exhaust(tires * cm as f32 * 0.01);
                                        }
                                        if !mv.on_ground && y < py && !soft {
                                            // A fall from an explosion, if the player rose first (`fall_after_explosion`).
                                            if starting_fall.is_none() {
                                                starting_fall = Some((x, y, z));
                                                if let Some((impact, cause)) = shared.players.take_explosion_impact(slot.uuid())
                                                    && impact.1 <= y
                                                {
                                                    crate::advancements::award(&shared, slot.uuid(), "fall_after_explosion", &crate::advancements::Event { entity: cause, amount: Some(y - impact.1), ..Default::default() });
                                                }
                                            }
                                        }
                                    }
                                }
                                // Stepping on redstone ore (moved onto it, not on tiptoe) makes it glow.
                                if mv.on_ground && !slot.is_sneaking()
                                    && last_move.is_none_or(|((px, _, pz), _)| (x - px).abs() > 1.0e-4 || (z - pz).abs() > 1.0e-4)
                                {
                                    crate::redstone::lit_ore(&shared, (bx, by - 1, bz));
                                }
                                let went_down = last_move.map_or(0.0, |((_, before, _), _)| before - y);
                                last_move = Some(((x, y, z), mv.on_ground));
                                // Landing on farmland may trample it back to dirt, surer the further the fall, and what grew on it comes loose.
                                if let Some(from) = slot.take_softened() {
                                    vitals.fall_from_at_most(from);
                                }
                                slot.set_fell(vitals.fallen(y));
                                if mv.on_ground {
                                    building::came_down(&shared, slot, (bx, by, bz), vitals.fallen(y));
                                }
                                // Landing ends a glide; gliding itself is no fall.
                                if mv.on_ground && slot.is_gliding() {
                                    slot.set_gliding(false);
                                }
                                let soft = soft || slot.is_gliding();
                                let ground = shared.world.block_at(bx, (y - 0.01).floor() as i32, bz);
                                let under = ground.map_or("", |s| blocks.name_of(s));
                                let landing = ground.map_or(crate::vitals::Landing::HARD, |s| crate::vitals::Landing::on(blocks, s));
                                // (Jump boost lets each level fall a block further unharmed.)
                                let (safe, multiplier) = (slot.attribute("safe_fall_distance"), slot.attribute("fall_damage_multiplier"));
                                // Sliding down the side of a honey block breaks a fall (`HoneyBlock.isSlidingDown`).
                                let slid = (!mv.on_ground && went_down > 0.08).then(|| sliding_on_honey(&shared, (x, y, z))).flatten();
                                if let Some(state) = slid {
                                    vitals.break_fall();
                                    if shared.world_ticks() % 20 == 0 {
                                        crate::advancements::award(&shared, slot.uuid(), "slide_down_block", &crate::advancements::Event { block: Some((blocks, state)), ..Default::default() });
                                    }
                                }
                                let fell = vitals.fallen(y);
                                if mv.on_ground && !soft && fell >= 2.0 {
                                    shared.statistics.add(slot.uuid(), crate::statistics::kind::CUSTOM, crate::statistics::custom::FALL_ONE_CM, (fell * landing.counts * 100.0).round() as i32);
                                }
                                // From the top of the world to the bottom of it, and alive to tell of it.
                                if mv.on_ground && fell >= 379.0 && y + fell >= 319.0 && y <= -59.0 {
                                    crate::advancements::award(&shared, slot.uuid(), "fall_from_height", &crate::advancements::Event { amount: Some(fell), ..Default::default() });
                                }
                                let damage = vitals.moved_onto(y, mv.on_ground, soft || !shared.rules.on(crate::gamerules::rule::FALL_DAMAGE) && y > shared.void_y(), (landing, safe, multiplier), shared.void_y());
                                // A hard landing throws up dust from the block landed on, more the further the fall,
                                // and those round about hear it (the player's own game makes the sounds for them).
                                let power = (fell + 1e-6 - safe).floor();
                                if mv.on_ground && !soft && power > 0.0 && !under.is_empty() && under != "air" {
                                    if let Some(state) = shared.world.block_at(bx, (y - 0.01).floor() as i32, bz) {
                                        let mut options = Vec::new();
                                        titan_protocol::WriteExt::write_varint(&mut options, i32::from(state));
                                        let count = (150.0 * (0.2 + power / 15.0).min(2.5)) as i32;
                                        if let Some(particle) = crate::particles::id("block") {
                                            crate::particles::show_with(&shared, particle, options, (x, y, z), (0.0, 0.0, 0.0), 0.15, count);
                                        }
                                    }
                                }
                                if damage > 0.0 {
                                    let thud = if damage > 4.0 { "entity.player.big_fall" } else { "entity.player.small_fall" };
                                    let ground = crate::sounds::of(under).and_then(|s| Some((s.fall?, s.volume * 0.5, s.pitch * 0.75)));
                                    for (sound, volume, pitch) in crate::sounds::id(thud).map(|s| (s, 1.0, 1.0)).into_iter().chain(ground) {
                                        {
                                            shared.players.broadcast_except(frame(&titan_protocol::packets::play::EntitySound { sound, source: titan_protocol::packets::play::sound_source::PLAYERS, entity_id: slot.entity_id(), volume, pitch }), slot.entity_id());
                                        }
                                    }
                                }
                                if damage > 0.0 {
                                    let cause = if y < shared.void_y() && !mv.on_ground { "out_of_world" } else { landing.cause };
                                    suffer(w, &shared, slot, &mut vitals, damage, cause).await?;
                                }
                            } else if mv.on_ground || slot.game_mode() == 3 || slot.is_flying() {
                                if let Some(from) = dropped_from.take().filter(|_| mv.on_ground && slot.game_mode() != 3) {
                                    building::came_down(&shared, slot, (x.floor() as i32, y.floor() as i32, z.floor() as i32), from - y);
                                }
                            } else {
                                dropped_from = Some(dropped_from.map_or(y, |from| from.max(y)));
                            }
                        }
                        if let Some((x, _, z)) = mv.position {
                            let moved = ((x / 16.0).floor() as i32, (z / 16.0).floor() as i32);
                            if moved != center {
                                let old = center;
                                center = moved;
                                let fresh: Vec<_> = crate::sight::chunks(center, radius)
                                    .into_iter()
                                    .filter(|&c| !crate::sight::has(old, radius, c))
                                    .collect();
                                let mut out = Vec::new();
                                encode_typed(&mut out, &SetCenterChunk { x: center.0, z: center.1 })?;
                                for away in crate::sight::chunks(old, radius).into_iter().filter(|&c| !crate::sight::has(center, radius, c)).map(|(x, z)| ForgetLevelChunk { x, z }) {
                                    encode_typed(&mut out, &away)?;
                                }
                                let left = shared.props.left_behind(old, radius, center, radius);
                                if !left.is_empty() {
                                    encode_typed(&mut out, &titan_protocol::packets::play::RemoveEntities { entity_ids: left })?;
                                }
                                w.write_all(&out).await.map_err(ProtocolError::from)?;
                                // What the player moved away from is no longer needed.
                                to_send.retain(|&c| crate::sight::has(center, radius, c));
                                made.retain(|&c, _| crate::sight::has(center, radius, c));
                                withheld.retain(|&c| crate::sight::has(center, radius, c));
                                to_send.extend(fresh);
                                // What is being made goes on being made (most of it is still wanted);
                                // what comes next is whatever is nearest now.
                                heading = ((center.0 - old.0).signum(), (center.1 - old.1).signum());
                                ready = reorder(&mut to_send, &made, center, heading);
                            }
                        }
                    }
                    serverbound::PLAYER_ACTION => {
                        let action: PlayerAction = packet.decode()?;
                        // A drawn bow let go of shoots.
                        if matches!(action.action, titan_protocol::packets::play::BlockAction::Other(titan_protocol::packets::play::RELEASE_USE_ITEM)) {
                            shared.weapons.release(&shared, slot);
                        }
                        // A spear's thrust.
                        if matches!(action.action, titan_protocol::packets::play::BlockAction::Other(titan_protocol::packets::play::STAB)) && slot.game_mode() != 3 && !vitals.is_dead() {
                            let held = slot.held_stack();
                            if crate::weapons::ready(&held, last_attack.elapsed().as_secs_f32(), slot.attribute("attack_speed") as f32) && crate::iteminfo::has(&held, "piercing_weapon") {
                                last_attack = Instant::now();
                                shared.weapons.thrust(&shared, slot, slot.attribute("attack_damage") as f32);
                            }
                        }
                        if matches!(action.action, titan_protocol::packets::play::BlockAction::Other(titan_protocol::packets::play::RELEASE_USE_ITEM | titan_protocol::packets::play::CANCEL_USE_ITEM)) {
                            shared.weapons.stop(&shared, slot.uuid());
                            if blocking.take().is_some() {
                                show_shield(&shared, slot, None);
                            }
                            if let Some((_, what, _)) = raised.take() {
                                show_shield(&shared, slot, None);
                                if what == "spyglass" {
                                    crate::hands::others_hear(&shared, slot, "item.spyglass.stop_using", 1.0, 1.0);
                                }
                            }
                            if eating.is_some() {
                                show_shield(&shared, slot, None);
                            }
                            eating = None; // let go of the item
                            brushing = None;
                        }
                        building::handle_action(&shared, slot, &action);
                    }
                    serverbound::USE_ITEM => 'use_item: {
                        let used: UseItem = packet.decode()?;
                        // (They use it the way they look now, which their last move need not have told.)
                        if used.yaw.is_finite() && used.pitch.is_finite() {
                            slot.apply_move(&PlayerMove { position: None, rotation: Some((crate::script::wrap(used.yaw), used.pitch.clamp(-90.0, 90.0))), on_ground: slot.on_ground() });
                        }
                        // The player's game is told its guess was heard, as after a click on a block (`ackBlockChangesUpTo`).
                        write_typed(w, &titan_protocol::packets::play::BlockChangedAck { sequence: used.sequence }).await?;
                        // From here on what they hold is what the hand they use holds.
                        let _hand = slot.using(used.off_hand);
                        let held_name = slot.held_item().and_then(crate::drops::item_name);
                        // A plugin may stop it: the player's game is told what they really hold.
                        if let Some(item) = held_name.filter(|_| shared.plugins.wants("on_item_use")) {
                            if shared.plugins.on_item_use(&shared, slot.name(), item) {
                                write_typed(w, &titan_protocol::packets::play::SetPlayerInventory { slot: crate::players::shown_slot(slot.selected_hotbar()), stack: slot.held_stack().to_raw() }).await?;
                                break 'use_item;
                            }
                        }
                        let using = slot.held_stack();
                        // What rests is not used yet.
                        if resting.on(&using) {
                            break 'use_item;
                        }
                        // A shield is raised: from the hand it is in (the other hand only when the main hand has no use of its own).
                        let key = if used.off_hand { 45 } else { 36 + usize::from(slot.selected_hotbar()) };
                        if slot.game_mode() != 3 && crate::uses::Guard::of(&using).is_some() && crate::uses::says(&using, "consumable").is_none() {
                            blocking = Some((Instant::now(), key as u8));
                            show_shield(&shared, slot, Some(used.off_hand));
                        }
                        // A bow, crossbow, trident or spear is raised.
                        if slot.game_mode() != 3 && shared.weapons.start(&shared, slot, used.off_hand) {
                            break 'use_item;
                        }
                        if slot.game_mode() != 3 {
                            match held_name {
                                Some("written_book" | "writable_book") => {
                                    crate::books::read(&shared, slot, used.off_hand);
                                    shared.statistics.item(slot.uuid(), crate::statistics::kind::USED, slot.held_item(), 1);
                                }
                                Some("goat_horn") => {
                                    if let Some(ticks) = crate::hands::blow_horn(&shared, slot) {
                                        let until = Instant::now() + std::time::Duration::from_millis(ticks.max(0) as u64 * 50);
                                        raised = Some((until, "goat_horn", slot.selected_hotbar()));
                                        write_typed(w, &resting.rest(&using, ticks)).await?;
                                        show_shield(&shared, slot, Some(used.off_hand));
                                        shared.statistics.item(slot.uuid(), crate::statistics::kind::USED, slot.held_item(), 1);
                                    }
                                }
                                Some("spyglass") => {
                                    raised = Some((Instant::now() + std::time::Duration::from_secs(60), "spyglass", slot.selected_hotbar()));
                                    show_shield(&shared, slot, Some(used.off_hand));
                                    crate::hands::others_hear(&shared, slot, "item.spyglass.use", 1.0, 1.0);
                                    shared.statistics.item(slot.uuid(), crate::statistics::kind::USED, slot.held_item(), 1);
                                }
                                // A bundle lets out one stack at once, and more while it is held up.
                                Some(name) if name == "bundle" || name.ends_with("_bundle") => {
                                    raised = Some((Instant::now() + std::time::Duration::from_secs(10), name, slot.selected_hotbar()));
                                    crate::hands::shake_out(&shared, slot, 1);
                                    show_shield(&shared, slot, Some(used.off_hand));
                                }
                                Some("knowledge_book") => crate::hands::knowledge_book(&shared, slot),
                                // An empty map becomes a filled one of the land round the player.
                                Some("map") => {
                                    let (x, _, z) = slot.position();
                                    let id = shared.maps.create(&shared, x, z);
                                    shared.statistics.item(slot.uuid(), crate::statistics::kind::USED, slot.held_item(), 1);
                                    if let Some(filled) = crate::maps::filled_map(id) {
                                        if slot.game_mode() == 1 {
                                            if !slot.give(&filled) {
                                                shared.drops.spawn(&shared.players, shared.next_entity_id(), slot.position(), filled);
                                            }
                                        } else {
                                            let left = slot.use_one(slot.selected_hotbar()).unwrap_or_else(|| vec![0]);
                                            if crate::container::item_of(&left).is_none() {
                                                slot.record_stack(36 + i16::from(slot.selected_hotbar()), &filled);
                                                write_typed(w, &titan_protocol::packets::play::SetPlayerInventory { slot: crate::players::shown_slot(slot.selected_hotbar()), stack: filled }).await?;
                                            } else {
                                                write_typed(w, &titan_protocol::packets::play::SetPlayerInventory { slot: crate::players::shown_slot(slot.selected_hotbar()), stack: left }).await?;
                                                if !slot.give(&filled) {
                                                    shared.drops.spawn(&shared.players, shared.next_entity_id(), slot.position(), filled);
                                                }
                                            }
                                        }
                                        if let Some(sound) = crate::sounds::id("ui.cartography_table.take_result") {
                                            write_typed(w, &titan_protocol::packets::play::Sound { sound, source: titan_protocol::packets::play::sound_source::PLAYERS, pos: slot.position(), volume: 1.0, pitch: 1.0 }).await?;
                                        }
                                    }
                                }
                                // An eye of ender thrown into the air flies towards the nearest stronghold.
                                Some("ender_eye") if shared.dim == 0 => {
                                    let (x, y, z) = slot.position();
                                    if shared.eyes.throw(&shared, (x, y + 0.9, z)) {
                                        shared.statistics.item(slot.uuid(), crate::statistics::kind::USED, slot.held_item(), 1);
                                        if slot.spends() {
                                            let left = slot.use_one(slot.selected_hotbar()).unwrap_or_else(|| vec![0]);
                                            write_typed(w, &titan_protocol::packets::play::SetPlayerInventory { slot: crate::players::shown_slot(slot.selected_hotbar()), stack: left }).await?;
                                        }
                                    }
                                }
                                // A firework rocket while gliding pulls the player along.
                                Some("firework_rocket") if slot.is_gliding() => {
                                    if let Some(rocket) = slot.inventory().map(|inv| inv[36 + usize::from(slot.selected_hotbar())].clone()).and_then(|s| crate::drops::with_count_one(&s)).filter(|r| !crate::happen::tell(crate::happen::Of::Boost, || about![slot.uuid(), crate::java::looks::item(r)]).no()) {
                                        shared.statistics.item(slot.uuid(), crate::statistics::kind::USED, slot.held_item(), 1);
                                        shared.rockets.boost(&shared, slot.entity_id(), slot.position(), &rocket);
                                        if slot.spends() {
                                            let left = slot.use_one(slot.selected_hotbar()).unwrap_or_else(|| vec![0]);
                                            write_typed(w, &titan_protocol::packets::play::SetPlayerInventory { slot: crate::players::shown_slot(slot.selected_hotbar()), stack: left }).await?;
                                        }
                                    }
                                }
                                // A fishing rod casts its line, or reels it in.
                                Some("fishing_rod") => {
                                    if let Some(me) = crate::script::select::player_of(&shared, slot.uuid()) {
                                        let eyes = (me.pos.0, me.pos.1 + me.eye, me.pos.2);
                                        let did = shared.fishing.use_rod(&shared, (slot.uuid(), slot.entity_id()), eyes, (used.yaw, used.pitch), &slot.held_stack());
                                        if let crate::fishing::Used::Reeled(worn @ 1..) = did {
                                            if slot.spends() {
                                                crate::wear::change(&shared, slot.uuid(), 36 + slot.selected_hotbar(), worn as i32);
                                            }
                                        }
                                    }
                                }
                                // Snowballs, eggs, ender pearls and bottles o' enchanting are thrown (a pearl rests a second after).
                                Some(name) if crate::throwables::Kind::of_item(name).is_some() => {
                                    let kind = crate::throwables::Kind::of_item(name).unwrap_or(crate::throwables::Kind::Snowball);
                                    let hand = 36 + usize::from(slot.selected_hotbar());
                                    let me = crate::script::select::player_of(&shared, slot.uuid());
                                    if let (Some(stack), Some(me)) = (slot.inventory().map(|inv| inv[hand].clone()).and_then(|s| crate::drops::with_count_one(&s)), me) {
                                        shared.statistics.item(slot.uuid(), crate::statistics::kind::USED, slot.held_item(), 1);
                                        let (lift, power) = kind.launch();
                                        let leaves = crate::weapons::thrown_from(&shared, &me, (used.yaw, used.pitch), lift, power);
                                        shared.throws.throw(&shared, kind, (slot.uuid(), slot.entity_id()), leaves, stack);
                                        if slot.spends() {
                                            let left = slot.use_one(slot.selected_hotbar()).unwrap_or_else(|| vec![0]);
                                            write_typed(w, &titan_protocol::packets::play::SetPlayerInventory { slot: crate::players::shown_slot(slot.selected_hotbar()), stack: left }).await?;
                                        }
                                    }
                                }
                                // A wind charge is thrown.
                                Some("wind_charge") => {
                                    shared.statistics.item(slot.uuid(), crate::statistics::kind::USED, slot.held_item(), 1);
                                    if let Some(me) = crate::script::select::player_of(&shared, slot.uuid()) {
                                        crate::weapons::throw_wind(&shared, &me);
                                    }
                                    if slot.spends() {
                                        let left = slot.use_one(slot.selected_hotbar()).unwrap_or_else(|| vec![0]);
                                        write_typed(w, &titan_protocol::packets::play::SetPlayerInventory { slot: crate::players::shown_slot(slot.selected_hotbar()), stack: left }).await?;
                                    }
                                }
                                // Splash and lingering potions are thrown.
                                Some("splash_potion" | "lingering_potion") => {
                                    let me = crate::script::select::player_of(&shared, slot.uuid());
                                    if let (Some(stack), Some(me)) = (slot.inventory().map(|inv| inv[36 + usize::from(slot.selected_hotbar())].clone()).and_then(|s| crate::drops::with_count_one(&s)), me) {
                                        shared.statistics.item(slot.uuid(), crate::statistics::kind::USED, slot.held_item(), 1);
                                        let leaves = crate::weapons::thrown_from(&shared, &me, (used.yaw, used.pitch), -20.0, 0.5);
                                        shared.splashes.throw(&shared, slot.entity_id(), leaves, stack);
                                        if slot.spends() {
                                            let left = slot.use_one(slot.selected_hotbar()).unwrap_or_else(|| vec![0]);
                                            write_typed(w, &titan_protocol::packets::play::SetPlayerInventory { slot: crate::players::shown_slot(slot.selected_hotbar()), stack: left }).await?;
                                        }
                                    }
                                }
                                _ => {}
                            }
                        }
                        // What says it rests does, once it is used (food, once it is eaten).
                        if slot.game_mode() != 3 && crate::uses::says(&using, "consumable").is_none() {
                            if let Some(rest) = resting.used(&using) {
                                write_typed(w, &rest).await?;
                            }
                        }
                        if slot.game_mode() != 3 {
                            building::handle_use_item(&shared, slot, &used);
                        }
                        if used.off_hand && slot.inventory().is_some_and(|inv| crate::container::item_of(&inv[45]).is_some()) {
                            slot.swing_off_hand();
                        }
                        // Food and drink are started on (in creative too, hungry or not), and what is worn is put on.
                        if slot.game_mode() != 3 {
                            if crate::uses::says(&using, "consumable").is_some() {
                                eating = crate::uses::Eating::start(using, slot.selected_hotbar(), &vitals, !crate::vitals::Vitals::vulnerable(slot.game_mode()));
                                if eating.is_some() {
                                    show_shield(&shared, slot, Some(used.off_hand));
                                }
                            } else {
                                crate::uses::put_on(&shared, slot);
                            }
                        }
                    }
                    serverbound::USE_ITEM_ON => {
                        let used: UseItemOn = packet.decode()?;
                        let _hand = slot.using(used.off_hand);
                        building::handle_use(&shared, slot, &hotbar, &used);
                        // A rocket set off on a block climbs from there.
                        let key = if used.off_hand { 45 } else { 36 + slot.selected_hotbar() };
                        if let Some(rocket) = shared.players.slot_of(slot.uuid(), key).map(|s| crate::menu::Stack::from_raw(&s)).filter(|s| !slot.is_gliding() && slot.game_mode() != 3 && slot.reaches(used.pos) && !s.is_empty() && crate::drops::item_name(s.item) == Some("firework_rocket")) {
                            let (dx, dy, dz) = [(0, -1, 0), (0, 1, 0), (0, 0, -1), (0, 0, 1), (-1, 0, 0), (1, 0, 0)][usize::from(used.face.min(5))];
                            let on = |b: i32, c: f32, d: i32| f64::from(b) + f64::from(c) + f64::from(d) * 0.15;
                            shared.rockets.light(&shared, (on(used.pos.0, used.cursor[0], dx), on(used.pos.1, used.cursor[1], dy), on(used.pos.2, used.cursor[2], dz)), Some((slot.uuid(), slot.entity_id())), &rocket);
                            shared.statistics.item(slot.uuid(), crate::statistics::kind::USED, Some(rocket.item), 1);
                            if slot.spends() {
                                shared.players.set_slot(slot.uuid(), key, crate::menu::Stack { count: rocket.count - 1, ..rocket }.to_raw());
                            }
                        }
                        // A brush on a block starts brushing it.
                        if slot.reaches(used.pos) && slot.game_mode() != 3 && slot.held_item().and_then(crate::drops::item_name) == Some("brush") {
                            brushing = Some(((used.pos, used.face), Instant::now(), 0));
                        }
                        if used.off_hand && slot.inventory().is_some_and(|inv| crate::container::item_of(&inv[45]).is_some()) {
                            slot.swing_off_hand();
                        }
                    }
                    serverbound::ATTACK => {
                        let hit: titan_protocol::packets::play::Attack = packet.decode()?;
                        // What pierces strikes only by a thrust, and some must have recovered so far first.
                        let weapon = slot.held_stack();
                        let may = !crate::iteminfo::has(&weapon, "piercing_weapon") && crate::weapons::ready(&weapon, last_attack.elapsed().as_secs_f32(), slot.attribute("attack_speed") as f32);
                        // (One that strikes only from afar does nothing to somebody close by.)
                        let least = crate::weapons::reach_of(&weapon, slot.game_mode() == 1, 3.0);
                        let may = may && (least.least - least.margin <= 3.0 || crate::powers::being(&shared, hit.entity_id).is_none_or(|b| {
                            let (at, half) = (slot.position(), b.size.0 / 2.0);
                            let off = |a: f64, lo: f64, hi: f64| (lo - a).max(a - hi).max(0.0);
                            let d = (off(at.0, b.pos.0 - half, b.pos.0 + half), off(at.1 + 1.62, b.pos.1, b.pos.1 + b.size.1), off(at.2, b.pos.2 - half, b.pos.2 + half));
                            (d.0 * d.0 + d.1 * d.1 + d.2 * d.2).sqrt() >= least.least - least.margin - 3.0
                        }));
                        if may && slot.game_mode() != 3 && !vitals.is_dead() {
                            let item = slot.held_item().and_then(crate::drops::item_name);
                            // 1.8's rules, for those `old_combat` gives them to: no cooldown, no sweep.
                            let old = match shared.config.old_combat.as_str() {
                                "everyone" => true,
                                "1.8_players" => slot.game_protocol() <= 47,
                                _ => false,
                            };
                            // A swing made before the weapon has recovered is weaker (`Player.attack`).
                            let recovered = if old { 1.0 } else { crate::combat::recovered(last_attack.elapsed().as_secs_f32(), slot.attribute("attack_speed") as f32) };
                            last_attack = Instant::now();
                            let full = recovered > 0.9;
                            // A full swing while sprinting knocks further.
                            let sprint_blow = full && slot.is_sprinting();
                            // A full one while falling is a critical hit: not sprinting, not blinded,
                            // and not in water or on a ladder (which end a fall).
                            let falling = last_move.is_some_and(|(_, on_ground)| !on_ground) && vitals.is_falling();
                            // (1.8 let a sprinting player strike one too.)
                            let critical = full && falling && (old || !slot.is_sprinting()) && !vitals.effects.has(crate::effects::id::BLINDNESS);
                            // (Strength adds to a hit and weakness takes from it.)
                            let damage = if old { (crate::combat::old_attack_damage(item) + vitals.effects.attack_bonus()).max(0.0) } else { slot.attribute("attack_damage") as f32 };
                            // A full swing of a sword, on the ground and moving no faster than a walk, sweeps.
                            let walking = stride.is_some_and(|(_, at, across, on_ground)| on_ground && (at.elapsed() > std::time::Duration::from_millis(100) || across < 0.25));
                            let sweep = !old && full && !critical && !sprint_blow && walking && item.is_some_and(|n| n.ends_with("_sword"));
                            let me = slot.position();
                            let range = crate::weapons::reach_of(&weapon, slot.game_mode() == 1, slot.attribute("entity_interaction_range"));
                            let reach = crate::mobs::ATTACK_REACH + range.most + range.margin - 3.0;
                            let done = crate::script::select::player_of(&shared, slot.uuid()).map(|me| crate::melee::swing(&shared, &me, hit.entity_id, &crate::melee::Swing { damage, recovered, critical, sprint: sprint_blow, reach, ..crate::melee::Swing::with(&weapon) })).unwrap_or_default();
                            if done.smashed {
                                vitals.break_fall();
                                slot.set_fell(0.0);
                                // (Thrown up again by the mace, they must land another blow to come down safely.)
                                if crate::enchant::level(&weapon, "wind_burst") == 0 {
                                    shared.players.soften(slot.uuid());
                                }
                            }
                            let sound = |name: &str| {
                                if let Some(sound) = crate::sounds::id(name) {
                                    shared.players.broadcast_near(frame(&titan_protocol::packets::play::EntitySound { sound, source: titan_protocol::packets::play::sound_source::PLAYERS, entity_id: slot.entity_id(), volume: 1.0, pitch: 1.0 }), me.0.floor() as i32, me.2.floor() as i32);
                                }
                            };
                            if done.landed {
                                if sprint_blow {
                                    sound("entity.player.attack.knockback");
                                }
                                if !done.hurt {
                                    sound("entity.player.attack.nodamage");
                                }
                            }
                            // (A blow that did no harm costs nothing.)
                            if done.hurt {
                                if sprint_blow {
                                    slot.set_sprinting(false);
                                }
                                if critical {
                                    sound("entity.player.attack.crit");
                                    shared.players.broadcast_near(crate::players::frame(&titan_protocol::packets::play::Animate { entity_id: hit.entity_id, action: titan_protocol::packets::play::Animate::CRITICAL_HIT }), me.0.floor() as i32, me.2.floor() as i32);
                                }
                                if sweep {
                                    sound("entity.player.attack.sweep");
                                    crate::melee::sweep_round(&shared, slot, hit.entity_id, done.plain, &weapon, recovered);
                                } else if !critical {
                                    sound(if full { "entity.player.attack.strong" } else { "entity.player.attack.weak" });
                                }
                                vitals.exhaust(0.1);
                                if slot.game_mode() != 1 && done.alive {
                                    if item.is_some_and(|_| crate::wear::cost_of_hitting(&slot.held_stack()) > 0) {
                                        shared.statistics.item(slot.uuid(), crate::statistics::kind::USED, slot.held_item(), 1);
                                    }
                                    building::wear_held_tool(&shared, slot, crate::wear::cost_of_hitting);
                                }
                            }
                        }
                    }
                    serverbound::BLOCK_ENTITY_TAG_QUERY | serverbound::ENTITY_TAG_QUERY => {
                        // F3+I: what is known of the block or creature looked at, for operators.
                        let mut r = titan_protocol::Reader::new(&packet.body);
                        let question = r.read_varint()?;
                        let block = packet.id == serverbound::BLOCK_ENTITY_TAG_QUERY;
                        let (pos, entity) = if block { (titan_protocol::packets::play::unpack_position(r.read_i64()?), 0) } else { ((0, 0, 0), r.read_varint()?) };
                        if crate::access::op_level(name) >= 2 {
                            let tag = if block { shared.world.block_at_resident(pos.0, pos.1, pos.2).and_then(|_| crate::script::data::block_nbt(&shared, pos)) } else { crate::script::data::entity_nbt(&shared, entity) };
                            if block || tag.is_some() {
                                let nbt = tag.map_or_else(|| vec![0], |t| crate::nbt::write_network(&t));
                                write_typed(w, &titan_protocol::packets::play::TagQueryAnswer { question, nbt }).await?;
                            }
                        }
                    }
                    serverbound::TELEPORT_TO_ENTITY => {
                        // A spectator picks somebody from their menu, whichever dimension they are in.
                        let who = titan_protocol::Reader::new(&packet.body).read_uuid()?;
                        if slot.game_mode() == 3 && who != slot.uuid() {
                            if let Some((_, _, _, view, at, _)) = shared.players.someone(who) {
                                if view.dim == slot.dim() {
                                    shared.players.teleport(slot.name(), at);
                                } else {
                                    shared.players.send_to_dimension(slot.uuid(), view.dim, at);
                                }
                            }
                        }
                    }
                    serverbound::PICK_ITEM_FROM_BLOCK | serverbound::PICK_ITEM_FROM_ENTITY => {
                        // Middle click: the block's own item, or a creature's spawn egg.
                        let mut r = titan_protocol::Reader::new(&packet.body);
                        let wanted = if packet.id == serverbound::PICK_ITEM_FROM_BLOCK {
                            let pos = titan_protocol::packets::play::unpack_position(r.read_i64()?);
                            let all = r.read_bool()? && slot.game_mode() == 1;
                            let picks = slot.reaches(pos) && !crate::happen::tell(crate::happen::Of::PickBlock, || about![slot.uuid(), pos.0, pos.1, pos.2, all]).no();
                            picks.then(|| crate::pick::block(&shared, pos, all)).flatten()
                        } else {
                            let entity = r.read_varint()?;
                            let all = r.read_bool().unwrap_or(false);
                            let picks = touches(&shared, slot, entity) && !crate::happen::tell(crate::happen::Of::PickEntity, || about![slot.uuid(), entity, all]).no();
                            picks.then(|| crate::pick::entity(&shared, entity)).flatten()
                        };
                        if let Some(item) = wanted {
                            for (index, stack) in slot.pick_item(&item) {
                                write_typed(w, &titan_protocol::packets::play::SetPlayerInventory { slot: i32::from(index), stack }).await?;
                            }
                            let selected = slot.selected_hotbar();
                            hotbar.select(i16::from(selected));
                            write_typed(w, &titan_protocol::packets::play::SetHeldSlot { slot: i32::from(selected) }).await?;
                        }
                    }
                    serverbound::SET_CARRIED_ITEM => {
                        let selected: SetCarriedItem = packet.decode()?;
                        if !hotbar.select(selected.slot) {
                            return kick(w, name, &crate::lang::tr("kick_bad_hotbar")).await;
                        }
                        let before = slot.held_item();
                        let was = slot.selected_hotbar();
                        if crate::java::heard::turned_to(slot.uuid(), was, selected.slot as u8) {
                            hotbar.select(i16::from(was));
                            write_typed(w, &titan_protocol::packets::play::SetHeldSlot { slot: i32::from(was) }).await?;
                        } else {
                            slot.select_hotbar(selected.slot as u8);
                        }
                        // Another weapon has yet to be raised.
                        if slot.held_item() != before {
                            last_attack = Instant::now();
                        }
                    }
                    serverbound::ACCEPT_TELEPORTATION => {
                        // (Only the last one counts, and only if there was one: a game that makes them up
                        // would never fall.)
                        let id = titan_protocol::Reader::new(&packet.body).read_varint()?;
                        if let Some(put) = slot.take_put() {
                            awaiting_teleport = Some((put, Instant::now()));
                        }
                        if awaiting_teleport.is_none_or(|(awaited, _)| awaited != id) {
                            continue;
                        }
                        // A teleport is not a fall, whatever height it started from.
                        dropped_from = None;
                        vitals.forget_fall();
                        last_move = None;
                        entered_lava_on_vehicle = None;
                        starting_fall = None;
                        awaiting_teleport = None;
                        moves.reset();
                    }
                    serverbound::CLIENT_COMMAND => {
                        let command: titan_protocol::packets::play::ClientCommand = packet.decode()?;
                        // The statistics screen asks for them.
                        if command.action == 1 {
                            write_typed(w, &titan_protocol::packets::play::AwardStats { entries: shared.statistics.all(slot.uuid()) }).await?;
                        }
                        // And an operator's screen of game rules for those.
                        if command.action == 2 && crate::access::op_level(name) >= 2 {
                            let rules = shared.rules.names().filter_map(|rule| Some((format!("minecraft:{rule}"), shared.rules.get(rule)?))).collect();
                            write_typed(w, &titan_protocol::packets::play::GameRuleValues { rules }).await?;
                        }
                        // The credits are over: home, as if through the portal.
                        if command.action == 0 && won {
                            won = false;
                            slot.see_credits();
                            travel = Some((0, None, 1));
                        }
                        if command.action == 0 && vitals.is_dead() {
                            crate::container::fall_out(&shared, slot, &hotbar);
                            vitals.revive();
                            burning_until = None;
                            // (Their inventory, experience and score come along only where they are kept.)
                            if !shared.rules.on(crate::gamerules::rule::KEEP_INVENTORY) && slot.game_mode() != 3 {
                                slot.reset_xp(true);
                            }
                            slot.lay_effects(Vec::new());
                            crate::attributes::refresh(&shared, slot.uuid());
                            vitals.set_most(slot.attribute("max_health") as f32);
                            vitals.fill();
                            // (Monsters leave the dead alone: they are told of it now, not when
                            // something next hurts or heals the player.)
                            slot.set_health(vitals.health());
                            slot.set_food(vitals.food());
                            vitals.begin_loading();
                            shared.plugins.on_respawn(&shared, name);
                            // Back to their bed or respawn anchor if it is still there, or to the world's spawn.
                            let (dim, to) = come_back(home, slot, true).await;
                            travel = Some((dim, Some(to), 0));
                            hotbar.leave();
                            // In hardcore there is no coming back to life: only watching.
                            if shared.config.hardcore && slot.game_mode() != 3 {
                                shared.players.set_game_mode(name, 3);
                            }
                        }
                    }
                    serverbound::CONTAINER_CLICK => {
                        container::handle_click(&shared, slot, &mut hotbar, &packet.decode::<titan_protocol::packets::play::ContainerClick>()?);
                    }
                    serverbound::INTERACT => {
                        // Getting into a vehicle, holding food out to an animal, or trading with a villager.
                        let mut r = titan_protocol::Reader::new(&packet.body);
                        let (entity, hand) = (r.read_varint()?, r.read_varint()?);
                        if !touches(&shared, slot, entity) {
                            continue;
                        }
                        if slot.game_mode() != 3 && crate::java::touched(&shared, slot.uuid(), entity, false, hand != 0) {
                            // (Their game may have taken one from the stack: it is shown again as it is.)
                            crate::books::show_all(&shared, slot);
                            continue;
                        }
                        if slot.game_mode() != 3 {
                            use crate::happen::{Of, tell, wanted};
                            let with = if hand == 0 { slot.held_stack().to_raw() } else { shared.players.slot_of(slot.uuid(), 45).unwrap_or_default() };
                            let name = crate::container::item_of(&with).and_then(crate::drops::item_name);
                            let stopped = match name {
                                Some("shears") if wanted(Of::Shear) && shared.mobs.shearable(entity) => tell(Of::Shear, || about![slot.uuid(), entity, crate::java::looks::item(&with)]).no(),
                                _ if !wanted(Of::Leash) && !wanted(Of::Unleash) => false,
                                _ => match shared.mobs.leasher(&shared, entity) {
                                    Some(by) if by == slot.entity_id() => tell(Of::Unleash, || about![slot.uuid(), entity]).no(),
                                    None if name == Some("lead") => tell(Of::Leash, || about![slot.uuid(), entity]).no(),
                                    _ => false,
                                },
                            };
                            if stopped {
                                crate::books::show_all(&shared, slot);
                                continue;
                            }
                        }
                        let before_mount = shared.mount_of(slot.uuid()).map(|m| m.0);
                        let trader = if hand == 0 && slot.game_mode() != 3 { shared.mobs.trader(entity) } else { None };
                        let _hand = slot.using(hand != 0);
                        let held = slot.held_stack().to_raw();
                        // The other hand gives, names, dyes and shears, but opens and rides nothing.
                        let has = hand == 0 || slot.held_item().is_some();
                        let spot = titan_protocol::packets::play::read_lp_vec3(&mut r).unwrap_or_default();
                        // The other hand has a go only where the first had nothing to do.
                        let key = 36 + slot.selected_hotbar();
                        let with = held.clone();
                        let placed = if slot.game_mode() == 3 || (slot.is_sneaking() && shared.props.soft(entity)) { None } else { shared.props.interact(&shared, entity, &with, spot, (slot.uuid(), slot.position()), slot.game_mode() == 1) };
                        if let Some(used) = placed {
                            // Put in a frame or on an armor stand, or taken from it, or turned.
                            match used {
                                crate::props::Used::One if slot.spends() => {
                                    let mut left = crate::menu::Stack::from_raw(&with);
                                    left.count -= 1;
                                    shared.players.set_slot(slot.uuid(), key, if left.count > 0 { left.to_raw() } else { vec![0] });
                                }
                                crate::props::Used::Swapped(stack) => shared.players.set_slot(slot.uuid(), key, stack),
                                _ => {}
                            }
                        } else if let Some(used) = (slot.game_mode() != 3 && slot.held_item().and_then(crate::drops::item_name) != Some("name_tag")).then(|| shared.mobs.use_lead(&shared, (slot.uuid(), slot.entity_id(), slot.position()), (slot.game_mode() == 1, slot.is_sneaking()), crate::drops::item_name(crate::menu::Stack::from_raw(&with).item), entity)).flatten() {
                            // Put on a lead, taken off it, or tied up.
                            match used {
                                crate::mobs::Used::Lead if slot.spends() => {
                                    let mut left = crate::menu::Stack::from_raw(&with);
                                    left.count -= 1;
                                    shared.players.set_slot(slot.uuid(), key, if left.count > 0 { left.to_raw() } else { vec![0] });
                                }
                                crate::mobs::Used::Shears if slot.spends() => building::wear_held_tool(&shared, slot, |_| 1),
                                _ => {}
                            }
                        } else if let Some((store, kind, title)) = (hand == 0 && slot.game_mode() != 3).then(|| shared.vehicles.opens(entity, slot.is_sneaking())).flatten() {
                            // A chest or hopper minecart, or a chest boat, is opened.
                            container::open_cart(&shared, slot, &hotbar, store, kind, &title);
                        } else if let Some(used) = (hand == 0 && slot.game_mode() != 3 && !slot.is_sneaking()).then(|| shared.vehicles.mount(&shared, (slot.uuid(), slot.entity_id()), slot.position(), slot.held_item().and_then(crate::drops::item_name), entity)).flatten() {
                            // In it now (or it was taken); or its furnace has the coal.
                            if used && slot.spends() {
                                let left = slot.use_one(slot.selected_hotbar()).unwrap_or_else(|| vec![0]);
                                write_typed(w, &titan_protocol::packets::play::SetPlayerInventory { slot: crate::players::shown_slot(slot.selected_hotbar()), stack: left }).await?;
                            }
                        } else if let Some(took) = (has && slot.game_mode() != 3).then(|| shared.mobs.use_on_copper_golem(&shared, entity, slot.held_item().and_then(crate::drops::item_name), slot.position())).flatten() {
                            match took {
                                crate::mobs::copper::Took::One => drop(crate::books::take_one(&shared, slot)),
                                crate::mobs::copper::Took::Wear if slot.spends() => building::wear_held_tool(&shared, slot, |_| 1),
                                _ => {}
                            }
                        } else if has && slot.game_mode() != 3 && slot.held_item().and_then(crate::drops::item_name) == Some("name_tag") && crate::enchant::name(&crate::menu::Stack::from_raw(&held)).is_some_and(|name| named(&shared, slot, entity, name)) {
                            // Named: the tag is used up.
                            if slot.spends() {
                                let left = slot.use_one(slot.selected_hotbar()).unwrap_or_else(|| vec![0]);
                                write_typed(w, &titan_protocol::packets::play::SetPlayerInventory { slot: crate::players::shown_slot(slot.selected_hotbar()), stack: left }).await?;
                            }
                        } else if let Some(took) = (has && slot.game_mode() != 3).then(|| shared.mobs.touch(&shared, &crate::mobs::touch::Reach { who: slot.uuid(), held: &slot.held_stack(), sneaking: slot.is_sneaking(), creative: slot.game_mode() == 1 }, entity)).flatten() {
                            // Fed, brushed, shorn, put in a bucket, given a chest, or its window opened.
                            match took {
                                crate::mobs::touch::Took::One => drop(crate::books::take_one(&shared, slot)),
                                crate::mobs::touch::Took::Swapped(stack) => {
                                    if slot.spends() {
                                        drop(crate::books::take_one(&shared, slot));
                                    }
                                    crate::books::hand_over(&shared, slot, &stack);
                                }
                                crate::mobs::touch::Took::Given(stack) => crate::books::hand_over(&shared, slot, &stack),
                                crate::mobs::touch::Took::Wear(n) if slot.spends() => drop(crate::wear::change(&shared, slot.uuid(), 36 + slot.selected_hotbar(), n)),
                                crate::mobs::touch::Took::Opened => container::open_mount(&shared, slot, &hotbar, entity),
                                _ => {}
                            }
                        } else if let Some(used) = (hand == 0 && slot.game_mode() != 3 && !slot.is_sneaking()).then(|| shared.mobs.ride(&shared, (slot.uuid(), slot.entity_id()), entity, &slot.held_stack())).flatten() {
                            // Saddled it (the saddle is used up), or got on.
                            if used && slot.spends() {
                                let left = slot.use_one(slot.selected_hotbar()).unwrap_or_else(|| vec![0]);
                                write_typed(w, &titan_protocol::packets::play::SetPlayerInventory { slot: crate::players::shown_slot(slot.selected_hotbar()), stack: left }).await?;
                            }
                        } else if let Some(trader) = trader {
                            match trader {
                                // (Asleep, or with somebody else at its stall, it has no time for them.)
                                _ if shared.mobs.engaged(entity, slot.uuid()) => {}
                                Some(trader) => container::open_merchant(&shared, slot, &hotbar, entity, &trader),
                                None => shared.mobs.refuse(&shared, entity),
                            }
                        } else if let Some(used) = (has && slot.game_mode() != 3).then(|| shared.mobs.tame_or_sit(&shared, entity, slot.uuid(), slot.held_item().and_then(crate::drops::item_name))).flatten() {
                            // A bone or fish given (used up), or a pet told to sit or stand.
                            if used && slot.spends() {
                                let left = slot.use_one(slot.selected_hotbar()).unwrap_or_else(|| vec![0]);
                                write_typed(w, &titan_protocol::packets::play::SetPlayerInventory { slot: crate::players::shown_slot(slot.selected_hotbar()), stack: left }).await?;
                            }
                        } else if slot.game_mode() != 3 && slot.held_item().and_then(crate::drops::item_name).is_some_and(|item| item.ends_with("_dye") && !undyed(&shared, slot, entity, item) && shared.mobs.dye(&shared, entity, slot.uuid(), item)) {
                            // The dye is used up.
                            if slot.spends() {
                                let left = slot.use_one(slot.selected_hotbar()).unwrap_or_else(|| vec![0]);
                                write_typed(w, &titan_protocol::packets::play::SetPlayerInventory { slot: crate::players::shown_slot(slot.selected_hotbar()), stack: left }).await?;
                            }
                        } else if slot.game_mode() != 3 && slot.held_item().and_then(crate::drops::item_name) == Some("shears") && shared.mobs.shear(&shared, entity) {
                            crate::vibrations::by(&shared, slot, "shear");
                            // Shorn: the shears wear.
                            if slot.spends() {
                                building::wear_held_tool(&shared, slot, |_| 1);
                            }
                        } else if let Some(filled) = (slot.game_mode() != 3).then(|| slot.held_item().and_then(crate::drops::item_name)).flatten().and_then(|held| shared.mobs.milk(&shared, entity, held)) {
                            // A bucket of milk, or a bowl of stew from a mooshroom, for the empty one.
                            if slot.spends() {
                                let left = slot.use_one(slot.selected_hotbar()).unwrap_or_else(|| vec![0]);
                                write_typed(w, &titan_protocol::packets::play::SetPlayerInventory { slot: crate::players::shown_slot(slot.selected_hotbar()), stack: left }).await?;
                                if let Some(item) = crate::drops::item_named(filled) {
                                    let stack = crate::drops::stack_of(item, 1);
                                    if !slot.give(&stack) {
                                        let at = slot.position();
                                        shared.drops.spawn(&shared.players, shared.next_entity_id(), (at.0, at.1 + 1.0, at.2), stack);
                                    }
                                }
                            }
                        } else if slot.game_mode() != 3 {
                            if let Some(food) = slot.held_item().and_then(crate::drops::item_name) {
                                if shared.mobs.feed(&shared, entity, food, slot.uuid()) {
                                    crate::vibrations::by(&shared, slot, "entity_interact");
                                    if slot.spends() {
                                        let _ = slot.use_one(slot.selected_hotbar());
                                    }
                                }
                            }
                        }
                        if crate::vibrations::wanted(&shared) && shared.mount_of(slot.uuid()).is_some_and(|m| Some(m.0) != before_mount) {
                            crate::vibrations::by(&shared, slot, "entity_mount");
                        }
                        // (Got on: a plugin may have them get off again.)
                        if crate::happen::wanted(crate::happen::Of::Mount)
                            && let Some((mount, _)) = shared.mount_of(slot.uuid()).filter(|m| Some(m.0) != before_mount)
                            && crate::happen::tell(crate::happen::Of::Mount, || about![slot.entity_id(), mount]).no()
                        {
                            shared.vehicles.dismount(&shared, slot.uuid()).or_else(|| shared.mobs.dismount(&shared, slot.uuid())).or_else(|| shared.props.dismount(&shared, slot.uuid()));
                        }
                    }
                    serverbound::CONTAINER_BUTTON_CLICK => {
                        let mut r = titan_protocol::Reader::new(&packet.body);
                        let (window, button) = (r.read_varint()?, r.read_varint()?);
                        container::handle_button(&shared, slot, &hotbar, window, button);
                    }
                    serverbound::SELECT_TRADE => {
                        let index = titan_protocol::Reader::new(&packet.body).read_varint()?;
                        container::handle_select_trade(&shared, slot, &hotbar, index);
                    }
                    serverbound::PLACE_RECIPE => {
                        let mut r = titan_protocol::Reader::new(&packet.body);
                        let (window, shown, most) = (r.read_varint()?, r.read_varint()?, r.read_bool()?);
                        container::handle_place_recipe(&shared, slot, &hotbar, window, shown, most);
                    }
                    serverbound::RECIPE_BOOK_CHANGE_SETTINGS => {
                        let mut r = titan_protocol::Reader::new(&packet.body);
                        let (kind, open, only) = (r.read_varint()?, r.read_bool()?, r.read_bool()?);
                        crate::recipebook::handle_settings(&shared, slot.uuid(), kind, open, only);
                    }
                    serverbound::RECIPE_BOOK_SEEN_RECIPE => {
                        crate::recipebook::handle_seen(&shared, slot.uuid(), titan_protocol::Reader::new(&packet.body).read_varint()?);
                    }
                    serverbound::BUNDLE_ITEM_SELECTED => {
                        let mut r = titan_protocol::Reader::new(&packet.body);
                        let (place, which) = (r.read_varint()?, r.read_varint()?);
                        hotbar.bundle.set(usize::try_from(place).ok().map(|p| (p, which)));
                    }
                    serverbound::CONTAINER_SLOT_STATE_CHANGED => {
                        let mut r = titan_protocol::Reader::new(&packet.body);
                        let (place, window, on) = (r.read_varint()?, r.read_varint()?, r.read_bool()?);
                        container::handle_slot_state(&shared, slot, &hotbar, window, place, on);
                    }
                    serverbound::EDIT_BOOK => {
                        if let Some((key, book)) = crate::books::handle_edit(slot, &packet.body)? {
                            if crate::happen::tell(crate::happen::Of::Book, || about![slot.uuid(), key, crate::java::looks::item(&book.to_raw())]).no() {
                                crate::books::show_hand(&shared, slot);
                                continue;
                            }
                            shared.players.set_slot(slot.uuid(), key, book.to_raw());
                        }
                    }
                    serverbound::RENAME_ITEM => {
                        let text = titan_protocol::Reader::new(&packet.body).read_string(100)?;
                        container::handle_rename(&shared, slot, &hotbar, &text);
                    }
                    serverbound::CONTAINER_CLOSE => {
                        container::handle_close(&shared, slot, &hotbar, packet.decode::<titan_protocol::packets::play::ContainerCloseRequest>()?.window);
                    }
                    serverbound::SET_COMMAND_BLOCK => crate::script::blocks::set(&shared, slot, &packet.decode::<SetCommandBlock>()?),
                    serverbound::COMMAND_SUGGESTION => {
                        let asked: titan_protocol::packets::play::CommandSuggestion = packet.decode()?;
                        // (Only for commands they may use: the rest tell them nothing.)
                        let first = asked.typed.trim_start_matches('/').split_whitespace().next().unwrap_or("").to_ascii_lowercase();
                        let line = asked.typed.strip_prefix('/').unwrap_or(&asked.typed);
                        if line.contains(' ') && let Some(fit) = tokio::task::block_in_place(|| shared.plugins.complete(&shared, name, line, crate::access::is_op(name))) {
                            let partial = line.rsplit(' ').next().unwrap_or("").len();
                            write_typed(w, &titan_protocol::packets::play::CommandSuggestions { id: asked.id, start: (asked.typed.len() - partial) as i32, length: partial as i32, fit }).await?;
                            continue;
                        }
                        // A Java plugin's command is completed by the plugin, which knows what it takes
                        // (and what whoever asks may see of it).
                        if line.contains(' ') && crate::java::owns(line.split(' ').next().unwrap_or("")) {
                            let mut fit = tokio::task::block_in_place(|| crate::java::complete(name, line));
                            fit.truncate(200);
                            if !fit.is_empty() {
                                let partial = line.rsplit(' ').next().unwrap_or("").len();
                                write_typed(w, &titan_protocol::packets::play::CommandSuggestions { id: asked.id, start: (asked.typed.len() - partial) as i32, length: partial as i32, fit }).await?;
                            }
                            continue;
                        }
                        let answer = tokio::task::block_in_place(|| crate::happen::tell(crate::happen::Of::Complete, || about![slot.uuid(), asked.typed]));
                        match answer {
                            crate::happen::Answer::Yes => {}
                            crate::happen::Answer::No => continue,
                            crate::happen::Answer::Instead(all) => {
                                let partial = asked.typed.rsplit([' ', '/']).next().unwrap_or("").len();
                                let fit = all.lines().take(200).map(str::to_owned).collect();
                                write_typed(w, &titan_protocol::packets::play::CommandSuggestions { id: asked.id, start: (asked.typed.len() - partial) as i32, length: partial as i32, fit }).await?;
                                continue;
                            }
                        }
                        let may = commands::may(&shared, name, crate::access::op_level(name), crate::script::bare(&first));
                        // Answer even with no matches: silence leaves the previous
                        // game's suggestions on screen when the player is not allowed.
                        let (start, length, fit) = if may {
                            crate::suggest::of(&shared, &asked.typed).unwrap_or((0, 0, Vec::new()))
                        } else {
                            (0, 0, Vec::new())
                        };
                        write_typed(w, &titan_protocol::packets::play::CommandSuggestions { id: asked.id, start: start as i32, length: length as i32, fit }).await?;
                    }
                    serverbound::SET_BEACON => crate::container::set_beacon(&shared, slot, &hotbar, &packet.decode::<SetBeacon>()?),
                    serverbound::SET_COMMAND_MINECART => crate::script::blocks::set_cart(&shared, slot, &packet.decode::<SetCommandMinecart>()?),
                    serverbound::SET_STRUCTURE_BLOCK => crate::mapmaker::set_structure(&shared, slot, &packet.decode::<SetStructureBlock>()?),
                    serverbound::SET_JIGSAW_BLOCK => crate::mapmaker::set_jigsaw(&shared, slot, &packet.decode::<SetJigsawBlock>()?),
                    serverbound::JIGSAW_GENERATE => crate::mapmaker::generate(&shared, slot, &packet.decode::<JigsawGenerate>()?),
                    serverbound::SET_TEST_BLOCK => crate::mapmaker::set_test(&shared, slot, &packet.decode::<SetTestBlock>()?),
                    // (The error the client has comes last and is left unread.)
                    serverbound::TEST_INSTANCE_BLOCK_ACTION => crate::trials::act(&shared, slot, &packet.decode_prefix::<TestInstanceBlockAction>()?),
                    serverbound::SIGN_UPDATE => {
                        building::handle_sign_update(&shared, slot, &packet.decode::<titan_protocol::packets::play::UpdateSign>()?);
                    }
                    serverbound::SET_CREATIVE_MODE_SLOT => {
                        // Only the start of the stack matters; see the packet's docs.
                        let set: SetCreativeModeSlot = packet.decode_prefix()?;
                        // Only creative players may conjure items.
                        let stack = crate::menu::Stack::from_raw(&set.stack);
                        // (Nor more of them than a slot holds.)
                        if slot.game_mode() == 1 && (stack.is_empty() || stack.count <= stack.max()) {
                            if crate::happen::tell(crate::happen::Of::Creative, || about![slot.uuid(), set.slot, crate::java::looks::item(&set.stack)]).no() {
                                // (Their game has it there already: it is shown what is.)
                                if let Some(stack) = u8::try_from(set.slot).ok().and_then(|key| shared.players.slot_of(slot.uuid(), key)) {
                                    write_typed(w, &titan_protocol::packets::play::ContainerSetSlot { window: 0, state_id: 0, slot: set.slot, stack }).await?;
                                }
                                continue;
                            }
                            if set.slot >= 1 {
                                slot.record_stack(set.slot, &set.stack);
                            } else if set.slot < 0 && !stack.is_empty() {
                                // Thrown out of the window: it lies on the ground, unless they throw a flood.
                                let (heat, since) = &mut thrown;
                                *heat = (*heat - since.elapsed().as_secs_f32() * 20.0).max(0.0);
                                *since = Instant::now();
                                if *heat < 1480.0 {
                                    *heat += 20.0;
                                    shared.drops.throw(&shared, slot, set.stack);
                                }
                            }
                        }
                    }
                    serverbound::PLAYER_ABILITIES => {
                        let abilities: titan_protocol::packets::play::ClientAbilities = packet.decode()?;
                        if abilities.flying != slot.is_flying() && crate::happen::tell(crate::happen::Of::Fly, || about![slot.uuid(), abilities.flying]).no() {
                            write_typed(w, &PlayerAbilities { flying: !abilities.flying, ..PlayerAbilities::for_game_mode(slot.game_mode()) }).await?;
                            continue;
                        }
                        // (Only who may.)
                        slot.set_flying(abilities.flying && slot.may_fly());
                    }
                    serverbound::PLAYER_INPUT => {
                        let input: PlayerInput = packet.decode()?;
                        if std::mem::replace(&mut keys, input.flags) != input.flags {
                            crate::happen::tell(crate::happen::Of::Input, || about![slot.uuid(), input.flags]);
                        }
                        if std::mem::replace(&mut crouching, input.sneaking()) != input.sneaking() {
                            crate::java::heard::crouched(slot.uuid(), input.sneaking());
                        }
                        slot.set_sneaking(input.sneaking());
                        // Sneaking gets a rider out; walking forward sets a minecart going.
                        if input.sneaking() {
                            // (And a spectator back to their own eyes.)
                            if let Some(id) = slot.camera()
                                && !crate::happen::tell(crate::happen::Of::SpectateEnd, || about![slot.uuid(), id]).no()
                            {
                                shared.players.look_through(slot.uuid(), None);
                            }
                            if crate::happen::wanted(crate::happen::Of::Dismount)
                                && let Some((mount, _)) = shared.mount_of(slot.uuid())
                                && crate::happen::tell(crate::happen::Of::Dismount, || about![slot.entity_id(), mount]).no()
                            {
                                continue;
                            }
                            if let Some(at) = shared.vehicles.dismount(&shared, slot.uuid()).or_else(|| shared.mobs.dismount(&shared, slot.uuid())).or_else(|| shared.props.dismount(&shared, slot.uuid())) {
                                crate::vibrations::by(&shared, slot, "entity_dismount");
                                shared.players.teleport(slot.name(), at);
                            }
                        } else {
                            shared.vehicles.press(slot.uuid(), input.flags);
                            shared.mobs.press(slot.uuid(), input.flags & 1 != 0);
                        }
                    }
                    // An operator changed game rules on the game's own screen.
                    serverbound::SET_GAME_RULE if crate::access::op_level(name) >= 2 => {
                        for (rule, value) in packet.decode::<titan_protocol::packets::play::SetGameRule>()?.rules {
                            commands::rule_chosen(&shared, name, &rule, &value);
                        }
                    }
                    serverbound::SPECTATOR_ACTION if slot.game_mode() == 3 => {
                        if let Some(id) = packet.decode::<titan_protocol::packets::play::SpectatorAction>()?.entity_id {
                            crate::spectating::look_through(&shared, slot, id);
                        }
                    }
                    // An operator chose the difficulty, or locked it, on the game's options screen.
                    serverbound::CHANGE_DIFFICULTY | serverbound::LOCK_DIFFICULTY if crate::access::op_level(name) >= 2 => {
                        let mut r = titan_protocol::Reader::new(&packet.body);
                        if packet.id == serverbound::LOCK_DIFFICULTY {
                            shared.rules.set_locked(r.read_bool()?);
                        } else if !shared.rules.locked() {
                            let level = r.read_varint()?;
                            if let Ok(now) = shared.rules.set_difficulty(&level.to_string()) {
                                tracing::info!("§7[{name}: set the difficulty to {now}]");
                            }
                        }
                        shared.players.broadcast_everywhere(crate::players::frame(&crate::gamerules::difficulty_packet(&shared.rules)));
                    }
                    serverbound::PADDLE_BOAT => {
                        let mut r = titan_protocol::Reader::new(&packet.body);
                        let (left, right) = (r.read_bool()?, r.read_bool()?);
                        shared.vehicles.paddle(&shared, slot.uuid(), left, right);
                    }
                    serverbound::PLAYER_COMMAND => {
                        let command: PlayerCommand = packet.decode()?;
                        if command.entity_id == slot.entity_id() {
                            match command.action {
                                CommandAction::StartSprinting | CommandAction::StopSprinting => {
                                    let on = command.action == CommandAction::StartSprinting;
                                    crate::java::heard::ran(slot.uuid(), on);
                                    slot.set_sprinting(on);
                                }
                                // The key that opens their own inventory, pressed while riding.
                                CommandAction::Other(5) => {
                                    if let Some((mount, _)) = shared.mobs.mount_id(slot.uuid()) {
                                        container::open_mount(&shared, slot, &hotbar, mount);
                                    } else if let Some((store, kind, title)) = shared.vehicles.mount_id(slot.uuid()).and_then(|id| shared.vehicles.opens(id, true)) {
                                        container::open_cart(&shared, slot, &hotbar, store, kind, &title);
                                    }
                                }
                                // The one who rides a camel sets it dashing.
                                CommandAction::Other(3) => shared.mobs.leaps(&shared, slot.uuid()),
                                // Starting to glide: only with an elytra (or another glider) on, not worn out, and in the air.
                                CommandAction::Other(6) => {
                                    let wet = || {
                                        let (x, y, z) = slot.position();
                                        shared.world.block_at_resident(x.floor() as i32, y.floor() as i32, z.floor() as i32).is_some_and(|s| shared.world.blocks().fluid_of(s).is_some())
                                    };
                                    if !crate::uses::gliders(&shared, slot).is_empty() && !last_move.is_some_and(|(_, on_ground)| on_ground) && !slot.is_flying() && !wet() && !vitals.effects.has(crate::effects::id::LEVITATION) && shared.mount_of(slot.uuid()).is_none() && !crate::happen::tell(crate::happen::Of::Glide, || about![slot.uuid(), true]).no() {
                                        slot.set_gliding(true);
                                    }
                                }
                                // Getting out of bed.
                                CommandAction::Other(0) => {
                                    if let Some(head) = slot.sleeping() {
                                        crate::farming::got_up(&shared, slot, head);
                                    }
                                }
                                CommandAction::Other(_) => {}
                            }
                        }
                    }
                    serverbound::PUNCH => {
                        packet.decode::<Punch>()?;
                        // A player can swing at most once a tick; ignore a flood.
                        if last_swing.elapsed() >= MIN_SWING_GAP {
                            last_swing = Instant::now();
                            if !crate::happen::tell(crate::happen::Of::Swing, || about![slot.uuid()]).no() {
                                slot.swing();
                            }
                        }
                        // Every swing starts the weapon's recovery again. (1.8's games swing before
                        // they strike, not after, so theirs would always be weak.)
                        if slot.game_protocol() > 47 {
                            last_attack = Instant::now();
                        }
                    }
                    serverbound::CLIENT_INFORMATION => {
                        let info: ClientInformation = packet.decode()?;
                        slot.set_client_info(info.skin_parts, info.main_hand);
                        wanted_sight = Some(info.view_distance);
                        hears = info.chat_visibility;
                        slot.set_listed(info.allow_listing);
                        crate::happen::tell(crate::happen::Of::Settings, || about![slot.uuid(), info.language, info.view_distance]);
                    }
                    play_id::COOKIE_RESPONSE => {
                        let answer: titan_protocol::packets::configuration::CookieResponse = packet.decode()?;
                        trace!(%name, key = %answer.key, size = answer.data.as_ref().map_or(0, |d| d.len()), "cookie answer");
                    }
                    play_id::CONFIGURATION_ACKNOWLEDGED => {
                        packet.decode::<titan_protocol::packets::configuration::FinishConfigurationAck>()?;
                        trace!(%name, "configuration acknowledged");
                    }
                    play_id::RESOURCE_PACK_RESPONSE => {
                        let answer: titan_protocol::packets::configuration::ResourcePackResponse = packet.decode()?;
                        if answer.action != 0 && shared.config.resource_pack_required {
                            return kick(w, name, "This server requires its resource pack.").await;
                        }
                    }
                    play_id::CUSTOM_CLICK_ACTION => {
                        let (id, payload) = custom_click_action(&packet.body)?;
                        trace!(%name, %id, size = payload.len(), "custom click action");
                    }
                    serverbound::CHAT => {
                        let chat: ChatMessage = packet.decode()?;
                        // What the game says it has seen is always taken in, and its
                        // signature always takes its place in the chain, said or not.
                        let seen = if signs {
                            match heard.seen.update(chat.seen) {
                                Ok(seen) => seen,
                                Err(why) => {
                                    info!("{name}'s game {why}");
                                    return kick(w, name, "Chat message validation failure").await;
                                }
                            }
                        } else {
                            Vec::new()
                        };
                        let mut place = Ok(None);
                        if let (true, Some(signature), Some(chain)) = (signs, &chat.signature, chain.as_mut()) {
                            crate::signed::trust(chain, &shared.players, slot.uuid());
                            if chain.trusted {
                                place = chain.take(signature, &chat.message, chat.timestamp_millis, chat.salt, &seen, crate::signed::now_millis()).map(Some);
                            } else {
                                chain.pass(chat.timestamp_millis);
                            }
                        }
                        if chat_limit.too_many(Instant::now()) && !crate::access::is_op(name) {
                            return kick(w, name, &crate::lang::tr("kick_spam")).await;
                        }
                        let place = match place {
                            Ok(place) => place,
                            // The player is told why they are not heard, as the game's server tells them.
                            Err(broken) => {
                                info!("{name}'s chat was not passed on: {}", broken.words());
                                send_notice(w, broken.words()).await?;
                                continue;
                            }
                        };
                        if needs_signatures && place.is_none() {
                            info!("{name}'s chat was not passed on: it is not signed");
                            send_notice(w, "§cChat disabled due to missing profile public key. Please try reconnecting.").await?;
                            continue;
                        }
                        if hears == 2 {
                            send_notice(w, "§cChat disabled in client options.").await?;
                            continue;
                        }
                        let text = clean_chat(&chat.message);
                        // (A Java plugin may stop what was said, or change it.)
                        let heard = if text.is_empty() || shared.plugins.on_chat(&shared, name, &text) { None } else { crate::java::chat(name, &text) };
                        if let Some(text) = heard.map(|said| clean_chat(&said)).filter(|said| !said.is_empty()) {
                            info!("§7<§f{name}§7>§r {}", text.replace('§', ""));
                            // A player on a team speaks under the team's colour, prefix and suffix.
                            let team = shared.scoreboard.team_of(name);
                            let plain = match &team {
                                Some((_, team)) => frame(&SystemChat::styled(format!("<{}> {}", team.styled(name), text.replace('§', "")))),
                                None => frame(&SystemChat::new(format!("<{name}> {text}"))),
                            };
                            match (place, chat.signature) {
                                // Signed, and the very words that were signed: they go on so.
                                (Some(index), Some(signature)) if text == chat.message => shared.players.broadcast_signed(
                                    plain,
                                    crate::signed::Line {
                                        sender: slot.uuid(),
                                        index,
                                        signature: signature.into(),
                                        text,
                                        stamp: chat.timestamp_millis,
                                        salt: chat.salt,
                                        seen,
                                        name: team.map_or_else(|| name.to_owned(), |(_, team)| team.styled(name)),
                                        kind: "chat",
                                        target: None,
                                    },
                                ),
                                _ => shared.players.say(None, plain),
                            }
                        }
                    }
                    // The F3+F4 switcher: for those who may use /gamemode, it is that command.
                    serverbound::CHANGE_GAME_MODE => {
                        let mode = titan_protocol::Reader::new(&packet.body).read_varint()?;
                        if let Some(mode) = ["survival", "creative", "adventure", "spectator"].get(mode as usize) {
                            let ctx = commands::Context { players: &shared.players, name, world: &shared.world, position: slot.position(), stats: Some(&shared.stats), latency: slot.latency(), server: Some(&*shared), op: crate::access::is_op(name), source: None };
                            let lines = commands::run(&format!("gamemode {mode}"), &ctx);
                            let mut out = Vec::new();
                            for line in lines {
                                encode_typed(&mut out, &SystemChat::styled(commands::shown(&line, shared.config.command_symbols)))?;
                            }
                            w.write_all(&out).await.map_err(ProtocolError::from)?;
                        }
                    }
                    serverbound::CHAT_ACK if signs => {
                        let ack: titan_protocol::packets::play::ChatAck = packet.decode()?;
                        if let Err(why) = heard.seen.move_on(ack.offset) {
                            info!("{name}'s game {why}");
                            return kick(w, name, "Chat message validation failure").await;
                        }
                    }
                    // The key the game signs with. The same key again changes nothing.
                    serverbound::CHAT_SESSION_UPDATE if signs => {
                        let update: titan_protocol::packets::play::ChatSessionUpdate = packet.decode()?;
                        let same = chain.as_ref().is_some_and(|c| c.session.key == update.session.key && c.session.expires_millis == update.session.expires_millis && c.session.key_signature == update.session.key_signature);
                        if !same {
                            let chain = chain.insert(crate::signed::Chain::new(slot.uuid(), update.session));
                            crate::signed::trust(chain, &shared.players, slot.uuid());
                        }
                    }
                    // older games' commands come signed (the translator sends them so); only the
                    // command itself is used
                    serverbound::CHAT_COMMAND | serverbound::CHAT_COMMAND_SIGNED => {
                        // The message the command came signed with, to be sent on so.
                        let mut carried = None;
                        let command: ChatCommand = if packet.id == serverbound::CHAT_COMMAND {
                            packet.decode()?
                        } else {
                            let signed: SignedChatCommand = packet.decode()?;
                            if signs {
                                let seen = match heard.seen.update(signed.seen) {
                                    Ok(seen) => seen,
                                    Err(why) => {
                                        info!("{name}'s game {why}");
                                        return kick(w, name, "Chat message validation failure").await;
                                    }
                                };
                                // Each argument the game signed is a link of its chain. A
                                // message said to somebody is checked, to be sent on signed.
                                if let Some(chain) = chain.as_mut() {
                                    crate::signed::trust(chain, &shared.players, slot.uuid());
                                    match (&signed.signatures[..], crate::signed::message_in(&signed.command)) {
                                        ([(argument, signature)], Some(text)) if chain.trusted && argument == "message" => {
                                            match chain.take(signature, text, signed.timestamp_millis, signed.salt, &seen, crate::signed::now_millis()) {
                                                Ok(index) => carried = Some(crate::signed::Carried { sender: slot.uuid(), index, signature: signature.clone().into(), text: text.to_owned(), stamp: signed.timestamp_millis, salt: signed.salt, seen }),
                                                Err(broken) => {
                                                    info!("{name}'s command was not run: {}", broken.words());
                                                    send_notice(w, broken.words()).await?;
                                                    continue;
                                                }
                                            }
                                        }
                                        (signatures, _) => signatures.iter().for_each(|_| chain.pass(signed.timestamp_millis)),
                                    }
                                }
                            }
                            ChatCommand { command: signed.command }
                        };
                        if command_limit.too_many(Instant::now()) && !crate::access::is_op(name) {
                            return kick(w, name, &crate::lang::tr("kick_spam")).await;
                        }
                        // What would be said by it must be signed, where that is asked for.
                        if needs_signatures && carried.is_none() && crate::signed::message_in(&command.command).is_some() {
                            send_notice(w, "§cUnable to verify the signature of that command").await?;
                            continue;
                        }
                        if shared.config.log_commands {
                            info!("§e{name}§r issued server command: §b/{}", clean_chat(&command.command));
                        }
                        let lines = {
                            let ctx = commands::Context {
                                players: &shared.players,
                                name,
                                world: &shared.world,
                                position: slot.position(),
                                stats: Some(&shared.stats),
                                latency: slot.latency(),
                                server: Some(&*shared),
                                op: crate::access::is_op(name),
                                source: None,
                            };
                            crate::signed::carrying(carried, || commands::run(clean_chat(&command.command).as_str(), &ctx))
                        };
                        let lines = commands::tell_admins(&shared, name, &command.command, lines);
                        let mut out = Vec::new();
                        for line in lines {
                            encode_typed(&mut out, &SystemChat::styled(commands::shown(&line, shared.config.command_symbols)))?;
                        }
                        w.write_all(&out).await.map_err(ProtocolError::from)?;
                    }
                    // Every other packet (teleport confirmation, ticks, ...)
                    // is accepted and ignored for now.
                    other => trace!(id = other, "ignoring play packet"),
                }
            }
            _ = heal_ticker.tick() => {
                slot.show_dig();
                crate::building::finish_dig(&shared, slot);
                container::keep_trading(&shared, slot, &hotbar);
                container::keep_open(&shared, slot, &hotbar);
                if overlays.mask != 0 {
                    let packets = overlays.update(&shared, center, radius).concat();
                    if !packets.is_empty() {
                        shared.players.send_to(slot.entity_id(), packets.into());
                    }
                }
                if let Some(ticks) = vitals.fight_over(false) {
                    write_typed(w, &titan_protocol::packets::play::EndCombat { ticks }).await?;
                }
                // (The villages' prices go by whether they are a hero just now.)
                let hero = crate::effects::effect_id("hero_of_the_village").and_then(|id| vitals.effects.list().iter().find(|e| e.id == id).map(|e| e.amplifier));
                if hero != slot.hero() {
                    slot.set_hero(hero);
                }
                // Under another set of effects than before: some advancements ask for many at once.
                let mut under: Vec<u8> = vitals.effects.list().iter().map(|e| e.id).collect();
                under.sort_unstable();
                if under != effects_known {
                    let names: Vec<&str> = under.iter().filter_map(|id| crate::effects::EFFECTS.get(usize::from(*id)).copied()).collect();
                    crate::advancements::award(&shared, slot.uuid(), "effects_changed", &crate::advancements::Event { inventory: &names, ..Default::default() });
                    effects_known = under;
                }
                // Floating up under levitation: fifty blocks of it is an advancement.
                if vitals.effects.has(crate::effects::id::LEVITATION) {
                    let from = *floating_from.get_or_insert(slot.position().1);
                    if slot.position().1 - from >= 50.0 {
                        crate::advancements::award(&shared, slot.uuid(), "levitation", &crate::advancements::Event { amount: Some(slot.position().1 - from), ..Default::default() });
                    }
                } else {
                    floating_from = None;
                }
                if !withheld.is_empty() {
                    withheld.retain(|&c| crate::sight::has(center, radius, c) && !to_send.contains(&c));
                    to_send.extend(withheld.drain(..));
                }
                let now = Instant::now();
                // Recipes come of what is picked up, and boats of the water.
                {
                    let (x, y, z) = slot.position();
                    let wet = shared.world.block_at_resident(x.floor() as i32, y.floor() as i32, z.floor() as i32).and_then(|s| shared.world.blocks().fluid_of(s)).is_some_and(|f| f.0 == crate::fluid::Fluid::Water);
                    crate::recipebook::look(&shared, slot, &mut found, wet || std::mem::take(&mut been_in_water));
                }
                // Who rides does not fall (they go where it goes each tick: see `Shared::carry_riders`).
                if shared.mount_of(slot.uuid()).is_some() {
                    vitals.forget_fall();
                }
                // One who sees through another's eyes goes along too, until that one is gone.
                if let Some(id) = slot.camera() {
                    match crate::script::select::one_with(&shared, id).filter(|_| slot.game_mode() == 3) {
                        Some(b) => slot.apply_move(&PlayerMove { position: Some(b.pos), rotation: None, on_ground: false }),
                        None => shared.players.look_through(slot.uuid(), None),
                    }
                }
                // The server was told to show more of the world, or less; or the player's own game was.
                let distances = (shared.live.view_distance(), shared.live.simulation_distance());
                let sight = sight_of(&shared, wanted_sight);
                if distances != (server_sight, simulated) {
                    (server_sight, simulated) = distances;
                    write_typed(w, &titan_protocol::packets::play::SetChunkCacheRadius(i32::from(server_sight))).await?;
                    write_typed(w, &titan_protocol::packets::play::SetSimulationDistance(i32::from(server_sight.min(simulated)))).await?;
                }
                if sight != radius {
                    let was = std::mem::replace(&mut radius, sight);
                    slot.set_sight(radius);
                    let mut out = Vec::new();
                    for (x, z) in crate::sight::chunks(center, was).into_iter().filter(|&c| !crate::sight::has(center, radius, c)) {
                        encode_typed(&mut out, &ForgetLevelChunk { x, z })?;
                    }
                    let left = shared.props.left_behind(center, was, center, radius);
                    if !left.is_empty() {
                        encode_typed(&mut out, &titan_protocol::packets::play::RemoveEntities { entity_ids: left })?;
                    }
                    w.write_all(&out).await.map_err(ProtocolError::from)?;
                    to_send.retain(|&c| crate::sight::has(center, radius, c));
                    withheld.retain(|&c| crate::sight::has(center, radius, c));
                    made.retain(|&c, _| crate::sight::has(center, radius, c));
                    to_send.extend(crate::sight::chunks(center, radius).into_iter().filter(|&c| !crate::sight::has(center, was, c)));
                    ready = reorder(&mut to_send, &made, center, heading);
                }
                // Chunks follow a player who rides, or was sent elsewhere and has not moved since.
                let at = slot.position();
                let moved = ((at.0 / 16.0).floor() as i32, (at.2 / 16.0).floor() as i32);
                if moved != center {
                    let old = center;
                    center = moved;
                    let fresh: Vec<_> = crate::sight::chunks(center, radius).into_iter().filter(|&c| !crate::sight::has(old, radius, c)).collect();
                    write_typed(w, &SetCenterChunk { x: center.0, z: center.1 }).await?;
                    for away in crate::sight::chunks(old, radius).into_iter().filter(|&c| !crate::sight::has(center, radius, c)).map(|(x, z)| ForgetLevelChunk { x, z }) {
                        write_typed(w, &away).await?;
                    }
                    let left = shared.props.left_behind(old, radius, center, radius);
                    if !left.is_empty() {
                        write_typed(w, &titan_protocol::packets::play::RemoveEntities { entity_ids: left }).await?;
                    }
                    to_send.retain(|&c| crate::sight::has(center, radius, c));
                    withheld.retain(|&c| crate::sight::has(center, radius, c));
                    made.retain(|&c, _| crate::sight::has(center, radius, c));
                    to_send.extend(fresh);
                    heading = ((center.0 - old.0).signum(), (center.1 - old.1).signum());
                    ready = reorder(&mut to_send, &made, center, heading);
                }
                let mut changed = false;
                // What hurts the player this time round, the worst of it.
                let mut harm = Harm::default();
                let hung = shared.props.maps_near(center, radius);
                if crate::vitals::Vitals::vulnerable(slot.game_mode()) && !vitals.is_dead() {
                    surroundings(&shared, slot, &mut harm, &mut frozen, &mut stood, vitals.effects.has(crate::effects::id::FREEZING));
                }
                // Standing in fire or lava burns, every other time round (twice a second).
                scorch = !scorch;
                if scorch && crate::vitals::Vitals::vulnerable(slot.game_mode()) {
                    let (x, y, z) = slot.position();
                    let feet = (x.floor() as i32, y.floor() as i32, z.floor() as i32);
                    let within = shared.world.block_at(feet.0, feet.1, feet.2).map_or("", |s| shared.world.blocks().name_of(s));
                    let heat = if within == "lava_cauldron" { 4.0 } else { crate::fire::heat(&shared, feet) };
                    // (A cauldron puts it out too, and has a level less for it.)
                    let cauldron = matches!(within, "water_cauldron" | "powder_snow_cauldron");
                    if cauldron && burning_until.is_some_and(|t| t > now) && !crate::building::guarded(&shared, slot, feet) {
                        crate::farming::douse(&shared, feet);
                    }
                    // Fire keeps burning after you step out: fifteen seconds from lava, eight from fire,
                    // until it runs out or water puts it out.
                    let wet = cauldron || shared.world.block_at(feet.0, feet.1, feet.2).is_some_and(|s| shared.world.blocks().fluid_of(s).is_some_and(|f| f.0 == crate::fluid::Fluid::Water));
                    let fire_hurts = shared.rules.on(crate::gamerules::rule::FIRE_DAMAGE) && !vitals.effects.has(crate::effects::id::FIRE_RESISTANCE);
                    if heat > 0.0 {
                        if fire_hurts {
                            harm.feel(heat, if heat >= 4.0 { "lava" } else { "in_fire" });
                        }
                        let lasts = if heat >= 4.0 { 15 } else { 8 };
                        burning_until = Some(now + std::time::Duration::from_secs_f64(lasts as f64 * slot.attribute("burning_time")));
                    } else if burning_until.is_some_and(|t| t > now) && !wet && fire_hurts && burn_beat {
                        // Burning on after stepping out: a point a second.
                        harm.feel(1.0, "on_fire");
                    }
                    burn_beat = !burn_beat;
                    // A blaze's fireball sets you alight.
                    let lit = slot.take_ignite();
                    if lit > 0 && lit != crate::players::DOUSE && fire_hurts && !wet {
                        let until = now + std::time::Duration::from_secs_f64(f64::from(lit) * slot.attribute("burning_time"));
                        burning_until = Some(burning_until.map_or(until, |t| t.max(until)));
                    }
                    if wet || lit == crate::players::DOUSE {
                        burning_until = None;
                    }
                }
                let burning = burning_until.is_some_and(|t| t > now) && crate::vitals::Vitals::vulnerable(slot.game_mode());
                if burning != shown_burning {
                    shown_burning = burning;
                    slot.set_burning(burning);
                }
                // Beyond the world border, past its safe distance: harm twice a second.
                if scorch {
                    let (x, _, z) = slot.position();
                    let harm_here = shared.border.harm_at((x, z), shared.world_ticks());
                    if harm_here > 0.0 {
                        harm.feel(harm_here, "outside_border");
                    }
                }
                let blow = slot.take_blow();
                // A pearl's flight is no fall.
                if blow.as_ref().is_some_and(|b| b.cause == "ender_pearl") {
                    vitals.forget_fall();
                }
                vitals.exhaust(slot.take_tired());
                // A shield raised long enough takes what comes from in front: it wears, or an axe
                // knocks it aside for five seconds.
                let held_up = blocking.and_then(|(since, key)| {
                    let stack = crate::menu::Stack::from_raw(&shared.players.slot_of(slot.uuid(), key)?);
                    let guard = crate::uses::Guard::of(&stack)?;
                    (since.elapsed() >= guard.delay()).then_some((key, stack, guard))
                });
                let mut blow = blow;
                if let Some((key, shield, guard)) = held_up {
                    let from = blow.as_ref().and_then(|b| b.push).filter(|p| *p != (0.0, 0.0));
                    let taken = match (&blow, from) {
                        (Some(b), Some(push)) if b.amount > 0.0 => guard.takes(b.cause, b.amount, turned_from(slot.rotation().0, push)),
                        _ => 0.0,
                    };
                    if let (Some(b), Some(_), true) = (blow.as_mut(), from, taken > 0.0) {
                        let at = slot.position();
                        let sound = |name: Option<String>, volume: f32| {
                            if let Some(name) = name {
                                crate::sounds::play(&shared, &name, titan_protocol::packets::play::sound_source::PLAYERS, at, volume, 0.8 + shared.drops.roll() as f32 * 0.4);
                            }
                        };
                        let whole = taken >= b.amount;
                        if whole {
                            sound(guard.sound(false), 1.0);
                        }
                        let mut rests = guard.rests(b.aside);
                        if rests > 0 {
                            rests = crate::happen::tell(crate::happen::Of::ShieldOut, || about![slot.uuid(), rests]).number(rests).unwrap_or_default();
                        }
                        if rests > 0 {
                            blocking = None;
                            show_shield(&shared, slot, None);
                            write_typed(w, &resting.rest(&shield, rests)).await?;
                            sound(guard.sound(true), 0.8);
                        }
                        shared.statistics.item(slot.uuid(), crate::statistics::kind::USED, Some(shield.item), 1);
                        // An arrow (or the like) turned aside.
                        if b.direct.is_some() {
                            crate::advancements::award(&shared, slot.uuid(), "entity_hurt_player", &Default::default());
                        }
                        if let Some(stat) = crate::statistics::custom_id("damage_blocked_by_shield") {
                            shared.statistics.add(slot.uuid(), crate::statistics::kind::CUSTOM, stat, (taken * 10.0).round() as i32);
                        }
                        if slot.spends() && crate::wear::change(&shared, slot.uuid(), key, guard.wears(taken)) == crate::wear::Wear::Broken {
                            blocking = None;
                            show_shield(&shared, slot, None);
                        }
                        // (A blow taken whole pushes nobody back; but a ravager is stunned, or throws them hard.)
                        if let Some(velocity) = shared.mobs.blocked_by_shield(&shared, b.by, at) {
                            write_typed(w, &titan_protocol::packets::play::SetEntityMotion { entity_id: slot.entity_id(), velocity }).await?;
                        }
                        b.amount -= taken;
                        if whole {
                            blow = None;
                        }
                    }
                }
                if let Some(blow) = blow {
                    harm.take(blow);
                }
                // `/kill` goes through everything, being in creative too.
                if let Some(blow) = harm.worst.filter(|b| (b.cause == "generic_kill" || crate::vitals::Vitals::vulnerable(slot.game_mode())) && !vitals.is_dead()) {
                    let bypasses = blow.cause == "generic_kill";
                    let weapon = crate::menu::Stack::from_raw(if blow.weapon.is_empty() { &[0] } else { &blow.weapon });
                    let strike = crate::script::select::player_of(&shared, slot.uuid()).map(|victim| {
                        let by = if blow.by == 0 { None } else { blow.striker.as_deref().cloned().or_else(|| crate::powers::being(&shared, blow.by)) };
                        let direct = blow.direct.map(|kind| crate::script::Being::flying(kind, 0, victim.pos, shared.dim));
                        crate::powers::Strike { cause: blow.cause, victim, by, direct, weapon: &weapon }
                    });
                    // A creature's enchanted weapon does its part here.
                    let mut blow = blow;
                    if let Some((plain, strike)) = blow.unweighed.zip(strike.as_ref()) {
                        blow.amount = shared.rules.monster_damage(strike.weigh(&shared, "damage", f64::from(plain)) as f32);
                        blow.push = blow.push.map(|p| crate::melee::player_push(p, strike.weigh(&shared, "knockback", 0.0) / 2.0, None));
                    }
                    let immune = !bypasses && strike.as_ref().is_some_and(|s| shared.players.look_of(slot.uuid()).is_some_and(|l| s.immune(&shared, &l.gear)));
                    if !immune && let Some((lands, afresh)) = vitals.lands(blow.amount, bypasses) {
                        let lands = shielded_by_armour(&shared, slot, strike.as_ref(), blow.cause, lands);
                        let shoved = afresh && !crate::powers::harm_is(&shared, blow.cause, "no_knockback");
                        hurt(w, &shared, slot, &mut vitals, lands, &blow, shoved).await?;
                        // What their armour's enchantments, and the weapon's, do once it has landed.
                        if let Some(strike) = strike.filter(|_| blow.by != 0) {
                            strike.landed(&shared);
                        }
                    }
                }
                if let Some((until, what, hand)) = raised {
                    let _hand = slot.using(hand == crate::players::OFF_HAND);
                    if now >= until || slot.selected_hotbar() != hand || slot.held_item().and_then(crate::drops::item_name) != Some(what) {
                        raised = None;
                        show_shield(&shared, slot, None);
                        if what == "spyglass" {
                            crate::hands::others_hear(&shared, slot, "item.spyglass.stop_using", 1.0, 1.0);
                        }
                    } else if what == "spyglass" {
                        // What the spyglass is pointed at earns the game's three spyglass advancements.
                        for kind in spyglass_targets(&shared, slot) {
                            crate::advancements::award(&shared, slot.uuid(), "using_item", &crate::advancements::Event { item: Some("spyglass"), entity: Some(kind), ..Default::default() });
                        }
                    } else if what.ends_with("bundle") && until.duration_since(now) < std::time::Duration::from_millis(9500) {
                        crate::hands::shake_out(&shared, slot, 2 + usize::from(until.duration_since(now).as_millis() / 250 % 2 == 0));
                    }
                }
                // Compasses that followed a lodestone that is gone.
                if looking {
                    if let Some(inventory) = slot.inventory() {
                        for (key, stack) in crate::hands::lost_lodestones(&shared, &inventory) {
                            shared.players.set_slot(slot.uuid(), key, stack.to_raw());
                        }
                    }
                }
                // Food from a block (a slice of cake), and how full the player is, for blocks to see.
                // A Java plugin's menu to open, or a window to close for it.
                match slot.take_menu() {
                    Some(Some((menu, screen, title))) => container::open_plugin(&shared, slot, &hotbar, menu, screen, title),
                    Some(None) => container::close_for_plugin(&shared, slot, &hotbar),
                    None => {}
                }
                crate::windows::take_put(&shared, slot, &hotbar);
                for order in slot.take_orders() {
                    match order {
                        crate::players::Order::Vital(crate::players::Vital::Air, to) => air = to as i32,
                        crate::players::Order::Vital(which, to) => {
                            vitals.set(which, to);
                            changed = true;
                        }
                        crate::players::Order::Hold(to) => {
                            hotbar.select(i16::from(to));
                            slot.select_hotbar(to);
                            write_typed(w, &titan_protocol::packets::play::SetHeldSlot { slot: i32::from(to) }).await?;
                        }
                        crate::players::Order::Open(kind, at) => {
                            container::close_for_plugin(&shared, slot, &hotbar);
                            crate::building::open_window(&shared, slot, &hotbar, at, &kind);
                        }
                        crate::players::Order::Work { token, kind, at, title } => container::open_work(&shared, slot, &hotbar, token, &kind, at, title),
                        crate::players::Order::Title(title) => container::retitle(&shared, slot, &hotbar, title),
                        crate::players::Order::Offers => container::show_offers(&shared, slot, &hotbar),
                    }
                }
                let (nutrition, saturation) = slot.take_fed();
                if nutrition > 0 {
                    vitals.eat(nutrition, saturation);
                    changed = true;
                }
                slot.set_food(vitals.food());
                // Objectives that follow these hear when they change (`ServerPlayer.doTick`).
                let xp = slot.xp();
                let now_has = [vitals.food(), slot.armour().0 as i32, xp.total, xp.level];
                for (i, criterion) in ["food", "armor", "xp", "level"].into_iter().enumerate() {
                    if now_has[i] != told[i] {
                        shared.scoreboard.count(&shared.players, slot.name(), criterion, now_has[i], true);
                    }
                }
                told = now_has;
                if xp.score != shown_score {
                    shown_score = xp.score;
                    write_typed(w, &titan_protocol::packets::play::SetEntityData { entity_id: slot.entity_id(), entries: vec![titan_protocol::packets::play::DataEntry::Int(SCORE, shown_score)] }).await?;
                }
                // A map in either hand is drawn round its holder twice a second.
                if now.duration_since(map_drawn) >= std::time::Duration::from_millis(500) {
                    map_drawn = now;
                    // Ten ticks of play.
                    {
                        use crate::statistics::{custom, kind};
                        for stat in [custom::PLAY_TIME, custom::TOTAL_WORLD_TIME, custom::TIME_SINCE_DEATH] {
                            shared.statistics.add(slot.uuid(), kind::CUSTOM, stat, 10);
                        }
                        if slot.sleeping().is_none() {
                            shared.statistics.add(slot.uuid(), kind::CUSTOM, custom::TIME_SINCE_REST, 10);
                        }
                        if slot.is_sneaking() {
                            shared.statistics.add(slot.uuid(), kind::CUSTOM, custom::SNEAK_TIME, 10);
                        }
                    }
                    // Once a second, advancements look at what the player carries and where they are.
                    looking = !looking;
                    if looking {
                        look_for_advancements(&shared, slot, &mut carried);
                    }
                    let hands = slot.inventory().map(|inv| [inv[36 + usize::from(slot.selected_hotbar())].clone(), inv[45].clone()]);
                    for stack in hands.into_iter().flatten() {
                        if let Some(id) = crate::maps::id_of(&stack) {
                            let first = maps_seen.insert(id);
                            if let Some(mut packet) = shared.maps.update(&shared, id, slot.position(), slot.rotation().0, first) {
                                if let Some(m) = &mut packet.markers {
                                    m.extend(shared.maps.frames(id, &hung));
                                }
                                maps_hung.remove(&id);
                                write_typed(w, &packet).await?;
                            }
                        }
                    }
                }
                // Maps in frames they can see, whenever there is something new on them.
                for id in hung.iter().map(|m| m.0).collect::<std::collections::BTreeSet<i32>>() {
                    let Some((version, packet)) = shared.maps.hung(id, &hung, maps_hung.get(&id).copied()) else { continue };
                    maps_hung.insert(id, version);
                    write_typed(w, &packet).await?;
                }
                // A player with the bad omen who comes near a trial spawner has it turned into the
                // trial omen (fifteen minutes), and the spawners near a player with that turn ominous.
                if let (Some(bad), Some(trial)) = (crate::effects::effect_id("bad_omen"), crate::effects::effect_id("trial_omen")) {
                    let here = (slot.position().0.floor() as i32, slot.position().1.floor() as i32, slot.position().2.floor() as i32);
                    // (A village is where villagers have their places, whoever built it.)
                    let in_village = || shared.rules.difficulty() > 0 && slot.game_mode() != 3 && crate::mobs::raiding::in_village(&shared.mobs.villages(), here) && shared.raids.may_grow(here);
                    let raid = crate::effects::effect_id("raid_omen");
                    if let (true, Some(raid)) = (vitals.effects.has(bad) && shared.dim == 0 && in_village(), raid) {
                        // Bad omen brought into a village turns to the raid omen: in thirty seconds a raid begins here.
                        let level = vitals.effects.amplifier(bad).unwrap_or(0);
                        let given = vec![crate::effects::Effect { id: bad, amplifier: 0, ticks: 0, how: 0 }, crate::effects::Effect { id: raid, amplifier: level, ticks: 600, how: 0 }];
                        take_effects(w, &shared, slot, &mut vitals, given, 0).await?;
                        raid_omen = Some(slot.position());
                    } else if vitals.effects.has(bad) && shared.mobs.omen_near(&shared, slot.uuid(), slot.position()) {
                        let given = vec![crate::effects::Effect { id: bad, amplifier: 0, ticks: 0, how: 0 }, crate::effects::Effect { id: trial, amplifier: 0, ticks: 18_000 * (i32::from(vitals.effects.amplifier(bad).unwrap_or(0)) + 1), how: 0 }];
                        take_effects(w, &shared, slot, &mut vitals, given, 0).await?;
                    } else if vitals.effects.has(trial) {
                        shared.mobs.omen_near(&shared, slot.uuid(), slot.position());
                    }
                    // The raid omen as good as ran out (and was not drunk away with milk): the raid, where
                    // it came over them. (Back in the world with it still on them, that is where they are now.)
                    let left = raid.and_then(|r| vitals.effects.list().iter().find(|e| e.id == r)).map(|e| (e.ticks, e.amplifier + 1));
                    raid_omen = left.map(|_| raid_omen.unwrap_or_else(|| slot.position()));
                    if let (Some(at), Some((_, level))) = (raid_omen, left.filter(|(ticks, _)| (0..=20).contains(ticks))) {
                        raid_omen = None;
                        if shared.dim == 0 && !vitals.is_dead() && slot.game_mode() != 3 {
                            if shared.raids.start(&shared, at, level) {
                                shared.statistics.one(slot.uuid(), "raid_trigger");
                            }
                            if let Some(raid) = raid {
                                take_effects(w, &shared, slot, &mut vitals, vec![crate::effects::Effect { id: raid, amplifier: 0, ticks: 0, how: 0 }], 0).await?;
                            }
                        }
                    }
                }
                // Under water a player runs out of breath (respiration and water breathing help),
                // and then drowns: two points a second. Out of water breath comes back fast.
                if crate::vitals::Vitals::vulnerable(slot.game_mode()) && !vitals.is_dead() {
                    let (x, y, z) = slot.position();
                    let water = |y: f64| shared.world.block_at_resident(x.floor() as i32, y.floor() as i32, z.floor() as i32).and_then(|s| shared.world.blocks().fluid_of(s)).is_some_and(|f| f.0 == crate::fluid::Fluid::Water);
                    // Swimming (sprinting in water) or gliding, the eyes are low; sneaking, a little lower.
                    let eye = if slot.is_gliding() || (slot.is_sprinting() && water(y)) { 0.4 } else if slot.is_sneaking() { 1.27 } else { 1.62 };
                    // A bubble column gives air instead of taking it.
                    let bubbles = shared.world.block_at_resident(x.floor() as i32, (y + eye).floor() as i32, z.floor() as i32).is_some_and(|s| shared.world.blocks().name_of(s) == "bubble_column");
                    let under = water(y + eye) && !bubbles;
                    // A turtle shell on the head holds ten seconds of breath, topped up whenever they surface.
                    if !under && shared.world_ticks() % 100 < 5 && slot.inventory().and_then(|inv| inv.get(5).map(|s| crate::menu::Stack::from_raw(s))).and_then(|s| crate::drops::item_name(s.item)) == Some("turtle_helmet") {
                        shared.players.give_effect(slot.uuid(), crate::effects::Effect { id: 12, amplifier: 0, ticks: 200, how: crate::effects::Effect::UNSEEN });
                    }
                    let full = vitals.effects.has(12) || vitals.effects.has(28);
                    // (On a nautilus no air is used, but none comes back either.)
                    let holds = vitals.effects.has(crate::effects::id::BREATH_OF_THE_NAUTILUS);
                    let breathes = full || holds;
                    if under && !breathes {
                        let respiration = slot.attribute("oxygen_bonus");
                        for _ in 0..5 {
                            // Respiration lets a breath last longer: a chance each tick that none is used.
                            if respiration > 0.0 && shared.drops.roll() * (respiration + 1.0) >= 1.0 {
                                continue;
                            }
                            air -= 1;
                            if air <= -20 {
                                air = 0;
                                // The bubbles of a drowning breath.
                                shared.players.broadcast_near(frame(&titan_protocol::packets::play::EntityEvent { entity_id: slot.entity_id(), event: 67 }), x.floor() as i32, z.floor() as i32);
                                if shared.rules.on(crate::gamerules::rule::DROWNING_DAMAGE) {
                                    suffer(w, &shared, slot, &mut vitals, 2.0, "drown").await?;
                                }
                            }
                        }
                    } else if air < 300 && (full || !holds) {
                        air = (air + 4 * 5).min(300);
                    }
                } else {
                    air = 300;
                }
                if air.max(0) != shown_air {
                    shown_air = air.max(0);
                    shared.scoreboard.count(&shared.players, slot.name(), "air", shown_air, true);
                    write_typed(w, &titan_protocol::packets::play::SetEntityData { entity_id: slot.entity_id(), entries: vec![titan_protocol::packets::play::DataEntry::Int(1, shown_air)] }).await?;
                }
                // Gliding wears the elytra a point a second; it stops one short of breaking.
                if slot.is_gliding() && (vitals.effects.has(crate::effects::id::LEVITATION) || slot.is_flying() || rides(&shared, slot.uuid())) {
                    slot.set_gliding(false);
                }
                if slot.is_gliding() {
                    glide_ticks += 5;
                    if glide_ticks >= 20 {
                        glide_ticks = 0;
                        // (One of them, if they wear several.)
                        let all = crate::uses::gliders(&shared, slot);
                        if let Some(key) = all.get(crate::enchant::chance(all.len().max(1) as u32) as usize) {
                            crate::wear::change(&shared, slot.uuid(), *key, 1);
                        }
                        if crate::uses::gliders(&shared, slot).is_empty() {
                            slot.set_gliding(false);
                        }
                    }
                }
                // Brushing, a stroke each half second while the brush is held on the block.
                if let Some(((pos, face), since, made)) = brushing {
                    if slot.held_item().and_then(crate::drops::item_name) != Some("brush") {
                        brushing = None;
                    } else {
                        // (Ten seconds is as long as one go lasts.)
                        let strokes = crate::archaeology::strokes_in(now.duration_since(since));
                        brushing = (strokes < 20).then_some(((pos, face), since, strokes));
                        if strokes > made && crate::archaeology::brush(&shared, (slot.uuid(), slot.entity_id()), pos, face) && slot.spends() {
                            building::wear_held_tool(&shared, slot, |_| 1);
                        }
                    }
                }
                // Putting the rod away takes the line in.
                if shared.fishing.has_line(slot.uuid()) && ![36 + slot.selected_hotbar(), 45].iter().any(|key| slot.inventory().is_some_and(|inv| crate::container::item_of(&inv[usize::from(*key)]).and_then(crate::drops::item_name) == Some("fishing_rod"))) {
                    shared.fishing.reel_away(&shared, slot.uuid());
                }
                // What is being eaten or drunk, until it is gone.
                if let Some(meal) = eating.take() {
                    let _hand = slot.using(meal.hand == crate::players::OFF_HAND);
                    if slot.selected_hotbar() != meal.hand || !slot.held_stack().same(&meal.stack) || vitals.is_dead() {
                        show_shield(&shared, slot, None);
                    } else if meal.done(now) {
                        show_shield(&shared, slot, None);
                        // (As many as there are by now.)
                        let mut meal = meal;
                        meal.stack = slot.held_stack();
                        let kept = crate::java::heard::consumed(slot.uuid(), &meal.stack, meal.hand == crate::players::OFF_HAND);
                        if kept {
                            // (Their game has eaten it already.)
                            shared.players.set_slot(slot.uuid(), 36 + meal.hand, meal.stack.to_raw());
                        }
                        let given = if kept { Vec::new() } else { meal.finish(&shared, slot, &mut vitals) };
                        if let Some(rest) = resting.used(&meal.stack) {
                            write_typed(w, &rest).await?;
                        }
                        if !given.is_empty() {
                            take_effects(w, &shared, slot, &mut vitals, given, 0).await?;
                        }
                        changed = true;
                    } else {
                        meal.munch(&shared, slot, now);
                        eating = Some(meal);
                    }
                }
                crate::uses::dressed(&shared, slot, &mut worn);
                // Effects given from elsewhere, and five ticks of those in force.
                let given = slot.take_effects();
                if !given.is_empty() || !vitals.effects.list().is_empty() {
                    take_effects(w, &shared, slot, &mut vitals, given, 5).await?;
                }
                {
                    // Peaceful: no hunger, and health and food come back on their own. (In creative
                    // and as an onlooker nothing tires them, but they heal like anyone.)
                    let vulnerable = crate::vitals::Vitals::vulnerable(slot.game_mode());
                    vitals.hungry = shared.config.hunger && vulnerable;
                    let over = vitals.set_most(slot.attribute("max_health") as f32);
                    let was = vitals.health();
                    changed |= over | vitals.tick(5, shared.rules.on(crate::gamerules::rule::NATURAL_REGENERATION), shared.rules.difficulty() == 0, shared.rules.starving_floor());
                    if vitals.health() > was {
                        let more = vitals.health() - was;
                        let to = crate::happen::tell(crate::happen::Of::Heal, || about![slot.entity_id(), more, if shared.rules.difficulty() == 0 { "peaceful" } else { "satiated" }]).number(more).unwrap_or(0.0);
                        if to != more {
                            vitals.set(crate::players::Vital::Health, was + to);
                        }
                    }
                    if vitals.take_starving() && vulnerable {
                        suffer(w, &shared, slot, &mut vitals, 1.0, "starve").await?;
                    }
                }
                if vitals.food() != last_food {
                    let to = if crate::java::listens(crate::java::heard::FOOD) { crate::java::heard::fed(slot.uuid(), last_food, vitals.food()) } else { vitals.food() };
                    if to != vitals.food() {
                        vitals.set(crate::players::Vital::Food, to as f32);
                        changed = true;
                    }
                    last_food = vitals.food();
                }
                if changed {
                    send_health(w, &shared, slot, &vitals).await?;
                }
                let fire = burning_until.map_or(0, |t| (t.saturating_duration_since(Instant::now()).as_millis() / 50) as i32);
                slot.set_body(crate::vitals::Body { air, fire, frozen, ..vitals.body() });
                if let Some((xp, told_of)) = slot.take_xp_change() {
                    let level = xp.level;
                    // Every fifth level is heard by all round them, at most every five seconds.
                    if told_of && last_ring.is_none_or(|t| t.elapsed() > std::time::Duration::from_secs(5)) {
                        last_ring = Some(Instant::now());
                        let volume = (level as f32 / 30.0).min(1.0) * 0.75;
                        crate::sounds::play(&shared, "entity.player.levelup", titan_protocol::packets::play::sound_source::PLAYERS, slot.position(), volume, 1.0);
                    }
                    if level != last_level {
                        crate::happen::tell(crate::happen::Of::Level, || about![slot.uuid(), last_level, level]);
                        last_level = level;
                    }
                    write_typed(w, &experience(xp)).await?;
                }
                for (key, stack) in slot.take_slot_changes() {
                    write_typed(w, &titan_protocol::packets::play::ContainerSetSlot { window: 0, state_id: 0, slot: i16::from(key), stack }).await?;
                }
                let updates = container::poll(&shared, &hotbar, slot.uuid());
                if !updates.is_empty() {
                    w.write_all(&updates).await.map_err(ProtocolError::from)?;
                }
                // Standing in a portal: at once in creative and spectator, after four seconds otherwise.
                // (Whoever rides goes when what they ride does.)
                let in_any = !vitals.is_dead() && !rides(&shared, slot.uuid()) && (crate::portal::inside(&shared, slot.position()) || crate::portal::in_end_portal(&shared, slot.position()) || crate::portal::by_gateway(&shared, slot.position()));
                if in_any {
                    clear_since = None;
                }
                // (Stopped by a plugin, they stay till they step out and in again.)
                let through = |to: u8, cause: &str, out: &mut bool| {
                    let stopped = crate::happen::tell(crate::happen::Of::Portal, || about![slot.uuid(), shared.dim, to, cause]).no();
                    *out &= !stopped;
                    stopped
                };
                if !in_any {
                    in_portal_since = None;
                    // Out of the portal they came by once clear of it for half a second.
                    if !out_of_portal && awaiting_teleport.is_none() {
                        let since = *clear_since.get_or_insert(now);
                        out_of_portal = now.duration_since(since) >= std::time::Duration::from_millis(500);
                    }
                } else if crate::portal::inside(&shared, slot.position()) {
                    let since = *in_portal_since.get_or_insert(now);
                    let delay = shared.rules.number(if matches!(slot.game_mode(), 1 | 3) { crate::gamerules::rule::PORTAL_CREATIVE_DELAY } else { crate::gamerules::rule::PORTAL_DELAY });
                    let wait = std::time::Duration::from_millis(50 * delay.max(0) as u64);
                    let allowed = shared.dim != 0 || shared.rules.on(crate::gamerules::rule::NETHER_PORTALS);
                    if out_of_portal && allowed && shared.other().is_some() && now.duration_since(since) >= wait && !through(1 - shared.dim.min(1), "nether_portal", &mut out_of_portal) {
                        travel = Some((1 - shared.dim.min(1), None, 3));
                    }
                } else if crate::portal::by_gateway(&shared, slot.position()) {
                    if let Some(gateway) = shared.world.blocks().state_of("end_gateway") {
                        crate::advancements::award(&shared, slot.uuid(), "enter_block", &crate::advancements::Event { block: Some((shared.world.blocks(), gateway)), ..Default::default() });
                    }
                    // An end gateway: out to the far islands, or back.
                    if out_of_portal && !through(shared.dim, "end_gateway", &mut out_of_portal) {
                        travel = Some((shared.dim, None, 3));
                    }
                } else if out_of_portal && shared.dim == 2 && !slot.seen_credits() {
                    // The first time out of the end the credits roll (`ServerPlayer.showEndCredits`):
                    // they go home when their game says they have seen them.
                    if !won {
                        won = true;
                        write_typed(w, &GameEvent { event: 4, value: 0.0 }).await?;
                    }
                } else if out_of_portal && !through(if shared.dim == 2 { 0 } else { 2 }, "end_portal", &mut out_of_portal) {
                    // An end portal takes you at once: into the end, or out of it home.
                    travel = Some((if shared.dim == 2 { 0 } else { 2 }, None, if shared.dim == 2 { 1 } else { 3 }));
                }
            }
            _ = ticker.tick() => {
                // Idle too long (`/setidletimeout`): standing still and looking the same way counts as doing nothing.
                let here = (slot.position(), slot.rotation());
                if here != idle_at {
                    (idle_at, last_active) = (here, Instant::now());
                }
                let most = u64::from(crate::players::idle_minutes());
                if most > 0 && last_active.elapsed() >= std::time::Duration::from_secs(most * 60) {
                    return kick(w, name, "You have been idle for too long!").await;
                }
                if let Some((_, sent)) = pending {
                    if sent.elapsed() >= timing.keep_alive_timeout {
                        return kick(w, name, &crate::lang::tr("kick_timeout")).await;
                    }
                } else {
                    let id = started.elapsed().as_millis() as i64;
                    write_typed(w, &KeepAlive { id }).await?;
                    pending = Some((id, Instant::now()));
                }
            }
        }
        // A plugin sent them to another dimension (or a spot in this one).
        if let Some((dim, to)) = slot.take_travel() {
            if dim == shared.dim {
                shared.players.teleport(name, to);
                vitals.forget_fall();
            } else if dim == 0 || home.dimension(dim).dim == dim {
                travel = Some((dim, Some(to), 3));
            }
        }
        if let Some((mut dim, mut place, keep)) = travel.take() {
            let by_portal = place.is_none();
            // They go on looking the way they did, except where the game turns them.
            let mut look = slot.rotation();
            // (Coming back to life, they look at their bed or anchor.)
            if keep == 0 {
                look = come_back_look(slot, place);
                // (Their game's new player has no score till it is told of one.)
                shown_score = 0;
            }
            // Out of the end: to where they come back to after dying.
            if by_portal && dim == 0 && shared.dim == 2 {
                let (home_dim, to) = come_back(home, slot, false).await;
                (dim, place) = (home_dim, Some(to));
                look = come_back_look(slot, Some(to));
                shown_score = 0;
            }
            let there = home.dimension(dim);
            let to = match place {
                Some(place) => place,
                // Through a gateway.
                None if there.dim == shared.dim => {
                    let (end, from) = (there.clone(), slot.position());
                    match tokio::task::spawn_blocking(move || crate::dragon::gateway_destination(&end, from)).await {
                        Ok(to) => to,
                        Err(_) => continue,
                    }
                }
                // Into the end: onto its platform.
                None if there.dim == 2 => {
                    let end = there.clone();
                    look.0 = 90.0;
                    match tokio::task::spawn_blocking(move || crate::portal::end_arrival(&end)).await {
                        Ok(to) => to,
                        Err(_) => continue,
                    }
                }
                None => {
                    let (from_dim, to_dim, from) = (shared.clone(), there.clone(), slot.position());
                    match tokio::task::spawn_blocking(move || crate::portal::destination(&from_dim, &to_dim, from)).await {
                        Ok(to) => {
                            // (A portal that stands the other way turns them with it.)
                            if crate::portal::nearby_axis(&shared, from) != crate::portal::nearby_axis(&there, to) {
                                look.0 = crate::script::wrap(look.0 + 90.0);
                            }
                            to
                        }
                        Err(_) => continue,
                    }
                }
            };
            shared.vehicles.dismount(&shared, slot.uuid());
            shared.mobs.dismount(&shared, slot.uuid());
            shared.props.dismount(&shared, slot.uuid());
            let changed = there.dim != shared.dim;
            if changed {
                info!("§7{name} went to {}", there.dimension_name().trim_start_matches("minecraft:"));
                tracing::debug!("{name} travelled from {:?} in {} to {to:?} in {}", slot.position(), shared.dimension_name(), there.dimension_name());
            }
            shared = there;
            // (Their game's new player is not on fire till told so again.)
            if std::mem::take(&mut shown_burning) {
                slot.set_burning(false);
            }
            let peers = slot.change_dim(shared.dim, to, look);
            if !changed {
                slot.apply_move(&PlayerMove { position: Some(to), rotation: Some(look), on_ground: true });
            }
            in_portal_since = None;
            // (On what they ride they come out in the portal too.)
            out_of_portal = !by_portal && !crate::portal::inside(&shared, to);
            clear_since = None;
            slot.take_put();
            let teleport_id = crate::players::next_teleport();
            awaiting_teleport = Some((teleport_id, Instant::now()));
            center = ((to.0.floor() as i32) >> 4, (to.2.floor() as i32) >> 4);
            let out = arrival(home, &shared, slot, &vitals, (to, look, teleport_id), keep, center, &peers)?;
            w.write_all(&out).await.map_err(ProtocolError::from)?;
            // Their game made its player anew: their effects and attributes are told again.
            slot.forget_attributes();
            crate::attributes::refresh(&shared, slot.uuid());
            if changed {
                let dimension = shared.dimension_name().trim_start_matches("minecraft:");
                crate::advancements::award(&shared, slot.uuid(), "changed_dimension", &crate::advancements::Event { dimension: Some(dimension), ..Default::default() });
                // Through the nether and out again far from where they went in.
                match shared.dim {
                    1 => nether_from = Some((to.0 * 8.0, to.2 * 8.0)),
                    0 => {
                        if let Some(from) = nether_from.take() {
                            crate::advancements::award(&shared, slot.uuid(), "nether_travel", &crate::advancements::Event { amount: Some((to.0 - from.0).hypot(to.2 - from.1)), ..Default::default() });
                        }
                    }
                    _ => {}
                }
                if shared.plugins.wants("on_world_change") {
                    shared.plugins.on_world_change(&shared, slot.name(), dimension);
                }
            }
            if keep == 0 && !by_portal {
                crate::happen::tell(crate::happen::Of::Respawned, || about![slot.uuid()]);
            }
            // The client threw its chunks away: send them all again.
            if let Some(task) = ahead.take() {
                let _ = task.await;
            }
            to_send = crate::sight::chunks(center, radius).into();
            made.clear();
            withheld.clear();
            ready = 0;
            hotbar.leave();
            last_move = None;
            entered_lava_on_vehicle = None;
            starting_fall = None;
            vitals.forget_fall();
        }
    }
}

/// Whether a player rides anything.
/// Whether an entity is near enough for the player's hands: three blocks further than they
/// reach by themselves, as the game allows for a slow connection. (What is not known of is
/// left to whoever knows it.)
fn touches(shared: &Shared, slot: &PlayerSlot<'_>, entity: i32) -> bool {
    use crate::script::select;
    let Some(b) = crate::powers::being(shared, entity).or_else(|| select::others(shared, None).into_iter().find(|b| b.id == entity)) else { return true };
    let (at, half) = (slot.position(), b.size.0 / 2.0);
    let off = |a: f64, lo: f64, hi: f64| (lo - a).max(a - hi).max(0.0);
    let d = (off(at.0, b.pos.0 - half, b.pos.0 + half), off(at.1 + slot.eye_height(), b.pos.1, b.pos.1 + b.size.1), off(at.2, b.pos.2 - half, b.pos.2 + half));
    b.dim == shared.dim && d.0 * d.0 + d.1 * d.1 + d.2 * d.2 < (slot.attribute("entity_interaction_range") + 3.0).powi(2)
}

fn rides(shared: &Shared, who: uuid::Uuid) -> bool {
    shared.vehicles.mount_id(who).is_some() || shared.mobs.mount_id(who).is_some()
}

/// Where a player comes back to: their bed, or beside their respawn anchor (which it takes a
/// charge from, if they `died`), or the spot `/spawnpoint` set; the world's spawn if it is gone.
async fn come_back(home: &std::sync::Arc<Shared>, slot: &PlayerSlot<'_>, died: bool) -> (u8, (f64, f64, f64)) {
    if let Some(at) = slot.bed() {
        let (there, forced, yaw) = (home.dimension(slot.bed_dim()), slot.spawn_forced(), slot.bed_look().0);
        let dim = there.dim;
        // (Looked for in the background: the chunk may have to be made.)
        let found = tokio::task::spawn_blocking(move || crate::respawn::beside(&there, at, yaw, forced, died)).await.ok().flatten();
        if let Some(to) = found {
            return (dim, to);
        }
        slot.set_bed(None, 0);
        home.players.send_to(slot.entity_id(), frame(&titan_protocol::packets::play::SystemChat::styled(crate::lang::tr("bed_missing"))));
    }
    (0, near_spawn(home).await)
}

/// Which way a player looks who comes back at `to`: at their bed or anchor, or as a command that
/// set the spot has it.
fn come_back_look(slot: &PlayerSlot<'_>, to: Option<(f64, f64, f64)>) -> (f32, f32) {
    if slot.spawn_forced() {
        return slot.bed_look();
    }
    (to.zip(slot.bed()).map_or(0.0, |(to, bed)| facing(to, bed)), 0.0)
}

/// Where a player with no bed appears, worked out in the background.
async fn near_spawn(home: &std::sync::Arc<Shared>) -> (f64, f64, f64) {
    let world = home.clone();
    tokio::task::spawn_blocking(move || crate::respawn::find(&world)).await.unwrap_or_else(|_| home.world.spawn())
}

/// Grants what carrying things and being somewhere earns (`inventory_changed`, `location`).
fn look_for_advancements(shared: &Shared, slot: &PlayerSlot<'_>, carried: &mut Vec<&'static str>) {
    let mut items: Vec<&'static str> = slot.inventory().unwrap_or_default().iter().map(|raw| crate::menu::Stack::from_raw(raw)).filter(|s| !s.is_empty()).filter_map(|s| crate::drops::item_name(s.item)).collect();
    items.sort_unstable();
    items.dedup();
    if items != *carried {
        *carried = items;
        crate::advancements::award(shared, slot.uuid(), "inventory_changed", &crate::advancements::Event { inventory: carried, ..Default::default() });
    }
    let (x, y, z) = slot.position();
    let at = (x.floor() as i32, y.floor() as i32, z.floor() as i32);
    let biome = shared.world.biome_at(at.0, at.1, at.2);
    let structure = shared.world.structure_at(at);
    let dimension = shared.dimension_name().trim_start_matches("minecraft:");
    crate::advancements::award(shared, slot.uuid(), "location", &crate::advancements::Event { biome: Some(&biome), structure: structure.as_deref(), dimension: Some(dimension), ..Default::default() });
    // Walking on powder snow in leather boots: the location trigger also checks
    // what the player stands on (the block just below their feet) and wears.
    let feet = shared.players.slot_of(slot.uuid(), 8).and_then(|raw| crate::container::item_of(&raw)).and_then(crate::drops::item_name);
    if feet == Some("leather_boots")
        && let Some(state) = shared.world.block_at_resident(at.0, (y - 0.500001).floor() as i32, at.2)
        && shared.world.blocks().name_of(state) == "powder_snow"
    {
        crate::advancements::award(shared, slot.uuid(), "location", &crate::advancements::Event { block: Some((shared.world.blocks(), state)), item: Some("leather_boots"), ..Default::default() });
    }
}

/// The way somebody at `from` looks who looks at `to`, up and down aside.
pub(crate) fn facing(from: (f64, f64, f64), to: (f64, f64, f64)) -> f32 {
    crate::script::wrap(((to.2 - from.2).atan2(to.0 - from.0).to_degrees() - 90.0) as f32)
}

/// What a player arriving in `shared` at `to` is sent (after death, or through
/// a portal): the client starts the world afresh, so it is told everything.
#[allow(clippy::too_many_arguments)]
fn arrival(home: &Shared, shared: &Shared, slot: &PlayerSlot<'_>, vitals: &crate::vitals::Vitals, (to, look, teleport_id): ((f64, f64, f64), (f32, f32), i32), keep: u8, center: (i32, i32), peers: &[crate::players::Peer]) -> Result<Vec<u8>, ConnectionError> {
    let mut out = Vec::new();
    encode_typed(&mut out, &titan_protocol::packets::play::Respawn {
        dimension_type: shared.dimension_type(),
        dimension: shared.dimension_name().to_owned(),
        game_mode: slot.game_mode(),
        is_flat: crate::land::is_flat(shared.world.kind()),
        sea_level: sea_level(shared),
        last_death: slot.last_death(),
        keep,
    })?;
    out.extend_from_slice(&slot.abilities());
    // (All this their game keeps with the world or the player it has just thrown away.)
    encode_typed(&mut out, &crate::gamerules::difficulty_packet(&shared.rules))?;
    encode_typed(&mut out, &titan_protocol::packets::play::EntityEvent { entity_id: slot.entity_id(), event: 24 + crate::access::op_level(slot.name()) })?;
    encode_typed(&mut out, &shared.border.join_packet(shared.world_ticks()))?;
    if let Some(pace) = shared.script.rate.join_packet() {
        encode_typed(&mut out, &pace)?;
    }
    let effects = crate::script::deeds::post_effects_of(slot.uuid());
    if !effects.is_empty() {
        encode_typed(&mut out, &titan_protocol::packets::play::PostEffects { effects })?;
    }
    if keep & 2 != 0 {
        encode_typed(&mut out, &titan_protocol::packets::play::SetHeldSlot { slot: i32::from(slot.selected_hotbar()) })?;
    }
    let spawn = home.world.spawn();
    encode_typed(&mut out, &SetDefaultSpawnPosition { dimension: "minecraft:overworld".to_owned(), x: spawn.0.floor() as i32, y: spawn.1 as i32, z: spawn.2.floor() as i32, yaw: 0.0, pitch: 0.0 })?;
    encode_typed(&mut out, &SyncPlayerPosition { teleport_id, x: to.0, y: to.1, z: to.2, yaw: look.0, pitch: look.1, keep_look: false })?;
    encode_typed(&mut out, &titan_protocol::packets::play::SetHealth { health: vitals.health(), food: vitals.food(), saturation: vitals.saturation() })?;
    if let Some(stacks) = slot.inventory() {
        encode_typed(&mut out, &titan_protocol::packets::play::ContainerSetContent { window: 0, state_id: 0, stacks, carried: vec![0] })?;
    }
    encode_typed(&mut out, &experience(slot.xp()))?;
    encode_typed(&mut out, &GameEvent { event: GameEvent::LEVEL_CHUNKS_LOAD_START, value: 0.0 })?;
    encode_typed(&mut out, &SetCenterChunk { x: center.0, z: center.1 })?;
    out.extend_from_slice(&shared.time_frame());
    for weather in shared.weather_frames() {
        out.extend_from_slice(&weather);
    }
    for peer in peers {
        peer.show(&mut out)?;
    }
    for e in vitals.effects.list() {
        out.extend(crate::effects::show(slot.entity_id(), e));
    }
    shared.mobs.join_packets(&mut out)?;
    crate::things::join_packets(shared, &mut out);
    creature_attributes(shared, &mut out);
    shared.fight.join_packets(&mut out)?;
    if shared.dim != 2 {
        encode_typed(&mut out, &crate::dragon::Fight::leave_packet())?;
    }
    Ok(out)
}

/// Tells a player's game of the creatures' attributes `/attribute` changed.
fn creature_attributes(shared: &Shared, out: &mut Vec<u8>) {
    for (id, uuid) in shared.mobs.names_now() {
        out.extend(shared.script.attribute_packet(uuid, id, &|n| shared.mobs.usual(id, n)).unwrap_or_default());
    }
}


/// Where a player's own game keeps their score, among what it knows of them.
const SCORE: u8 = 18;

/// The experience bar.
fn experience(xp: crate::xp::Experience) -> titan_protocol::packets::play::SetExperience {
    titan_protocol::packets::play::SetExperience { progress: xp.bar, level: xp.level, total: xp.total }
}

/// Tells the player how their health stands.
async fn send_health<W: AsyncWrite + Unpin>(w: &mut W, shared: &Shared, slot: &PlayerSlot<'_>, vitals: &crate::vitals::Vitals) -> Result<(), ConnectionError> {
    slot.set_health(vitals.health());
    // Objectives that count health follow it.
    shared.scoreboard.count(&shared.players, slot.name(), "health", (vitals.health() + vitals.absorption()).ceil() as i32, true);
    write_typed(w, &titan_protocol::packets::play::SetHealth { health: vitals.health(), food: vitals.food(), saturation: vitals.saturation() }).await?;
    Ok(())
}

/// Takes on effects (`given`; one of id 255 clears them all, one lasting 0
/// ticks clears that one), lets `ticks` ticks of them pass, and does what
/// they do: heals, hurts, feeds, and tells the player's game. Returns whether
/// health or food changed.
async fn take_effects<W: AsyncWrite + Unpin>(w: &mut W, shared: &Shared, slot: &PlayerSlot<'_>, vitals: &mut crate::vitals::Vitals, given: Vec<crate::effects::Effect>, ticks: u32) -> Result<bool, ConnectionError> {
    use crate::effects::id;
    let me = slot.entity_id();
    let mut out = crate::effects::Outcome::default();
    let mut attributes = false;
    for e in given {
        if e.id == 255 {
            for gone in vitals.effects.clear() {
                w.write_all(&crate::effects::hide(me, gone)).await.map_err(ProtocolError::from)?;
                out.ended.retain(|x| *x != gone);
                if gone == id::ABSORPTION {
                    vitals.set_absorption(0.0);
                }
                attributes = true;
            }
        } else if e.ticks == 0 {
            if vitals.effects.remove(e.id) {
                w.write_all(&crate::effects::hide(me, e.id)).await.map_err(ProtocolError::from)?;
                if e.id == id::ABSORPTION {
                    vitals.set_absorption(0.0);
                }
                attributes = true;
            }
        } else if e.id != crate::effects::HEAL && crate::happen::tell(crate::happen::Of::Effect, || about![me, crate::effects::effect_name(e.id).unwrap_or("-"), e.amplifier, e.ticks]).no() {
            // (A plugin would not have it.)
        } else if vitals.effects.add(e, &mut out) {
            // (Of the one in force: a weaker one may have changed only how that shows.)
            let e = vitals.effects.list().iter().find(|now| now.id == e.id).copied().unwrap_or(e);
            w.write_all(&crate::effects::show(me, &e)).await.map_err(ProtocolError::from)?;
            if e.id == id::ABSORPTION {
                vitals.set_absorption(vitals.absorption().max(4.0 * f32::from(e.amplifier + 1)));
            }
            attributes = true;
        }
    }
    vitals.effects.tick(ticks, &mut out);
    // A weaker one that lasts longer counts again.
    for e in &out.again {
        w.write_all(&crate::effects::show(me, e)).await.map_err(ProtocolError::from)?;
        if e.id == id::ABSORPTION {
            vitals.set_absorption(vitals.absorption().min(4.0 * f32::from(e.amplifier + 1)));
        }
        attributes = true;
    }
    for gone in &out.ended {
        w.write_all(&crate::effects::hide(me, *gone)).await.map_err(ProtocolError::from)?;
        if *gone == id::ABSORPTION {
            vitals.set_absorption(0.0);
        }
        attributes = true;
    }
    let mut changed = false;
    if out.heal > 0.0 {
        vitals.heal(crate::happen::tell(crate::happen::Of::Heal, || about![me, out.heal, "magic"]).number(out.heal).unwrap_or(0.0));
        changed = true;
    }
    if out.exhaustion > 0.0 {
        vitals.exhaust(out.exhaustion);
    }
    if out.food > 0 {
        vitals.eat(out.food, out.food as f32);
        changed = true;
    }
    if attributes {
        slot.lay_effects(vitals.effects.laid());
        crate::attributes::refresh(shared, slot.uuid());
        changed |= vitals.set_most(slot.attribute("max_health") as f32);
        slot.set_dig_speed(vitals.effects.dig_speed());
        slot.set_veiled(vitals.effects.list());
        write_typed(w, &titan_protocol::packets::play::SetEntityData { entity_id: me, entries: vec![titan_protocol::packets::play::DataEntry::Float(17, vitals.absorption())] }).await?;
    }
    if crate::vitals::Vitals::vulnerable(slot.game_mode()) {
        // Poison never kills; wither and harming can.
        let bites = std::iter::repeat_n(("magic", 1.0, true), out.poison as usize).chain(std::iter::repeat_n(("wither", 1.0, false), out.wither as usize)).chain((out.harm > 0.0).then_some(("magic", out.harm, false)));
        for (cause, amount, spares) in bites {
            if vitals.is_dead() || spares && vitals.health() <= 1.0 {
                continue;
            }
            suffer(w, shared, slot, vitals, amount, cause).await?;
        }
    }
    if changed {
        send_health(w, shared, slot, vitals).await?;
    }
    Ok(changed)
}

/// How far round from where a player looks (they face `yaw`) a blow came from that pushes them
/// along `push`, in degrees: up to 90 a shield can block.
fn turned_from(yaw: f32, push: (f64, f64)) -> f32 {
    let yaw = f64::from(yaw).to_radians();
    let look = (-yaw.sin(), yaw.cos());
    // The blow comes from against the push.
    let far = push.0.hypot(push.1);
    ((look.0 * -push.0 + look.1 * -push.1) / far).clamp(-1.0, 1.0).acos().to_degrees() as f32
}

/// Shows others that a player holds a shield up (in the other hand or not), or has put it down.
/// Where a player's eyes are and which way they look.
fn gaze_ray(slot: &PlayerSlot<'_>) -> ((f64, f64, f64), (f64, f64, f64)) {
    let (x, y, z) = slot.position();
    let eye = y + if slot.is_swimming() || slot.is_gliding() { 0.4 } else if slot.is_sneaking() { 1.27 } else { 1.62 };
    let (yaw, pitch) = slot.rotation();
    let (yaw, pitch) = (f64::from(yaw).to_radians(), f64::from(pitch).to_radians());
    ((x, eye, z), (-yaw.sin() * pitch.cos(), -pitch.sin(), yaw.cos() * pitch.cos()))
}

/// Whether the ray from `o` along `d` meets a box, within a spyglass's reach.
fn ray_hits_box((ox, oy, oz): (f64, f64, f64), (dx, dy, dz): (f64, f64, f64), (x0, y0, z0): (f64, f64, f64), (x1, y1, z1): (f64, f64, f64)) -> bool {
    let (mut near, mut far) = (0.0_f64, 256.0_f64);
    for (o, d, lo, hi) in [(ox, dx, x0, x1), (oy, dy, y0, y1), (oz, dz, z0, z1)] {
        if d.abs() < 1e-9 {
            if o < lo || o > hi {
                return false;
            }
        } else {
            let (a, b) = ((lo - o) / d, (hi - o) / d);
            let (a, b) = if a < b { (a, b) } else { (b, a) };
            near = near.max(a);
            far = far.min(b);
            if near > far {
                return false;
            }
        }
    }
    true
}

/// The creatures a raised spyglass is pointed at that the game's advancements ask for.
fn spyglass_targets(shared: &Shared, slot: &PlayerSlot<'_>) -> Vec<&'static str> {
    let (eye, dir) = gaze_ray(slot);
    let mut kinds: Vec<&'static str> = Vec::new();
    let mut add = |kind: &'static str| {
        if !kinds.contains(&kind) {
            kinds.push(kind);
        }
    };
    for (id, p, height) in shared.mobs.bodies() {
        let Some(kind) = shared.mobs.type_of(id).and_then(crate::mobs::entity_name_of) else { continue };
        if !matches!(kind, "ghast" | "parrot") {
            continue;
        }
        let half = (height * 0.5).max(0.6);
        if ray_hits_box(eye, dir, (p.0 - half, p.1, p.2 - half), (p.0 + half, p.1 + height, p.2 + half))
            && crate::mobs::in_sight(shared, eye, (p.0, p.1 + height * 0.5, p.2))
        {
            add(kind);
        }
    }
    {
        for (id, p, width, height) in shared.fight.boxes() {
            if !shared.fight.is_of_dragon(id) {
                continue;
            }
            let half = width * 0.5;
            if ray_hits_box(eye, dir, (p.0 - half, p.1, p.2 - half), (p.0 + half, p.1 + height, p.2 + half))
                && crate::mobs::in_sight(shared, eye, (p.0, p.1 + height * 0.5, p.2))
            {
                add("ender_dragon");
                break;
            }
        }
    }
    kinds
}

fn show_shield(shared: &Shared, slot: &PlayerSlot<'_>, raised: Option<bool>) {
    use titan_protocol::packets::play::{DataEntry, SetEntityData};
    // The living entity's flags: 1 using an item, 2 with the other hand.
    let flags = match raised {
        Some(off_hand) => 1 | if off_hand { 2 } else { 0 },
        None => 0,
    };
    if raised.is_some() {
        crate::uses::used_vibration(shared, slot, &slot.held_stack(), "item_interact_start");
    }
    shared.players.broadcast_except(frame(&SetEntityData { entity_id: slot.entity_id(), entries: vec![DataEntry::Byte(8, flags)] }), slot.entity_id());
}

/// The worst of what hurts a player in one round: how much, and the game's name for the cause.
#[derive(Default)]
struct Harm {
    worst: Option<Blow>,
}

impl Harm {
    fn feel(&mut self, amount: f32, cause: &'static str) {
        self.take(Blow { amount, cause, ..Blow::default() });
    }

    fn take(&mut self, blow: Blow) {
        if blow.amount > 0.0 && self.worst.as_ref().is_none_or(|b| blow.amount > b.amount) {
            self.worst = Some(blow);
        }
    }
}

/// A name tag is used on a creature. Whether it goes by that name now.
fn named(shared: &Shared, slot: &PlayerSlot<'_>, entity: i32, name: String) -> bool {
    let name = match crate::happen::tell(crate::happen::Of::NameTag, || about![slot.uuid(), entity, name]) {
        crate::happen::Answer::Yes => name,
        crate::happen::Answer::No => return false,
        crate::happen::Answer::Instead(other) => other,
    };
    shared.mobs.name(shared, entity, name)
}

/// Whether a player swims, and the pose they are in where the one they want does not fit
/// (`Player.updateSwimming` and `updatePlayerPose`): a player sprinting with their eyes and
/// feet in water swims, and keeps swimming while sprinting in water; one standing where only
/// crouching fits crouches, and where only a body lying down fits, crawls.
fn update_pose(shared: &Shared, slot: &PlayerSlot<'_>, at: (f64, f64, f64)) {
    use titan_protocol::packets::play::entity_data::{POSE_CROUCHING, POSE_SWIMMING};
    let blocks = shared.world.blocks();
    let water = |y: f64| shared.world.block_at_resident(at.0.floor() as i32, y.floor() as i32, at.2.floor() as i32).and_then(|s| blocks.fluid_of(s)).is_some_and(|f| f.0 == crate::fluid::Fluid::Water);
    let sprinting = slot.is_sprinting() && slot.game_mode() != 3;
    let swimming = if slot.is_swimming() { sprinting && (water(at.1) || water(at.1 + 0.5)) } else { sprinting && water(at.1) && water(at.1 + 1.62) };
    if swimming != slot.is_swimming() && !crate::happen::tell(crate::happen::Of::Swim, || about![slot.uuid(), swimming]).no() {
        slot.set_swimming(swimming);
    }
    // Spectators go through everything, and a sleeper lies where the bed is.
    if slot.game_mode() == 3 || slot.sleeping().is_some() {
        slot.set_squeezed(None);
        return;
    }
    let world = crate::physics::World { shared, on_lava: false };
    let fits = |height: f64| {
        let body = crate::physics::Aabb::of(at, 0.6, height);
        let shrunk = crate::physics::Aabb { min: body.min.map(|v| v + 1e-7), max: body.max.map(|v| v - 1e-7) };
        !world.collides(&shrunk)
    };
    // Where not even crawling fits (inside a block), the pose is left as it was.
    if !fits(0.6) {
        return;
    }
    let wanted = if slot.is_gliding() || swimming { 0.6 } else if slot.is_sneaking() { 1.5 } else { 1.8 };
    let squeezed = if fits(wanted) {
        None
    } else if fits(1.5) {
        Some(POSE_CROUCHING)
    } else {
        Some(POSE_SWIMMING)
    };
    slot.set_squeezed(squeezed);
}

/// What armour and its enchantments take off a hurt of a kind. Some harm goes through armour
/// (falls, magic, drowning), and some through its enchantments too (starving, `/kill`).
fn shielded_by_armour(shared: &Shared, slot: &PlayerSlot<'_>, strike: Option<&crate::powers::Strike<'_>>, cause: &str, amount: f32) -> f32 {
    use crate::powers::harm_is;
    let amount = if harm_is(shared, cause, "bypasses_armor") {
        amount
    } else {
        let (points, toughness) = slot.armour();
        wear_armour(shared, slot, cause, amount);
        let keeps = f64::from(crate::combat::armour_keeps(amount, points, toughness));
        amount * (1.0 - strike.map_or(keeps, |s| s.weigh(shared, "armor_effectiveness", keeps)).clamp(0.0, 1.0) as f32)
    };
    if amount <= 0.0 || harm_is(shared, cause, "bypasses_effects") || harm_is(shared, cause, "bypasses_enchantments") {
        return amount;
    }
    let points = strike.zip(shared.players.look_of(slot.uuid())).map_or(0.0, |(s, look)| s.protection(shared, &look.gear));
    amount * (1.0 - points.clamp(0.0, 20.0) as f32 / 25.0)
}

/// Each piece worn wears by a quarter of the blow, once at least (`Player.hurtArmor`); a falling
/// block's or anvil's is for the helmet alone.
fn wear_armour(shared: &Shared, slot: &PlayerSlot<'_>, cause: &str, amount: f32) {
    if amount <= 0.0 || !slot.spends() {
        return;
    }
    let Some(worn) = slot.inventory() else { return };
    let head_only = matches!(cause, "falling_anvil" | "falling_block" | "falling_stalactite");
    for key in 5..=if head_only { 5 } else { 8u8 } {
        let piece = crate::menu::Stack::from_raw(&worn[usize::from(key)]);
        // Elytra wear by flying; and fire does nothing to netherite.
        let wears = crate::uses::says(&piece, "equippable").is_some_and(|t| t.get("damage_on_hurt").and_then(crate::script::snbt::number).is_none_or(|n| n != 0.0));
        if !wears || crate::uses::withstands(&piece, cause) {
            continue;
        }
        crate::wear::change(shared, slot.uuid(), key, ((amount / 4.0) as i32).max(1));
    }
}

/// What the blocks round a player do to them each round (a quarter second):
/// cactus pricks, a magma block burns feet (unless they sneak), a lit campfire burns, a berry bush scratches those who move through
/// it, and powder snow freezes those who stay in it (unless they wear leather).
fn surroundings(shared: &Shared, slot: &PlayerSlot<'_>, harm: &mut Harm, frozen: &mut i32, stood: &mut Option<(f64, f64, f64)>, chilled: bool) {
    let (x, y, z) = slot.position();
    let blocks = shared.world.blocks();
    let name_at = |bx: i32, by: i32, bz: i32| shared.world.block_at(bx, by, bz).map_or("", |s| blocks.name_of(s));
    let state_at = |bx: i32, by: i32, bz: i32| shared.world.block_at(bx, by, bz);
    let cell = |v: f64| v.floor() as i32;
    let (fx, fy, fz) = (cell(x), cell(y), cell(z));
    // Cactus: touching one anywhere along the body.
    let edge = 0.3 + 0.001;
    'cactus: for bx in cell(x - edge)..=cell(x + edge) {
        for bz in cell(z - edge)..=cell(z + edge) {
            for by in fy..=cell(y + 1.79) {
                if name_at(bx, by, bz) == "cactus" {
                    // The cactus fills its block but for a sixteenth all round.
                    let near = |v: f64, b: i32| v + edge > f64::from(b) + 0.0625 - 0.001 && v - edge < f64::from(b) + 0.9375 + 0.001;
                    if near(x, bx) && near(z, bz) {
                        harm.feel(1.0, "cactus");
                        break 'cactus;
                    }
                }
            }
        }
    }
    let worn = slot.worn();
    // Underfoot.
    let below = name_at(fx, cell(y - 0.01), fz);
    if below == "magma_block" && (y - y.floor()) < 0.01 && !slot.is_sneaking() && shared.rules.on(crate::gamerules::rule::FIRE_DAMAGE) {
        harm.feel(1.0, "hot_floor");
    }
    if let Some(state) = state_at(fx, fy, fz) {
        let name = blocks.name_of(state);
        if name.ends_with("campfire") && blocks.property(state, "lit") == Some("true") && shared.rules.on(crate::gamerules::rule::FIRE_DAMAGE) {
            harm.feel(if name == "soul_campfire" { 2.0 } else { 1.0 }, "campfire");
        }
        if name == "wither_rose" && shared.rules.difficulty() > 0 && slot.game_mode() != 1 && slot.game_mode() != 3 {
            harm.feel(1.0, "wither");
            if shared.world_ticks() % 10 == 0 {
                shared.players.give_effect(slot.uuid(), crate::effects::Effect { id: crate::effects::id::WITHER, amplifier: 0, ticks: 40, how: 0 });
            }
        }
        // A grown berry bush scratches whoever pushes through it (not those standing still).
        if name == "sweet_berry_bush" && blocks.property(state, "age") != Some("0") {
            let moved = stood.is_some_and(|(px, _, pz)| (x - px).hypot(z - pz) > 0.015);
            if moved {
                harm.feel(1.0, "sweet_berry_bush");
            }
        }
    }
    *stood = Some((x, y, z));
    // With their eyes inside a solid block there is no air: sand or gravel that fell on them, say.
    let eyes = match slot.height() {
        h if h > 1.7 => 1.62,
        h if h > 1.0 => 1.27,
        _ => 0.4,
    };
    let solid = |s: u16| blocks.dampening(s) >= 15 && [(0, 1, 0), (0, -1, 0), (0, 0, -1), (1, 0, 0)].into_iter().all(|side| crate::support::sturdy(s, side));
    if !matches!(slot.game_mode(), 1 | 3) && slot.sleeping().is_none() && state_at(fx, cell(y + eyes), fz).is_some_and(solid) {
        harm.feel(1.0, "in_wall");
    }
    // Powder snow: up to seven seconds to freeze; then a point every two seconds.
    let in_snow = name_at(fx, fy, fz) == "powder_snow" || name_at(fx, cell(y + 1.62), fz) == "powder_snow";
    let leather = worn.iter().any(|w| w.starts_with("leather_"));
    let before = *frozen;
    // Past seven seconds the count runs on to 180 and starts again from 140: a beat every two
    // seconds. (The freezing effect freezes as snow does, and both at once twice as fast.)
    let cold = in_snow || chilled;
    let more = if *frozen < 140 && in_snow && chilled { 10 } else { 5 };
    *frozen = if cold && !leather { *frozen + more } else { (*frozen - 10).clamp(0, 140) };
    if *frozen >= 180 {
        *frozen = 140;
        if shared.rules.on(crate::gamerules::rule::FREEZE_DAMAGE) {
            harm.feel(if chilled { 1.5 } else { 1.0 }, "freeze");
        }
    }
    // Everyone sees the frost on them, and they go slower for it.
    if (before == 0) != (*frozen == 0) || (before < 140) != (*frozen < 140) || (cold && *frozen < 140 && *frozen % 20 == 0) {
        shared.players.broadcast(crate::players::frame(&titan_protocol::packets::play::SetEntityData { entity_id: slot.entity_id(), entries: vec![titan_protocol::packets::play::DataEntry::Int(7, (*frozen).min(140))] }));
        slot.set_frozen(f64::from((*frozen).min(140)) / 140.0);
        crate::attributes::refresh(shared, slot.uuid());
    }
}

/// The game's name for the message of a kind of harm (each damage type's `message_id`).
fn death_message_id(cause: &str) -> &'static str {
    // (A pack's kind of harm says which.)
    if let Some(id) = crate::extras::of("damage_type").find(|(n, _)| *n == cause).and_then(|(_, d)| d["message_id"].as_str()) {
        return id;
    }
    match cause {
        "arrow" => "arrow",
        "bad_respawn_point" => "badRespawnPoint",
        "cactus" => "cactus",
        "campfire" | "soul_campfire" | "in_fire" => "inFire",
        "cramming" => "cramming",
        "dragon_breath" => "dragonBreath",
        "drown" => "drown",
        "dry_out" => "dryout",
        "explosion" => "explosion",
        "player_explosion" => "explosion.player",
        "falling_anvil" => "anvil",
        "falling_block" => "fallingBlock",
        "falling_stalactite" => "fallingStalactite",
        "fireball" => "fireball",
        "fireworks" => "fireworks",
        "fly_into_wall" => "flyIntoWall",
        "freeze" => "freeze",
        "generic_kill" => "genericKill",
        "hot_floor" => "hotFloor",
        "in_wall" => "inWall",
        "indirect_magic" => "indirectMagic",
        "lava" => "lava",
        "lightning_bolt" => "lightningBolt",
        "mace_smash" => "mace_smash",
        "magic" => "magic",
        "mob_attack" | "mob_attack_no_aggro" | "mob_projectile" | "spit" | "wind_charge" => "mob",
        "on_fire" | "unattributed_fireball" => "onFire",
        "out_of_world" => "outOfWorld",
        "outside_border" => "outsideBorder",
        "player_attack" => "player",
        "sonic_boom" => "sonic_boom",
        "spear" => "spear",
        "stalagmite" => "stalagmite",
        "starve" => "starve",
        "sting" => "sting",
        "sweet_berry_bush" => "sweetBerryBush",
        "thorns" => "thorns",
        "thrown" => "thrown",
        "trident" => "trident",
        "wither" => "wither",
        "wither_skull" => "witherSkull",
        _ => "generic",
    }
}

/// The message the game shows when a player dies, as its translation key and the parts
/// that go into it (the game's `DamageSource.getLocalizedDeathMessage`): the player, and
/// whoever killed them (a player by name, a creature by its kind, in the reader's
/// language). A fall is "fell from a high place".
#[cfg(test)]
fn death_message(shared: &Shared, victim: &str, cause: &str, killer: Option<i32>) -> (String, Vec<titan_protocol::text::TextPart>) {
    death_message_of(shared, titan_protocol::text::TextPart::Plain(victim.to_owned()), cause, killer)
}

/// The name of the weapon a player holds, for a death message, where it was given one
/// ("slain by Steve using Excalibur"); a weapon with no name of its own is not told of.
fn weapon_name(shared: &Shared, killer: Option<i32>) -> Option<titan_protocol::text::TextPart> {
    use titan_protocol::text::TextPart;
    let uuid = killer.and_then(|id| shared.players.uuid_of_entity(id))?;
    let key = shared.players.held_key(uuid)?;
    let raw = shared.players.slot_of(uuid, key)?;
    let stack = crate::menu::Stack::from_raw(&raw);
    if stack.is_empty() || stack.item == 0 {
        return None;
    }
    let named = crate::components::to_nbt(&stack.data).into_iter().find_map(|(kind, value)| (kind.trim_start_matches("minecraft:") == "custom_name").then_some(value).and_then(|v| v.as_str().map(str::to_owned)));
    // (Only a weapon somebody named is told of, as in the game: `DamageSource.getLocalizedDeathMessage`.)
    named.map(TextPart::Plain)
}

/// The same for a player, with what led up to it: whoever hurt them shortly before (`foe`:
/// "drowned while trying to escape Zombie") and what they fell off ("fell off a ladder").
fn death_message_after(shared: &Shared, victim: &str, cause: &str, killer: Option<i32>, foe: Option<i32>, climbed: Option<&str>) -> (String, Vec<titan_protocol::text::TextPart>) {
    use titan_protocol::text::TextPart;
    let victim = TextPart::Plain(victim.to_owned());
    // Who a creature or player is, as a message names them.
    let named = |id: i32| shared.players.name_of(id).map(TextPart::Plain).or_else(|| shared.mobs.called(id));
    let foe = foe.filter(|_| killer.is_none()).and_then(named);
    if matches!(cause, "fall" | "ender_pearl") {
        return match (foe, climbed) {
            (Some(foe), _) => ("death.fell.assist".to_owned(), vec![victim, foe]),
            (None, Some(what)) => (format!("death.fell.accident.{what}"), vec![victim]),
            (None, None) => ("death.fell.accident.generic".to_owned(), vec![victim]),
        };
    }
    // The causes the game has a "while fighting" message for.
    const WITH_FOE: [&str; 30] = ["anvil", "cactus", "cramming", "dragonBreath", "drown", "dryout", "explosion", "fallingBlock", "fallingStalactite", "fireworks", "flyIntoWall", "freeze", "generic", "genericKill", "hotFloor", "inFire", "inWall", "lava", "lightningBolt", "magic", "onFire", "outOfWorld", "outsideBorder", "sonic_boom", "stalagmite", "starve", "sting", "sulfurCubeHot", "sweetBerryBush", "wither"];
    let id = death_message_id(cause);
    match foe {
        Some(foe) if WITH_FOE.contains(&id) => (format!("death.attack.{id}.player"), vec![victim, foe]),
        _ => {
            // A player killed with a weapon names it too: the game's
            // `.item` message ("killed by Steve using Excalibur").
            let mut out = death_message_of(shared, victim, cause, killer);
            if killer.is_some_and(|id| shared.players.name_of(id).is_some())
                && matches!(out.0.as_str(), "death.attack.player" | "death.attack.mob")
                && let Some(weapon) = weapon_name(shared, killer)
            {
                out = (format!("death.attack.{}.item", out.0.strip_prefix("death.attack.").unwrap_or(&out.0)), {
                    let mut args = out.1;
                    args.push(weapon);
                    args
                });
            }
            out
        }
    }
}

/// The same for any that dies: a tamed animal (by its name, or its kind), say.
pub(crate) fn death_message_of(shared: &Shared, victim: titan_protocol::text::TextPart, cause: &str, killer: Option<i32>) -> (String, Vec<titan_protocol::text::TextPart>) {
    use titan_protocol::text::TextPart;
    let mut args = vec![victim];
    if matches!(cause, "fall" | "ender_pearl") {
        return ("death.fell.accident.generic".to_owned(), args);
    }
    let player = killer.and_then(|id| shared.players.name_of(id));
    let creature = killer.and_then(|id| shared.mobs.called(id));
    let mut id = death_message_id(cause);
    if id == "mob" && player.is_some() {
        id = "player";
    }
    match (player, creature) {
        (Some(name), _) => args.push(TextPart::Plain(name)),
        (None, Some(creature)) => args.push(creature),
        // Harm that needs someone to have dealt it, with nobody: the plain message.
        (None, None) if matches!(id, "mob" | "player" | "arrow" | "thorns" | "sonic_boom" | "indirectMagic" | "witherSkull" | "trident" | "thrown" | "sting" | "spear" | "mace_smash") => id = "generic",
        (None, None) => {}
    }
    (format!("death.attack.{id}"), args)
}

/// How much harm of a kind tires whoever it hurts (`DamageSource.getFoodExhaustion`).
fn tires(cause: &str) -> f32 {
    let pack = crate::extras::of("damage_type").find(|(name, _)| name.trim_start_matches("minecraft:") == cause).and_then(|(_, json)| json["exhaustion"].as_f64());
    pack.map_or_else(
        || match cause {
            "cramming" | "dragon_breath" | "drown" | "ender_pearl" | "fall" | "fly_into_wall" | "freeze" | "generic" | "generic_kill" | "in_wall" | "indirect_magic" | "magic" | "on_fire" | "out_of_world" | "outside_border" | "sonic_boom" | "stalagmite" | "starve" | "wither" => 0.0,
            _ => 0.1,
        },
        |n| n as f32,
    )
}

/// The honey block whose side a player at `at`, going down, slides along (`HoneyBlock.isSlidingDown`).
fn sliding_on_honey(shared: &Shared, at: (f64, f64, f64)) -> Option<u16> {
    let blocks = shared.world.blocks();
    let cell = |v: f64| v.floor() as i32;
    for y in cell(at.1)..=cell(at.1 + 1.8) {
        for x in cell(at.0 - 0.3)..=cell(at.0 + 0.3) {
            for z in cell(at.2 - 0.3)..=cell(at.2 + 0.3) {
                let beside = |v: f64, block: i32| (f64::from(block) + 0.5 - v).abs() + 1.0e-7 > 0.4375 + 0.3;
                if at.1 > f64::from(y) + 0.9375 - 1.0e-7 || !(beside(at.0, x) || beside(at.2, z)) {
                    continue;
                }
                if let Some(state) = shared.world.block_at_resident(x, y, z).filter(|s| blocks.name_of(*s) == "honey_block") {
                    return Some(state);
                }
            }
        }
    }
    None
}

/// Harm nobody dealt them (a fall, poison, no air): what the last hurt and their enchantments let through.
async fn suffer<W: AsyncWrite + Unpin>(w: &mut W, shared: &Shared, slot: &PlayerSlot<'_>, vitals: &mut crate::vitals::Vitals, amount: f32, cause: &'static str) -> Result<(), ConnectionError> {
    let Some((lands, _)) = vitals.lands(amount, false) else { return Ok(()) };
    let bare = crate::menu::Stack::EMPTY;
    let strike = crate::script::select::player_of(shared, slot.uuid()).map(|victim| crate::powers::Strike { cause, victim, by: None, direct: None, weapon: &bare });
    let lands = shielded_by_armour(shared, slot, strike.as_ref(), cause, lands);
    hurt(w, shared, slot, vitals, lands, &Blow::of(cause), false).await?;
    Ok(())
}

/// Hurts the player; if that kills them, shows the death screen.
async fn hurt<W: AsyncWrite + Unpin>(
    w: &mut W,
    shared: &Shared,
    slot: &PlayerSlot<'_>,
    vitals: &mut crate::vitals::Vitals,
    amount: f32,
    blow: &Blow,
    shoved: bool,
) -> Result<(), ConnectionError> {
    let cause = blow.cause;
    // Their game has not shown them the world yet: nothing can hurt them.
    if cause != "generic_kill" && vitals.is_loading() {
        return Ok(());
    }
    let hit_by = (blow.by != 0).then_some(blow.by);
    if let Some(by) = hit_by.filter(|_| amount > 0.0) {
        vitals.foe = Some((by, Instant::now()));
        if shared.players.name_of(by).is_some() {
            vitals.foe_player = vitals.foe;
        }
    }
    if amount > 0.0 && vitals.fights(hit_by.is_some()) {
        write_typed(w, &titan_protocol::packets::play::EnterCombat).await?;
    }
    // A plugin may spare them.
    if amount > 0.0 && shared.plugins.wants("on_damage") && shared.plugins.on_damage(shared, slot.name(), cause, amount) {
        return Ok(());
    }
    // Nobody sleeps through being hurt.
    if amount > 0.0 {
        let bed = slot.sleeping();
        if let Some(head) = bed.filter(|_| shared.players.wake(slot.uuid())) {
            crate::farming::stand_by(shared, slot.uuid(), head);
        }
    }
    // Resistance softens most harm (not starving or falling out of the world).
    let unsoftened = amount;
    let amount = if matches!(cause, "starve" | "out_of_world" | "generic_kill") { amount } else { vitals.effects.resisted(amount) };
    let shielded = vitals.absorption() > 0.0;
    let soaked = amount.min(vitals.absorption());
    // What resistance and absorption kept off them is counted. Only the Resistance effect is
    // `damage_resisted`; armour and enchantments are not either statistic.
    for (stat, kept) in [(crate::statistics::custom::DAMAGE_RESISTED, unsoftened - amount), (crate::statistics::custom::DAMAGE_ABSORBED, soaked)] {
        if kept > 0.0 {
            shared.statistics.add(slot.uuid(), crate::statistics::kind::CUSTOM, stat, (kept * 10.0).round() as i32);
        }
    }
    // (And a player who struck them is told what their absorption hearts took of the blow.)
    if let Some(striker) = hit_by.and_then(|by| shared.players.uuid_of_entity(by)).filter(|_| soaked > 0.0) {
        shared.statistics.add(striker, crate::statistics::kind::CUSTOM, crate::statistics::custom::DAMAGE_DEALT_ABSORBED, (soaked * 10.0).round() as i32);
    }
    if amount > soaked {
        vitals.exhaust(tires(cause));
    }
    let mut died = vitals.hurt(amount);
    if amount > 0.0 {
        crate::vibrations::by(shared, slot, "entity_damage");
    }
    // A totem in either hand saves them.
    if died {
        if let Some(given) = crate::uses::saved(shared, slot, cause) {
            vitals.spare();
            died = false;
            given.into_iter().for_each(|e| {
                shared.players.give_effect(slot.uuid(), e);
            });
        }
    }
    crate::nature::creeping::hurt(shared, vitals.effects.list(), slot.position(), 1.8, "player");
    shared.mobs.off_shoulders(shared, slot.uuid());
    if let Some(by) = hit_by {
        shared.script.struck(slot.entity_id(), by, false, shared.world_ticks());
    }
    // Whoever hurt them in the last five seconds has them on their conscience, though a fall or
    // a fire finished it.
    let killer_id = if died { vitals.credit() } else { None };
    // Scoreboards that count deaths, and kills of players by players.
    if died {
        crate::vibrations::by(shared, slot, "entity_die");
        shared.scoreboard.count(&shared.players, slot.name(), "deathCount", 1, false);
        if let Some(killer) = killer_id.filter(|id| *id != slot.entity_id()).and_then(|id| shared.players.name_of(id)) {
            shared.scoreboard.count(&shared.players, &killer, "playerKillCount", 1, false);
            shared.scoreboard.count(&shared.players, &killer, "totalKillCount", 1, false);
            shared.scoreboard.team_kill(&shared.players, &killer, slot.name());
            if let Some((killer, _)) = shared.players.uuid_of(&killer) {
                shared.statistics.add(killer, crate::statistics::kind::CUSTOM, crate::statistics::custom::PLAYER_KILLS, 1);
            }
        }
    }
    // Statistics: damage taken (in tenths), and a death, and (by a creature) what killed them.
    {
        use crate::statistics::{custom, kind};
        let stats = &shared.statistics;
        let to_health = amount - soaked;
        if to_health > 0.0 {
            stats.add(slot.uuid(), kind::CUSTOM, custom::DAMAGE_TAKEN, (to_health * 10.0).round() as i32);
        }
        if died {
            stats.add(slot.uuid(), kind::CUSTOM, custom::DEATHS, 1);
            stats.set(slot.uuid(), kind::CUSTOM, custom::TIME_SINCE_DEATH, 0);
            stats.set(slot.uuid(), kind::CUSTOM, custom::TIME_SINCE_REST, 0);
            let kind_of = |id: i32| shared.players.name_of(id).and_then(|_| crate::statistics::entity_id("player")).or_else(|| shared.mobs.type_of(id));
            if let Some(killer) = killer_id.and_then(kind_of) {
                stats.add(slot.uuid(), kind::KILLED_BY, killer, 1);
            }
        }
    }
    if shielded {
        write_typed(w, &titan_protocol::packets::play::SetEntityData { entity_id: slot.entity_id(), entries: vec![titan_protocol::packets::play::DataEntry::Float(17, vitals.absorption())] }).await?;
    }
    send_health(w, shared, slot, vitals).await?;
    // Everyone, the player included, sees the hit (the player's camera tilts with it).
    let kind = crate::config_data::registry_entry_id("damage_type", cause).unwrap_or(0);
    shared.players.broadcast(frame(&titan_protocol::packets::play::DamageEvent { entity_id: slot.entity_id(), kind, attacker: hit_by }));
    // Hit from one side, the camera tilts away from it (`ServerPlayer.indicateDamage`).
    let from = blow.push.filter(|p| *p != (0.0, 0.0));
    if let Some((dx, dz)) = from {
        let yaw = ((-dz).atan2(-dx).to_degrees() - f64::from(slot.rotation().0)) as f32;
        write_typed(w, &titan_protocol::packets::play::HurtAnimation { entity_id: slot.entity_id(), yaw }).await?;
    }
    // The cry: everyone else hears it from here; the player's own game makes it for them.
    let cry = match cause {
        "drown" => "entity.player.hurt_drown",
        "on_fire" | "in_fire" | "lava" | "hot_floor" | "campfire" => "entity.player.hurt_on_fire",
        "freeze" => "entity.player.hurt_freeze",
        "sweet_berry_bush" => "entity.player.hurt_sweet_berry_bush",
        _ => "entity.player.hurt",
    };
    if let Some(sound) = crate::sounds::id(if died { "entity.player.death" } else { cry }) {
        shared.players.broadcast_except(frame(&titan_protocol::packets::play::EntitySound { sound, source: titan_protocol::packets::play::sound_source::PLAYERS, entity_id: slot.entity_id(), volume: 1.0, pitch: 1.0 }), slot.entity_id());
    }
    if let Some((dx, dz)) = from.filter(|_| shoved) {
        // A hit pushes the player back and a little up, as the game does, less what they resist.
        let keeps = 1.0 - slot.attribute("knockback_resistance");
        if keeps > 0.0 {
            let mut velocity = vitals.drift.knock((dx, dz), keeps, slot.on_ground(), blow.striker.is_none());
            velocity.1 += blow.lift * keeps;
            write_typed(w, &titan_protocol::packets::play::SetEntityMotion { entity_id: slot.entity_id(), velocity }).await?;
        }
    }
    if died {
        let name = slot.name();
        slot.died_at(shared.dim);
        shared.vehicles.dismount(shared, slot.uuid());
        shared.mobs.dismount(shared, slot.uuid());
        shared.props.dismount(shared, slot.uuid());
        shared.mobs.player_died(shared, slot.uuid(), slot.position());
        crate::nature::creeping::died(shared, vitals.effects.list(), slot.position(), 1.8, true);
        // The game's own message for how they died, which each player's game shows in their language.
        if let Some(killer) = killer_id {
            crate::mobs::script::rose(shared, killer, slot.position());
            crate::advancements::award(shared, slot.uuid(), "entity_killed_player", &Default::default());
        }
        // (Whoever hurt them in the last five seconds had a hand in it.)
        let (key, args) = death_message_after(shared, name, cause, hit_by, killer_id, vitals.climbed.take());
        (vitals.foe, vitals.foe_player) = (None, None);
        if let Some(ticks) = vitals.fight_over(true) {
            write_typed(w, &titan_protocol::packets::play::EndCombat { ticks }).await?;
        }
        // (With death messages off, the death screen says nothing of it either.)
        if !shared.rules.on(crate::gamerules::rule::SHOW_DEATH_MESSAGES) {
            write_typed(w, &titan_protocol::packets::play::PlayerDied { entity_id: slot.entity_id(), message: String::new() }).await?;
        } else {
            write_typed(w, &titan_protocol::packets::play::PlayerDiedTranslated { entity_id: slot.entity_id(), key: key.clone(), args: args.clone() }).await?;
            let told = frame(&titan_protocol::packets::play::SystemChatTranslated { key, args });
            // A team may keep its deaths to itself, or from itself (`deathMessageVisibility`).
            match shared.scoreboard.team_of(name).filter(|(_, team)| team.death != 0) {
                None => shared.players.broadcast_everywhere(told),
                Some((_, team)) => {
                    for other in shared.players.names().into_iter().filter(|other| other != name && team.tells_of_death(other)) {
                        if let Some((entity, _)) = shared.players.entity_of(&other) {
                            shared.players.send_to(entity, told.clone());
                        }
                    }
                }
            }
        }
        // (An onlooker, whom only a command can kill, keeps it all.)
        if !shared.rules.on(crate::gamerules::rule::KEEP_INVENTORY) && slot.game_mode() != 3 {
            // Everything carried falls where the player died.
            let at = slot.position();
            if let Some(stacks) = slot.inventory() {
                for (i, stack) in stacks.iter().enumerate().skip(1) {
                    if crate::container::item_of(stack).is_some() {
                        // (What is cursed to vanish does.)
                        if !crate::powers::has(&crate::menu::Stack::from_raw(stack), "prevent_equipment_drop") {
                            shared.drops.scatter(&shared.players, shared.next_entity_id(), at, stack.clone());
                        }
                        slot.record_stack(i as i16, &[0]);
                    }
                }
                write_typed(w, &titan_protocol::packets::play::ContainerSetContent { window: 0, state_id: 0, stacks: vec![vec![0]; 46], carried: vec![0] }).await?;
            }
            // Seven points for each level they had, up to a hundred, fall as orbs; the rest is gone.
            let points = (slot.xp().level.min(100) * 7).min(100) as u32;
            if points == 0 || !shared.creeping.fed(shared, at, points) {
                shared.orbs.drop_xp(shared, at, points);
            }
            slot.reset_xp(false);
        }
        info!("§c! §f{name}§r died");
        tracing::debug!("{name} died at {:?} in {}", slot.position(), shared.dimension_name());
        shared.plugins.on_death(shared, name);
    }
    Ok(())
}

/// Tells one player something, in red, without involving anyone else.
async fn send_notice<W: AsyncWrite + Unpin>(w: &mut W, text: &str) -> Result<(), ConnectionError> {
    write_typed(w, &SystemChat::colored(text, "red")).await?;
    Ok(())
}

async fn kick<W: AsyncWrite + Unpin>(
    w: &mut W,
    name: &str,
    reason: &str,
) -> Result<(), ConnectionError> {
    info!("§c! §f{name}§r was kicked: §c{reason}");
    write_typed(w, &PlayDisconnect { reason: reason.to_owned() }).await?;
    Ok(())
}

/// Whether a plugin would not have a player dye a sheep's wool.
fn undyed(shared: &Shared, slot: &PlayerSlot<'_>, entity: i32, dye: &str) -> bool {
    crate::happen::wanted(crate::happen::Of::WoolDye)
        && shared.mobs.seen_one(entity).is_some_and(|m| m.kind == "sheep")
        && crate::happen::tell(crate::happen::Of::WoolDye, || about![slot.uuid(), entity, dye.trim_end_matches("_dye")]).no()
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use titan_protocol::Packet;

    #[test]
    fn chunks_go_at_the_pace_a_game_asks_for() {
        let mut pace = Pace::default();
        for _ in 0..50 {
            assert!(pace.may_send(), "one that never answers is not kept waiting");
            pace.sent(pace.batch());
        }
        let mut pace = Pace::default();
        pace.sent(8);
        pace.taken(20.0);
        assert_eq!(pace.batch(), 20);
        for _ in 0..10 {
            pace.sent(20);
        }
        assert!(!pace.may_send(), "ten unanswered are the most");
        pace.taken(f32::NAN);
        assert!(pace.may_send() && pace.batch() == 1);
        // An answer does not let the next go sooner than a tick after the last.
        let mut pace = Pace::default();
        pace.sent(8);
        pace.taken(1.0);
        pace.sent(1);
        pace.taken(1.0);
        assert!(pace.next >= pace.last + std::time::Duration::from_millis(49));
    }

    #[test]
    fn chunks_still_to_send_are_put_in_the_order_they_are_wanted() {
        let made: Made = [((9, 0), std::sync::Arc::from(vec![0u8])), ((3, 3), std::sync::Arc::from(vec![0u8]))].into_iter().collect();
        let mut to_send: std::collections::VecDeque<(i32, i32)> = [(9, 0), (0, 5), (-2, 0), (2, 0), (3, 3), (1, 0)].into_iter().collect();
        // Flying east from (0, 0): what is made first, then the nearest, those ahead before those behind.
        let ready = reorder(&mut to_send, &made, (0, 0), (1, 0));
        assert_eq!(ready, 2);
        assert_eq!(Vec::from(to_send.clone()), [(3, 3), (9, 0), (1, 0), (2, 0), (-2, 0), (0, 5)]);
        // Standing still nothing is ahead: two as near come in the order they were in.
        let mut to_send: std::collections::VecDeque<(i32, i32)> = [(-2, 0), (2, 0), (1, 1)].into_iter().collect();
        assert_eq!(reorder(&mut to_send, &Made::new(), (0, 0), (0, 0)), 0);
        assert_eq!(Vec::from(to_send), [(1, 1), (-2, 0), (2, 0)]);
        assert!((4..=GENERATE_AHEAD).contains(&group_size()));
    }
    use crate::net::testing::Dribble;

    #[test]
    fn a_shield_takes_blows_from_in_front_only() {
        // Facing south (+z): a blow from the south pushes north and is blocked; one from behind is not.
        let faces = |yaw, push| turned_from(yaw, push) < 90.0;
        assert!(faces(0.0, (0.0, -1.0)));
        assert!(!faces(0.0, (0.0, 1.0)));
        // Facing east (yaw -90, +x): from the east yes, from the north (pushing south) no.
        assert!(faces(-90.0, (-1.0, 0.0)));
        assert!(!faces(-90.0, (0.0, 1.0)));
    }

    #[test]
    fn cactus_magma_berries_and_powder_snow_hurt_as_in_the_game() {
        let config = crate::config::Config { world_dir: std::path::PathBuf::new(), world_type: "flat".to_owned(), online_mode: false, spawn_monsters: false, spawn_animals: false, ..Default::default() };
        let shared = Shared::new(config, Default::default()).unwrap();
        let blocks = shared.world.blocks();
        let put = |p: (i32, i32, i32), name: &str| shared.edit_block(p, blocks.parse_state(name).unwrap()).unwrap();
        let slot = shared.players.reserve(uuid::Uuid::from_u128(1), "Feel", 99).unwrap();
        let _ = slot.announce();
        let go = |x: f64, y: f64, z: f64| slot.apply_move(&PlayerMove { position: Some((x, y, z)), rotation: None, on_ground: true });
        let round = |frozen: &mut i32, stood: &mut Option<(f64, f64, f64)>| {
            let mut harm = Harm::default();
            surroundings(&shared, &slot, &mut harm, frozen, stood, false);
            harm.worst.map(|b| (b.amount, b.cause))
        };
        let (mut frozen, mut stood) = (0, None);
        // Pressed against a cactus (its side is a sixteenth in from the block's).
        put((5, -60, 5), "cactus");
        go(4.7625, -60.0, 5.5);
        assert_eq!(round(&mut frozen, &mut stood), Some((1.0, "cactus")));
        go(4.5, -60.0, 5.5);
        assert_eq!(round(&mut frozen, &mut stood), None, "a hair away it does not prick");
        // Magma underfoot, unless sneaking.
        put((10, -61, 10), "magma_block");
        go(10.5, -60.0, 10.5);
        assert_eq!(round(&mut frozen, &mut stood), Some((1.0, "hot_floor")));
        slot.set_sneaking(true);
        assert_eq!(round(&mut frozen, &mut stood), None);
        slot.set_sneaking(false);
        // A grown berry bush scratches only while moving through it.
        put((20, -60, 20), "sweet_berry_bush[age=2]");
        go(20.3, -60.0, 20.5);
        round(&mut frozen, &mut stood);
        assert_eq!(round(&mut frozen, &mut stood), None, "standing still");
        go(20.6, -60.0, 20.5);
        assert_eq!(round(&mut frozen, &mut stood), Some((1.0, "sweet_berry_bush")));
        // Sand on their head: no air. Glass does not smother, and nothing does in creative.
        shared.players.set_game_mode_for_tests(slot.uuid(), 0);
        go(40.5, -60.0, 40.5);
        put((40, -59, 40), "glass");
        assert_eq!(round(&mut frozen, &mut stood), None);
        put((40, -59, 40), "sand");
        assert_eq!(round(&mut frozen, &mut stood), Some((1.0, "in_wall")));
        slot.set_sneaking(true);
        assert_eq!(round(&mut frozen, &mut stood), Some((1.0, "in_wall")), "crouching, their eyes are still in it");
        slot.set_sneaking(false);
        shared.players.set_game_mode_for_tests(slot.uuid(), 1);
        assert_eq!(round(&mut frozen, &mut stood), None);
        shared.players.set_game_mode_for_tests(slot.uuid(), 0);
        // Powder snow: seven seconds (28 rounds) to freeze, then a point every two seconds.
        for y in [-60, -59] {
            put((30, y, 30), "powder_snow");
        }
        go(30.5, -60.0, 30.5);
        let hurts: Vec<usize> = (0..60).filter(|_| round(&mut frozen, &mut stood).is_some()).collect();
        assert_eq!(hurts.first(), Some(&35), "{hurts:?}");
        assert_eq!(hurts.windows(2).map(|w| w[1] - w[0]).collect::<Vec<_>>(), vec![8; hurts.len() - 1]);
        std::mem::forget(slot);
    }

    fn secs(start: Instant, s: f64) -> Instant {
        start + Duration::from_secs_f64(s)
    }

    #[tokio::test]
    async fn a_batch_is_the_same_bytes_whether_copied_or_gathered() {
        use crate::world::WorldBlocks;
        let world = World::new(5, WorldBlocks::load());
        world.set_block((20, -60, 3), 1, |_| {}).unwrap(); // one edited chunk among pristine ones
        let chunks: Vec<(i32, i32)> = (0..3).flat_map(|x| (0..2).map(move |z| (x, z))).collect();

        // What the old code sent: start, every chunk copied into one buffer, finish.
        let mut expected = Vec::new();
        encode_typed(&mut expected, &ChunkBatchStart).unwrap();
        for &(x, z) in &chunks {
            world.encode_chunk(&mut expected, x, z);
        }
        encode_typed(&mut expected, &ChunkBatchFinished { batch_size: chunks.len() as i32 }).unwrap();

        for limit in [3, 4096, usize::MAX] {
            let mut w = Dribble { out: Vec::new(), limit, calls: 0 };
            send_batch(&mut w, &world, &chunks, &mut Made::new()).await.unwrap();
            assert_eq!(w.out, expected, "limit {limit}");
        }
        // And an empty batch is just the two markers.
        let mut w = Dribble { out: Vec::new(), limit: usize::MAX, calls: 0 };
        send_batch(&mut w, &world, &[], &mut Made::new()).await.unwrap();
        let mut markers = Vec::new();
        encode_typed(&mut markers, &ChunkBatchStart).unwrap();
        encode_typed(&mut markers, &ChunkBatchFinished { batch_size: 0 }).unwrap();
        assert_eq!(w.out, markers);
    }

    #[test]
    fn the_tenth_message_at_once_is_spam_and_a_second_makes_room_for_one() {
        let t0 = Instant::now();
        let mut limit = Throttle::new(10, t0);
        assert_eq!((0..10).position(|_| limit.too_many(t0)), Some(9));
        let mut limit = Throttle::new(10, t0);
        assert!((0..60).all(|i| !limit.too_many(secs(t0, f64::from(i)))), "one a second is never too many");
        let mut none = Throttle::new(0, t0);
        assert!((0..500).all(|_| !none.too_many(t0)));
        // A steady hundred packets a second are seen for what they are within some seconds.
        let mut rate = Rate { average: 0.0, count: 0, since: t0 };
        let seen: Vec<f32> = (1..=1500).filter_map(|i| rate.count(secs(t0, f64::from(i) / 100.0))).collect();
        assert!(seen.len() >= 14 && seen[0] < 30.0 && *seen.last().unwrap() > 95.0, "{seen:?}");
    }

    #[test]
    fn chat_is_cleaned() {
        assert_eq!(clean_chat("  hello \u{7}world\n"), "hello world");
        assert_eq!(clean_chat("\u{a7}cred"), "cred");
        assert_eq!(clean_chat("\u{7}\u{7}"), "");
    }

    #[test]
    fn a_player_sees_no_further_than_they_or_the_server_would() {
        let shared = crate::script::tests::flat(None);
        shared.live.set_view_distance(10);
        assert_eq!([None, Some(4), Some(32), Some(0), Some(200)].map(|w| sight_of(&shared, w)), [10, 4, 10, 2, 2]);
    }

    #[test]
    fn moving_one_chunk_changes_one_row() {
        use crate::sight::{chunks, has};
        let gone: Vec<_> = chunks((0, 0), 2).into_iter().filter(|c| !has((1, 0), 2, *c)).collect();
        assert_eq!(gone.len(), 7);
        assert!(gone.iter().all(|c| c.0 < 0));
        let mut out = Vec::new();
        encode_typed(&mut out, &ForgetLevelChunk { x: -2, z: 3 }).unwrap();
        assert_eq!(out[0], 9, "one byte of packet id and eight of chunk position");
        assert_eq!(out[1], ForgetLevelChunk::ID as u8);
        assert_eq!(&out[2..], &((-2i64 & 0xFFFF_FFFF) | (3i64 << 32)).to_be_bytes());
    }

    #[test]
    fn only_some_harm_tires_whoever_it_hurts() {
        for cause in ["fall", "drown", "on_fire", "wither", "magic", "starve", "out_of_world"] {
            assert_eq!(super::tires(cause), 0.0, "{cause}");
        }
        for cause in ["mob_attack", "arrow", "lava", "explosion", "cactus"] {
            assert_eq!(super::tires(cause), 0.1, "{cause}");
        }
    }

    /// Writes one sample of each packet Titan sends, as hex, for the game's own decoder to read
    /// (see docs/VERIFYING.md). Run with `--ignored`; the output goes to /tmp/mca/packets.txt.
    #[test]
    #[ignore = "writes /tmp/mca/packets.txt for an external check"]
    fn write_packet_samples_for_the_game() {
        use titan_protocol::packets::play::*;
        use titan_protocol::encode_typed;
        let uuid = uuid::Uuid::from_u128(7);
        // The game cannot read item stacks here (it needs its data pack loaded), so the
        // packets that carry them are checked with empty stacks: the framing is what differs.
        let stack = vec![0];
        let mut lines = Vec::new();
        let mut add = |name: &str, f: &dyn Fn(&mut Vec<u8>)| {
            let mut out = Vec::new();
            f(&mut out);
            lines.push(format!("{name} {}", out.iter().map(|b| format!("{b:02x}")).collect::<String>()));
        };
        add("UpdateRecipes", &|o| titan_protocol::encode_frame(o, 0x89, &crate::crafting::table().packet).unwrap());
        add("ShulkerItem", &|o| {
            let mut contents = vec![vec![0u8]; 27];
            contents[0] = crate::drops::stack_of(1, 64);
            contents[3] = crate::drops::stack_of(crate::drops::item_named("diamond").unwrap(), 5);
            let stack = crate::station::pack_box(crate::drops::item_named("shulker_box").unwrap(), &contents);
            encode_typed(o, &titan_protocol::packets::play::ContainerSetSlot { window: 0, state_id: 0, slot: 36, stack }).unwrap()
        });
        add("Explode", &|o| o.extend_from_slice(&crate::explosion::packet((1.5, 70.0, -2.5), 4.0, 12)));
        add("CreeperSwell", &|o| encode_typed(o, &SetEntityData { entity_id: 9, entries: vec![DataEntry::Int(16, 1)] }).unwrap());
        add("ArrowSpawn", &|o| encode_typed(o, &titan_protocol::packets::play::SpawnObject { entity_id: 12, uuid: uuid::Uuid::from_u128(3), kind: 6, x: 1.0, y: 65.5, z: -2.0, data: 0, velocity: (1.2, 0.3, -0.4), yaw: 90.0, pitch: 10.0 }).unwrap());
        for (name, color, place) in [("WaypointBlock", Some(0xFF8800), WaypointPlace::Block((-5, 70, 900))), ("WaypointChunk", None, WaypointPlace::Chunk(-3, 40)), ("WaypointAzimuth", None, WaypointPlace::Azimuth(1.5))] {
            add(name, &|o| encode_typed(o, &TrackedWaypoint { operation: WaypointOperation::Update, who: uuid, style: "minecraft:bowtie".into(), color, place: place.clone() }).unwrap());
        }
        add("WaypointGone", &|o| encode_typed(o, &TrackedWaypoint::gone(uuid)).unwrap());
        add("GlobalLevelEvent", &|o| encode_typed(o, &GlobalLevelEvent(LevelEvent { event: 1023, pos: (1, 70, -2), data: 0 })).unwrap());
        add("AdvancementChat", &|o| encode_typed(o, &SystemChatNbt { nbt: crate::advancements::announcement_sample(), overlay: false }).unwrap());
        {
            use titan_protocol::packets::play::{AddEntityMotion, DisguisedChat, SetActionBarNbt, SetBorderSize, SetBorderWarningDelay, SetBorderWarningDistance, SetCursorItem};
            let text = |s: &str| crate::nbt::write_network(&crate::nbt::Tag::String(s.to_owned()));
            add("AddMotion", &|o| encode_typed(o, &AddEntityMotion { entity_id: 5, push: (0.5, 1.25, -0.75) }).unwrap());
            add("Disguised", &|o| encode_typed(o, &DisguisedChat { message: text("hello"), chat_type: 1, name: text("Server") }).unwrap());
            add("ActionBar", &|o| encode_typed(o, &SetActionBarNbt(text("over the hotbar"))).unwrap());
            add("BorderSize", &|o| encode_typed(o, &SetBorderSize(250.5)).unwrap());
            add("BorderDelay", &|o| encode_typed(o, &SetBorderWarningDelay(15)).unwrap());
            add("BorderDistance", &|o| encode_typed(o, &SetBorderWarningDistance(5)).unwrap());
            add("CursorItem", &|o| encode_typed(o, &SetCursorItem(crate::drops::stack_of(1, 64))).unwrap());
            for (name, packet) in crate::overlays::samples() {
                add(name, &|o| o.extend_from_slice(&packet));
            }
        }
        add("BlockChangedAck", &|o| encode_typed(o, &BlockChangedAck { sequence: 9 }).unwrap());
        add("BlockUpdate", &|o| encode_typed(o, &BlockUpdate { pos: (1, 70, -2), state: 9 }).unwrap());
        add("ChunkBatchStart", &|o| encode_typed(o, &ChunkBatchStart).unwrap());
        add("ChunkBatchFinished", &|o| encode_typed(o, &ChunkBatchFinished { batch_size: 4 }).unwrap());
        add("GameEvent", &|o| encode_typed(o, &GameEvent { event: 3, value: 1.0 }).unwrap());
        add("KeepAlive", &|o| encode_typed(o, &KeepAlive { id: 12345 }).unwrap());
        add("MoveEntityPos", &|o| encode_typed(o, &MoveEntityPos { entity_id: 5, delta: [100, -20, 3], on_ground: true }).unwrap());
        add("MoveEntityPosRot", &|o| encode_typed(o, &MoveEntityPosRot { entity_id: 5, delta: [1, 2, 3], yaw: 45.0, pitch: 10.0, on_ground: false }).unwrap());
        add("MoveEntityRot", &|o| encode_typed(o, &MoveEntityRot { entity_id: 5, yaw: 45.0, pitch: 10.0, on_ground: true }).unwrap());
        add("PlayerAbilities", &|o| encode_typed(o, &PlayerAbilities { invulnerable: true, flying: false, may_fly: true, instant_build: true, flying_speed: 0.05, walking_speed: 0.1 }).unwrap());
        add("PlayerInfoRemove", &|o| encode_typed(o, &PlayerInfoRemove { players: vec![uuid] }).unwrap());
        add("PlayerInfoUpdate", &|o| encode_typed(o, &PlayerInfoUpdate { players: vec![PlayerListEntry { uuid, name: "Zed".into(), game_mode: 1, properties: std::sync::Arc::from([]) }] }).unwrap());
        add("RotateHead", &|o| encode_typed(o, &RotateHead { entity_id: 5, yaw: 90.0 }).unwrap());
        add("SectionBlocksUpdate", &|o| encode_typed(o, &SectionBlocksUpdate { section: (0, 4, -1), blocks: vec![(1, 2, 3, 9), (15, 0, 15, 100)] }).unwrap());
        add("SetCenterChunk", &|o| encode_typed(o, &SetCenterChunk { x: -3, z: 7 }).unwrap());
        add("ForgetLevelChunk", &|o| encode_typed(o, &ForgetLevelChunk { x: -3, z: 7 }).unwrap());
        add("SetDefaultSpawnPosition", &|o| encode_typed(o, &SetDefaultSpawnPosition { dimension: "minecraft:overworld".into(), x: 1, y: 70, z: 2, yaw: 0.0, pitch: 0.0 }).unwrap());
        add("PongResponse", &|o| encode_typed(o, &PongResponse { time: 123_456_789 }).unwrap());
        add("DebugSample", &|o| encode_typed(o, &DebugSample { sample: [3_000_000, 3_000_000, 0, 47_000_000] }).unwrap());
        add("SelectAdvancementsTab", &|o| encode_typed(o, &SelectAdvancementsTab { tab: Some("minecraft:story/root".into()) }).unwrap());
        add("NoAdvancementsTab", &|o| encode_typed(o, &SelectAdvancementsTab { tab: None }).unwrap());
        add("ServerData", &|o| encode_typed(o, &ServerData { motd: "§aA Titan §fserver".into(), icon: Some(crate::status::icon_png()) }).unwrap());
        add("ServerDataPlain", &|o| encode_typed(o, &ServerData { motd: "Plain".into(), icon: None }).unwrap());
        add("PostEffects", &|o| encode_typed(o, &PostEffects { effects: vec!["minecraft:creeper".into(), "t:blur".into()] }).unwrap());
        add("SetTime", &|o| encode_typed(o, &SetTime { game_time: 100, clock: 0, clock_ticks: 6000, partial: 0.0, others: vec![(1, 40, 0.5, 2.0)], rate: 1.0 }).unwrap());
        add("SwingAnimation", &|o| encode_typed(o, &SwingAnimation { entity_id: 5, off_hand: false }).unwrap());
        add("SyncPlayerPosition", &|o| encode_typed(o, &SyncPlayerPosition { keep_look: false, teleport_id: 3, x: 1.0, y: 70.0, z: 2.0, yaw: 90.0, pitch: 0.0 }).unwrap());
        add("PearlTeleport", &|o| encode_typed(o, &SyncPlayerPosition { keep_look: true, teleport_id: 4, x: 1.0, y: 70.0, z: 2.0, yaw: 0.0, pitch: 0.0 }).unwrap());
        add("OminousBanner", &|o| encode_typed(o, &titan_protocol::packets::play::SetEquipment { entity_id: 7, entries: vec![(5, crate::mobs::ominous_banner())] }).unwrap());
        add("RaidBar", &|o| encode_typed(o, &titan_protocol::packets::play::BossEvent { id: uuid::Uuid::from_u128(9), change: titan_protocol::packets::play::BossChange::Add { title: titan_protocol::packets::play::Title::Key("event.minecraft.raid".into()), progress: 0.5, color: 2, notches: 2, flags: 0 } }).unwrap());
        add("RaidTitle", &|o| encode_typed(o, &titan_protocol::packets::play::BossEvent { id: uuid::Uuid::from_u128(9), change: titan_protocol::packets::play::BossChange::Title(titan_protocol::packets::play::Title::Count("event.minecraft.raid", "event.minecraft.raid.raiders_remaining", 2)) }).unwrap());
        add("TitleText", &|o| encode_typed(o, &titan_protocol::packets::play::SetTitleText { text: "§6Welcome".into() }).unwrap());
        add("SubtitleText", &|o| encode_typed(o, &titan_protocol::packets::play::SetSubtitleText { text: "to the server".into() }).unwrap());
        add("TitleTimes", &|o| encode_typed(o, &titan_protocol::packets::play::SetTitlesAnimation { fade_in: 10, stay: 70, fade_out: 20 }).unwrap());
        add("BorderInit", &|o| encode_typed(o, &titan_protocol::packets::play::InitializeBorder { center: (10.0, -5.0), size: 100.0, target: 50.0, ticks: 200, most: 29_999_984, warning_blocks: 5, warning_time: 15 }).unwrap());
        add("BorderCenter", &|o| encode_typed(o, &titan_protocol::packets::play::SetBorderCenter { center: (1.0, 2.0) }).unwrap());
        add("BorderLerp", &|o| encode_typed(o, &titan_protocol::packets::play::SetBorderLerpSize { from: 100.0, target: 50.0, ticks: 200 }).unwrap());
        add("ClearTitles", &|o| encode_typed(o, &titan_protocol::packets::play::ClearTitles { reset: true }).unwrap());
        add("BossStyle", &|o| encode_typed(o, &titan_protocol::packets::play::BossEvent { id: uuid::Uuid::from_u128(9), change: titan_protocol::packets::play::BossChange::Style { color: 3, notches: 2 } }).unwrap());
        add("Objective", &|o| encode_typed(o, &titan_protocol::packets::play::SetObjective { name: "kills".into(), method: 0, display: "§cKills".into(), hearts: false, format: Some(titan_protocol::packets::play::NumberFormat::Blank) }).unwrap());
        add("Score", &|o| encode_typed(o, &titan_protocol::packets::play::SetScore { owner: "Amy".into(), objective: "kills".into(), score: 7, shown: Some("§aAmy the Bold".into()), format: Some(titan_protocol::packets::play::NumberFormat::Fixed("§6first".into())) }).unwrap());
        add("ScoreGone", &|o| encode_typed(o, &titan_protocol::packets::play::ResetScore { owner: "Amy".into(), objective: Some("kills".into()) }).unwrap());
        add("ShowObjective", &|o| encode_typed(o, &titan_protocol::packets::play::SetDisplayObjective { slot: 1, objective: "kills".into() }).unwrap());
        add("Team", &|o| encode_typed(o, &titan_protocol::packets::play::SetPlayerTeam { name: "red".into(), method: 0, settings: Some(titan_protocol::packets::play::TeamSettings { display: "Red".into(), prefix: "[R] ".into(), suffix: String::new(), nametag: 2, collision: 0, color: Some(12), options: 2 }), players: vec!["Amy".into(), "Bob".into()] }).unwrap());
        add("TeamJoin", &|o| encode_typed(o, &titan_protocol::packets::play::SetPlayerTeam { name: "red".into(), method: 3, settings: None, players: vec!["Cat".into()] }).unwrap());
        add("Cooldown", &|o| encode_typed(o, &titan_protocol::packets::play::Cooldown { group: "minecraft:ender_pearl".to_owned(), ticks: 20 }).unwrap());
        add("SystemChat", &|o| encode_typed(o, &SystemChat { text: "hello".into(), color: Some("yellow"), overlay: false }).unwrap());
        add("PlayDisconnect", &|o| encode_typed(o, &PlayDisconnect { reason: "§#ff8800§lBye\n§7see you §oagain".into() }).unwrap());
        add("SpawnPlayer", &|o| encode_typed(o, &SpawnPlayer { entity_id: 5, uuid, x: 1.0, y: 70.0, z: 2.0, yaw: 90.0, pitch: 0.0 }).unwrap());
        add("SetEntityData", &|o| encode_typed(o, &SetEntityData { entity_id: 5, entries: vec![DataEntry::Flags(2), DataEntry::Pose(5), DataEntry::MainHand(1), DataEntry::SkinParts(127)] }).unwrap());
        add("SpawnItem", &|o| encode_typed(o, &SpawnItem { entity_id: 5, uuid, x: 1.0, y: 70.0, z: 2.0, velocity: (0.1, 0.2, -0.1) }).unwrap());
        add("ItemEntityData", &|o| encode_typed(o, &ItemEntityData { entity_id: 5, stack: stack.clone() }).unwrap());
        add("TakeItemEntity", &|o| encode_typed(o, &TakeItemEntity { item: 5, collector: 9, count: 1 }).unwrap());
        add("SetPlayerInventory", &|o| encode_typed(o, &SetPlayerInventory { slot: 3, stack: stack.clone() }).unwrap());
        add("ContainerSetSlot", &|o| encode_typed(o, &ContainerSetSlot { window: 2, state_id: 1, slot: 4, stack: stack.clone() }).unwrap());
        add("ContainerSetData", &|o| encode_typed(o, &ContainerSetData { window: 2, property: 1, value: 100 }).unwrap());
        add("ContainerClose", &|o| encode_typed(o, &ContainerClose { window: 2 }).unwrap());
        add("ContainerSetContent", &|o| encode_typed(o, &ContainerSetContent { window: 2, state_id: 1, stacks: vec![stack.clone(), vec![0]], carried: vec![0] }).unwrap());
        add("OpenScreen", &|o| encode_typed(o, &OpenScreen { window: 2, menu: 15, title: crate::container::title("Furnace") }).unwrap());
        add("SetExperience", &|o| encode_typed(o, &SetExperience { progress: 0.5, level: 3, total: 40 }).unwrap());
        add("DamageEvent", &|o| encode_typed(o, &DamageEvent { entity_id: 5, kind: 10, attacker: Some(8) }).unwrap());
        add("SetEntityMotion", &|o| encode_typed(o, &SetEntityMotion { entity_id: 5, velocity: (0.4, 0.36, -0.2) }).unwrap());
        add("SetEntityMotionBig", &|o| encode_typed(o, &SetEntityMotion { entity_id: 5, velocity: (6.5, -0.5, 0.25) }).unwrap());
        add("LevelEvent", &|o| encode_typed(o, &LevelEvent { event: 2001, pos: (1, 70, -2), data: 9 }).unwrap());
        add("BlockEvent", &|o| encode_typed(o, &BlockEvent { pos: (1, 70, -2), action: 1, param: 1, block: 245 }).unwrap());
        add("Sound", &|o| encode_typed(o, &Sound { sound: 248, source: sound_source::BLOCKS, pos: (1.5, 70.5, -1.5), volume: 0.5, pitch: 1.0 }).unwrap());
        add("EntitySound", &|o| encode_typed(o, &EntitySound { sound: 893, source: sound_source::NEUTRAL, entity_id: 5, volume: 1.0, pitch: 1.0 }).unwrap());
        add("SetHeldSlot", &|o| encode_typed(o, &SetHeldSlot { slot: 4 }).unwrap());
        add("SetHealth", &|o| encode_typed(o, &SetHealth { health: 10.0, food: 15, saturation: 2.0 }).unwrap());
        add("PlayerDied", &|o| encode_typed(o, &PlayerDied { entity_id: 5, message: "Zed died".into() }).unwrap());
        add("Respawn", &|o| encode_typed(o, &Respawn { dimension_type: 0, dimension: "minecraft:overworld".into(), game_mode: 0, is_flat: false, sea_level: 63, last_death: Some(("minecraft:overworld".into(), (1, 60, -2))), keep: 0 }).unwrap());
        add("SpawnMob", &|o| encode_typed(o, &SpawnMob { entity_id: 5, uuid, kind: 103, x: 1.0, y: 70.0, z: 2.0, yaw: 90.0 }).unwrap());
        {
            use titan_protocol::packets::play::{AddTransientBlock, EndCombat, EnterCombat, HighlightTestPos, LookAt, LowDiskSpace, MoveVehicle, ProjectilePower, TurnPlayer};
            add("AddTransientBlock", &|o| encode_typed(o, &AddTransientBlock { pos: (3, 64, -7), state: 1 }).unwrap());
            add("MoveVehicle", &|o| encode_typed(o, &MoveVehicle { pos: (1.5, 64.0, -2.5), yaw: 90.0, pitch: 0.0 }).unwrap());
            add("EnterCombat", &|o| encode_typed(o, &EnterCombat).unwrap());
            add("EndCombat", &|o| encode_typed(o, &EndCombat { ticks: 120 }).unwrap());
            add("LookAt", &|o| encode_typed(o, &LookAt { eyes: true, at: (1.0, 65.0, 2.0), entity: None }).unwrap());
            add("LookAtEntity", &|o| encode_typed(o, &LookAt { eyes: false, at: (1.0, 65.0, 2.0), entity: Some((5, true)) }).unwrap());
            add("TurnPlayer", &|o| encode_typed(o, &TurnPlayer { yaw: 45.0, pitch: -10.0 }).unwrap());
            add("ProjectilePower", &|o| encode_typed(o, &ProjectilePower { entity_id: 5, power: 0.1 }).unwrap());
            add("LowDiskSpace", &|o| encode_typed(o, &LowDiskSpace).unwrap());
            add("HighlightTestPos", &|o| encode_typed(o, &HighlightTestPos { at: (3, 64, -7), within: (1, 2, 3) }).unwrap());
        }
        add("HurtAnimation", &|o| encode_typed(o, &HurtAnimation { entity_id: 5, yaw: 90.0 }).unwrap());
        add("EntityEvent", &|o| encode_typed(o, &EntityEvent { entity_id: 5, event: 3 }).unwrap());
        add("RemoveEntities", &|o| encode_typed(o, &RemoveEntities { entity_ids: vec![5, 6] }).unwrap());
        add("EntityPositionSync", &|o| encode_typed(o, &EntityPositionSync { entity_id: 5, x: 1.0, y: 70.0, z: 2.0, yaw: 90.0, pitch: 0.0, head_yaw: 90.0, on_ground: true }).unwrap());
        add("SetEquipment", &|o| encode_typed(o, &SetEquipment { entity_id: 5, entries: vec![(0, stack.clone()), (5, vec![0])] }).unwrap());
        add("OpenSignEditor", &|o| encode_typed(o, &OpenSignEditor { pos: (1, 70, 2), front: true }).unwrap());
        let sign = crate::blockentity::Sign { front: ["a".into(), "b".into(), "c".into(), "d".into()], ..Default::default() };
        add("BlockEntityData", &|o| encode_typed(o, &BlockEntityData { pos: (1, 70, 2), kind: 7, nbt: sign.nbt() }).unwrap());
        add("Particles", &|o| encode_typed(o, &LevelParticles { particle: 13, options: Vec::new(), pos: (1.0, 70.0, 2.0), spread: (0.1, 0.0, 0.1), speed: 0.2, count: 4, important: false }).unwrap());
        add("ParticlesDust", &|o| encode_typed(o, &LevelParticles { particle: crate::particles::id("dust").unwrap(), options: { let mut v = Vec::new(); titan_protocol::WriteExt::write_i32(&mut v, 0xff0000); titan_protocol::WriteExt::write_f32(&mut v, 1.5); v }, pos: (1.0, 70.0, 2.0), spread: (0.5, 0.5, 0.5), speed: 0.0, count: 40, important: true }).unwrap());
        add("ParticlesBlock", &|o| encode_typed(o, &LevelParticles { particle: crate::particles::id("block").unwrap(), options: vec![1], pos: (1.0, 70.0, 2.0), spread: (0.5, 0.5, 0.5), speed: 0.0, count: 10, important: false }).unwrap());
        add("Animate", &|o| encode_typed(o, &Animate { entity_id: 5, action: Animate::CRITICAL_HIT }).unwrap());
        add("SpawnerEntity", &|o| encode_typed(o, &BlockEntityData { pos: (1, 70, 2), kind: crate::blockentity::SPAWNER_TYPE, nbt: crate::blockentity::spawner_nbt("zombie") }).unwrap());
        add("Sleeping", &|o| encode_typed(o, &SetEntityData { entity_id: 5, entries: vec![DataEntry::Pose(2), DataEntry::SleepingAt(Some((1, 64, -3)))] }).unwrap());
        add("Awake", &|o| encode_typed(o, &SetEntityData { entity_id: 5, entries: vec![DataEntry::Pose(0), DataEntry::SleepingAt(None)] }).unwrap());
        add("Variety", &|o| encode_typed(o, &SetEntityData { entity_id: 9, entries: vec![DataEntry::Listed(20, 21, 9), DataEntry::Listed(23, 25, 4), DataEntry::Listed(18, 27, 2), DataEntry::Listed(18, 23, 0), DataEntry::Listed(19, 28, 1), DataEntry::Listed(18, 30, 2), DataEntry::Byte(18, 14 | 0x10)] }).unwrap());
        add("ChangeDifficulty", &|o| encode_typed(o, &ChangeDifficulty { difficulty: 3, locked: false }).unwrap());
        add("Effect", &|o| o.extend_from_slice(&crate::effects::show(5, &crate::effects::Effect { id: 1, amplifier: 2, ticks: 600, how: 0 })));
        add("EffectGone", &|o| o.extend_from_slice(&crate::effects::hide(5, 1)));
        add("Attributes", &|o| {
            let mut a = crate::effects::Active::default();
            let mut out = crate::effects::Outcome::default();
            a.add(crate::effects::Effect { id: 0, amplifier: 1, ticks: 600, how: 0 }, &mut out);
            a.add(crate::effects::Effect { id: 21, amplifier: 0, ticks: 600, how: 0 }, &mut out);
            o.extend(crate::effects::attribute_packet(5, &[(26, 0.1, a.laid().into_iter().map(|l| l.1).collect())]));
        });
        add("PotionSlot", &|o| encode_typed(o, &ContainerSetSlot { window: 0, state_id: 0, slot: 36, stack: crate::effects::potion_stack("splash_potion", "strong_healing", 1).unwrap() }).unwrap());
        add("Passengers", &|o| encode_typed(o, &SetPassengers { vehicle: 9, passengers: vec![5] }).unwrap());
        add("MapData", &|o| encode_typed(o, &MapItemData { map_id: 3, scale: 0, locked: false, markers: Some(vec![(0, -5, 12, 7)]), patch: Some((2, 2, 10, 20, vec![5, 6, 7, 8])) }).unwrap());
        add("MapData", &|o| encode_typed(o, &MapItemData { map_id: 3, scale: 0, locked: false, markers: None, patch: None }).unwrap());
        add("Advancements", &|o| o.extend_from_slice(&crate::advancements::Advancements::default().join_packet(uuid::Uuid::from_u128(1))));
        add("AdvancementProgress", &|o| {
            let a = crate::advancements::Advancements::default();
            let who = uuid::Uuid::from_u128(1);
            let inventory = ["crafting_table"];
            let e = crate::advancements::Event { inventory: &inventory, ..Default::default() };
            o.extend_from_slice(&a.trigger(who, "inventory_changed", &e).expect("crafting table earns something"));
        });
        add("Sleeping", &|o| encode_typed(o, &SetEntityData { entity_id: 5, entries: vec![DataEntry::OptionalBlock(16, Some(9)), DataEntry::OptionalBlock(16, None), DataEntry::Byte(18, 5), DataEntry::Int(18, 2)] }).unwrap());
        std::fs::create_dir_all("/tmp/mca").unwrap();
        std::fs::write("/tmp/mca/packets.txt", lines.join("\n")).unwrap();
    }
}
#[cfg(test)]
mod spyglass_aim {
    use super::ray_hits_box;

    #[test]
    fn a_ray_meets_a_box_only_when_it_points_into_it() {
        let eye = (0.0, 0.0, 0.0);
        assert!(ray_hits_box(eye, (1.0, 0.0, 0.0), (5.0, -1.0, -1.0), (6.0, 1.0, 1.0)));
        assert!(!ray_hits_box(eye, (0.0, 1.0, 0.0), (5.0, -1.0, -1.0), (6.0, 1.0, 1.0)));
        assert!(!ray_hits_box(eye, (-1.0, 0.0, 0.0), (5.0, -1.0, -1.0), (6.0, 1.0, 1.0)), "behind");
    }
}

#[cfg(test)]
mod death_messages {
    use super::{death_message, death_message_after};
    use titan_protocol::text::TextPart;

    #[test]
    fn each_death_has_the_games_own_message() {
        let config = crate::config::Config { world_dir: std::path::PathBuf::new(), world_type: "flat".to_owned(), online_mode: false, ..Default::default() };
        let shared = crate::state::Shared::new(config, Default::default()).unwrap();
        let steve = TextPart::Plain("Steve".into());
        assert_eq!(death_message(&shared, "Steve", "drown", None), ("death.attack.drown".into(), vec![steve.clone()]));
        assert_eq!(death_message(&shared, "Steve", "fall", None), ("death.fell.accident.generic".into(), vec![steve.clone()]));
        assert_eq!(death_message(&shared, "Steve", "on_fire", None).0, "death.attack.onFire");
        assert_eq!(death_message(&shared, "Steve", "sonic_boom", None).0, "death.attack.generic", "no warden to name");
        shared.mobs.summon(&shared, "zombie", (0.5, -60.0, 0.5));
        let zombie = shared.mobs.state_ids_for_tests()[0];
        assert_eq!(death_message(&shared, "Steve", "mob_attack", Some(zombie)), ("death.attack.mob".into(), vec![steve.clone(), TextPart::Key("entity.minecraft.zombie".into())]));
        // With a zombie on their heels: drowned trying to escape it, was doomed to fall by it.
        let it = TextPart::Key("entity.minecraft.zombie".into());
        assert_eq!(death_message_after(&shared, "Steve", "drown", None, Some(zombie), None), ("death.attack.drown.player".into(), vec![steve.clone(), it.clone()]));
        assert_eq!(death_message_after(&shared, "Steve", "fall", None, Some(zombie), Some("ladder")), ("death.fell.assist".into(), vec![steve.clone(), it.clone()]));
        // Off a ladder, or vines; and killed outright, the one who did it is named once.
        assert_eq!(death_message_after(&shared, "Steve", "fall", None, None, Some("ladder")), ("death.fell.accident.ladder".into(), vec![steve.clone()]));
        assert_eq!(death_message_after(&shared, "Steve", "fall", None, None, Some("vines")).0, "death.fell.accident.vines");
        assert_eq!(death_message_after(&shared, "Steve", "fall", None, None, None).0, "death.fell.accident.generic");
        assert_eq!(death_message_after(&shared, "Steve", "mob_attack", Some(zombie), Some(zombie), None), ("death.attack.mob".into(), vec![steve.clone(), it]));
        // Someone long gone is not named.
        assert_eq!(death_message_after(&shared, "Steve", "lava", None, Some(-5), None), ("death.attack.lava".into(), vec![steve]));
    }
}

#[cfg(test)]
mod play_messages {
    use super::*;
    use titan_protocol::{Encode, encode_frame};

    #[test]
    fn remaining_play_structs_have_known_ids_and_encodings() {
        use titan_protocol::packets::play as p;
        use titan_protocol::{Decode, Packet, Reader};

        assert_eq!(p::MoveMinecart::ID, 0x39);
        assert_eq!(p::MerchantOffers::ID, 0x36);
        assert_eq!(p::OpenMountScreen::ID, 0x2B);
        assert_eq!(p::SetTitleNbt::ID, p::SetTitleText::ID);
        assert_eq!(p::SetSubtitleNbt::ID, p::SetSubtitleText::ID);
        assert_eq!(p::SetEntityLink::ID, 0x67);
        assert_eq!(p::TickingState::ID, 0x83);
        assert_eq!(p::TickingStep::ID, 0x84);
        assert_eq!(p::ChunkBiomes::ID, 0x0E);
        assert_eq!(p::TestInstanceBlockStatus::ID, 0x82);
        assert_eq!(p::SetCommandBlock::ID, serverbound::SET_COMMAND_BLOCK);
        assert_eq!(p::SetBeacon::ID, serverbound::SET_BEACON);
        assert_eq!(p::SetCommandMinecart::ID, serverbound::SET_COMMAND_MINECART);
        assert_eq!(p::SetStructureBlock::ID, serverbound::SET_STRUCTURE_BLOCK);
        assert_eq!(p::SetJigsawBlock::ID, serverbound::SET_JIGSAW_BLOCK);
        assert_eq!(p::JigsawGenerate::ID, serverbound::JIGSAW_GENERATE);
        assert_eq!(p::SetTestBlock::ID, serverbound::SET_TEST_BLOCK);
        assert_eq!(p::TestInstanceBlockAction::ID, serverbound::TEST_INSTANCE_BLOCK_ACTION);

        let mut body = Vec::new();
        p::OpenMountScreen { window: 2, columns: 3, entity: 7 }.encode(&mut body);
        assert_eq!(body, [2, 3, 7, 0, 0, 0]);

        body.clear();
        p::TickingState { rate: 20.0, frozen: true }.encode(&mut body);
        assert_eq!(body, [0x41, 0xA0, 0, 0, 1]);

        body.clear();
        p::TickingStep { steps: 5 }.encode(&mut body);
        assert_eq!(body, [5]);

        body.clear();
        p::SetEntityLink { entity: 4, holder: Some(9) }.encode(&mut body);
        assert_eq!(body, [4, 0, 0, 0, 9, 0, 0, 0]);

        body.clear();
        p::ChunkBiomes { chunk: (1, 2), sections: vec![] }.encode(&mut body);
        assert_eq!(body, [1, 0, 0, 0, 1, 0, 0, 0, 2, 0]);

        body.clear();
        p::SetTitleNbt(vec![1, 2, 3]).encode(&mut body);
        assert_eq!(body, [1, 2, 3]);
        body.clear();
        p::SetSubtitleNbt(vec![4, 5]).encode(&mut body);
        assert_eq!(body, [4, 5]);

        body.clear();
        p::TestInstanceBlockStatus { status: vec![9], size: Some((1, 2, 3)) }.encode(&mut body);
        assert_eq!(body, [9, 1, 1, 2, 3]);

        body.clear();
        let step = p::CartStep { pos: (0.0, 0.0, 0.0), velocity: (0.0, 0.0, 0.0), yaw: 0.0, pitch: 0.0, weight: 1.0 };
        p::MoveMinecart { entity_id: 3, steps: vec![step] }.encode(&mut body);
        assert_eq!(&body[..2], &[3, 1]);

        body.clear();
        let offers: Vec<p::MerchantOffer> = Vec::new();
        p::MerchantOffers { window: 2, offers, level: 3, xp: 4, show_progress: true, can_restock: false }.encode(&mut body);
        assert_eq!(body, [2, 0, 3, 4, 1, 0]);

        let mut r = Reader::new(&[7, 0, 0, 0, 1, 2, 3, 42]);
        let seen = p::SeenUpdate::decode(&mut r).unwrap();
        assert_eq!((seen.offset, seen.shown, seen.checksum), (7, 0x030201, 42));
        r.finish().unwrap();
        let hashed = p::Hashed { item: 1, count: 2, components: 0 };
        assert_eq!((hashed.item, hashed.count, hashed.components), (1, 2, 0));
    }

    #[test]
    fn cookie_store_request_and_pack_pop_use_the_play_protocol() {
        let mut body = Vec::new();
        titan_protocol::packets::configuration::StoreCookie { key: "titan:server".into(), data: titan_protocol::GAME_VERSION.as_bytes().to_vec() }.encode(&mut body);
        let mut frame = Vec::new();
        encode_frame(&mut frame, play_id::STORE_COOKIE, &body).unwrap();
        let mut expected = vec![(1 + body.len() as u8), play_id::STORE_COOKIE as u8, 12];
        expected.extend_from_slice(b"titan:server");
        expected.push(titan_protocol::GAME_VERSION.len() as u8);
        expected.extend_from_slice(titan_protocol::GAME_VERSION.as_bytes());
        assert_eq!(frame, expected);
        assert_eq!(frame[0] as usize, frame.len() - 1, "frame length is the id plus the body");

        body.clear();
        titan_protocol::packets::configuration::CookieRequest { key: "titan:server".into() }.encode(&mut body);
        let mut frame = Vec::new();
        encode_frame(&mut frame, play_id::COOKIE_REQUEST, &body).unwrap();
        assert_eq!(frame, [14, 0x16, 12, b't', b'i', b't', b'a', b'n', b':', b's', b'e', b'r', b'v', b'e', b'r']);

        let mut frame = Vec::new();
        encode_frame(&mut frame, play_id::RESOURCE_PACK_POP, &resource_pack_pop(None)).unwrap();
        assert_eq!(frame, [2, 0x52, 0]);
        let mut frame = Vec::new();
        encode_frame(&mut frame, play_id::RESOURCE_PACK_POP, &resource_pack_pop(Some(7))).unwrap();
        assert_eq!(&frame[..3], &[18, 0x52, 1]);
        assert_eq!(&frame[3..], &[0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 7]);
    }

    #[test]
    fn play_server_links_and_pack_push_use_the_play_protocol() {
        use titan_protocol::packets::configuration::{ResourcePackPush, ServerLinks};
        use titan_protocol::Reader;
        fn split(frame: &[u8]) -> (i32, &[u8]) {
            let mut r = Reader::new(frame);
            let len = r.read_varint().unwrap() as usize;
            let packet = r.read_bytes(len).unwrap();
            r.finish().unwrap();
            let mut p = Reader::new(packet);
            let id = p.read_varint().unwrap();
            (id, &packet[packet.len() - p.remaining()..])
        }
        let links = ServerLinks { known: vec![(titan_protocol::packets::configuration::link_kind::REPORT_BUG, "https://example.com/bugs".into())] };
        let mut frame = Vec::new();
        encode_frame(&mut frame, play_id::SERVER_LINKS, &server_links(&links)).unwrap();
        let (id, body) = split(&frame);
        assert_eq!(id, play_id::SERVER_LINKS);
        let mut r = Reader::new(body);
        assert_eq!(r.read_varint().unwrap(), 1);
        assert!(r.read_bool().unwrap(), "a known link kind");
        assert_eq!(r.read_varint().unwrap(), 0);
        assert_eq!(r.read_string(32767).unwrap(), "https://example.com/bugs");
        r.finish().unwrap();

        let pack = ResourcePackPush { id: 7, url: "https://example.com/p.zip".into(), hash: "a".repeat(40), required: true, prompt: None };
        let mut body = Vec::new();
        pack.encode(&mut body);
        let mut frame = Vec::new();
        encode_frame(&mut frame, play_id::RESOURCE_PACK_PUSH, &body).unwrap();
        let (id, body) = split(&frame);
        assert_eq!(id, play_id::RESOURCE_PACK_PUSH);
        let mut r = Reader::new(body);
        assert_eq!(r.read_uuid().unwrap(), uuid::Uuid::from_u128(7));
        assert_eq!(r.read_string(32767).unwrap(), pack.url);
        assert_eq!(r.read_string(32767).unwrap(), pack.hash);
        assert!(r.read_bool().unwrap(), "required");
        assert!(!r.read_bool().unwrap(), "no prompt");
        r.finish().unwrap();
    }

    #[test]
    fn op_plugin_payloads_use_the_play_protocol() {
        use titan_protocol::packets::configuration::{CookieRequest, StoreCookie};
        use titan_protocol::{Decode, Reader};

        let mut body = Vec::new();
        StoreCookie { key: "titan:op".into(), data: b"ok".to_vec() }.encode(&mut body);
        let mut frame = Vec::new();
        encode_frame(&mut frame, play_id::STORE_COOKIE, &body).unwrap();
        let mut r = Reader::new(&frame);
        let len = r.read_varint().unwrap() as usize;
        let packet = r.read_bytes(len).unwrap();
        r.finish().unwrap();
        let mut p = Reader::new(packet);
        assert_eq!(p.read_varint().unwrap(), play_id::STORE_COOKIE);
        let cookie = StoreCookie::decode(&mut p).unwrap();
        assert_eq!(cookie.key, "titan:op");
        assert_eq!(cookie.data, b"ok");
        p.finish().unwrap();

        let mut body = Vec::new();
        CookieRequest { key: "titan:op".into() }.encode(&mut body);
        let mut frame = Vec::new();
        encode_frame(&mut frame, play_id::COOKIE_REQUEST, &body).unwrap();
        assert_eq!(frame, [10, 0x16, 8, b't', b'i', b't', b'a', b'n', b':', b'o', b'p']);
    }

    #[test]
    fn op_play_structs_encode_and_frame_round_trip() {
        use titan_protocol::packets::play as p;
        use titan_protocol::{Packet, Reader};

        fn frame_of<T: Encode + Packet>(value: &T) -> (i32, Vec<u8>) {
            let mut body = Vec::new();
            value.encode(&mut body);
            let mut frame = Vec::new();
            encode_frame(&mut frame, T::ID, &body).unwrap();
            assert_eq!(frame[0] as usize, frame.len() - 1, "frame length is the id plus the body");
            let mut r = Reader::new(&frame);
            let len = r.read_varint().unwrap() as usize;
            let packet = r.read_bytes(len).unwrap();
            r.finish().unwrap();
            let mut p = Reader::new(packet);
            let id = p.read_varint().unwrap();
            let rest = p.remaining();
            (id, packet[packet.len() - rest..].to_vec())
        }

        let (id, body) = frame_of(&p::NudgePlayer { teleport_id: 7, up: 1.5 });
        assert_eq!(id, p::SyncPlayerPosition::ID);
        assert_eq!(body.len(), 61);
        assert_eq!(&body[..4], &[7, 0, 0, 0]);
        assert_eq!(&body[9..17], &[0x3F, 0xF8, 0, 0, 0, 0, 0, 0]);
        assert_eq!(&body[57..], &[0, 0, 1, 0xFF]);

        let (id, body) = frame_of(&p::OpenBook { off_hand: false });
        assert_eq!(id, 0x3C);
        assert_eq!(body, [0]);
        let (_, body) = frame_of(&p::OpenBook { off_hand: true });
        assert_eq!(body, [1]);

        let uuid = uuid::Uuid::from_u128(7);
        let (id, body) = frame_of(&p::PlayerListName { player: uuid, name: Some("A".into()) });
        assert_eq!(id, p::PlayerInfoUpdate::ID);
        let mut expected = vec![1 << 5, 1];
        expected.extend_from_slice(uuid.as_bytes());
        expected.extend_from_slice(&[1, 8, 0, 1, b'A']);
        assert_eq!(body, expected);
        let (_, body) = frame_of(&p::PlayerListName { player: uuid, name: None });
        assert_eq!(body.last(), Some(&0));

        let (id, body) = frame_of(&p::StopSound { source: None, name: None });
        assert_eq!(id, 0x7A);
        assert_eq!(body, [0]);
        let (_, body) = frame_of(&p::StopSound { source: Some(0), name: Some("minecraft:click".into()) });
        let mut expected = vec![3, 0, 15];
        expected.extend_from_slice(b"minecraft:click");
        assert_eq!(body, expected);

        let (id, body) = frame_of(&p::NamedSound { name: "bell".into(), source: 0, pos: (1.0, 2.0, 3.0), volume: 1.0, pitch: 1.0 });
        assert_eq!(id, p::Sound::ID);
        assert_eq!(body.len(), 36);
        assert_eq!(&body[..6], &[0, 4, b'b', b'e', b'l', b'l']);
        assert_eq!(body[6], 0, "no fixed range");

        let (id, body) = frame_of(&p::SetCamera { entity_id: 42 });
        assert_eq!(id, 0x60);
        assert_eq!(body, [42]);

        let (id, body) = frame_of(&p::BlockDestruction { entity_id: 9, pos: (1, 2, 3), stage: 4 });
        assert_eq!(id, 0x06);
        assert_eq!(body.len(), 10);
        assert_eq!(body[0], 9);
        assert_eq!(body[9], 4);

        let (id, body) = frame_of(&p::PlayerLatency { players: vec![(uuid, 42)] });
        assert_eq!(id, p::PlayerInfoUpdate::ID);
        let mut expected = vec![0b1_0000, 1];
        expected.extend_from_slice(uuid.as_bytes());
        expected.push(42);
        assert_eq!(body, expected);

        let (id, body) = frame_of(&p::ShowDialog { known: Some(3), written: Vec::new() });
        assert_eq!(id, 0x90);
        assert_eq!(body, [4]);
        let (_, body) = frame_of(&p::ShowDialog { known: None, written: vec![9, 0] });
        assert_eq!(body, [0, 9, 0]);

        let (id, body) = frame_of(&p::ClearDialog);
        assert_eq!(id, 0x8F);
        assert!(body.is_empty());
    }

    #[test]
    fn report_details_and_serverbound_answers_decode_as_in_the_game() {
        use titan_protocol::packets::configuration::{CookieResponse, ResourcePackResponse};
        use titan_protocol::Decode;
        let body = crate::connection::report_details(&[("Server", "Titan")]);
        assert_eq!(body, [1, 6, b'S', b'e', b'r', b'v', b'e', b'r', 5, b'T', b'i', b't', b'a', b'n']);
        let mut frame = Vec::new();
        encode_frame(&mut frame, 0x10, &body).unwrap();
        assert_eq!(frame[0] as usize, frame.len() - 1);
        assert_eq!(frame[1], 0x10, "configuration custom report details");

        let mut answer = vec![12];
        answer.extend_from_slice(b"titan:server");
        answer.extend_from_slice(&[1, 3, b'a', b'b', b'c']);
        let cookie = CookieResponse::decode(&mut titan_protocol::Reader::new(&answer)).unwrap();
        assert_eq!(cookie.key, "titan:server");
        assert_eq!(cookie.data, Some(b"abc".to_vec()));

        let mut answer = vec![0; 16];
        answer.extend_from_slice(&[3]);
        let pack = ResourcePackResponse::decode(&mut titan_protocol::Reader::new(&answer)).unwrap();
        assert_eq!(pack.action, 3);
        assert!(pack.under_way());

        assert_eq!(custom_click_action(&[4, b'b', b'o', b'o', b'm', 2, 9, 0]).unwrap(), ("boom".to_owned(), &[9, 0][..]));
        assert!(custom_click_action(&[1, b'x', 0x81, 0x80, 0x04]).is_err(), "an overlarge payload is refused");
    }

    #[test]
    fn join_details_bundle_has_cookies_and_report_details() {
        use titan_protocol::packets::configuration::{CookieRequest, StoreCookie};
        use titan_protocol::packets::play::BundleDelimiter;
        use titan_protocol::{Decode, Packet, Reader};
        let split = |wire: &[u8]| {
            let mut r = Reader::new(wire);
            let mut frames = Vec::new();
            while r.remaining() > 0 {
                let len = r.read_varint().unwrap() as usize;
                let mut body = Reader::new(r.read_bytes(len).unwrap());
                let id = body.read_varint().unwrap();
                frames.push((id, body.read_bytes(body.remaining()).unwrap().to_vec()));
            }
            frames
        };

        let frames = split(&join_details_frame(true));
        assert_eq!(frames.len(), 5, "open, store, request, report, close");
        assert_eq!(frames[0].0, BundleDelimiter::ID);
        assert_eq!(frames[1].0, play_id::STORE_COOKIE);
        let cookie = StoreCookie::decode(&mut Reader::new(&frames[1].1)).unwrap();
        assert_eq!(cookie.key, "titan:server");
        assert_eq!(cookie.data, titan_protocol::GAME_VERSION.as_bytes());
        assert_eq!(frames[2].0, play_id::COOKIE_REQUEST);
        let asked = CookieRequest::decode(&mut Reader::new(&frames[2].1)).unwrap();
        assert_eq!(asked.key, "titan:server");
        assert_eq!(frames[3].0, play_id::CUSTOM_REPORT_DETAILS);
        assert_eq!(frames[3].1, crate::connection::report_details(&[("Server", "Titan"), ("Version", titan_protocol::GAME_VERSION)]));
        assert_eq!(frames[4].0, BundleDelimiter::ID);

        let plain = split(&join_details_frame(false));
        assert_eq!(plain.iter().map(|(id, _)| *id).collect::<Vec<_>>(), [play_id::STORE_COOKIE, play_id::COOKIE_REQUEST], "older games only get the cookies");
    }
}
