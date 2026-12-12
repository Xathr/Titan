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

/// One changed block inside a section: relative x, y, z and the state.
type SectionEntry = (u8, u8, u8, i32);

/// A block change waiting for a tick: `(due tick, block)`.
type Due = (i64, (i32, i32, i32));

/// A seed for a new world: not secret, just different each time.
fn random_seed() -> u64 {
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |d| d.as_nanos() as u64);
    (nanos ^ (u64::from(std::process::id()) << 40)).wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 1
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
    /// Present when `online_mode` is on.
    #[cfg(feature = "online")]
    pub auth: Option<crate::online::Authenticator>,
    /// Block changes waiting for a later tick: `(due tick, block)`.
    scheduled: std::sync::Mutex<Vec<Due>>,
}

impl Shared {
    pub fn new(config: Config, timing: PlayTiming) -> std::io::Result<Self> {
        let config_data = ConfigData::load().expect("embedded registry data is valid");
        let biome = registry_entry_id("worldgen/biome", "plains").expect("plains biome exists");
        let overworld_type =
            registry_entry_id("dimension_type", "overworld").expect("overworld dimension exists");
        let overworld_clock =
            registry_entry_id("world_clock", "overworld").expect("overworld clock exists");
        let kind = crate::terrain::Kind::parse(&config.world_type).unwrap_or(crate::terrain::Kind::Terrain);
        let seed = match config.seed {
            0 => random_seed(),
            fixed => fixed as u64,
        };
        let world = if config.world_dir.as_os_str().is_empty() {
            World::with_generator(biome, WorldBlocks::load(), kind, seed)
        } else {
            World::open_with(biome, WorldBlocks::load(), &config.world_dir, kind, seed)?
        };
        #[cfg(feature = "online")]
        let auth = if config.online_mode {
            let auth = crate::online::Authenticator::new(&config.session_server)
                .map_err(|e| std::io::Error::other(format!("could not make the server's encryption key: {e}")))?;
            Some(auth)
        } else {
            None
        };
        #[cfg(not(feature = "online"))]
        if config.online_mode {
            return Err(std::io::Error::other(
                "online_mode is on, but this build does not include it. Rebuild without --no-default-features: cargo build --release",
            ));
        }
        Ok(Self {
            #[cfg(feature = "online")]
            auth,
            players: Players::with_spawn(config.max_players as usize, world.spawn()),
            config,
            config_data,
            world,
            timing,
            overworld_type,
            overworld_clock,
            world_ticks: AtomicI64::new(0),
            scheduled: std::sync::Mutex::new(Vec::new()),
            next_entity_id: AtomicI32::new(1),
        })
    }

    pub fn next_entity_id(&self) -> i32 {
        self.next_entity_id.fetch_add(1, Ordering::Relaxed)
    }

    /// Ticks the world has run, which only advances while players are online.
    /// Changes many blocks at once, sending one packet per 16x16x16 section
    /// instead of one per block. Returns how many actually changed.
    pub fn edit_many(&self, edits: &[((i32, i32, i32), u16)]) -> usize {
        let mut sections: std::collections::HashMap<(i32, i32, i32), Vec<SectionEntry>> = Default::default();
        let mut changed = 0;
        for &((x, y, z), state) in edits {
            if matches!(self.world.set_block((x, y, z), state, |_| {}), Ok(true)) {
                changed += 1;
                sections
                    .entry((x >> 4, y >> 4, z >> 4))
                    .or_default()
                    .push(((x & 15) as u8, (y & 15) as u8, (z & 15) as u8, i32::from(state)));
            }
        }
        for (section, blocks) in sections {
            self.players.broadcast(frame(&titan_protocol::packets::play::SectionBlocksUpdate { section, blocks }));
        }
        changed
    }

    /// Asks for the block at `pos` to be looked at again after `delay` ticks.
    pub fn schedule(&self, delay: i64, pos: (i32, i32, i32)) {
        let due = self.world_ticks() + delay;
        self.scheduled.lock().unwrap_or_else(|e| e.into_inner()).push((due, pos));
    }

    /// Runs everything that has come due: buttons pop back out.
    pub fn run_scheduled(&self, now: i64) {
        let due: Vec<_> = {
            let mut queue = self.scheduled.lock().unwrap_or_else(|e| e.into_inner());
            if queue.iter().all(|(t, _)| *t > now) {
                return;
            }
            let (due, later) = queue.drain(..).partition(|(t, _)| *t <= now);
            *queue = later;
            due
        };
        let blocks = self.world.blocks();
        for (_, pos) in due {
            let Some(state) = self.world.block_at(pos.0, pos.1, pos.2) else { continue };
            if let Some(def) = blocks.def_of(state)
                && def.name.ends_with("_button")
                && def.get(state, "powered") == Some("true")
            {
                let _ = self.edit_block(pos, def.with(state, &[("powered", "false")]));
            }
        }
    }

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
