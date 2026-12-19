//! The network for plugins: TCP connections out and in, UDP, and HTTP
//! requests. Only plugins the server's owner lists in `plugin_network` in
//! `titan.toml` may use it.
//!
//! Nothing here runs on the game's tick. Each connection has its own threads
//! that connect, read and write; what arrives is queued and handed to the
//! plugin on the next tick as events (`on_socket_data` and the rest), and
//! what a plugin sends is queued for the writer. So a slow or silent peer
//! never holds the server up.

use std::collections::{HashMap, VecDeque};
use std::io::{Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream, ToSocketAddrs, UdpSocket};
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::mpsc::{SyncSender, TrySendError, sync_channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// The most handles (connections, listeners, UDP sockets and requests) one plugin may have open.
pub const MOST_PER_PLUGIN: usize = 32;
/// The most bytes one read or one datagram hands a plugin, and one send may carry.
pub const MOST_AT_ONCE: usize = 64 * 1024;
/// How long a connection or request may take to be made.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// How many events may wait for the next tick before readers hold back.
const QUEUE_LIMIT: usize = 4096;
/// How many sends may wait for one connection's writer.
const SEND_QUEUE: usize = 256;
/// The most of an HTTP reply handed to a plugin.
const MOST_REPLY: usize = 1024 * 1024;

/// What the network has for a plugin, handed over on the next tick.
#[derive(Debug, Clone, PartialEq)]
pub enum NetEvent {
    /// A connection the plugin asked for is made.
    Open { plugin: String, handle: i32 },
    /// Bytes came in on a connection.
    Data { plugin: String, handle: i32, bytes: Vec<u8> },
    /// A connection (or listener, or UDP socket) is closed, with why if it failed.
    Close { plugin: String, handle: i32, reason: String },
    /// Someone connected to a plugin's listener: the listener, the new connection, and who.
    Accept { plugin: String, listener: i32, handle: i32, peer: String },
    /// A datagram came to a plugin's UDP socket.
    Datagram { plugin: String, handle: i32, peer: String, bytes: Vec<u8> },
    /// An HTTP request finished: its id, the status (0 if it failed) and the body.
    Http { plugin: String, id: i32, status: i32, body: Vec<u8> },
}

impl NetEvent {
    pub fn plugin(&self) -> &str {
        match self {
            NetEvent::Open { plugin, .. } | NetEvent::Data { plugin, .. } | NetEvent::Close { plugin, .. } | NetEvent::Accept { plugin, .. } | NetEvent::Datagram { plugin, .. } | NetEvent::Http { plugin, .. } => plugin,
        }
    }
}

/// What a writer is asked to do.
enum Out {
    Bytes(Vec<u8>),
    Close,
}

/// One open handle.
struct Handle {
    plugin: String,
    /// Where sends for a TCP connection go.
    sender: Option<SyncSender<Out>>,
    /// A UDP socket, to send from.
    udp: Option<UdpSocket>,
    /// Set to stop a listener's or a UDP socket's thread.
    stop: Arc<AtomicBool>,
}

#[derive(Default)]
pub struct Net {
    next: AtomicI32,
    handles: Mutex<HashMap<i32, Handle>>,
    events: Mutex<VecDeque<NetEvent>>,
}

impl Net {
    pub fn new() -> Arc<Self> {
        Arc::new(Self { next: AtomicI32::new(1), ..Default::default() })
    }

    fn handles(&self) -> std::sync::MutexGuard<'_, HashMap<i32, Handle>> {
        self.handles.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn push(&self, event: NetEvent) {
        // Readers hold back while the queue is full, so a flood cannot use up memory.
        loop {
            {
                let mut events = self.events.lock().unwrap_or_else(|e| e.into_inner());
                // Closing is always let through, so nothing waits on a full queue forever.
                if events.len() < QUEUE_LIMIT || matches!(event, NetEvent::Close { .. }) {
                    events.push_back(event);
                    return;
                }
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// Up to `most` events waiting, oldest first.
    pub fn take_events(&self, most: usize) -> Vec<NetEvent> {
        let mut events = self.events.lock().unwrap_or_else(|e| e.into_inner());
        let n = most.min(events.len());
        events.drain(..n).collect()
    }

    /// A new handle for a plugin, if it has room for another.
    fn claim(&self, plugin: &str, handle: Handle) -> Option<i32> {
        let mut handles = self.handles();
        if handles.values().filter(|h| h.plugin == plugin).count() >= MOST_PER_PLUGIN {
            return None;
        }
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        handles.insert(id, handle);
        Some(id)
    }

    fn release(&self, handle: i32) {
        self.handles().remove(&handle);
    }

    /// Starts a TCP connection to `host:port`. Returns its handle at once
    /// (sends wait until it is made), or -1 if the plugin has too many open.
    pub fn connect(self: &Arc<Self>, plugin: &str, host: &str, port: u16) -> i32 {
        let (tx, rx) = sync_channel::<Out>(SEND_QUEUE);
        let Some(handle) = self.claim(plugin, Handle { plugin: plugin.to_owned(), sender: Some(tx), udp: None, stop: Arc::default() }) else { return -1 };
        let (net, plugin, host) = (self.clone(), plugin.to_owned(), host.to_owned());
        let _ = std::thread::Builder::new().name(format!("plugin {plugin} tcp")).spawn(move || {
            let stream = (host.as_str(), port).to_socket_addrs().map_err(|e| e.to_string()).and_then(|mut addrs| {
                let addr = addrs.next().ok_or_else(|| "no address for that name".to_owned())?;
                TcpStream::connect_timeout(&addr, CONNECT_TIMEOUT).map_err(|e| e.to_string())
            });
            match stream {
                Ok(stream) => {
                    net.push(NetEvent::Open { plugin: plugin.clone(), handle });
                    net.run_connection(&plugin, handle, stream, rx);
                }
                Err(reason) => {
                    net.release(handle);
                    net.push(NetEvent::Close { plugin, handle, reason });
                }
            }
        });
        handle
    }

    /// Reads on its own thread, and writes what is queued on this one, until either side closes.
    fn run_connection(self: &Arc<Self>, plugin: &str, handle: i32, stream: TcpStream, rx: std::sync::mpsc::Receiver<Out>) {
        let _ = stream.set_nodelay(true);
        let reader = stream.try_clone();
        let (net, owner) = (self.clone(), plugin.to_owned());
        if let Ok(mut reader) = reader {
            let _ = std::thread::Builder::new().name(format!("plugin {plugin} read")).spawn(move || {
                let mut buffer = vec![0u8; MOST_AT_ONCE];
                let reason = loop {
                    match reader.read(&mut buffer) {
                        Ok(0) => break String::new(),
                        Ok(n) => net.push(NetEvent::Data { plugin: owner.clone(), handle, bytes: buffer[..n].to_vec() }),
                        Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                        Err(e) => break e.to_string(),
                    }
                };
                // Gone from the handles means the plugin closed it itself: it is told only of the other side going.
                let was_open = net.handles().remove(&handle).is_some();
                if was_open {
                    net.push(NetEvent::Close { plugin: owner, handle, reason });
                }
            });
        }
        let mut writer = stream;
        let _ = writer.set_write_timeout(Some(Duration::from_secs(30)));
        for out in rx {
            match out {
                Out::Bytes(bytes) => {
                    if writer.write_all(&bytes).is_err() {
                        break;
                    }
                }
                Out::Close => break,
            }
        }
        let _ = writer.shutdown(Shutdown::Both);
    }

    /// Listens for TCP connections on `port` (on every address). Returns its handle, or -1.
    pub fn listen(self: &Arc<Self>, plugin: &str, port: u16) -> Result<i32, String> {
        let listener = TcpListener::bind(("0.0.0.0", port)).map_err(|e| e.to_string())?;
        listener.set_nonblocking(true).map_err(|e| e.to_string())?;
        let stop = Arc::new(AtomicBool::new(false));
        let Some(handle) = self.claim(plugin, Handle { plugin: plugin.to_owned(), sender: None, udp: None, stop: stop.clone() }) else { return Err("too many open".to_owned()) };
        let (net, owner) = (self.clone(), plugin.to_owned());
        let _ = std::thread::Builder::new().name(format!("plugin {plugin} listen")).spawn(move || {
            while !stop.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((stream, peer)) => {
                        let _ = stream.set_nonblocking(false);
                        let (tx, rx) = sync_channel::<Out>(SEND_QUEUE);
                        // Over the limit, the connection is turned away.
                        let Some(conn) = net.claim(&owner, Handle { plugin: owner.clone(), sender: Some(tx), udp: None, stop: Arc::default() }) else { continue };
                        net.push(NetEvent::Accept { plugin: owner.clone(), listener: handle, handle: conn, peer: peer.to_string() });
                        let (net, owner) = (net.clone(), owner.clone());
                        let _ = std::thread::Builder::new().name(format!("plugin {owner} tcp")).spawn(move || net.run_connection(&owner, conn, stream, rx));
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => std::thread::sleep(Duration::from_millis(50)),
                    Err(_) => std::thread::sleep(Duration::from_millis(200)),
                }
            }
        });
        Ok(handle)
    }

    /// A UDP socket on `port` (0 for any free port). Returns its handle.
    pub fn bind_udp(self: &Arc<Self>, plugin: &str, port: u16) -> Result<i32, String> {
        let socket = UdpSocket::bind(("0.0.0.0", port)).map_err(|e| e.to_string())?;
        socket.set_read_timeout(Some(Duration::from_millis(200))).map_err(|e| e.to_string())?;
        let sender = socket.try_clone().map_err(|e| e.to_string())?;
        let stop = Arc::new(AtomicBool::new(false));
        let Some(handle) = self.claim(plugin, Handle { plugin: plugin.to_owned(), sender: None, udp: Some(sender), stop: stop.clone() }) else { return Err("too many open".to_owned()) };
        let (net, owner) = (self.clone(), plugin.to_owned());
        let _ = std::thread::Builder::new().name(format!("plugin {plugin} udp")).spawn(move || {
            let mut buffer = vec![0u8; MOST_AT_ONCE];
            while !stop.load(Ordering::Relaxed) {
                if let Ok((n, peer)) = socket.recv_from(&mut buffer) {
                    net.push(NetEvent::Datagram { plugin: owner.clone(), handle, peer: peer.to_string(), bytes: buffer[..n].to_vec() });
                }
            }
        });
        Ok(handle)
    }

    /// Queues bytes for a TCP connection. False if it is not the plugin's, is closed, or is too far behind.
    pub fn send(&self, plugin: &str, handle: i32, bytes: Vec<u8>) -> bool {
        let handles = self.handles();
        let Some(sender) = handles.get(&handle).filter(|h| h.plugin == plugin).and_then(|h| h.sender.as_ref()) else { return false };
        !matches!(sender.try_send(Out::Bytes(bytes)), Err(TrySendError::Full(_) | TrySendError::Disconnected(_)))
    }

    /// Sends a datagram from a plugin's UDP socket to `to` (`host:port`).
    pub fn send_to(&self, plugin: &str, handle: i32, to: &str, bytes: &[u8]) -> bool {
        let Some(addr) = to.to_socket_addrs().ok().and_then(|mut a| a.next()) else { return false };
        let handles = self.handles();
        let Some(socket) = handles.get(&handle).filter(|h| h.plugin == plugin).and_then(|h| h.udp.as_ref()) else { return false };
        socket.send_to(bytes, addr).is_ok()
    }

    /// Closes one of a plugin's handles.
    pub fn close(&self, plugin: &str, handle: i32) {
        let mut handles = self.handles();
        if handles.get(&handle).is_some_and(|h| h.plugin == plugin) {
            if let Some(h) = handles.remove(&handle) {
                shut(h);
            }
        }
    }

    /// Closes everything (the plugins are being loaded again, or the server stops).
    pub fn close_all(&self) {
        for (_, h) in self.handles().drain() {
            shut(h);
        }
        self.events.lock().unwrap_or_else(|e| e.into_inner()).clear();
    }

    /// Makes an HTTP request on its own thread; the answer comes as an event with this id.
    pub fn http(self: &Arc<Self>, plugin: &str, method: &str, url: &str, headers: &str, body: Vec<u8>) -> i32 {
        let Some(id) = self.claim(plugin, Handle { plugin: plugin.to_owned(), sender: None, udp: None, stop: Arc::default() }) else { return -1 };
        let (net, owner, method, url, headers) = (self.clone(), plugin.to_owned(), method.to_ascii_uppercase(), url.to_owned(), headers.to_owned());
        let _ = std::thread::Builder::new().name(format!("plugin {plugin} http")).spawn(move || {
            let (status, reply) = request(&method, &url, &headers, &body);
            net.release(id);
            net.push(NetEvent::Http { plugin: owner, id, status, body: reply });
        });
        id
    }

    /// How many handles a plugin has open.
    #[cfg(test)]
    pub fn open_count(&self, plugin: &str) -> usize {
        self.handles().values().filter(|h| h.plugin == plugin).count()
    }
}

fn shut(h: Handle) {
    h.stop.store(true, Ordering::Relaxed);
    if let Some(sender) = h.sender {
        let _ = sender.try_send(Out::Close);
    }
}

/// One HTTP request: the status (0 if it could not be made) and the body, cut at a megabyte.
#[cfg(feature = "online")]
fn request(method: &str, url: &str, headers: &str, body: &[u8]) -> (i32, Vec<u8>) {
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        return (0, b"only http and https addresses".to_vec());
    }
    let agent = ureq::AgentBuilder::new().timeout_connect(CONNECT_TIMEOUT).timeout(Duration::from_secs(30)).build();
    let mut req = agent.request(method, url);
    for line in headers.lines() {
        if let Some((name, value)) = line.split_once(':') {
            req = req.set(name.trim(), value.trim());
        }
    }
    let result = if body.is_empty() && matches!(method, "GET" | "HEAD" | "DELETE") { req.call() } else { req.send_bytes(body) };
    let response = match result {
        Ok(r) | Err(ureq::Error::Status(_, r)) => r,
        Err(e) => return (0, e.to_string().into_bytes()),
    };
    let status = i32::from(response.status());
    let mut reply = Vec::new();
    let _ = response.into_reader().take(MOST_REPLY as u64).read_to_end(&mut reply);
    (status, reply)
}

#[cfg(not(feature = "online"))]
fn request(_method: &str, _url: &str, _headers: &str, _body: &[u8]) -> (i32, Vec<u8>) {
    (0, b"this server was built without HTTP".to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wait_for(net: &Net, what: impl Fn(&NetEvent) -> bool) -> NetEvent {
        for _ in 0..200 {
            if let Some(found) = net.take_events(100).into_iter().find(|e| what(e)) {
                return found;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("nothing came");
    }

    #[test]
    fn a_plugin_listens_connects_echoes_and_closes() {
        let net = Net::new();
        // A listener on a free port, found by binding one first.
        let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let listener = net.listen("echo", port).unwrap();
        let client = net.connect("client", "127.0.0.1", port);
        assert!(client > 0);
        // Both sides hear of the connection.
        let accepted = wait_for(&net, |e| matches!(e, NetEvent::Accept { .. }));
        let NetEvent::Accept { listener: l, handle: server_side, .. } = accepted else { unreachable!() };
        assert_eq!(l, listener);
        assert!(net.send("client", client, b"ping".to_vec()));
        let NetEvent::Data { handle, bytes, .. } = wait_for(&net, |e| matches!(e, NetEvent::Data { plugin, .. } if plugin == "echo")) else { unreachable!() };
        assert_eq!((handle, bytes.as_slice()), (server_side, &b"ping"[..]));
        // One plugin cannot send on another's connection.
        assert!(!net.send("client", server_side, b"x".to_vec()));
        assert!(net.send("echo", server_side, b"pong".to_vec()));
        let NetEvent::Data { bytes, .. } = wait_for(&net, |e| matches!(e, NetEvent::Data { plugin, .. } if plugin == "client")) else { unreachable!() };
        assert_eq!(bytes, b"pong");
        // The client closes: the other side is told.
        net.close("client", client);
        let NetEvent::Close { handle, .. } = wait_for(&net, |e| matches!(e, NetEvent::Close { plugin, .. } if plugin == "echo")) else { unreachable!() };
        assert_eq!(handle, server_side);
        net.close_all();
        assert_eq!(net.open_count("echo"), 0);
    }

    #[test]
    fn udp_goes_both_ways_and_a_failed_connection_is_reported() {
        let net = Net::new();
        let a = net.bind_udp("a", 0).unwrap();
        let b = net.bind_udp("b", 0).unwrap();
        let port_of = |h: i32| net.handles().get(&h).and_then(|h| h.udp.as_ref()).unwrap().local_addr().unwrap().port();
        let to_b = format!("127.0.0.1:{}", port_of(b));
        assert!(net.send_to("a", a, &to_b, b"hello"));
        let NetEvent::Datagram { handle, bytes, .. } = wait_for(&net, |e| matches!(e, NetEvent::Datagram { .. })) else { unreachable!() };
        assert_eq!((handle, bytes.as_slice()), (b, &b"hello"[..]));
        // Nobody listens on this port: the connection fails, and the plugin hears why.
        let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let h = net.connect("c", "127.0.0.1", port);
        let NetEvent::Close { handle, reason, .. } = wait_for(&net, |e| matches!(e, NetEvent::Close { plugin, .. } if plugin == "c")) else { unreachable!() };
        assert_eq!(handle, h);
        assert!(!reason.is_empty());
        // A plugin may only have so many open (these stay open: the listener is there, just never answers).
        let held = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = held.local_addr().unwrap().port();
        let many: Vec<i32> = (0..MOST_PER_PLUGIN + 2).map(|_| net.connect("greedy", "127.0.0.1", port)).collect();
        assert_eq!(many.iter().filter(|h| **h == -1).count(), 2);
        net.close_all();
    }
}
