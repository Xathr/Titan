//! Who is online, and how the server talks to everyone at once.
//!
//! Packets meant for all players (chat, the player list, the clock) are
//! encoded once into a [`Frame`] and fanned out through a broadcast channel;
//! each connection just copies the shared bytes to its socket.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};

use titan_protocol::packets::play::{
    PlayerInfoRemove, PlayerInfoUpdate, PlayerListEntry, SystemChat,
};
use titan_protocol::{Encode, Packet, encode_typed};
use tokio::sync::{Notify, broadcast};
use tracing::info;
use uuid::Uuid;

/// A complete, ready-to-send packet frame shared between connections.
pub type Frame = Arc<[u8]>;

/// How many undelivered frames a connection may fall behind before it is
/// disconnected rather than allowed to hold memory.
const BACKLOG: usize = 256;

/// Encodes `packet` once for sharing.
pub fn frame<P: Packet + Encode>(packet: &P) -> Frame {
    let mut out = Vec::new();
    encode_typed(&mut out, packet).expect("broadcast packets are small");
    out.into()
}

#[derive(Debug, PartialEq, Eq)]
pub enum JoinError {
    Full(usize),
    AlreadyOnline,
}

struct Member {
    name: String,
    game_mode: i32,
    /// True once the player is in the world and visible to others.
    announced: bool,
}

pub struct Players {
    members: Mutex<HashMap<Uuid, Member>>,
    tx: broadcast::Sender<Frame>,
    wake: Notify,
    max: usize,
}

impl Players {
    pub fn new(max: usize) -> Self {
        Self { members: Mutex::default(), tx: broadcast::channel(BACKLOG).0, wake: Notify::new(), max }
    }

    fn members(&self) -> MutexGuard<'_, HashMap<Uuid, Member>> {
        // A panic elsewhere must not take the whole player list down with it.
        self.members.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Players in the world, as shown in the server list.
    pub fn online(&self) -> u32 {
        self.members().values().filter(|m| m.announced).count() as u32
    }

    /// Names of the players in the world.
    pub fn names(&self) -> Vec<String> {
        let mut names: Vec<_> =
            self.members().values().filter(|m| m.announced).map(|m| m.name.clone()).collect();
        names.sort_unstable_by_key(|n| n.to_lowercase());
        names
    }

    pub fn max(&self) -> usize {
        self.max
    }

    pub fn is_empty(&self) -> bool {
        self.members().is_empty()
    }

    /// Receives every broadcast from now on.
    pub fn subscribe(&self) -> broadcast::Receiver<Frame> {
        self.tx.subscribe()
    }

    pub fn broadcast(&self, frame: Frame) {
        // Fails only when nobody is listening, which is fine.
        let _ = self.tx.send(frame);
    }

    /// Resolves once at least one player is connected.
    pub async fn wait_for_players(&self) {
        while self.is_empty() {
            self.wake.notified().await;
        }
    }

    /// Claims a place for a player who is logging in. The place is released
    /// when the returned slot is dropped.
    pub fn reserve(&self, uuid: Uuid, name: &str) -> Result<PlayerSlot<'_>, JoinError> {
        let mut members = self.members();
        if members.contains_key(&uuid) {
            return Err(JoinError::AlreadyOnline);
        }
        if members.len() >= self.max {
            return Err(JoinError::Full(self.max));
        }
        members.insert(uuid, Member { name: name.to_owned(), game_mode: 1, announced: false });
        drop(members);
        self.wake.notify_one();
        Ok(PlayerSlot { players: self, uuid, name: name.to_owned() })
    }
}

/// A player's place on the server, held from login until disconnect.
pub struct PlayerSlot<'a> {
    players: &'a Players,
    uuid: Uuid,
    name: String,
}

impl PlayerSlot<'_> {
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Makes the player visible: tells everyone they joined and returns the
    /// players who were already there.
    ///
    /// Call [`Players::subscribe`] first so the announcement reaches this
    /// player's own connection too.
    pub fn announce(&self) -> Vec<PlayerListEntry> {
        let mut members = self.players.members();
        let others = members
            .iter()
            .filter(|(id, m)| m.announced && **id != self.uuid)
            .map(|(id, m)| PlayerListEntry { uuid: *id, name: m.name.clone(), game_mode: m.game_mode })
            .collect();
        let me = members.get_mut(&self.uuid).expect("slot is reserved");
        me.announced = true;
        let entry = PlayerListEntry { uuid: self.uuid, name: self.name.clone(), game_mode: me.game_mode };
        // Sent while the lock is held so no join or leave can slip in between
        // the snapshot above and this announcement.
        self.players.broadcast(frame(&PlayerInfoUpdate { players: vec![entry] }));
        self.players.broadcast(frame(&SystemChat::colored(
            format!("{} joined the game", self.name),
            "yellow",
        )));
        others
    }
}

impl Drop for PlayerSlot<'_> {
    fn drop(&mut self) {
        let mut members = self.players.members();
        let announced = members.remove(&self.uuid).is_some_and(|m| m.announced);
        if announced {
            info!(name = %self.name, "left the game");
            self.players.broadcast(frame(&PlayerInfoRemove { players: vec![self.uuid] }));
            self.players.broadcast(frame(&SystemChat::colored(
                format!("{} left the game", self.name),
                "yellow",
            )));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(n: u128) -> Uuid {
        Uuid::from_u128(n)
    }

    #[test]
    fn duplicate_and_full_are_refused() {
        let players = Players::new(2);
        let a = players.reserve(id(1), "A").unwrap();
        assert_eq!(players.reserve(id(1), "A").err(), Some(JoinError::AlreadyOnline));
        let _b = players.reserve(id(2), "B").unwrap();
        assert_eq!(players.reserve(id(3), "C").err(), Some(JoinError::Full(2)));
        drop(a);
        assert!(players.reserve(id(3), "C").is_ok(), "a freed place can be reused");
    }

    #[test]
    fn only_announced_players_are_online() {
        let players = Players::new(4);
        let a = players.reserve(id(1), "Bob").unwrap();
        let b = players.reserve(id(2), "alice").unwrap();
        assert_eq!(players.online(), 0, "logging in is not the same as being in the world");
        let _rx = players.subscribe();
        assert!(a.announce().is_empty());
        assert_eq!(b.announce().len(), 1, "the second player sees the first");
        assert_eq!(players.online(), 2);
        assert_eq!(players.names(), ["alice", "Bob"], "sorted ignoring case");
    }

    #[tokio::test]
    async fn announcements_reach_subscribers_in_order() {
        let players = Players::new(4);
        let mut rx = players.subscribe();
        let a = players.reserve(id(1), "Ann").unwrap();
        a.announce();
        assert_eq!(rx.recv().await.unwrap()[1], PlayerInfoUpdate::ID as u8);
        assert_eq!(rx.recv().await.unwrap()[1], SystemChat::ID as u8);
        drop(a);
        assert_eq!(rx.recv().await.unwrap()[1], PlayerInfoRemove::ID as u8);
        assert_eq!(rx.recv().await.unwrap()[1], SystemChat::ID as u8);
        assert!(players.is_empty());
    }

    #[test]
    fn leaving_before_joining_the_world_is_silent() {
        let players = Players::new(4);
        let mut rx = players.subscribe();
        drop(players.reserve(id(1), "Ghost").unwrap());
        assert!(rx.try_recv().is_err());
    }
}
