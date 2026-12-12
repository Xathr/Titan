//! Per-connection protocol handling.

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncWrite, BufReader};
use tokio::net::TcpStream;
use tokio::time::timeout;
use tracing::{debug, trace};
use titan_protocol::packets::handshake::{Handshake, Intent};
use titan_protocol::packets::status::{PingRequest, PongResponse, StatusRequest, StatusResponse};
use titan_protocol::{ProtocolError, RawPacket, Packet, read_packet, write_typed};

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
        // Login is implemented in a later release; close politely for now.
        Intent::Login | Intent::Transfer => Ok(()),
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
