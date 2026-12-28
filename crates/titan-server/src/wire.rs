//! Lets Java plugins see and change the packets of a connection. While one has asked to be told
//! of connections (see `Wire.java`), each connection is served in two halves: this one, which
//! faces the player's game and does the compressing and encrypting, and the server's own, which
//! works as ever over a pipe in memory. Every packet between them goes through the handlers
//! plugins have put in, on Java's own threads, and comes back as they left it, changed or not
//! at all; plugins send packets of their own the same way.
//!
//! With no such plugin none of this is there, and a connection is served directly.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

use titan_protocol::terms::Terms;
use titan_protocol::{FrameReader, FrameWriter, RawPacket, WriteExt};

use crate::connection::{Trusted, handle_frames};
use crate::state::Shared;

/// How many of the server's packets are with the plugins at a time at most.
const MOST_AWAY: usize = 64;

/// How long a player's game may take nothing of what it is sent before it is given up on (as
/// long as the game waits for a sign of life).
const STUCK: std::time::Duration = std::time::Duration::from_secs(30);

/// What Java says of a connection.
pub enum Heard {
    ToClient(Vec<u8>),
    ToServer(Vec<u8>),
    /// The handlers are done with a packet the player sent.
    Read,
    /// They are done with one the server sent.
    Written,
    Closed,
}

static WANTED: AtomicBool = AtomicBool::new(false);
static NEXT: AtomicI32 = AtomicI32::new(1);

fn lines() -> MutexGuard<'static, HashMap<i32, UnboundedSender<Heard>>> {
    static LINES: std::sync::OnceLock<Mutex<HashMap<i32, UnboundedSender<Heard>>>> = std::sync::OnceLock::new();
    LINES.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner())
}

/// A plugin wants to be told of connections, or none does any more.
pub fn want(on: bool) {
    WANTED.store(on, Ordering::Relaxed);
}

/// Whether connections opened now go by way of plugins.
pub fn wanted() -> bool {
    WANTED.load(Ordering::Relaxed)
}

/// Java has something to say of a connection.
pub fn heard(id: i32, what: Heard) {
    if let Some(line) = lines().get(&id) {
        let _ = line.send(what);
    }
}

/// A connection plugins know of; they are told it is over when this goes.
struct Line {
    id: i32,
    from_java: UnboundedReceiver<Heard>,
}

impl Line {
    fn open(peer: SocketAddr) -> Self {
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let (send, from_java) = unbounded_channel();
        lines().insert(id, send);
        crate::java::wire_opened(id, peer);
        Self { id, from_java }
    }
}

impl Drop for Line {
    fn drop(&mut self) {
        lines().remove(&self.id);
        crate::java::wire_over(self.id);
    }
}

/// Serves a connection by way of the plugins.
pub async fn serve<R, W>(read: R, write: W, peer: SocketAddr, shared: Arc<Shared>, trusted: Option<Trusted>)
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
{
    let terms = Arc::new(Terms::default());
    let (near, far) = tokio::io::duplex(256 * 1024);
    let (far_read, far_write) = tokio::io::split(far);
    let mut client = FrameWriter::new(write);
    let server = handle_frames(FrameReader::facing(far_read, terms.clone()), FrameWriter::facing(far_write, terms.clone()), peer, shared, trusted);
    let carry = carry(FrameReader::new(read), &mut client, near, Line::open(peer), &terms);
    // (Each ends the other: the pipe between them closes.)
    tokio::join!(server, carry);
    let _ = client.shutdown().await;
}

/// A packet as Java has it: its number, then the rest.
fn whole(packet: &RawPacket) -> Vec<u8> {
    let mut all = Vec::with_capacity(packet.body.len() + 3);
    all.write_varint(packet.id);
    all.extend_from_slice(&packet.body);
    all
}

/// Puts a packet after what is to be sent, with its length before it.
fn frame(out: &mut Vec<u8>, packet: &[u8]) {
    out.write_varint(packet.len() as i32);
    out.extend_from_slice(packet);
}

/// Sends the player's game something; false where it takes no more.
async fn send<W: AsyncWrite + Unpin>(to: &mut FrameWriter<W>, what: &[u8]) -> bool {
    let sent = tokio::time::timeout(STUCK, async { to.write_all(what).await.is_ok() && to.flush().await.is_ok() });
    sent.await.unwrap_or(false)
}

async fn carry<R, W>(mut from_client: FrameReader<R>, to_client: &mut FrameWriter<W>, near: tokio::io::DuplexStream, mut line: Line, terms: &Terms)
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
{
    let (near_read, mut to_server) = tokio::io::split(near);
    let mut from_server = FrameReader::new(near_read);
    // Whether the next packet of the player's is to be read, and whether one is with the plugins.
    let (mut reading, mut with_plugins) = (false, false);
    let (mut away, mut server_done) = (0usize, false);
    let mut first = true;
    let mut out = Vec::new();
    loop {
        if server_done && away == 0 {
            return;
        }
        tokio::select! {
            biased;
            heard = line.from_java.recv() => {
                // (All there is at once, so that many small packets are one write.)
                let mut next = heard;
                while let Some(heard) = next {
                    match heard {
                        Heard::ToClient(packet) => frame(&mut out, &packet),
                        Heard::ToServer(packet) => {
                            let mut framed = Vec::with_capacity(packet.len() + 3);
                            frame(&mut framed, &packet);
                            terms.given();
                            if to_server.write_all(&framed).await.is_err() && server_done {
                                return;
                            }
                        }
                        Heard::Read => with_plugins = false,
                        Heard::Written => away = away.saturating_sub(1),
                        Heard::Closed => {
                            let _ = send(to_client, &out).await;
                            return;
                        }
                    }
                    next = if out.len() < 256 * 1024 { line.from_java.try_recv().ok() } else { None };
                }
                if !out.is_empty() {
                    terms.settle_writer(to_client);
                    if !send(to_client, &out).await {
                        return;
                    }
                    out.clear();
                    out.shrink_to(16 * 1024);
                }
            }
            () = terms.wanted(), if !reading && !with_plugins => {
                terms.settle_reader(&mut from_client);
                reading = true;
            }
            packet = from_client.next_packet(), if reading => {
                let Ok(packet) = packet else { return };
                if std::mem::take(&mut first) {
                    let version = titan_protocol::Reader::new(&packet.body).read_varint().unwrap_or(0);
                    terms.plain.store(version != titan_protocol::PROTOCOL_VERSION, Ordering::Relaxed);
                }
                (reading, with_plugins) = (false, true);
                crate::java::wire_read(line.id, &whole(&packet));
            }
            packet = from_server.next_packet(), if !server_done && away < MOST_AWAY => match packet {
                Ok(packet) => {
                    away += 1;
                    crate::java::wire_write(line.id, &whole(&packet));
                }
                Err(_) => server_done = true,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packets_are_put_together_as_java_and_the_game_have_them() {
        let packet = RawPacket { id: 300, body: vec![7, 8, 9] };
        let all = whole(&packet);
        assert_eq!(all, [0xAC, 0x02, 7, 8, 9], "its number, then the rest");
        let mut out = vec![1];
        frame(&mut out, &all);
        assert_eq!(out, [1, 5, 0xAC, 0x02, 7, 8, 9], "its length before it");
    }

    #[test]
    fn connections_are_served_directly_while_no_plugin_asks() {
        assert!(!wanted());
        // (Something said of a connection that is gone goes nowhere.)
        heard(-1, Heard::Read);
    }

    #[tokio::test]
    async fn without_java_a_connection_is_ended_and_not_left_hanging() {
        let (near, _far) = tokio::io::duplex(1024);
        let (_client, server) = tokio::io::duplex(1024);
        let (read, write) = tokio::io::split(server);
        let line = Line::open("127.0.0.1:1".parse().unwrap());
        let id = line.id;
        let terms = Terms::default();
        carry(FrameReader::new(read), &mut FrameWriter::new(write), near, line, &terms).await;
        assert!(!lines().contains_key(&id));
    }
}
