//! Firework rockets that boost a gliding player.
//!
//! A rocket used while gliding is fired from the player and pulls them along
//! (their own game works out the pull, as the game's does), then goes off.

use std::sync::Mutex;

use titan_protocol::packets::play::{DataEntry, EntityEvent, ItemEntityData, RemoveEntities, SetEntityData, SpawnObject};

use crate::players::frame;
use crate::state::Shared;

const FIREWORK: i32 = 54;

struct Rocket {
    id: i32,
    life: u32,
}

#[derive(Default)]
pub struct Rockets(Mutex<Vec<Rocket>>);

impl Rockets {
    /// A firework rocket fired by a gliding player: it pulls them along for a while.
    pub fn boost(&self, shared: &Shared, rider: i32, at: (f64, f64, f64), rocket: &[u8]) {
        let id = shared.next_entity_id();
        shared.players.broadcast(frame(&SpawnObject { entity_id: id, uuid: uuid::Uuid::new_v4(), kind: FIREWORK, x: at.0, y: at.1, z: at.2, data: 0, velocity: (0.0, 0.0, 0.0), yaw: 0.0, pitch: 0.0 }));
        shared.players.broadcast(frame(&ItemEntityData { entity_id: id, stack: rocket.to_vec() }));
        shared.players.broadcast(frame(&SetEntityData { entity_id: id, entries: vec![DataEntry::OptionalUnsigned(9, Some(rider))] }));
        if let Some(sound) = crate::sounds::id("entity.firework_rocket.launch") {
            shared.players.broadcast_near(frame(&titan_protocol::packets::play::Sound { sound, source: titan_protocol::packets::play::sound_source::BLOCKS, pos: at, volume: 1.0, pitch: 1.0 }), at.0.floor() as i32, at.2.floor() as i32);
        }
        // One flight's worth (the plain rocket's) and a little.
        let life = 20 + (shared.drops.roll() * 12.0) as u32;
        self.0.lock().unwrap_or_else(|e| e.into_inner()).push(Rocket { id, life });
    }

    pub fn tick(&self, shared: &Shared) {
        let mut rockets = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if rockets.is_empty() {
            return;
        }
        let mut gone = Vec::new();
        for r in rockets.iter_mut() {
            r.life = r.life.saturating_sub(1);
            if r.life == 0 {
                shared.players.broadcast(frame(&EntityEvent { entity_id: r.id, event: 17 }));
                gone.push(r.id);
            }
        }
        rockets.retain(|r| r.life > 0);
        drop(rockets);
        if !gone.is_empty() {
            shared.players.broadcast(frame(&RemoveEntities { entity_ids: gone }));
        }
    }
}
