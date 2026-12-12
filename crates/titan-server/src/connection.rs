//! Per-connection protocol handling.

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::time::timeout;
use tracing::{debug, trace};
use titan_protocol::packets::configuration::{
    ClientInformation, ConfigDisconnect, FeatureFlags, FinishConfiguration, FinishConfigurationAck, IGNORABLE_SERVERBOUND,
    KnownPack, KnownPacksRequest, KnownPacksResponse, PluginMessage,
};
use titan_protocol::packets::handshake::{Handshake, Intent};
use titan_protocol::packets::login::{LoginAcknowledged, LoginDisconnect, LoginStart, LoginSuccess, SetCompression};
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

pub async fn handle(stream: TcpStream, peer: SocketAddr, shared: Arc<Shared>) {
    // Packets are small and latency-sensitive; do not wait for Nagle.
    let _ = stream.set_nodelay(true);
    let (read, write) = stream.into_split();
    let mut write = FrameWriter::new(write);
    let mut read = FrameReader::new(read);

    match serve(&mut read, &mut write, &shared, peer).await {
        Ok(()) => trace!(%peer, "connection closed"),
        Err(ConnectionError::Protocol(err)) if err.is_disconnect() => {
            trace!(%peer, "client disconnected");
        }
        Err(err) => debug!(%peer, %err, "connection ended with error"),
    }
}

async fn recv<R: AsyncRead + Unpin>(r: &mut FrameReader<R>) -> Result<RawPacket, ConnectionError> {
    match timeout(IDLE_TIMEOUT, r.next_packet()).await {
        Ok(packet) => Ok(packet?),
        Err(_) => Err(ConnectionError::TimedOut),
    }
}

async fn serve<R, W>(r: &mut FrameReader<R>, w: &mut FrameWriter<W>, shared: &Arc<Shared>, peer: SocketAddr) -> Result<(), ConnectionError>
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

    match handshake.intent {
        Intent::Status => serve_status(r, w, shared).await,
        Intent::Login | Intent::Transfer => serve_login(r, w, &handshake, shared, peer).await,
    }
}

async fn serve_status<R, W>(r: &mut FrameReader<R>, w: &mut W, shared: &Shared) -> Result<(), ConnectionError>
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
                let json = status_json(&shared.config, shared.players.online());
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
    let start: LoginStart = packet.decode()?;
    if !is_valid_name(&start.name) {
        write_typed(w, &LoginDisconnect::plain("Invalid player name.")).await?;
        return finish(r, w).await;
    }

    // Online mode proves the account with Mojang. Offline mode trusts the
    // claimed name and derives the UUID from it.
    #[cfg(feature = "online")]
    let verified = match &shared.auth {
        Some(auth) => match verify_online(r, w, auth, &start.name).await? {
            Some(profile) => Some(profile),
            None => return Ok(()),
        },
        None => None,
    };
    #[cfg(not(feature = "online"))]
    let verified: Option<crate::login::Verified> = None;
    let (uuid, name, properties) = match verified {
        Some(profile) => (profile.uuid, profile.name, profile.properties),
        None => (offline_uuid(&start.name), start.name.clone(), Vec::new()),
    };
    let slot = match shared.players.reserve(uuid, &name, shared.next_entity_id()) {
        Ok(slot) => slot,
        Err(err) => {
            let message = match err {
                JoinError::Full(max) => format!("The server is full ({max}/{max} players)."),
                JoinError::AlreadyOnline => "A player with that name is already online.".to_owned(),
            };
            write_typed(w, &LoginDisconnect::plain(&message)).await?;
            return finish(r, w).await;
        }
    };
    slot.set_address(peer);
    slot.set_properties(properties.clone());
    debug!(%name, %uuid, "player logging in");
    let threshold = shared.config.compression_threshold;
    if threshold >= 0 {
        write_typed(w, &SetCompression { threshold }).await?;
        w.flush().await.map_err(ProtocolError::from)?;
        w.enable(threshold);
        r.enable_compression(threshold);
    }
    write_typed(w, &LoginSuccess { uuid, name, properties, session_id: Uuid::new_v4() }).await?;

    let ack = recv(r).await?;
    if ack.id != LoginAcknowledged::ID {
        return Err(ConnectionError::UnexpectedPacket(ack.id));
    }
    ack.decode::<LoginAcknowledged>()?;

    serve_configuration(r, w, shared, &slot).await
}

/// Encrypts the connection and asks Mojang who the player is. `None` means the
/// player was refused and has been told why.
#[cfg(feature = "online")]
async fn verify_online<R, W>(
    r: &mut FrameReader<R>,
    w: &mut FrameWriter<W>,
    auth: &crate::online::Authenticator,
    name: &str,
) -> Result<Option<crate::online::Profile>, ConnectionError>
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
{
    use rand_core::{OsRng, RngCore};
    use titan_protocol::crypto::ciphers;
    use titan_protocol::packets::login::{EncryptionRequest, EncryptionResponse};

    let mut challenge = [0u8; 4];
    OsRng.fill_bytes(&mut challenge);
    write_typed(
        w,
        &EncryptionRequest {
            server_id: String::new(),
            public_key: auth.public_der().to_vec(),
            challenge: challenge.to_vec(),
            should_authenticate: true,
        },
    )
    .await?;
    w.flush().await.map_err(ProtocolError::from)?;

    let packet = recv(r).await?;
    if packet.id != EncryptionResponse::ID {
        return Err(ConnectionError::UnexpectedPacket(packet.id));
    }
    let reply: EncryptionResponse = packet.decode()?;
    let secret = auth.decrypt(&reply.shared_secret).and_then(|s| <[u8; 16]>::try_from(s).ok());
    let proved = auth.decrypt(&reply.challenge).is_some_and(|c| c == challenge);
    let (Some(secret), true) = (secret, proved) else {
        write_typed(w, &LoginDisconnect::plain("Encryption failed.")).await?;
        finish(r, w).await?;
        return Ok(None);
    };
    let (encrypt, decrypt) = ciphers(&secret);
    w.enable_encryption(encrypt);
    r.enable_encryption(decrypt);

    let hash = crate::online::server_hash("", &secret, auth.public_der());
    match auth.verify(name, &hash).await {
        Ok(profile) => Ok(Some(profile)),
        Err(err) => {
            debug!(%name, %err, "login refused");
            let message = match err {
                crate::online::AuthError::NotVerified => "Failed to verify username! Try restarting your game and the launcher.",
                _ => "Could not reach the authentication servers. Please try again.",
            };
            write_typed(w, &LoginDisconnect::plain(message)).await?;
            finish(r, w).await?;
            Ok(None)
        }
    }
}

/// Reads packets until one with `wanted` arrives, skipping the harmless
/// packets a vanilla client sends in the configuration state.
///
/// The client's settings may arrive at any point in between; they are kept in
/// `info`, since they say which skin layers to show.
async fn expect<R: AsyncRead + Unpin>(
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
        if !IGNORABLE_SERVERBOUND.contains(&packet.id) {
            return Err(ConnectionError::UnexpectedPacket(packet.id));
        }
    }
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
    // Opening burst, sent as one write.
    let core = KnownPack::core(GAME_VERSION);
    let mut out = Vec::with_capacity(256);
    encode_typed(&mut out, &PluginMessage::brand("Titan"))?;
    encode_typed(&mut out, &FeatureFlags { flags: vec!["minecraft:vanilla".to_owned()] })?;
    encode_typed(&mut out, &KnownPacksRequest { packs: vec![core.clone()] })?;
    w.write_all(&out).await.map_err(ProtocolError::from)?;

    // Registry entries are sent by name only, so the client must already have
    // the vanilla data pack for exactly this version.
    let mut info = None;
    let response: KnownPacksResponse = expect(r, KnownPacksResponse::ID, &mut info).await?.decode()?;
    if !response.packs.contains(&core) {
        let message = format!("Your client does not have the data for Minecraft {GAME_VERSION}.");
        write_typed(w, &ConfigDisconnect { reason: message }).await?;
        return finish(r, w).await;
    }

    // Every registry and the tags, then finish. The registry data is the same
    // for everyone, so it goes out from where it is stored, not from a copy.
    let mut finish_frame = Vec::new();
    encode_typed(&mut finish_frame, &FinishConfiguration)?;
    write_all_vectored(w, &[&shared.config_data.frames, &finish_frame]).await.map_err(ProtocolError::from)?;

    expect(r, FinishConfigurationAck::ID, &mut info).await?.decode::<FinishConfigurationAck>()?;

    // Now in the play state. When it ends, close without losing a final kick.
    let result = serve_play(r, w, shared, slot, info).await;
    // Close gracefully so a final kick message is not lost to a TCP reset.
    let _ = finish(r, w).await;
    result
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
