//! State shared by every connection.

use std::sync::atomic::{AtomicI32, AtomicU32, Ordering};
use std::time::Duration;

use crate::config::Config;
use crate::config_data::{ConfigData, registry_entry_id};
use crate::world::FlatWorld;

/// Timing of the play-state keep-alive exchange.
#[derive(Debug, Clone, Copy)]
pub struct PlayTiming {
    /// How often a keep-alive is sent.
    pub keep_alive_interval: Duration,
    /// How long a client may leave a keep-alive unanswered before being kicked.
    pub keep_alive_timeout: Duration,
}

impl Default for PlayTiming {
    fn default() -> Self {
        Self {
            keep_alive_interval: Duration::from_secs(10),
            keep_alive_timeout: Duration::from_secs(25),
        }
    }
}

pub struct Shared {
    pub config: Config,
    pub config_data: ConfigData,
    pub world: FlatWorld,
    pub timing: PlayTiming,
    /// Index of the overworld in the `dimension_type` registry.
    pub overworld_type: i32,
    online: AtomicU32,
    next_entity_id: AtomicI32,
}

impl Shared {
    pub fn new(config: Config, timing: PlayTiming) -> Self {
        let config_data = ConfigData::load().expect("embedded registry data is valid");
        let biome = registry_entry_id("worldgen/biome", "plains").expect("plains biome exists");
        let overworld_type =
            registry_entry_id("dimension_type", "overworld").expect("overworld dimension exists");
        Self {
            config,
            config_data,
            world: FlatWorld::new(biome),
            timing,
            overworld_type,
            online: AtomicU32::new(0),
            next_entity_id: AtomicI32::new(1),
        }
    }

    pub fn online(&self) -> u32 {
        self.online.load(Ordering::Relaxed)
    }

    pub fn next_entity_id(&self) -> i32 {
        self.next_entity_id.fetch_add(1, Ordering::Relaxed)
    }

    /// Counts a player as online until the returned guard is dropped.
    pub fn join(&self) -> OnlineGuard<'_> {
        self.online.fetch_add(1, Ordering::Relaxed);
        OnlineGuard(self)
    }
}

pub struct OnlineGuard<'a>(&'a Shared);

impl Drop for OnlineGuard<'_> {
    fn drop(&mut self) {
        self.0.online.fetch_sub(1, Ordering::Relaxed);
    }
}
