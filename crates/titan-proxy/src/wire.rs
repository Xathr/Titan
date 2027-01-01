//! Frames on the wire, handled as cheaply as a proxy can.
//!
//! Almost every packet that passes through is of no interest to the proxy, so
//! it is never decoded: a frame is found by its length prefix and its bytes
//! are handed on as they came, compressed or not. Only the packet number is
//! looked at, and for a compressed frame that means inflating its first few
//! bytes, not the whole of it.
//!
//! Buffers are only held while there is something in them. A player standing
//! still costs no buffer memory at all.

use std::cell::RefCell;
use std::io;
use std::time::Duration;

use flate2::{Compress, Compression, FlushCompress, Status};
use miniz_oxide::inflate::TINFLStatus;
use miniz_oxide::inflate::core::inflate_flags::{TINFL_FLAG_PARSE_ZLIB_HEADER, TINFL_FLAG_USING_NON_WRAPPING_OUTPUT_BUF};
use miniz_oxide::inflate::core::{DecompressorOxide, decompress};
use titan_protocol::crypto::{Decrypt, Encrypt};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::io::{DuplexStream, ReadHalf, WriteHalf};
use tokio::net::tcp::{OwnedReadHalf, OwnedWriteHalf};

/// Where a connection's bytes come from: a socket, or a pipe inside the proxy (a player
/// on another version, whose packets the translator hands over already in 26.4.1).
pub enum ReadSide {
    Tcp(OwnedReadHalf),
    Pipe(ReadHalf<DuplexStream>),
}

impl From<OwnedReadHalf> for ReadSide {
    fn from(read: OwnedReadHalf) -> Self {
        Self::Tcp(read)
    }
}

impl From<ReadHalf<DuplexStream>> for ReadSide {
    fn from(read: ReadHalf<DuplexStream>) -> Self {
        Self::Pipe(read)
    }
}

impl ReadSide {
    async fn readable(&self) -> io::Result<()> {
        match self {
            Self::Tcp(read) => read.readable().await,
            // A pipe has nothing to wait on separately: the read itself waits.
            Self::Pipe(_) => Ok(()),
        }
    }

    async fn read_buf(&mut self, buf: &mut Vec<u8>) -> io::Result<usize> {
        match self {
            Self::Tcp(read) => read.read_buf(buf).await,
            Self::Pipe(read) => read.read_buf(buf).await,
        }
    }
}

/// Where a connection's bytes go, as [`ReadSide`].
pub enum WriteSide {
    Tcp(OwnedWriteHalf),
    Pipe(WriteHalf<DuplexStream>),
}

impl From<OwnedWriteHalf> for WriteSide {
    fn from(write: OwnedWriteHalf) -> Self {
        Self::Tcp(write)
    }
}

impl From<WriteHalf<DuplexStream>> for WriteSide {
    fn from(write: WriteHalf<DuplexStream>) -> Self {
        Self::Pipe(write)
    }
}

impl WriteSide {
    fn try_write(&self, bytes: &[u8]) -> io::Result<usize> {
        match self {
            Self::Tcp(write) => write.try_write(bytes),
            Self::Pipe(_) => Err(io::ErrorKind::WouldBlock.into()),
        }
    }

    async fn write_all(&mut self, bytes: &[u8]) -> io::Result<()> {
        match self {
            Self::Tcp(write) => write.write_all(bytes).await,
            Self::Pipe(write) => write.write_all(bytes).await,
        }
    }

    async fn shutdown(&mut self) -> io::Result<()> {
        match self {
            Self::Tcp(write) => write.shutdown().await,
            Self::Pipe(write) => write.shutdown().await,
        }
    }
}

/// How long a game that has been sent away has to hang up itself.
const GOODBYE: Duration = Duration::from_secs(1);

/// Ends a connection so that the last thing written to it arrives. A socket dropped while the
/// game still sends is reset by the system, and the game then shows "Connection reset" in
/// place of why it was sent away. So this side is closed first, and what still comes is read
/// and forgotten until the game closes its own.
pub async fn close(inbound: &mut Inbound, outbound: &mut Outbound) {
    if outbound.write.shutdown().await.is_err() {
        return;
    }
    let _ = tokio::time::timeout(GOODBYE, async {
        while inbound.fill().await.is_ok() {
            inbound.pos = inbound.buf.len();
        }
    })
    .await;
}

/// The same for a socket the translator holds itself.
pub async fn close_socket(read: &mut OwnedReadHalf, write: &mut OwnedWriteHalf) {
    if write.shutdown().await.is_err() {
        return;
    }
    let mut lost = [0u8; 1024];
    let _ = tokio::time::timeout(GOODBYE, async { while read.read(&mut lost).await.is_ok_and(|n| n > 0) {} }).await;
}

/// The longest frame the game allows (a three-byte length).
pub const MAX_FRAME: usize = (1 << 21) - 1;
/// The most a compressed packet may expand to, as in the game.
pub const MAX_PLAIN: usize = 8 * 1024 * 1024;
/// Compressed frames that expand to more than this are never one of the
/// packets the proxy handles itself, so their packet number is not looked up.
pub const PEEK_LIMIT: usize = 32 * 1024;
/// How long a peer may refuse what is written to it before it is dropped.
const WRITE_TIMEOUT: Duration = Duration::from_secs(30);
const MIN_READ: usize = 4 * 1024;
const MAX_READ: usize = 64 * 1024;

/// What has passed through since the proxy started, for the console's `stats`.
pub mod counted {
    use std::sync::atomic::AtomicU64;
    pub static READS: AtomicU64 = AtomicU64::new(0);
    pub static WRITES: AtomicU64 = AtomicU64::new(0);
    pub static BYTES_IN: AtomicU64 = AtomicU64::new(0);
    pub static BYTES_OUT: AtomicU64 = AtomicU64::new(0);
}

fn count(what: &std::sync::atomic::AtomicU64, by: usize) {
    what.fetch_add(by as u64, std::sync::atomic::Ordering::Relaxed);
}

fn bad(what: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, what)
}

/// Reads a VarInt from the start of `buf`: its value and length. `Ok(None)`
/// when `buf` ends before the number does.
pub fn varint(buf: &[u8]) -> io::Result<Option<(i32, usize)>> {
    let mut value = 0u32;
    for (i, &byte) in buf.iter().take(5).enumerate() {
        value |= u32::from(byte & 0x7F) << (7 * i);
        if byte & 0x80 == 0 {
            return Ok(Some((value as i32, i + 1)));
        }
    }
    if buf.len() >= 5 { Err(bad("a number that is too long")) } else { Ok(None) }
}

/// Reads a VarInt that must be whole.
pub fn varint_whole(buf: &[u8]) -> io::Result<(i32, usize)> {
    varint(buf)?.ok_or_else(|| bad("a packet cut short"))
}

pub fn put_varint(out: &mut Vec<u8>, value: i32) {
    let mut v = value as u32;
    loop {
        if v < 0x80 {
            out.push(v as u8);
            return;
        }
        out.push((v as u8 & 0x7F) | 0x80);
        v >>= 7;
    }
}

thread_local! {
    /// One inflater and one deflater for each worker thread, used by whichever
    /// connection that thread is serving: their state (tens of kilobytes, and
    /// hundreds for the deflater) is not paid once for every player.
    static INFLATER: RefCell<Box<DecompressorOxide>> = RefCell::new(Box::default());
    static DEFLATER: RefCell<Option<(u32, Compress)>> = const { RefCell::new(None) };
}

/// Inflates the whole of a compressed packet, which must come to `size` bytes.
///
/// The packet is inflated straight into its own buffer: there is no sliding
/// window to keep (or to clear between packets), as a stream would need.
pub fn inflate(data: &[u8], size: usize) -> io::Result<Vec<u8>> {
    if size > MAX_PLAIN {
        return Err(bad("a packet that expands too far"));
    }
    INFLATER.with(|cell| {
        let mut z = cell.borrow_mut();
        z.init();
        let mut out = vec![0u8; size];
        // A packet that claims to be smaller than it is runs out of room, and is refused.
        match decompress(&mut z, data, &mut out, 0, TINFL_FLAG_PARSE_ZLIB_HEADER | TINFL_FLAG_USING_NON_WRAPPING_OUTPUT_BUF) {
            (TINFLStatus::Done, _, written) if written == size => Ok(out),
            _ => Err(bad("a badly compressed packet")),
        }
    })
}

/// The first bytes of a compressed packet: enough for its packet number.
fn inflate_start(data: &[u8]) -> io::Result<[u8; 5]> {
    INFLATER.with(|cell| {
        let mut z = cell.borrow_mut();
        z.init();
        let mut out = [0u8; 5];
        match decompress(&mut z, data, &mut out, 0, TINFL_FLAG_PARSE_ZLIB_HEADER | TINFL_FLAG_USING_NON_WRAPPING_OUTPUT_BUF) {
            // A packet shorter than five bytes leaves the rest as zeroes, which end the number.
            (TINFLStatus::Done | TINFLStatus::HasMoreOutput, _, _) => Ok(out),
            _ => Err(bad("a badly compressed packet")),
        }
    })
}

fn deflate(level: u32, plain: &[u8], out: &mut Vec<u8>) {
    DEFLATER.with(|cell| {
        let mut slot = cell.borrow_mut();
        if slot.as_ref().is_none_or(|(l, _)| *l != level) {
            *slot = Some((level, Compress::new(Compression::new(level), true)));
        }
        let z = &mut slot.as_mut().expect("just made").1;
        z.reset();
        out.reserve(plain.len() / 2 + 64);
        loop {
            let consumed = z.total_in() as usize;
            match z.compress_vec(&plain[consumed..], out, FlushCompress::Finish) {
                Ok(Status::StreamEnd) => break,
                Ok(_) => out.reserve(out.capacity().max(4096)),
                Err(_) => unreachable!("deflating into memory cannot fail"),
            }
        }
    });
}

/// One frame found in an [`Inbound`]'s buffer, as positions in that buffer.
/// They hold until the buffer is next filled.
#[derive(Debug, Clone, Copy)]
pub struct Frame {
    /// Where the frame starts, its length prefix included.
    pub start: usize,
    /// Where what the length counts starts.
    pub body: usize,
    pub end: usize,
}

/// What a frame holds, as far as the proxy needs to know.
pub struct Peek {
    /// The packet number; `None` for a large compressed frame, which is never looked into.
    pub id: Option<i32>,
    /// The packet's size before compression; 0 for a frame that is not compressed.
    pub size: usize,
}

/// The reading half of a connection.
pub struct Inbound {
    read: ReadSide,
    pub buf: Vec<u8>,
    pos: usize,
    decrypt: Option<Decrypt>,
    /// Whether frames carry an uncompressed size (compression is switched on).
    pub compressed: bool,
    /// How much room to offer the next read: grows while reads fill it.
    grow: usize,
    /// Bytes still missing from a frame that has started to arrive.
    need: usize,
}

impl Inbound {
    pub fn new(read: impl Into<ReadSide>) -> Self {
        Self { read: read.into(), buf: Vec::new(), pos: 0, decrypt: None, compressed: false, grow: MIN_READ, need: 0 }
    }

    /// Decrypts everything from now on, including what has arrived but not been used.
    pub fn enable_encryption(&mut self, mut cipher: Decrypt) {
        cipher.apply(&mut self.buf[self.pos..]);
        self.decrypt = Some(cipher);
    }

    /// The next whole frame in the buffer, if there is one.
    pub fn next_frame(&mut self) -> io::Result<Option<Frame>> {
        let avail = &self.buf[self.pos..];
        // A frame's length is at most three bytes long.
        let head = &avail[..avail.len().min(3)];
        let Some(prefix) = head.iter().position(|b| b & 0x80 == 0).map(|i| i + 1) else {
            return if head.len() < 3 { Ok(None) } else { Err(bad("a frame length that is too long")) };
        };
        let len = head[..prefix].iter().enumerate().fold(0u32, |v, (i, b)| v | (u32::from(b & 0x7F) << (7 * i))) as i32;
        let len = usize::try_from(len).ok().filter(|&l| l > 0 && l <= MAX_FRAME).ok_or_else(|| bad("a bad frame length"))?;
        if avail.len() < prefix + len {
            self.need = prefix + len - avail.len();
            return Ok(None);
        }
        let frame = Frame { start: self.pos, body: self.pos + prefix, end: self.pos + prefix + len };
        self.pos = frame.end;
        Ok(Some(frame))
    }

    /// Waits for more bytes. Safe to abandon part-way (in a `select!`).
    /// Positions of frames found before this call no longer hold after it.
    pub async fn fill(&mut self) -> io::Result<()> {
        // Wait without holding a buffer: one is only made once there is something to read.
        self.read.readable().await?;
        if self.pos == self.buf.len() {
            self.buf.clear();
        } else if self.pos > 0 {
            self.buf.drain(..self.pos);
        }
        self.pos = 0;
        let spare = self.buf.capacity() - self.buf.len();
        if spare < MIN_READ || spare < self.need {
            self.buf.reserve(self.grow.max(self.need));
        }
        let offered = self.buf.capacity() - self.buf.len();
        // An ordinary read rather than a "try": when it gets less than it had room for,
        // the runtime knows the socket is empty without asking the system a second time.
        // Abandoning it part-way loses nothing: the bytes are either in the buffer or
        // still in the socket.
        let n = self.read.read_buf(&mut self.buf).await?;
        if n == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        count(&counted::READS, 1);
        count(&counted::BYTES_IN, n);
        if let Some(cipher) = self.decrypt.as_mut() {
            let start = self.buf.len() - n;
            cipher.apply(&mut self.buf[start..]);
        }
        self.need = 0;
        if n == offered {
            self.grow = (self.grow * 2).min(MAX_READ);
        } else if n < self.grow / 4 {
            self.grow = (self.grow / 2).max(MIN_READ);
        }
        Ok(())
    }

    /// Gives the buffer's memory back if nothing is waiting in it. Called once
    /// everything that arrived has been dealt with.
    pub fn release(&mut self) {
        if self.pos == self.buf.len() && self.buf.capacity() > 0 {
            self.buf = Vec::new();
            self.pos = 0;
        }
    }

    /// The bytes that have arrived and not been used.
    pub fn unread(&self) -> &[u8] {
        &self.buf[self.pos..]
    }

    /// Moves past bytes that were dealt with by hand.
    pub fn skip(&mut self, n: usize) {
        self.pos += n;
    }

    /// Whether bytes of an unfinished frame are waiting.
    #[cfg(test)]
    pub fn is_empty(&self) -> bool {
        self.pos == self.buf.len()
    }

    /// Looks at a frame without decoding it. `deep` looks into large compressed
    /// frames too, for the rare large packet the proxy wants.
    pub fn peek(&self, frame: Frame, deep: bool) -> io::Result<Peek> {
        let body = &self.buf[frame.body..frame.end];
        if !self.compressed {
            return Ok(Peek { id: Some(varint_whole(body)?.0), size: 0 });
        }
        let (size, n) = varint_whole(body)?;
        if size == 0 {
            return Ok(Peek { id: Some(varint_whole(&body[n..])?.0), size: 0 });
        }
        let size = usize::try_from(size).map_err(|_| bad("a negative size"))?;
        if size > PEEK_LIMIT && !deep {
            return Ok(Peek { id: None, size });
        }
        let start = inflate_start(&body[n..])?;
        Ok(Peek { id: Some(varint_whole(&start)?.0), size })
    }

    /// A frame's packet, uncompressed: its number and what follows.
    pub fn packet(&self, frame: Frame) -> io::Result<(i32, Vec<u8>)> {
        let mut body = &self.buf[frame.body..frame.end];
        let inflated;
        if self.compressed {
            let (size, n) = varint_whole(body)?;
            body = &body[n..];
            if size != 0 {
                inflated = inflate(body, usize::try_from(size).map_err(|_| bad("a negative size"))?)?;
                body = &inflated;
            }
        }
        let (id, n) = varint_whole(body)?;
        Ok((id, body[n..].to_vec()))
    }

    /// Waits for the next packet and takes it whole: for the few exchanges
    /// (handshake, login) where every packet matters.
    pub async fn next_packet(&mut self) -> io::Result<(i32, Vec<u8>)> {
        loop {
            if let Some(frame) = self.next_frame()? {
                return self.packet(frame);
            }
            self.fill().await?;
        }
    }
}

/// The writing half of a connection.
pub struct Outbound {
    write: WriteSide,
    encrypt: Option<Encrypt>,
    /// The compression threshold; negative while frames are not compressed.
    pub threshold: i32,
    /// How hard to compress (1 to 9).
    pub level: u32,
    /// Frames made here rather than passed on, waiting to be written.
    scratch: Vec<u8>,
}

impl Outbound {
    pub fn new(write: impl Into<WriteSide>, level: u32) -> Self {
        Self { write: write.into(), encrypt: None, threshold: -1, level, scratch: Vec::new() }
    }

    pub fn enable_encryption(&mut self, cipher: Encrypt) {
        self.encrypt = Some(cipher);
    }

    pub fn compressed(&self) -> bool {
        self.threshold >= 0
    }

    /// Writes frames that are already in this connection's layout. They are
    /// encrypted where they lie, so the caller's copy is spoiled.
    pub async fn write_raw(&mut self, bytes: &mut [u8]) -> io::Result<()> {
        if let Some(cipher) = self.encrypt.as_mut() {
            cipher.apply(bytes);
        }
        count(&counted::WRITES, 1);
        count(&counted::BYTES_OUT, bytes.len());
        // Nearly always the socket takes it all at once, with no waiting and so
        // no timer to set up.
        let sent = match self.write.try_write(bytes) {
            Ok(n) if n == bytes.len() => return Ok(()),
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => 0,
            Err(e) => return Err(e),
        };
        match tokio::time::timeout(WRITE_TIMEOUT, self.write.write_all(&bytes[sent..])).await {
            Ok(done) => done,
            Err(_) => Err(io::ErrorKind::TimedOut.into()),
        }
    }

    /// Frames a packet (its number and body as one run of bytes) for this connection.
    pub fn queue_plain(&mut self, packet: &[u8]) {
        let out = &mut self.scratch;
        if self.threshold < 0 {
            put_varint(out, packet.len() as i32);
            out.extend_from_slice(packet);
        } else if packet.len() < self.threshold as usize {
            put_varint(out, packet.len() as i32 + 1);
            out.push(0);
            out.extend_from_slice(packet);
        } else {
            // The frame length is not known until the packet is deflated: leave
            // three bytes for it (a frame is never longer than that can say).
            let at = out.len();
            out.extend_from_slice(&[0; 3]);
            put_varint(out, packet.len() as i32);
            deflate(self.level, packet, out);
            let len = out.len() - at - 3;
            out[at] = (len as u8 & 0x7F) | 0x80;
            out[at + 1] = ((len >> 7) as u8 & 0x7F) | 0x80;
            out[at + 2] = (len >> 14) as u8 & 0x7F;
        }
    }

    /// Frames a packet from its number and body.
    pub fn queue(&mut self, id: i32, body: &[u8]) {
        let mut packet = Vec::with_capacity(body.len() + 2);
        put_varint(&mut packet, id);
        packet.extend_from_slice(body);
        self.queue_plain(&packet);
    }

    /// Takes a frame that came from a connection laid out differently
    /// (`compressed` says how) and frames it again for this one.
    pub fn queue_converted(&mut self, body: &[u8], compressed: bool) -> io::Result<()> {
        if !compressed {
            self.queue_plain(body);
            return Ok(());
        }
        let (size, n) = varint_whole(body)?;
        if size == 0 {
            self.queue_plain(&body[n..]);
        } else {
            let plain = inflate(&body[n..], usize::try_from(size).map_err(|_| bad("a negative size"))?)?;
            self.queue_plain(&plain);
        }
        Ok(())
    }

    pub fn has_queued(&self) -> bool {
        !self.scratch.is_empty()
    }

    /// Writes what was queued.
    pub async fn flush(&mut self) -> io::Result<()> {
        if self.scratch.is_empty() {
            return Ok(());
        }
        let mut scratch = std::mem::take(&mut self.scratch);
        let done = self.write_raw(&mut scratch).await;
        // Keep a small buffer for the next packets; let a large one go.
        if scratch.capacity() <= 4096 {
            scratch.clear();
            self.scratch = scratch;
        }
        done
    }

    /// Queues a packet and writes it at once.
    pub async fn send(&mut self, id: i32, body: &[u8]) -> io::Result<()> {
        self.queue(id, body);
        self.flush().await
    }
}

/// Whether a frame from a connection laid out one way can go to `to` as it
/// is. `check_size` is for frames going to a server, which refuses a
/// compressed packet smaller than its own threshold; a client takes any.
pub fn passes_as_is(from_compressed: bool, to: &Outbound, size: usize, check_size: bool) -> bool {
    from_compressed == to.compressed() && (!check_size || size == 0 || size >= to.threshold as usize)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::net::{TcpListener, TcpStream};

    async fn pair() -> (TcpStream, TcpStream) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let a = TcpStream::connect(listener.local_addr().unwrap()).await.unwrap();
        let (b, _) = listener.accept().await.unwrap();
        (a, b)
    }

    #[test]
    fn numbers_round_trip() {
        for v in [0, 1, 127, 128, 255, 2_097_151, i32::MAX, -1] {
            let mut out = Vec::new();
            put_varint(&mut out, v);
            assert_eq!(varint(&out).unwrap(), Some((v, out.len())));
            assert_eq!(varint(&out[..out.len() - 1]).unwrap(), None, "cut short");
        }
        assert!(varint(&[0x80; 5]).is_err());
    }

    #[tokio::test]
    async fn frames_pass_between_layouts() {
        let (a, b) = pair().await;
        let (_, a_write) = a.into_split();
        let (b_read, _) = b.into_split();
        let mut out = Outbound::new(a_write, 4);
        let mut inbound = Inbound::new(b_read);

        // Plain layout.
        out.send(5, b"hello").await.unwrap();
        assert_eq!(inbound.next_packet().await.unwrap(), (5, b"hello".to_vec()));

        // Compressed layout: a small packet stays as it is, a large one is deflated.
        out.threshold = 64;
        inbound.compressed = true;
        let big: Vec<u8> = (0..5000u32).map(|i| (i % 7) as u8).collect();
        out.queue(9, b"small");
        out.queue(300, &big);
        out.flush().await.unwrap();
        let frame = loop {
            if let Some(f) = inbound.next_frame().unwrap() {
                break f;
            }
            inbound.fill().await.unwrap();
        };
        let peek = inbound.peek(frame, false).unwrap();
        assert_eq!((peek.id, peek.size), (Some(9), 0));
        assert_eq!(inbound.packet(frame).unwrap(), (9, b"small".to_vec()));
        let frame = loop {
            if let Some(f) = inbound.next_frame().unwrap() {
                break f;
            }
            inbound.fill().await.unwrap();
        };
        let peek = inbound.peek(frame, false).unwrap();
        assert_eq!((peek.id, peek.size), (Some(300), big.len() + 2), "the number is read without inflating the rest");
        assert!(frame.end - frame.start < 200, "it was compressed");
        assert_eq!(inbound.packet(frame).unwrap(), (300, big.clone()));

        // And back to the plain layout, as when a server does not compress.
        let mut plain = Outbound::new(out.write, 4);
        plain.queue_converted(&inbound.buf[frame.body..frame.end], true).unwrap();
        plain.flush().await.unwrap();
        inbound.compressed = false;
        assert_eq!(inbound.next_packet().await.unwrap(), (300, big));
        assert!(inbound.is_empty());
        inbound.release();
        assert_eq!(inbound.buf.capacity(), 0, "an idle connection holds no buffer");
    }

    #[test]
    fn a_frame_goes_on_untouched_only_where_it_is_valid() {
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        rt.block_on(async {
            let (a, _b) = pair().await;
            let (_, w) = a.into_split();
            let mut to = Outbound::new(w, 4);
            assert!(passes_as_is(false, &to, 0, true));
            assert!(!passes_as_is(true, &to, 0, true));
            to.threshold = 256;
            assert!(passes_as_is(true, &to, 0, true), "not compressed, any size");
            assert!(passes_as_is(true, &to, 300, true));
            assert!(!passes_as_is(true, &to, 100, true), "a server refuses this");
            assert!(passes_as_is(true, &to, 100, false), "a client does not");
        });
    }
}
