//! Signed chat (`signed_chat` in `titan.toml`): what players say goes on to the others as
//! their own games signed it, so those games can show it as theirs and unaltered.
//!
//! Each game signs with a key the account service has signed for its player ([`Chain`]),
//! and each message names the signed messages its sender's game had already been shown.
//! So the server keeps, for every game: which signed messages it has been sent and has said
//! it has shown ([`Seen`]), and the signatures it still remembers, which need not be sent
//! it in full again ([`Heard`]). All of it follows the game's own rules to the letter: a
//! game that finds one thing out of place takes the player off the server.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use titan_multiversion::crypto;
use titan_protocol::packets::play::{ChatSession, PlayerChat, SeenSignature, SeenUpdate};
use uuid::Uuid;

/// A message's signature: 256 bytes, shared by everyone who keeps it.
pub type Signature = Arc<[u8]>;

/// How many signed messages back a game speaks of.
const WINDOW: usize = 20;
/// How many signatures a game remembers.
const KEPT: usize = 128;
/// More signed messages than this sent and never spoken of, and the game is not listening.
pub const MOST_UNSEEN: usize = 4096;

/// Why a game's word on what it has seen cannot be right.
pub type Wrong = String;

/// The signed messages a game has been sent, oldest first: for each, whether the game has
/// said yet that it showed it. The first twenty are the window it speaks of.
pub struct Seen {
    tracked: VecDeque<Option<(Signature, bool)>>,
    last_sent: Option<Signature>,
}

impl Default for Seen {
    fn default() -> Self {
        Self { tracked: std::iter::repeat_with(|| None).take(WINDOW).collect(), last_sent: None }
    }
}

impl Seen {
    /// A signed message has been sent to the game.
    pub fn sent(&mut self, signature: &Signature) {
        if self.last_sent.as_ref() != Some(signature) {
            self.tracked.push_back(Some((signature.clone(), true)));
            self.last_sent = Some(signature.clone());
        }
    }

    pub fn len(&self) -> usize {
        self.tracked.len()
    }

    /// The window moves on by `offset` messages.
    pub fn move_on(&mut self, offset: i32) -> Result<(), Wrong> {
        let most = self.tracked.len() - WINDOW;
        if offset < 0 || offset as usize > most {
            return Err(format!("moved on by {offset} messages, when {most} at the most were sent"));
        }
        self.tracked.drain(..offset as usize);
        Ok(())
    }

    /// What the game says it has seen, checked against what it was sent: the signatures of
    /// the messages it has shown, oldest first.
    pub fn update(&mut self, update: SeenUpdate) -> Result<Vec<Signature>, Wrong> {
        self.move_on(update.offset)?;
        if update.shown >> WINDOW != 0 {
            return Err("spoke of more messages than the window holds".to_owned());
        }
        let mut seen = Vec::with_capacity(update.shown.count_ones() as usize);
        for i in 0..WINDOW {
            let shown = update.shown >> i & 1 == 1;
            let entry = &mut self.tracked[i];
            match (shown, entry.as_mut()) {
                (true, None) => return Err(format!("showed a message never sent, or one passed over before, at {i}")),
                (true, Some((signature, waiting))) => {
                    *waiting = false;
                    seen.push(signature.clone());
                }
                (false, Some((_, false))) => return Err(format!("passed over a message it had shown before, at {i}")),
                (false, _) => *entry = None,
            }
        }
        if update.checksum != 0 && update.checksum != checksum(&seen) {
            return Err("its sum over what it has seen is not ours: the two have come apart".to_owned());
        }
        Ok(seen)
    }
}

/// The game's sum over the signatures it has seen (Java's `Arrays.hashCode`, folded).
fn checksum(seen: &[Signature]) -> u8 {
    let mut sum = 1i32;
    for signature in seen {
        let hash = signature.iter().fold(1i32, |h, b| h.wrapping_mul(31).wrapping_add(i32::from(*b as i8)));
        sum = sum.wrapping_mul(31).wrapping_add(hash);
    }
    match sum as u8 {
        0 => 1,
        other => other,
    }
}

/// Why a signed message is not passed on. The player is told (in red), as the game's own
/// server tells them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Broken {
    Expired,
    Chain,
    OutOfOrder,
    Signature,
}

impl Broken {
    pub fn words(self) -> &'static str {
        match self {
            Broken::Expired => "Chat disabled due to expired profile public key. Please try reconnecting.",
            Broken::Chain => "Chat disabled due to broken chain. Please try reconnecting.",
            Broken::OutOfOrder => "Chat received out-of-order. Did your system time change?",
            Broken::Signature => "Chat had an invalid signature. Please try reconnecting.",
        }
    }
}

/// A player's chain of signed messages: each is signed over its place in the chain, so none
/// can be left out, put in or said twice.
pub struct Chain {
    sender: Uuid,
    pub session: Arc<ChatSession>,
    /// Whether the account service's signature on the key has been checked and holds. Until
    /// then the chain is only counted along and what the player says goes out unsigned.
    pub trusted: bool,
    /// Whether it has been checked at all.
    checked: bool,
    /// The place the next signature takes; none once the chain is broken.
    next: Option<i32>,
    last_stamp: i64,
}

impl Chain {
    pub fn new(sender: Uuid, session: ChatSession) -> Self {
        Self { sender, session: Arc::new(session), trusted: false, checked: false, next: Some(0), last_stamp: 0 }
    }

    /// Checks a message's signature and takes its place in the chain: the place, to be sent
    /// on with it.
    pub fn take(&mut self, signature: &[u8], text: &str, stamp: i64, salt: i64, seen: &[Signature], now: i64) -> Result<i32, Broken> {
        if self.session.expires_millis < now {
            return Err(Broken::Expired);
        }
        let Some(index) = self.next else { return Err(Broken::Chain) };
        if stamp < self.last_stamp {
            self.next = None;
            return Err(Broken::OutOfOrder);
        }
        self.last_stamp = stamp;
        if !crypto::signed_sha256(&self.session.key, &signed_bytes(self.sender, self.session.id, index, salt, stamp, text, seen), signature) {
            self.next = None;
            return Err(Broken::Signature);
        }
        self.next = index.checked_add(1);
        Ok(index)
    }

    /// A signature that is not checked (a command's argument, or a message while the key is
    /// not trusted yet) takes its place all the same: the game has moved on by one.
    pub fn pass(&mut self, stamp: i64) {
        if let Some(index) = self.next {
            self.next = index.checked_add(1);
            self.last_stamp = self.last_stamp.max(stamp);
        }
    }
}

/// What a message's signature is made over.
pub fn signed_bytes(sender: Uuid, session: Uuid, index: i32, salt: i64, stamp_millis: i64, text: &str, seen: &[Signature]) -> Vec<u8> {
    let mut out = Vec::with_capacity(64 + text.len() + seen.len() * 256);
    out.extend_from_slice(&1i32.to_be_bytes());
    out.extend_from_slice(sender.as_bytes());
    out.extend_from_slice(session.as_bytes());
    out.extend_from_slice(&index.to_be_bytes());
    out.extend_from_slice(&salt.to_be_bytes());
    out.extend_from_slice(&stamp_millis.div_euclid(1000).to_be_bytes());
    out.extend_from_slice(&(text.len() as i32).to_be_bytes());
    out.extend_from_slice(text.as_bytes());
    out.extend_from_slice(&(seen.len() as i32).to_be_bytes());
    for signature in seen {
        out.extend_from_slice(signature);
    }
    out
}

/// Whether the account service signed this key for this player.
pub fn key_is_theirs(session: &ChatSession, player: Uuid, service_keys: &[Vec<u8>]) -> bool {
    let mut signed = Vec::with_capacity(24 + session.key.len());
    signed.extend_from_slice(player.as_bytes());
    signed.extend_from_slice(&session.expires_millis.to_be_bytes());
    signed.extend_from_slice(&session.key);
    service_keys.iter().any(|key| crypto::signed_sha1(key, &signed, &session.key_signature))
}

/// Checks a player's key against the account service's, once those are to hand. A key that
/// is theirs is told to everyone, and from then on what they sign is passed on signed.
pub fn trust(chain: &mut Chain, players: &crate::players::Players, player: Uuid) {
    if chain.checked {
        return;
    }
    let keys = service_keys();
    if keys.is_empty() {
        return;
    }
    chain.checked = true;
    chain.trusted = key_is_theirs(&chain.session, player, &keys);
    if chain.trusted {
        players.set_chat_session(player, chain.session.clone());
    } else {
        tracing::debug!("{player}'s chat key is not signed for them by the account service: their chat goes out unsigned");
    }
}

/// What a player said, signed, on its way to everyone.
#[derive(Clone)]
pub struct Line {
    pub sender: Uuid,
    pub index: i32,
    pub signature: Signature,
    pub text: String,
    pub stamp: i64,
    pub salt: i64,
    /// The signed messages the sender's game had shown when it signed this one.
    pub seen: Vec<Signature>,
    /// The sender's name as shown (with a team's colours).
    pub name: String,
    /// How it is shown: the chat type's name (`chat`, `say_command`, ...).
    pub kind: &'static str,
    /// Whom it was said to, for the kinds that show it.
    pub target: Option<String>,
}

/// A message that came signed as a command's argument (`/msg`, `/say`, ...), its signature
/// checked and its place in the chain taken: all a [`Line`] needs but how it is shown.
#[derive(Clone)]
pub struct Carried {
    pub sender: Uuid,
    pub index: i32,
    pub signature: Signature,
    pub text: String,
    pub stamp: i64,
    pub salt: i64,
    pub seen: Vec<Signature>,
}

thread_local! {
    /// What the command now being run on this thread was sent with.
    static CARRIED: std::cell::RefCell<Option<Carried>> = const { std::cell::RefCell::new(None) };
}

/// Runs a command with the signed message it came with to hand: the command that says it
/// takes it with [`carried`], and sends it on signed.
pub fn carrying<T>(carried: Option<Carried>, run: impl FnOnce() -> T) -> T {
    CARRIED.with(|c| *c.borrow_mut() = carried);
    let done = run();
    CARRIED.with(|c| *c.borrow_mut() = None);
    done
}

/// The signed message the command being run came with, if these are its very words, as
/// a line to send on, shown as `kind` and said to `target`.
pub fn carried(text: &str, name: &str, kind: &'static str, target: Option<String>) -> Option<Line> {
    let carried = CARRIED.with(|c| c.borrow_mut().take_if(|c| c.text == text))?;
    Some(Line { sender: carried.sender, index: carried.index, signature: carried.signature, text: carried.text, stamp: carried.stamp, salt: carried.salt, seen: carried.seen, name: name.to_owned(), kind, target })
}

/// The message in a command that a game signs: what follows the command's word (and, in a
/// whisper, whom it is to), exactly as it was typed.
pub fn message_in(command: &str) -> Option<&str> {
    let (word, rest) = command.split_once(' ')?;
    match word.trim_start_matches("minecraft:") {
        "say" | "me" | "teammsg" | "tm" => Some(rest),
        "msg" | "tell" | "w" => {
            // A selector's brackets may hold spaces.
            let end = if rest.starts_with('@') && rest[..rest.find(' ').unwrap_or(rest.len())].contains('[') { rest.find("] ")? + 1 } else { rest.find(' ')? };
            Some(&rest[end + 1..])
        }
        _ => None,
    }
}

/// Something sent to everyone that only games that check signatures can take as it is.
pub enum Said {
    /// Something a player said, unsigned: for all who want to see chat.
    Plain,
    /// A player's key (the frame holds it): other games are not sent it.
    Key,
    /// A signed message: each game is sent its own packing of it, and other games the
    /// frame, which holds the same words unsigned.
    Line(Line),
}

/// What one game has been sent: how many signed messages, and the signatures it remembers.
#[derive(Default)]
pub struct Heard {
    count: i32,
    kept: Vec<Option<Signature>>,
    pub seen: Seen,
}

impl Heard {
    /// Packs a signed message for this game and counts it as sent.
    pub fn hear(&mut self, line: &Line, out: &mut Vec<u8>) -> Result<(), titan_protocol::ProtocolError> {
        let seen = line.seen.iter().map(|s| self.kept.iter().position(|k| k.as_ref() == Some(s)).map_or(SeenSignature::Full(s), |at| SeenSignature::Kept(at as i32))).collect();
        titan_protocol::encode_typed(
            out,
            &PlayerChat {
                global_index: self.count,
                sender: line.sender,
                index: line.index,
                signature: &line.signature,
                text: &line.text,
                timestamp_millis: line.stamp,
                salt: line.salt,
                seen,
                chat_type: crate::config_data::registry_entry_id("chat_type", line.kind).unwrap_or(0),
                name: &line.name,
                target: line.target.as_deref(),
            },
        )?;
        self.count += 1;
        self.keep(&line.seen, &line.signature);
        self.seen.sent(&line.signature);
        Ok(())
    }

    /// The game remembers a message's signature and those it names, newest first, and so
    /// does the server, in step with it.
    fn keep(&mut self, seen: &[Signature], signature: &Signature) {
        if self.kept.is_empty() {
            self.kept.resize(KEPT, None);
        }
        let new: Vec<Signature> = seen.iter().chain(std::iter::once(signature)).cloned().collect();
        let mut queue: VecDeque<Signature> = new.iter().cloned().collect();
        for slot in &mut self.kept {
            let Some(newest) = queue.pop_back() else { break };
            if let Some(old) = slot.replace(newest) {
                if !new.contains(&old) {
                    queue.push_front(old);
                }
            }
        }
    }
}

/// The account service's keys, with which it signs players' keys.
struct Service {
    keys: Option<Arc<Vec<Vec<u8>>>>,
    asked: Option<std::time::Instant>,
}

static SERVICE: Mutex<Service> = Mutex::new(Service { keys: None, asked: None });

/// The account service's keys, if they have been fetched. If not, they are asked for in the
/// background (again every few minutes while the service does not answer).
pub fn service_keys() -> Arc<Vec<Vec<u8>>> {
    let mut service = SERVICE.lock().unwrap_or_else(|e| e.into_inner());
    if service.keys.is_none() && service.asked.is_none_or(|at| at.elapsed().as_secs() > 300) {
        service.asked = Some(std::time::Instant::now());
        fetch();
    }
    service.keys.clone().unwrap_or_default()
}

#[cfg(all(feature = "online", not(test)))]
fn fetch() {
    std::thread::spawn(|| {
        let agent = ureq::AgentBuilder::new().timeout(std::time::Duration::from_secs(10)).build();
        let keys = agent.get("https://api.minecraftservices.com/publickeys").call().ok().and_then(|r| r.into_string().ok()).map(|body| keys_in(&body)).unwrap_or_default();
        if keys.is_empty() {
            tracing::warn!("The account service's keys could not be fetched: chat goes out unsigned for now");
        } else {
            SERVICE.lock().unwrap_or_else(|e| e.into_inner()).keys = Some(Arc::new(keys));
        }
    });
}

#[cfg(not(all(feature = "online", not(test))))]
fn fetch() {}

/// A key more that players' keys may be signed with: a made-up account service's.
#[cfg(test)]
pub fn trust_service_key(key: Vec<u8>) {
    let mut service = SERVICE.lock().unwrap_or_else(|e| e.into_inner());
    let mut keys = service.keys.as_deref().cloned().unwrap_or_default();
    keys.push(key);
    service.keys = Some(Arc::new(keys));
}

/// The keys in the account service's answer: those it signs players' keys with.
fn keys_in(body: &str) -> Vec<Vec<u8>> {
    let Ok(json) = serde_json::from_str::<serde_json::Value>(body) else { return Vec::new() };
    let keys = json["playerCertificateKeys"].as_array().map(|a| a.as_slice()).unwrap_or_default();
    keys.iter().filter_map(|key| key["publicKey"].as_str()).filter_map(from_base64).collect()
}

fn from_base64(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len() * 3 / 4);
    let (mut bits, mut held) = (0u32, 0u32);
    for c in text.bytes().filter(|c| !c.is_ascii_whitespace() && *c != b'=') {
        let six = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            _ => return None,
        };
        held = held << 6 | u32::from(six);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((held >> bits) as u8);
        }
    }
    Some(out)
}

/// The time now, as the game's messages are stamped.
pub fn now_millis() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A player's game, as far as chat goes: it signs what it says, remembers what it is
    /// sent and says what it has shown, by the game's own rules (written out apart from the
    /// server's side above, so each checks the other).
    pub struct Game {
        pub player: Uuid,
        signer: &'static crypto::Signer,
        pub session: ChatSession,
        index: i32,
        /// The signed messages shown, oldest first, and whether each has been spoken of.
        shown: Vec<Option<Signature>>,
        /// How many have left the window since the server was last told.
        moved: i32,
        kept: Vec<Option<Signature>>,
        next_global: i32,
        /// What was read from the server: (sender, words).
        pub read: Vec<(Uuid, String)>,
    }

    /// A made-up account service, trusted by the tests' server.
    pub fn service() -> &'static crypto::Signer {
        static SERVICE: std::sync::OnceLock<crypto::Signer> = std::sync::OnceLock::new();
        SERVICE.get_or_init(|| {
            let signer = crypto::Signer::generate(1024).unwrap();
            trust_service_key(signer.public_der.clone());
            signer
        })
    }

    impl Game {
        pub fn new(player: Uuid) -> Self {
            // (Keys are slow to make, so the tests' games share one.)
            static KEY: std::sync::OnceLock<crypto::Signer> = std::sync::OnceLock::new();
            let signer = KEY.get_or_init(|| crypto::Signer::generate(2048).unwrap());
            let expires_millis = now_millis() + 3_600_000;
            let mut signed = player.as_bytes().to_vec();
            signed.extend_from_slice(&expires_millis.to_be_bytes());
            signed.extend_from_slice(&signer.public_der);
            let session = ChatSession { id: Uuid::new_v4(), expires_millis, key: signer.public_der.clone(), key_signature: service().sign_sha1(&signed) };
            Self { player, signer, session, index: 0, shown: vec![None; WINDOW], moved: 0, kept: vec![None; KEPT], next_global: 0, read: Vec::new() }
        }

        /// What the game tells the server it has seen, with the signatures themselves.
        fn seen(&mut self) -> (SeenUpdate, Vec<Signature>) {
            let window = &self.shown[self.shown.len() - WINDOW..];
            let mut shown = 0;
            let mut list = Vec::new();
            for (i, s) in window.iter().enumerate() {
                if let Some(s) = s {
                    shown |= 1 << i;
                    list.push(s.clone());
                }
            }
            let update = SeenUpdate { offset: std::mem::take(&mut self.moved), shown, checksum: checksum(&list) };
            (update, list)
        }

        /// Signs a message: the bytes of the packet the game sends, after its number.
        pub fn say(&mut self, text: &str) -> Vec<u8> {
            self.packet(text, text, true)
        }

        /// A message from a game with no key.
        pub fn say_unsigned(&mut self, text: &str) -> Vec<u8> {
            self.packet(text, text, false)
        }

        /// Other words sent under a signature than those signed.
        pub fn forge(&mut self, signed: &str, sent: &str) -> Vec<u8> {
            self.packet(signed, sent, true)
        }

        /// A command whose message the game signs (`msg Bob hello`): the packet's bytes.
        pub fn command(&mut self, command: &str) -> Vec<u8> {
            use titan_protocol::WriteExt;
            let (update, seen) = self.seen();
            let (stamp, salt) = (now_millis(), 78);
            let signature = self.signer.sign_sha256(&signed_bytes(self.player, self.session.id, self.index, salt, stamp, message_in(command).unwrap(), &seen));
            self.index += 1;
            let mut out = Vec::new();
            out.write_string(command);
            out.write_i64(stamp);
            out.write_i64(salt);
            out.write_varint(1);
            out.write_string("message");
            out.write_bytes(&signature);
            out.write_varint(update.offset);
            out.write_bytes(&update.shown.to_le_bytes()[..3]);
            out.write_u8(update.checksum);
            out
        }

        /// How far the window has moved on since the server was last told, to tell it now.
        pub fn ack(&mut self) -> i32 {
            std::mem::take(&mut self.moved)
        }

        fn packet(&mut self, signed: &str, sent: &str, sign: bool) -> Vec<u8> {
            use titan_protocol::WriteExt;
            let (update, seen) = self.seen();
            let (stamp, salt) = (now_millis(), 77);
            let mut out = Vec::new();
            out.write_string(sent);
            out.write_i64(stamp);
            out.write_i64(salt);
            out.write_bool(sign);
            if sign {
                out.write_bytes(&self.signer.sign_sha256(&signed_bytes(self.player, self.session.id, self.index, salt, stamp, signed, &seen)));
                self.index += 1;
            }
            out.write_varint(update.offset);
            out.write_bytes(&update.shown.to_le_bytes()[..3]);
            out.write_u8(update.checksum);
            out
        }

        /// Takes a signed message from the server (a Player Chat packet's bytes after its
        /// number), checking everything the game checks. `key_of` gives a sender's session.
        pub fn hear(&mut self, packet: &[u8], key_of: &dyn Fn(Uuid) -> Option<ChatSession>) -> Result<(), String> {
            let mut r = titan_protocol::Reader::new(packet);
            let e = |e: titan_protocol::ProtocolError| e.to_string();
            let global = r.read_varint().map_err(e)?;
            if global != self.next_global {
                return Err(format!("message {global} came when {} was due", self.next_global));
            }
            self.next_global += 1;
            let sender = r.read_uuid().map_err(e)?;
            let index = r.read_varint().map_err(e)?;
            if !r.read_bool().map_err(e)? {
                return Err("no signature".to_owned());
            }
            let signature: Signature = r.read_bytes(256).map_err(e)?.into();
            let text = r.read_string(256).map_err(e)?;
            let stamp = r.read_i64().map_err(e)?;
            let salt = r.read_i64().map_err(e)?;
            let mut seen = Vec::new();
            for _ in 0..r.read_varint().map_err(e)? {
                let place = r.read_varint().map_err(e)? - 1;
                seen.push(if place == -1 { r.read_bytes(256).map_err(e)?.into() } else { self.kept.get(place as usize).cloned().flatten().ok_or("a signature the game does not remember")? });
            }
            if r.read_bool().map_err(e)? {
                return Err("unsigned words in its place".to_owned());
            }
            if r.read_varint().map_err(e)? != 0 {
                return Err("filtered".to_owned());
            }
            // (The rest is the chat type and the name.)
            // The game remembers the signatures, as the server does.
            let new: Vec<Signature> = seen.iter().chain(std::iter::once(&signature)).cloned().collect();
            let mut queue: VecDeque<Signature> = new.iter().cloned().collect();
            for slot in &mut self.kept {
                let Some(newest) = queue.pop_back() else { break };
                if let Some(old) = slot.replace(newest) {
                    if !new.contains(&old) {
                        queue.push_front(old);
                    }
                }
            }
            let session = key_of(sender).ok_or("the sender has no key")?;
            if !crypto::signed_sha256(&session.key, &signed_bytes(sender, session.id, index, salt, stamp, &text, &seen), &signature) {
                return Err(format!("the signature on '{text}' does not hold"));
            }
            self.shown.push(Some(signature));
            self.moved += 1;
            self.read.push((sender, text));
            Ok(())
        }
    }

    fn signature(n: u8) -> Signature {
        vec![n; 256].into()
    }

    #[test]
    fn what_a_game_says_it_has_seen_is_checked_against_what_it_was_sent() {
        let mut seen = Seen::default();
        assert_eq!(seen.update(SeenUpdate::default()).unwrap().len(), 0);
        assert!(seen.move_on(1).is_err(), "nothing was sent");
        seen.sent(&signature(1));
        seen.sent(&signature(2));
        // Both have come into the window, and the game has shown them.
        let both = [signature(1), signature(2)];
        let update = SeenUpdate { offset: 2, shown: 0b11 << 18, checksum: checksum(&both) };
        assert_eq!(seen.update(update).unwrap(), both);
        // Said again, nothing new: the same.
        assert_eq!(seen.update(SeenUpdate { offset: 0, ..update }).unwrap(), both);
        // A wrong sum, one never sent, and one shown before and now passed over.
        assert!(seen.update(SeenUpdate { offset: 0, shown: 0b11 << 18, checksum: 99 }).is_err());
        assert!(seen.update(SeenUpdate { offset: 0, shown: 0b111 << 17, checksum: 0 }).is_err());
        assert!(seen.update(SeenUpdate { offset: 0, shown: 0b01 << 18, checksum: 0 }).is_err());
        assert!(Seen::default().update(SeenUpdate { offset: 0, shown: 1 << 20, checksum: 0 }).is_err());
        // One sent and never shown may be passed over, but not shown afterwards.
        let mut seen = Seen::default();
        seen.sent(&signature(3));
        assert_eq!(seen.update(SeenUpdate { offset: 1, shown: 0, checksum: 0 }).unwrap().len(), 0);
        assert!(seen.update(SeenUpdate { offset: 0, shown: 1 << 19, checksum: 0 }).is_err());
    }

    #[test]
    fn the_sum_is_javas() {
        // Arrays.hashCode of 256 zero bytes is 31^256 (as an int): 1 + ... folded by hand.
        let zero = (0..256).fold(1i32, |h, _| h.wrapping_mul(31));
        let expect = 1i32.wrapping_mul(31).wrapping_add(zero) as u8;
        assert_eq!(checksum(&[signature(0)]), if expect == 0 { 1 } else { expect });
        assert_eq!(checksum(&[]), 1);
        // Bytes count as signed, as Java's do.
        let high = (0..256).fold(1i32, |h, _| h.wrapping_mul(31).wrapping_add(-1));
        assert_eq!(checksum(&[signature(255)]), match 31i32.wrapping_add(high) as u8 { 0 => 1, o => o });
    }

    #[test]
    fn a_chain_takes_each_message_once_and_in_its_place() {
        let player = Uuid::new_v4();
        let mut game = Game::new(player);
        let mut chain = Chain::new(player, game.session.clone());
        assert!(key_is_theirs(&chain.session, player, &service_keys()));
        assert!(!key_is_theirs(&chain.session, Uuid::new_v4(), &service_keys()), "somebody else's key");
        let now = now_millis();
        let sign = |game: &mut Game, index: i32, text: &str, stamp: i64| game.signer.sign_sha256(&signed_bytes(player, game.session.id, index, 5, stamp, text, &[]));
        let first = sign(&mut game, 0, "one", now);
        assert_eq!(chain.take(&first, "one", now, 5, &[], now), Ok(0));
        // A command's signed argument takes a place too.
        chain.pass(now);
        let third = sign(&mut game, 2, "three", now);
        assert_eq!(chain.take(&third, "three", now, 5, &[], now), Ok(2));
        // Said twice, or other words under the signature: the chain is broken for good.
        assert_eq!(chain.take(&third, "three", now, 5, &[], now), Err(Broken::Signature));
        let fourth = sign(&mut game, 3, "four", now);
        assert_eq!(chain.take(&fourth, "four", now, 5, &[], now), Err(Broken::Chain));
        // A stamp from before the last, and a key past its time.
        let mut chain = Chain::new(player, game.session.clone());
        assert_eq!(chain.take(&first, "one", now, 5, &[], now), Ok(0));
        assert_eq!(chain.take(&first, "one", now - 5, 5, &[], now), Err(Broken::OutOfOrder));
        let mut chain = Chain::new(player, game.session.clone());
        assert_eq!(chain.take(&first, "one", now, 5, &[], game.session.expires_millis + 1), Err(Broken::Expired));
    }

    #[test]
    fn games_are_sent_signatures_in_full_once_and_by_their_place_after() {
        let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
        let mut heard = Heard::default();
        let line = |sender, n: u8, seen: Vec<Signature>| Line { sender, index: i32::from(n), signature: signature(n), text: format!("m{n}"), stamp: 1, salt: 2, seen, name: "A".into(), kind: "chat", target: None };
        let packed = |heard: &mut Heard, line: &Line| {
            let mut out = Vec::new();
            heard.hear(line, &mut out).unwrap();
            out
        };
        let first = packed(&mut heard, &line(a, 1, vec![]));
        // The second names the first, which the game remembers at place 0.
        let second = packed(&mut heard, &line(b, 2, vec![signature(1)]));
        assert!(second.len() < first.len() + 8, "one byte for the place, not 256 again");
        // The newest is first among those remembered.
        assert_eq!(heard.kept[0], Some(signature(2)));
        assert_eq!(heard.kept[1], Some(signature(1)));
        assert_eq!(heard.seen.len(), WINDOW + 2);
        assert_eq!(heard.count, 2);
        // More than are remembered: the oldest fall away.
        for n in 3..=200 {
            packed(&mut heard, &line(a, n, vec![]));
        }
        assert_eq!(heard.kept[0], Some(signature(200)));
        assert!(!heard.kept.contains(&Some(signature(1))));
        assert_eq!(heard.kept.len(), KEPT);
    }

    /// The game's own classes were run through a made-up conversation, and what they made
    /// of it written down (`data/signed_chat_test.txt`): the sums, what signatures are made
    /// over, which signatures a game remembers where, and what the game's server takes of
    /// what a game says it has seen. This must make the same of all of it.
    #[test]
    fn it_all_goes_as_the_games_own_classes_have_it() {
        let made = |n: i32| -> Signature { (0..256).map(|i| (n * 31 + i * 7 + (n >> 3)) as u8).collect::<Vec<u8>>().into() };
        let list = |text: &str| -> Vec<i32> { text.trim_matches(['[', ']']).split(',').filter(|n| !n.is_empty()).map(|n| n.parse().unwrap()).collect() };
        let hex = |text: &str| -> Vec<u8> { (0..text.len() / 2).map(|i| u8::from_str_radix(&text[i * 2..i * 2 + 2], 16).unwrap()).collect() };
        let mut heard = Heard::default();
        let mut seen = Seen::default();
        let mut counts = [0; 6];
        for line in include_str!("../data/signed_chat_test.txt").lines() {
            let words: Vec<&str> = line.split(' ').collect();
            match words[0] {
                "sum" => {
                    let signatures: Vec<Signature> = list(words[1]).into_iter().map(made).collect();
                    assert_eq!(i32::from(checksum(&signatures)), words[2].parse::<i32>().unwrap(), "{line}");
                    counts[0] += 1;
                }
                "signed" => {
                    let text = String::from_utf8(hex(words[6].trim_end_matches('x'))).unwrap();
                    let seen: Vec<Signature> = list(words[7]).into_iter().map(made).collect();
                    let ours = signed_bytes(words[1].parse().unwrap(), words[2].parse().unwrap(), words[3].parse().unwrap(), words[4].parse().unwrap(), words[5].parse().unwrap(), &text, &seen);
                    assert_eq!(ours, hex(words[8]), "{}", &line[..120]);
                    counts[1] += 1;
                }
                "keep" => {
                    let named: Vec<Signature> = list(words[1]).into_iter().map(made).collect();
                    let places: Vec<i32> = named.iter().map(|s| heard.kept.iter().position(|k| k.as_ref() == Some(s)).map_or(-1, |p| p as i32)).collect();
                    assert_eq!(places, list(words[3]), "{line}");
                    heard.keep(&named, &made(words[2].parse().unwrap()));
                    counts[2] += 1;
                }
                "fresh" => seen = Seen::default(),
                "sent" => seen.sent(&made(words[1].parse().unwrap())),
                "update" => {
                    let update = SeenUpdate { offset: words[1].parse().unwrap(), shown: words[2].parse().unwrap(), checksum: words[3].parse().unwrap() };
                    let expect: Vec<Signature> = list(words[4]).into_iter().map(made).collect();
                    assert_eq!(seen.update(update).map_err(|e| format!("{e}: {line}")), Ok(expect), "{line}");
                    counts[3] += 1;
                }
                "ack" => {
                    seen.move_on(words[1].parse().unwrap()).unwrap();
                    counts[4] += 1;
                }
                "try" => {
                    let update = SeenUpdate { offset: words[1].parse().unwrap(), shown: words[2].parse().unwrap(), checksum: words[3].parse().unwrap() };
                    assert_eq!(seen.update(update).is_ok(), words[4] == "ok", "{line}");
                    counts[5] += 1;
                }
                other => panic!("{other}"),
            }
        }
        assert!(counts.iter().all(|n| *n >= 12), "{counts:?}");
    }

    /// The game's own code made a key, had a made-up account service sign it, and signed
    /// three messages in a row with it (`data/signed_chat_keys_test.txt` holds the packets
    /// it would send). Its key is found to be its player's, and each message is taken.
    #[test]
    fn what_the_games_own_code_signs_is_taken() {
        use titan_protocol::packets::play::{ChatMessage, ChatSessionUpdate, PlayerChatSessions};
        use titan_protocol::Decode;
        let hex = |text: &str| -> Vec<u8> { (0..text.len() / 2).map(|i| u8::from_str_radix(&text[i * 2..i * 2 + 2], 16).unwrap()).collect() };
        let lines: Vec<(&str, &str)> = include_str!("../data/signed_chat_keys_test.txt").lines().map(|l| l.split_once(' ').unwrap()).collect();
        let service = hex(lines[0].1);
        let player: Uuid = lines[1].1.parse().unwrap();
        let session = ChatSessionUpdate::decode(&mut titan_protocol::Reader::new(&hex(lines[2].1))).unwrap().session;
        assert!(key_is_theirs(&session, player, std::slice::from_ref(&service)));
        assert!(!key_is_theirs(&session, Uuid::nil(), std::slice::from_ref(&service)));
        assert!(!key_is_theirs(&ChatSession { expires_millis: session.expires_millis + 1, ..session.clone() }, player, &[service]));

        let mut chain = Chain::new(player, session.clone());
        let mut heard = Heard::default();
        let mut sent = Vec::new();
        titan_protocol::encode_typed(&mut sent, &PlayerChatSessions { players: vec![(player, session)] }).unwrap();
        let mut told = vec![sent];
        for (i, (_, packet)) in lines[3..].iter().enumerate() {
            let chat = ChatMessage::decode(&mut titan_protocol::Reader::new(&hex(packet))).unwrap();
            let seen = heard.seen.update(chat.seen).unwrap();
            assert_eq!(seen.len(), i, "it has shown its own messages before this one");
            let signature = chat.signature.unwrap();
            // Other words under the signature would not do (tried on a chain of its own).
            let mut other = Chain { session: chain.session.clone(), ..Chain::new(player, (*chain.session).clone()) };
            other.next = chain.next;
            assert_eq!(other.take(&signature, "other words", chat.timestamp_millis, chat.salt, &seen, 0), Err(Broken::Signature));
            assert_eq!(chain.take(&signature, &chat.message, chat.timestamp_millis, chat.salt, &seen, chat.timestamp_millis), Ok(i as i32));
            // It goes back to the game that said it, among everyone.
            let line = Line { sender: player, index: i as i32, signature: signature.into(), text: chat.message, stamp: chat.timestamp_millis, salt: chat.salt, seen, name: if i == 1 { "\u{a7}cRed\u{a7}r Anna".into() } else { "Anna".into() }, kind: if i == 2 { "msg_command_outgoing" } else { "chat" }, target: (i == 2).then(|| "Bob".to_owned()) };
            let mut sent = Vec::new();
            heard.hear(&line, &mut sent).unwrap();
            told.push(sent);
        }
        assert_eq!(told.len(), 4);
        // (For reading back with the game's own code, by hand: see the scratch harness.)
        if let Ok(path) = std::env::var("TITAN_CHAT_OUT") {
            let text: String = told.iter().map(|p| p.iter().map(|b| format!("{b:02x}")).collect::<String>() + "\n").collect();
            std::fs::write(path, text).unwrap();
        }
    }

    #[test]
    fn the_message_in_a_command_is_what_the_game_signs() {
        assert_eq!(message_in("say hello  there"), Some("hello  there"));
        assert_eq!(message_in("minecraft:me waves"), Some("waves"));
        assert_eq!(message_in("msg Bob psst, you"), Some("psst, you"));
        assert_eq!(message_in("tell @a[name=\"Bob B\", limit=1] hi all"), Some("hi all"));
        assert_eq!(message_in("w @p hi"), Some("hi"));
        assert_eq!(message_in("tm go left"), Some("go left"));
        assert_eq!(message_in("msg Bob"), None);
        assert_eq!(message_in("kick Bob for nothing"), None);
        assert_eq!(message_in("say"), None);
    }

    #[test]
    fn the_account_services_answer_is_read() {
        let body = r#"{"profilePropertyKeys":[{"publicKey":"AAEC"}],"playerCertificateKeys":[{"publicKey":"AQID"},{"publicKey":"/+8="}]}"#;
        assert_eq!(keys_in(body), vec![vec![1, 2, 3], vec![0xff, 0xef]]);
        assert!(keys_in("not json").is_empty());
    }
}
