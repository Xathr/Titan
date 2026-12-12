//! State shared by every connection.

use std::sync::atomic::{AtomicI32, AtomicI64, Ordering};
use std::time::Duration;

use crate::config::Config;
use crate::config_data::{ConfigData, registry_entry_id};
use crate::players::{Frame, Players, frame};
use crate::world::{EditError, World, WorldBlocks};
use titan_protocol::packets::play::{BlockUpdate, SetTime};

/// Time of day when the world is first created: early morning.
const START_CLOCK_TICKS: i64 = 1000;

/// Timing of the play-state keep-alive exchange.
#[derive(Debug, Clone, Copy)]
pub struct PlayTiming {
    /// Length of one server tick.
    pub tick_interval: Duration,
    /// How often a keep-alive is sent.
    pub keep_alive_interval: Duration,
    /// How long a client may leave a keep-alive unanswered before being kicked.
    pub keep_alive_timeout: Duration,
}

impl Default for PlayTiming {
    fn default() -> Self {
        Self {
            tick_interval: Duration::from_millis(50),
            keep_alive_interval: Duration::from_secs(10),
            keep_alive_timeout: Duration::from_secs(25),
        }
    }
}

pub struct Shared {
    pub config: Config,
    pub config_data: ConfigData,
    pub world: World,
    pub timing: PlayTiming,
    /// Index of the overworld in the `dimension_type` registry.
    pub overworld_type: i32,
    /// Index of the overworld clock in the `world_clock` registry.
    overworld_clock: i32,
    pub players: Players,
    world_ticks: AtomicI64,
    next_entity_id: AtomicI32,
}

impl Shared {
    pub fn new(config: Config, timing: PlayTiming) -> std::io::Result<Self> {
        let config_data = ConfigData::load().expect("embedded registry data is valid");
        let biome = registry_entry_id("worldgen/biome", "plains").expect("plains biome exists");
        let overworld_type =
            registry_entry_id("dimension_type", "overworld").expect("overworld dimension exists");
        let overworld_clock =
            registry_entry_id("world_clock", "overworld").expect("overworld clock exists");
        let world = if config.world_dir.as_os_str().is_empty() {
            World::new(biome, WorldBlocks::load())
        } else {
            World::open(biome, WorldBlocks::load(), &config.world_dir)?
        };
        Ok(Self {
            players: Players::new(config.max_players as usize),
            config,
            config_data,
            world,
            timing,
            overworld_type,
            overworld_clock,
            world_ticks: AtomicI64::new(0),
            next_entity_id: AtomicI32::new(1),
        })
    }

    pub fn next_entity_id(&self) -> i32 {
        self.next_entity_id.fetch_add(1, Ordering::Relaxed)
    }

    /// Ticks the world has run, which only advances while players are online.
    pub fn world_ticks(&self) -> i64 {
        self.world_ticks.load(Ordering::Relaxed)
    }

    /// Advances the world by one tick and returns the new tick count.
    pub fn advance_world(&self) -> i64 {
        self.world_ticks.fetch_add(1, Ordering::Relaxed) + 1
    }

    /// Changes a block and tells every player about it. Returns whether the
    /// block actually changed.
    pub fn edit_block(&self, pos: (i32, i32, i32), state: u16) -> Result<bool, EditError> {
        self.world.set_block(pos, state, |_| {
            self.players.broadcast(frame(&BlockUpdate { pos, state: i32::from(state) }));
        })
    }

    /// The current clock state, ready to broadcast or send to a new player.
    pub fn time_frame(&self) -> Frame {
        let ticks = self.world_ticks();
        frame(&SetTime {
            game_time: ticks,
            clock: self.overworld_clock,
            clock_ticks: START_CLOCK_TICKS + ticks,
            rate: 1.0,
        })
    }
}
