//! Per-connection protocol handling.

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::time::timeout;
use tracing::{debug, trace};
use titan_protocol::packets::configuration::{
    ClientInformation, CookieResponse, FeatureFlags, FinishConfiguration, FinishConfigurationAck,
    IGNORABLE_SERVERBOUND, KnownPack, KnownPacksRequest, KnownPacksResponse, PluginMessage, StoreCookie,
};
use titan_protocol::packets::handshake::{Handshake, Intent};
use titan_protocol::packets::login::{LoginAcknowledged, LoginDisconnect, LoginStart, LoginSuccess, OPTION_COMPRESSION, SetCompression};
use titan_protocol::packets::status::{PingRequest, PongResponse, StatusRequest, StatusResponse};
use titan_protocol::{
    FrameReader, FrameWriter, GAME_VERSION, PROTOCOL_VERSION, Packet, ProtocolError, RawPacket, encode_typed,
    write_typed,
};
use uuid::Uuid;

use crate::login::{is_valid_name, offline_uuid};
use crate::net::write_all_vectored;
use crate::play::serve_play;
use crate::players::{JoinError, PlayerSlot};
use crate::state::Shared;
use crate::status::status_json;

/// How long a client may sit idle between packets before being dropped.
const IDLE_TIMEOUT: Duration = Duration::from_secs(30);
#[derive(Debug, thiserror::Error)]
pub enum ConnectionError {
    #[error(transparent)]
    Protocol(#[from] ProtocolError),
    #[error("timed out waiting for the client")]
    TimedOut,
    #[error("unexpected packet id {0:#04x}")]
    UnexpectedPacket(i32),
}

/// A profile already checked by the version translator, for a connection it opened itself.
pub type Trusted = Arc<std::sync::Mutex<Handover>>;

/// What the translator hands the server about a player it has let through: who they are
/// (if it checked), and which version their game is.
pub struct Handover {
    pub profile: Option<crate::login::Verified>,
    pub game_protocol: i32,
}

pub async fn handle(mut stream: TcpStream, peer: SocketAddr, shared: Arc<Shared>) {
    // Packets are small and latency-sensitive; do not wait for Nagle.
    let _ = stream.set_nodelay(true);
    // A game older than 1.7 asks the server list in the protocol that came before the handshake.
    // It is answered as the game's own server answers it (it cannot then join).
    if (shared.config.old_server_list && shared.live.server_list()) && crate::status::serve_legacy_ping(&mut stream, &shared.live, shared.players.max(), shared.players.online()).await {
        trace!(%peer, "legacy server-list ping answered");
        return;
    }
    // A client on another version goes through the translator, if that is allowed.
    if shared.config.multiversion {
        if let Some(protocol) = crate::multiversion::peek_protocol(&stream).await {
            if protocol != PROTOCOL_VERSION {
                return crate::multiversion::serve(stream, peer, shared).await;
            }
        }
    }
    let (read, write) = stream.into_split();
    handle_stream(read, write, peer, shared, None).await;
}

/// Serves one connection over any pair of streams. `trusted` is set for the
/// inner side of a translated connection, whose player is already verified.
pub async fn handle_stream<R, W>(read: R, write: W, peer: SocketAddr, shared: Arc<Shared>, trusted: Option<Trusted>)
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
{
    // (Boxed: it is only there for some, and the others need not carry its size.)
    if crate::wire::wanted() {
        return Box::pin(crate::wire::serve(read, write, peer, shared, trusted)).await;
    }
    handle_frames(FrameReader::new(read), FrameWriter::new(write), peer, shared, trusted).await;
}

/// Serves one connection over what frames its packets.
pub(crate) async fn handle_frames<R, W>(mut read: FrameReader<R>, mut write: FrameWriter<W>, peer: SocketAddr, shared: Arc<Shared>, trusted: Option<Trusted>)
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
{
    match serve(&mut read, &mut write, &shared, peer, trusted).await {
        Ok(()) => trace!(%peer, "connection closed"),
        Err(ConnectionError::Protocol(err)) if err.is_disconnect() => {
            trace!(%peer, "client disconnected");
        }
        Err(err) => {
            #[cfg(test)]
            eprintln!("connection ended with error: {err}");
            debug!(%peer, %err, "connection ended with error");
        }
    }
}

async fn recv<R: AsyncRead + Unpin>(r: &mut FrameReader<R>) -> Result<RawPacket, ConnectionError> {
    match timeout(IDLE_TIMEOUT, r.next_packet()).await {
        Ok(packet) => Ok(packet?),
        Err(_) => Err(ConnectionError::TimedOut),
    }
}

/// Whether a handshake host carries one of the allowed connection ids:
/// `<id>@<host>`, or a `?_id=<id>` property in the query part.
fn connection_id_allowed(allowed: &[String], host: &str) -> bool {
    let id = match host.split_once('@') {
        Some((id, _)) => Some(id),
        None => host.split_once('?').and_then(|(_, query)| {
            query.split('&').find_map(|pair| pair.split_once('=').filter(|(k, _)| *k == "_id").map(|(_, v)| v))
        }),
    };
    id.is_some_and(|id| allowed.iter().any(|a| a == id))
}

/// Checks both the name a client claimed in `LoginStart` and the name it was
/// finally verified as (which a proxy or the session server can supply itself).
fn settled_refusal(claimed: &str, settled: &str, refused: impl Fn(&str) -> Option<String>) -> Option<String> {
    refused(claimed).or_else(|| refused(settled))
}

async fn serve<R, W>(r: &mut FrameReader<R>, w: &mut FrameWriter<W>, shared: &Arc<Shared>, peer: SocketAddr, trusted: Option<Trusted>) -> Result<(), ConnectionError>
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
{
    let first = recv(r).await?;
    if first.id != Handshake::ID {
        return Err(ConnectionError::UnexpectedPacket(first.id));
    }
    let handshake: Handshake = first.decode()?;
    trace!(?handshake, "handshake");

    // When connection ids are set, only those in the handshake's host may
    // join or even see the server list (the game's allowed-connection-ids).
    // A status ask is refused by silence, as in the game.
    if !shared.config.allowed_connection_ids.is_empty()
        && !connection_id_allowed(&shared.config.allowed_connection_ids, &handshake.server_address)
    {
        if matches!(handshake.intent, Intent::Status) {
            return Ok(());
        }
        write_typed(w, &LoginDisconnect::plain(&crate::lang::tr("connection_id_not_allowed"))).await?;
        return finish(r, w).await;
    }

    match handshake.intent {
        // (Not answered at all: the server shows as offline.)
        Intent::Status if !shared.live.server_list() => Ok(()),
        Intent::Transfer if !shared.live.accept_transfers() => {
            write_typed(w, &LoginDisconnect::plain("Server does not accept transfers")).await?;
            finish(r, w).await
        }
        Intent::Status => serve_status(r, w, shared, peer).await,
        Intent::Login | Intent::Transfer => serve_login(r, w, &handshake, shared, peer, trusted).await,
    }
}

async fn serve_status<R, W>(r: &mut FrameReader<R>, w: &mut W, shared: &Shared, peer: SocketAddr) -> Result<(), ConnectionError>
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
{
    let mut answered_status = false;
    loop {
        let packet = recv(r).await?;
        match packet.id {
            StatusRequest::ID if !answered_status => {
                packet.decode::<StatusRequest>()?;
                answered_status = true;
                let json = status_json(&shared.config, &shared.live, shared.players.max(), shared.players.online(), &shared.players.sample(12));
                let Some(json) = crate::java::heard::asked_after(json, peer) else { return Ok(()) };
                write_typed(w, &StatusResponse { json }).await?;
            }
            PingRequest::ID => {
                let ping: PingRequest = packet.decode()?;
                write_typed(w, &PongResponse { payload: ping.payload }).await?;
                return Ok(());
            }
            other => return Err(ConnectionError::UnexpectedPacket(other)),
        }
    }
}

async fn serve_login<R, W>(
    r: &mut FrameReader<R>,
    w: &mut FrameWriter<W>,
    handshake: &Handshake,
    shared: &Arc<Shared>,
    peer: SocketAddr,
    trusted: Option<Trusted>,
) -> Result<(), ConnectionError>
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
{
    if handshake.protocol_version != PROTOCOL_VERSION {
        let message = format!("This server runs Minecraft {GAME_VERSION}. Please use that version.");
        write_typed(w, &LoginDisconnect::plain(&message)).await?;
        return finish(r, w).await;
    }

    let packet = recv(r).await?;
    if packet.id != LoginStart::ID {
        return Err(ConnectionError::UnexpectedPacket(packet.id));
    }
    crate::manage::activity();
    let start: LoginStart = packet.decode()?;
    if !is_valid_name(&start.name) {
        write_typed(w, &LoginDisconnect::plain("Invalid player name.")).await?;
        return finish(r, w).await;
    }

    if let Some(reason) = crate::access::refusal(&start.name) {
        write_typed(w, &LoginDisconnect::plain(&reason)).await?;
        return finish(r, w).await;
    }

    // Online mode proves the account with Mojang. Offline mode trusts the
    // claimed name and derives the UUID from it.
    // The translator has already checked a player on another version.
    // The translator's own link to the server is in memory: never compressed.
    let internal = trusted.is_some();
    let mut game_protocol = trusted.as_ref().map(|t| t.lock().unwrap_or_else(|e| e.into_inner()).game_protocol);
    let handed_over = trusted.as_ref().map(|t| t.lock().unwrap_or_else(|e| e.into_inner()).profile.take());
    // Behind a proxy, the proxy has checked the player and says who they are.
    let mut peer = peer;
    let handed_over = match handed_over {
        None if !shared.config.forwarding_secret.is_empty() => match forwarded(r, w, shared.config.forwarding_secret.as_bytes()).await? {
            Some(player) => {
                if let Ok(ip) = player.address.parse() {
                    peer = SocketAddr::new(ip, peer.port());
                }
                Some(Some(crate::login::Verified { uuid: player.uuid, name: player.name, properties: player.properties }))
            }
            None => {
                write_typed(w, &LoginDisconnect::plain("This server only takes players through its proxy.")).await?;
                return finish(r, w).await;
            }
        },
        None if shared.config.bungeecord => match crate::login::bungee(&handshake.server_address, &start.name) {
            Some((ip, player)) => {
                peer = SocketAddr::new(ip, peer.port());
                Some(Some(player))
            }
            None => {
                write_typed(w, &LoginDisconnect::plain("This server only takes players through its proxy.")).await?;
                return finish(r, w).await;
            }
        },
        other => other,
    };
    if let Some(reason) = crate::access::refusal_from(peer.ip()) {
        write_typed(w, &LoginDisconnect::plain(&reason)).await?;
        return finish(r, w).await;
    }
    let (uuid, name, mut properties) = match handed_over {
        Some(profile) => {
            let p = profile.unwrap_or(crate::login::Verified { uuid: start.uuid, name: start.name.clone(), properties: Vec::new() });
            (p.uuid, p.name, p.properties)
        }
        None => {
            // Online mode proves the account with Mojang. Offline mode trusts the
            // claimed name and derives the UUID from it.
            #[cfg(feature = "online")]
            let verified = match &shared.auth {
                Some(auth) => match verify_online(r, w, auth, &start.name, shared.config.prevent_proxy_connections.then(|| peer.ip())).await? {
                    Some(profile) => Some(profile),
                    None => return Ok(()),
                },
                None => None,
            };
            #[cfg(not(feature = "online"))]
            let verified: Option<crate::login::Verified> = None;
            match verified {
                Some(profile) => (profile.uuid, profile.name, profile.properties),
                None => (offline_uuid(&start.name), start.name.clone(), Vec::new()),
            }
        }
    };
    // A proxy or the session server can settle on a name different from the one
    // typed in LoginStart, so check the final identity against the access lists
    // too: otherwise a banned or unwhitelisted player could join by claiming
    // somebody else's name at login.
    if let Some(reason) = settled_refusal(&start.name, &name, crate::access::refusal) {
        write_typed(w, &LoginDisconnect::plain(&reason)).await?;
        return finish(r, w).await;
    }
    // From here on what a plugin says they may do is kept, until they are gone again.
    let _here = shared.plugins.permissions.arrives(uuid);
    if let Some(reason) = shared.plugins.ask_login(shared, uuid, &name, peer.ip()).await {
        tracing::info!("§c! §f{name}§r ({}) was turned away by a plugin: {}", peer.ip(), titan_protocol::text::strip_codes(&reason).replace('\n', " "));
        write_typed(w, &LoginDisconnect::plain(&reason)).await?;
        return finish(r, w).await;
    }
    let slot = match shared.players.reserve(uuid, &name, shared.next_entity_id()) {
        Ok(slot) => slot,
        Err(err) => {
            let message = match err {
                JoinError::Full(max) => crate::lang::tr_with("server_full", &[("max", &max.to_string())]),
                JoinError::AlreadyOnline => crate::lang::tr("already_online"),
            };
            write_typed(w, &LoginDisconnect::plain(&message)).await?;
            return finish(r, w).await;
        }
    };
    slot.set_address(peer);
    // A translator (Titan's own, or Titan Proxy's) says which version the player's game is.
    if let Some(protocol) = properties.iter().find(|p| p.name == crate::multiversion::GAME_PROTOCOL).and_then(|p| p.value.parse().ok()) {
        game_protocol = Some(protocol);
    }
    if let Some(protocol) = game_protocol {
        slot.set_game_protocol(protocol);
    }
    properties.retain(|p| p.name != crate::multiversion::GAME_PROTOCOL);
    slot.set_properties(properties.clone());
    debug!(%name, %uuid, "player logging in");
    // The threshold is announced now but only takes effect once the player has
    // confirmed the login (the options byte of the login packet says so).
    let threshold = if internal || r.stays_plain() { -1 } else { threshold_for(&shared.config, peer.ip()) };
    let options = if threshold >= 0 { OPTION_COMPRESSION } else { 0 };
    if threshold >= 0 {
        write_typed(w, &SetCompression { threshold }).await?;
    }
    write_typed(w, &LoginSuccess { uuid, name, properties, session_id: Uuid::new_v4(), options }).await?;
    w.flush().await.map_err(ProtocolError::from)?;

    let ack = recv(r).await?;
    if ack.id != LoginAcknowledged::ID {
        return Err(ConnectionError::UnexpectedPacket(ack.id));
    }
    ack.decode::<LoginAcknowledged>()?;
    if threshold >= 0 {
        // (The login packet's options byte told the game; by now it is in the
        // configuration state, where nothing more is asked about it.)
        w.enable(threshold);
        r.enable_compression(threshold);
    }

    serve_configuration(r, w, shared, &slot).await
}

/// The compression threshold for a player at `ip`: off for players on this
/// machine or the local network unless `compress_local` asks for it.
/// Asks the proxy in front of this server who the player is (modern
/// forwarding). `None` unless the answer is signed with the shared secret.
async fn forwarded<R, W>(r: &mut FrameReader<R>, w: &mut FrameWriter<W>, secret: &[u8]) -> Result<Option<titan_protocol::forwarding::Forwarded>, ConnectionError>
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
{
    use titan_protocol::WriteExt;
    use titan_protocol::forwarding::{CHANNEL, VERSION_LAZY_SESSION, verify};
    // A login plugin request (0x04): a message number, the channel, and the newest layout understood.
    let mut ask = Vec::with_capacity(CHANNEL.len() + 3);
    ask.write_varint(0);
    ask.write_string(CHANNEL);
    ask.push(VERSION_LAZY_SESSION);
    titan_protocol::write_packet(w, 0x04, &ask).await?;
    w.flush().await.map_err(ProtocolError::from)?;
    let answer = recv(r).await?;
    // The answer (0x02): the message number, whether it was understood, and the details.
    if answer.id != 0x02 {
        return Ok(None);
    }
    let mut body = titan_protocol::Reader::new(&answer.body);
    if body.read_varint().is_err() || !body.read_bool().unwrap_or(false) {
        return Ok(None);
    }
    Ok(body.read_bytes(body.remaining()).ok().and_then(|data| verify(secret, data)))
}

pub(crate) fn threshold_for(config: &crate::config::Config, ip: std::net::IpAddr) -> i32 {
    let local = match ip {
        std::net::IpAddr::V4(v4) => v4.is_loopback() || v4.is_private() || v4.is_link_local(),
        std::net::IpAddr::V6(v6) => v6.is_loopback() || v6.to_ipv4_mapped().is_some_and(|v4| v4.is_loopback() || v4.is_private() || v4.is_link_local()) || (v6.segments()[0] & 0xfe00) == 0xfc00 || (v6.segments()[0] & 0xffc0) == 0xfe80,
    };
    if local && !config.compress_local { -1 } else { config.compression_threshold }
}

/// Does the key exchange, asks Mojang who the player is and then encrypts the
/// connection. `None` means the player was refused and has been told why.
#[cfg(feature = "online")]
async fn verify_online<R, W>(
    r: &mut FrameReader<R>,
    w: &mut FrameWriter<W>,
    auth: &crate::online::Authenticator,
    name: &str,
    from: Option<std::net::IpAddr>,
) -> Result<Option<crate::online::Profile>, ConnectionError>
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
{
    use rand_core::{OsRng, RngCore};
    use titan_protocol::crypto::ciphers;
    use titan_protocol::packets::login::{ApplyOptions, EncryptionRequest, EncryptionResponse, OPTION_ENCRYPTION, OptionsApplied};
    use titan_protocol::session::{Common, Exchange, decode_public_key, encode_public_key, stream_ivs};

    const SERVER_NAME: &str = "server";
    let mut secret = [0u8; 32];
    OsRng.fill_bytes(&mut secret);
    let salt = OsRng.next_u64() as i64;
    let common = Common { protocol: PROTOCOL_VERSION, salt, authentication_requested: true };
    let exchange = Exchange::new(secret, SERVER_NAME, true, common);
    write_typed(
        w,
        &EncryptionRequest { salt, server_id: SERVER_NAME.to_owned(), public_key: encode_public_key(&exchange.public_key()), should_authenticate: true },
    )
    .await?;
    w.flush().await.map_err(ProtocolError::from)?;

    let packet = recv(r).await?;
    if packet.id != EncryptionResponse::ID {
        return Err(ConnectionError::UnexpectedPacket(packet.id));
    }
    let reply: EncryptionResponse = packet.decode()?;
    let Some(client_key) = decode_public_key(&reply.public_key) else {
        write_typed(w, &LoginDisconnect::plain("Encryption failed.")).await?;
        finish(r, w).await?;
        return Ok(None);
    };
    let keys = exchange.derive(&client_key, name);
    let integrity = keys.integrity_digest();
    // Compared in constant time, since it is a signature.
    let matches = integrity.iter().zip(&reply.signature).fold(0u8, |acc, (a, b)| acc | (a ^ b)) == 0;
    if !matches {
        write_typed(w, &LoginDisconnect::plain("Encryption failed.")).await?;
        finish(r, w).await?;
        return Ok(None);
    }

    let profile = match auth.verify(name, &keys.authentication_digest(), from).await {
        Ok(profile) => profile,
        Err(err) => {
            debug!(%name, %err, "login refused");
            let message = match err {
                crate::online::AuthError::NotVerified => "Failed to verify username! Try restarting your game and the launcher.",
                _ => "Could not reach the authentication servers. Please try again.",
            };
            write_typed(w, &LoginDisconnect::plain(message)).await?;
            finish(r, w).await?;
            return Ok(None);
        }
    };

    // Both sides switch encryption on at the same point: the client confirms
    // (still in the clear) and everything after it is encrypted.
    write_typed(w, &ApplyOptions { options: OPTION_ENCRYPTION }).await?;
    w.flush().await.map_err(ProtocolError::from)?;
    let packet = recv(r).await?;
    if packet.id != OptionsApplied::ID {
        return Err(ConnectionError::UnexpectedPacket(packet.id));
    }
    let (to_client, to_server) = stream_ivs(&integrity);
    let (encrypt, decrypt) = ciphers(&keys.a_to_b, &to_client, &keys.b_to_a, &to_server);
    w.enable_encryption(encrypt);
    r.enable_encryption(decrypt);
    Ok(Some(profile))
}

/// Reads packets until one with `wanted` arrives, skipping the harmless
/// packets a vanilla client sends in the configuration state.
///
/// The client's settings may arrive at any point in between; they are kept in
/// `info`, since they say which skin layers to show.
pub(crate) async fn expect<R: AsyncRead + Unpin>(
    r: &mut FrameReader<R>,
    wanted: i32,
    info: &mut Option<ClientInformation>,
) -> Result<RawPacket, ConnectionError> {
    loop {
        let packet = recv(r).await?;
        if packet.id == wanted {
            return Ok(packet);
        }
        if packet.id == ClientInformation::ID {
            *info = Some(packet.decode()?);
            continue;
        }
        if packet.id == CookieResponse::ID {
            let answer: CookieResponse = packet.decode()?;
            trace!(key = %answer.key, size = answer.data.as_ref().map_or(0, |d| d.len()), "cookie answer");
            continue;
        }
        // Keep Alive (0x04) carries an eight-byte id; Pong (0x05) echoes the
        // Ping id as a VarInt. Both are harmless answers to wait out (a play
        // packet still in flight when reconfiguring may share either id).
        if packet.id == 0x04 || packet.id == 0x05 {
            let mut r = titan_protocol::Reader::new(&packet.body);
            let readable = (if packet.id == 0x04 { r.read_i64().map(|_| ()) } else { r.read_varint().map(|_| ()) }).and_then(|()| r.finish()).is_ok();
            trace!(packet_id = packet.id, readable, "configuration keep alive answer");
            continue;
        }
        // Custom Click Action (0x08): the same body as in play (Play 0x44).
        if packet.id == 0x08 {
            match crate::play::custom_click_action(&packet.body) {
                Ok((action, payload)) => trace!(%action, size = payload.len(), "configuration click action"),
                Err(_) => trace!("unreadable configuration click action"),
            }
            continue;
        }
        if !IGNORABLE_SERVERBOUND.contains(&packet.id) {
            return Err(ConnectionError::UnexpectedPacket(packet.id));
        }
    }
}

/// Body of Custom Report Details (Configuration 0x10, Play 0x8C): a counted list
/// of title/description pairs that go into a bug report made from the game.
pub(crate) fn report_details(details: &[(&str, &str)]) -> Vec<u8> {
    use titan_protocol::WriteExt;
    let mut out = Vec::new();
    out.write_varint(details.len() as i32);
    for (title, description) in details {
        out.write_string(title);
        out.write_string(description);
    }
    out
}

/// How the configuration phase ended: ready for play, or sent away for refusing
/// a required resource pack.
pub(crate) enum ConfigOutcome {
    Play(Option<ClientInformation>),
    Refused,
}

pub(crate) async fn configuration_phase<R, W>(
    r: &mut FrameReader<R>,
    w: &mut W,
    shared: &Arc<Shared>,
    slot: &PlayerSlot<'_>,
) -> Result<ConfigOutcome, ConnectionError>
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
{
    // Opening burst, sent as one write.
    let core = KnownPack::core(GAME_VERSION);
    let mut out = Vec::with_capacity(256);
    encode_typed(&mut out, &PluginMessage::brand("Titan"))?;
    let mut flags = vec!["minecraft:vanilla".to_owned()];
    flags.extend(shared.rules.experiments(&shared.script.packs().feature_flags));
    encode_typed(&mut out, &FeatureFlags { flags })?;
    let report = &shared.config.bug_report_link;
    if !report.is_empty() {
        let links = titan_protocol::packets::configuration::ServerLinks { known: vec![(titan_protocol::packets::configuration::link_kind::REPORT_BUG, report.clone())] };
        encode_typed(&mut out, &links)?;
    }
    // What the game puts in a bug report, and a cookie that goes with the player
    // if they are transferred to another server.
    titan_protocol::encode_frame(&mut out, 0x10, &report_details(&[("Server", "Titan"), ("Version", GAME_VERSION)]))?;
    encode_typed(&mut out, &StoreCookie { key: "titan:server".to_owned(), data: GAME_VERSION.as_bytes().to_vec() })?;
    encode_typed(&mut out, &KnownPacksRequest { packs: vec![core.clone()] })?;
    w.write_all(&out).await.map_err(ProtocolError::from)?;

    // A client that has the vanilla data pack for exactly this version is
    // sent registry entries by name only. Any other client, which means one
    // on another version, is sent every entry in full.
    let mut info = None;
    let response: KnownPacksResponse = expect(r, KnownPacksResponse::ID, &mut info).await?.decode()?;
    let mut finish_frame = Vec::new();
    encode_typed(&mut finish_frame, &FinishConfiguration)?;
    let data = &shared.config_data;
    // The server's resource pack is offered once the registries are across, and the player
    // goes on when their game has it, or has said no.
    let pack = &shared.config.resource_pack;
    let conduct = shared.conduct.for_language(info.as_ref().map_or("en_us", |i| i.language.as_str()));
    let last: &[u8] = if pack.is_empty() && conduct.is_none() { &finish_frame } else { &[] };
    if response.packs.contains(&core) {
        write_all_vectored(w, &[data.registries(), &crate::config_data::tags_now(data), last]).await.map_err(ProtocolError::from)?;
    } else {
        write_all_vectored(w, &[data.full_registries(), &crate::config_data::tags_now(data), last]).await.map_err(ProtocolError::from)?;
    }
    // The code of conduct, which they accept (or leave) before anything else.
    if let Some(text) = conduct {
        use titan_protocol::packets::configuration::{CodeOfConduct, ConfigKeepAlive};
        write_typed(w, &CodeOfConduct { text: text.to_owned() }).await?;
        let began = std::time::Instant::now();
        // (Reading takes a while: the game is kept from thinking the server gone.)
        loop {
            match timeout(std::time::Duration::from_secs(10), expect(r, CodeOfConduct::ACCEPTED, &mut info)).await {
                Ok(packet) => break drop(packet?),
                Err(_) if began.elapsed() > std::time::Duration::from_secs(1800) => return Err(ConnectionError::TimedOut),
                Err(_) => write_typed(w, &ConfigKeepAlive { id: began.elapsed().as_millis() as i64 }).await?,
            }
        }
        if pack.is_empty() {
            w.write_all(&finish_frame).await.map_err(ProtocolError::from)?;
        }
    }
    if !pack.is_empty() {
        use titan_protocol::packets::configuration::{ConfigDisconnect, ConfigKeepAlive, ResourcePackPush, ResourcePackResponse};
        let config = &shared.config;
        // (The same pack has the same id, so a game that has it does not fetch it again.)
        let half = |start: u64| pack.bytes().fold(start, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01B3));
        let made = || u128::from(half(0xCBF2_9CE4_8422_2325)) << 64 | u128::from(half(0x8422_2325_CBF2_9CE4));
        let id = Uuid::parse_str(&config.resource_pack_id).map_or_else(|_| made(), |id| id.as_u128());
        let prompt = Some(config.resource_pack_prompt.clone()).filter(|p| !p.is_empty());
        write_typed(w, &ResourcePackPush { id, url: pack.clone(), hash: config.resource_pack_sha1.to_lowercase(), required: config.resource_pack_required, prompt }).await?;
        // A big pack takes a while to fetch: the game is kept from thinking the server gone.
        let began = std::time::Instant::now();
        let answer = loop {
            match timeout(std::time::Duration::from_secs(10), expect(r, ResourcePackResponse::ID, &mut info)).await {
                Ok(packet) => {
                    let answer: ResourcePackResponse = packet?.decode()?;
                    if !answer.under_way() {
                        break answer;
                    }
                }
                Err(_) if began.elapsed() > std::time::Duration::from_secs(600) => return Err(ConnectionError::TimedOut),
                Err(_) => write_typed(w, &ConfigKeepAlive { id: began.elapsed().as_millis() as i64 }).await?,
            }
        };
        if answer.action != 0 && config.resource_pack_required {
            tracing::info!("§c! §f{}§r did not take the resource pack and was sent away", slot.name());
            write_typed(w, &ConfigDisconnect { reason: "This server requires its resource pack.".to_owned() }).await?;
            return Ok(ConfigOutcome::Refused);
        }
        w.write_all(&finish_frame).await.map_err(ProtocolError::from)?;
    }

    expect(r, FinishConfigurationAck::ID, &mut info).await?.decode::<FinishConfigurationAck>()?;
    Ok(ConfigOutcome::Play(info))
}

async fn serve_configuration<R, W>(
    r: &mut FrameReader<R>,
    w: &mut W,
    shared: &Arc<Shared>,
    slot: &PlayerSlot<'_>,
) -> Result<(), ConnectionError>
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
{
    let info = match configuration_phase(r, w, shared, slot).await? {
        ConfigOutcome::Play(info) => info,
        ConfigOutcome::Refused => return finish(r, w).await,
    };

    // Now in the play state. When it ends, close without losing a final kick.
    let result = serve_play(r, w, shared, slot, info).await;
    // If the server gave up on the player, say why: to them and in the console.
    match &result {
        Err(ConnectionError::Protocol(err)) if err.is_disconnect() => {}
        Err(err) => {
            let reason = match err {
                ConnectionError::TimedOut => crate::lang::tr("kick_timeout"),
                ConnectionError::UnexpectedPacket(id) => crate::lang::tr_with("kick_unknown_packet", &[("packet", &format!("{id:#04x}"))]),
                ConnectionError::Protocol(err) => crate::lang::tr_with("kick_bad_packet", &[("packet", &format!("{:#04x}", slot.last_packet())), ("error", &err.to_string())]),
            };
            tracing::warn!("§c! §f{}§r was disconnected: §c{reason}", slot.name());
            let _ = write_typed(w, &titan_protocol::packets::play::PlayDisconnect { reason }).await;
        }
        Ok(()) => {}
    }
    shared.plugins.on_leave(shared, slot.name());
    // Close gracefully so a final kick message is not lost to a TCP reset.
    let _ = finish(r, w).await;
    result
}

/// Moves a player from play back into the configuration phase — the game shows
/// its loading screen again — and returns them to play when their game has
/// acknowledged the configuration. Returns false if they were sent away.
pub(crate) async fn reconfigure<R, W>(
    r: &mut FrameReader<R>,
    w: &mut W,
    shared: &Arc<Shared>,
    slot: &PlayerSlot<'_>,
) -> Result<bool, ConnectionError>
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
{
    // Take the resource packs off before the configuration phase offers them again.
    titan_protocol::write_packet(w, crate::play::play_id::RESOURCE_PACK_POP, &crate::play::resource_pack_pop(None)).await?;
    titan_protocol::write_packet(w, crate::play::play_id::START_CONFIGURATION, &[]).await?;
    let mut info = None;
    expect(r, crate::play::play_id::CONFIGURATION_ACKNOWLEDGED, &mut info).await?;
    match configuration_phase(r, w, shared, slot).await? {
        ConfigOutcome::Play(info) => {
            if let Some(info) = info {
                slot.set_client_info(info.skin_parts, info.main_hand);
            }
            Ok(true)
        }
        ConfigOutcome::Refused => Ok(false),
    }
}

/// Closes the connection without losing the final packet.
///
/// Dropping a socket that still has unread data makes the OS send a TCP reset,
/// which can discard our last packet before the client reads it. So close our
/// side first, then briefly drain whatever the client still sends.
async fn finish<R, W>(r: &mut FrameReader<R>, w: &mut W) -> Result<(), ConnectionError>
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
{
    w.shutdown().await.map_err(ProtocolError::from)?;
    let drain = async { while r.next_packet().await.is_ok() {} };
    let _ = timeout(Duration::from_secs(1), drain).await;
    Ok(())
}

#[cfg(test)]
mod compression_tests {
    use super::threshold_for;
    use crate::config::Config;

    #[test]
    fn players_nearby_are_sent_plain_unless_asked() {
        let config = Config::default();
        for local in ["127.0.0.1", "192.168.1.20", "10.0.0.5", "::1", "fe80::1"] {
            assert_eq!(threshold_for(&config, local.parse().unwrap()), -1, "{local}");
        }
        assert_eq!(threshold_for(&config, "8.8.8.8".parse().unwrap()), 256);
        let always = Config { compress_local: true, ..Config::default() };
        assert_eq!(threshold_for(&always, "127.0.0.1".parse().unwrap()), 256);
    }

    #[test]
    fn a_verified_name_cannot_bypass_a_ban_or_whitelist_by_claiming_another_name() {
        use super::settled_refusal;
        let banned = crate::access::Access::parse(false, "", "Notch broke the spawn");
        let check = |n: &str| banned.refusal(n);
        assert_eq!(settled_refusal("Typed", "Notch", check).as_deref(), Some("broke the spawn"));
        assert!(settled_refusal("Notch", "Notch", check).is_some());
        assert!(settled_refusal("Typed", "Typed", check).is_none());
        let whitelist = crate::access::Access::parse(true, "Typed", "");
        let check = |n: &str| whitelist.refusal(n);
        assert!(settled_refusal("Typed", "Notch", check).is_some());
        assert!(settled_refusal("Typed", "Typed", check).is_none());
    }

    #[tokio::test]
    async fn a_configuration_cookie_answer_is_decoded_and_does_not_break_the_handshake() {
        use titan_protocol::packets::configuration::{CookieResponse, FinishConfigurationAck};
        use titan_protocol::{Encode, FrameReader, Packet, encode_frame};
        let mut wire = Vec::new();
        let mut body = Vec::new();
        CookieResponse { key: "titan:server".into(), data: Some(b"26.4.1".to_vec()) }.encode(&mut body);
        encode_frame(&mut wire, CookieResponse::ID, &body).unwrap();
        encode_frame(&mut wire, FinishConfigurationAck::ID, &[]).unwrap();
        let mut r = FrameReader::new(wire.as_slice());
        let mut info = None;
        let ack = super::expect(&mut r, FinishConfigurationAck::ID, &mut info).await.unwrap();
        assert_eq!(ack.id, FinishConfigurationAck::ID);
        assert!(ack.body.is_empty());
    }

    #[tokio::test]
    async fn configuration_keep_alive_pong_and_click_action_are_read() {
        use titan_protocol::packets::configuration::FinishConfigurationAck;
        use titan_protocol::{FrameReader, Packet, WriteExt, encode_frame};
        let mut wire = Vec::new();
        let mut body = Vec::new();
        body.write_i64(42);
        encode_frame(&mut wire, 0x04, &body).unwrap();
        body.clear();
        body.write_varint(7);
        encode_frame(&mut wire, 0x05, &body).unwrap();
        body.clear();
        body.write_string("titan:accept");
        body.write_varint(0);
        encode_frame(&mut wire, 0x08, &body).unwrap();
        encode_frame(&mut wire, FinishConfigurationAck::ID, &[]).unwrap();
        let mut r = FrameReader::new(wire.as_slice());
        let mut info = None;
        let ack = super::expect(&mut r, FinishConfigurationAck::ID, &mut info).await.unwrap();
        assert_eq!(ack.id, FinishConfigurationAck::ID);
        assert!(ack.body.is_empty());
    }
}
