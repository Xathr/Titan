//! Per-connection protocol handling.

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::net::TcpStream;
use tokio::time::timeout;
use tracing::{debug, trace};
use titan_protocol::packets::configuration::{
    ConfigDisconnect, FeatureFlags, FinishConfiguration, FinishConfigurationAck, IGNORABLE_SERVERBOUND,
    KnownPack, KnownPacksRequest, KnownPacksResponse, PluginMessage,
};
use titan_protocol::packets::play::PlayDisconnect;
use titan_protocol::packets::handshake::{Handshake, Intent};
use titan_protocol::packets::login::{LoginAcknowledged, LoginDisconnect, LoginStart, LoginSuccess};
use titan_protocol::packets::status::{PingRequest, PongResponse, StatusRequest, StatusResponse};
use titan_protocol::{
    GAME_VERSION, PROTOCOL_VERSION, Packet, ProtocolError, RawPacket, encode_typed, read_packet,
    write_typed,
};
use uuid::Uuid;

use crate::login::{is_valid_name, offline_uuid};
use crate::state::Shared;
use crate::status::status_json;

/// How long a client may sit idle between packets before being dropped.
const IDLE_TIMEOUT: Duration = Duration::from_secs(30);
/// Small read buffer: packets in these phases are tiny, and many idle
/// connections should not each pin a large buffer.
const READ_BUFFER: usize = 1024;

#[derive(Debug, thiserror::Error)]
enum ConnectionError {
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
    let (read, mut write) = stream.into_split();
    let mut read = BufReader::with_capacity(READ_BUFFER, read);

    match serve(&mut read, &mut write, &shared).await {
        Ok(()) => trace!(%peer, "connection closed"),
        Err(ConnectionError::Protocol(err)) if err.is_disconnect() => {
            trace!(%peer, "client disconnected");
        }
        Err(err) => debug!(%peer, %err, "connection ended with error"),
    }
}

async fn recv<R: AsyncRead + Unpin>(r: &mut R) -> Result<RawPacket, ConnectionError> {
    match timeout(IDLE_TIMEOUT, read_packet(r)).await {
        Ok(packet) => Ok(packet?),
        Err(_) => Err(ConnectionError::TimedOut),
    }
}

async fn serve<R, W>(r: &mut R, w: &mut W, shared: &Shared) -> Result<(), ConnectionError>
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
        Intent::Login | Intent::Transfer => serve_login(r, w, &handshake, shared).await,
    }
}

async fn serve_status<R, W>(r: &mut R, w: &mut W, shared: &Shared) -> Result<(), ConnectionError>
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
                let json = status_json(&shared.config, shared.online());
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

/// Shown to players who log in successfully until the play state exists.
const NOT_JOINABLE: &str = "Titan is still under construction: logging in works, \
but joining the world is not implemented yet.";

async fn serve_login<R, W>(
    r: &mut R,
    w: &mut W,
    handshake: &Handshake,
    shared: &Shared,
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

    // Offline mode: trust the claimed name and derive the UUID from it.
    let uuid = offline_uuid(&start.name);
    debug!(name = %start.name, %uuid, "player logging in");
    write_typed(w, &LoginSuccess { uuid, name: start.name, session_id: Uuid::new_v4() }).await?;

    let ack = recv(r).await?;
    if ack.id != LoginAcknowledged::ID {
        return Err(ConnectionError::UnexpectedPacket(ack.id));
    }
    ack.decode::<LoginAcknowledged>()?;

    serve_configuration(r, w, shared).await
}

/// Reads packets until one with `wanted` arrives, skipping the harmless
/// packets a vanilla client sends in the configuration state.
async fn expect<R: AsyncRead + Unpin>(r: &mut R, wanted: i32) -> Result<RawPacket, ConnectionError> {
    loop {
        let packet = recv(r).await?;
        if packet.id == wanted {
            return Ok(packet);
        }
        if !IGNORABLE_SERVERBOUND.contains(&packet.id) {
            return Err(ConnectionError::UnexpectedPacket(packet.id));
        }
    }
}

async fn serve_configuration<R, W>(r: &mut R, w: &mut W, shared: &Shared) -> Result<(), ConnectionError>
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
    let response: KnownPacksResponse = expect(r, KnownPacksResponse::ID).await?.decode()?;
    if !response.packs.contains(&core) {
        let message = format!("Your client does not have the data for Minecraft {GAME_VERSION}.");
        write_typed(w, &ConfigDisconnect { reason: message }).await?;
        return finish(r, w).await;
    }

    // Every registry and the tags, then finish: again a single write.
    let mut out = Vec::with_capacity(shared.config_data.frames.len() + 8);
    out.extend_from_slice(&shared.config_data.frames);
    encode_typed(&mut out, &FinishConfiguration)?;
    w.write_all(&out).await.map_err(ProtocolError::from)?;

    expect(r, FinishConfigurationAck::ID).await?.decode::<FinishConfigurationAck>()?;

    // Now in the play state, which is not implemented yet.
    write_typed(w, &PlayDisconnect { reason: NOT_JOINABLE.to_owned() }).await?;
    finish(r, w).await
}

/// Closes the connection without losing the final packet.
///
/// Dropping a socket that still has unread data makes the OS send a TCP reset,
/// which can discard our last packet before the client reads it. So close our
/// side first, then briefly drain whatever the client still sends.
async fn finish<R, W>(r: &mut R, w: &mut W) -> Result<(), ConnectionError>
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
{
    w.shutdown().await.map_err(ProtocolError::from)?;
    let mut scratch = [0u8; 512];
    let drain = async {
        while matches!(r.read(&mut scratch).await, Ok(n) if n > 0) {}
    };
    let _ = timeout(Duration::from_secs(1), drain).await;
    Ok(())
}
