//! State shared by every connection.

use std::sync::atomic::{AtomicI32, AtomicI64, Ordering};
use std::sync::{Arc, OnceLock, Weak};
use std::time::Duration;

use crate::config::Config;
use crate::config_data::{ConfigData, registry_entry_id};
use crate::players::{Frame, Players, frame};
use crate::world::{EditError, World, WorldBlocks};
use titan_protocol::packets::play::{BlockUpdate, SetTime};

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

/// Blocks waiting to be looked at, each at most once.
#[derive(Default)]
struct Schedule {
    /// Earliest first.
    queue: std::collections::BinaryHeap<std::cmp::Reverse<Due>>,
    pending: std::collections::HashSet<(i32, i32, i32)>,
    /// Chunks that something due waits for, to be made away from the tick, and whether some are being made.
    wanted: std::collections::HashSet<(i32, i32)>,
    making: bool,
}

/// The most fluid and button updates run in one tick, so a huge flood spreads
/// over several ticks instead of stalling the server.
const UPDATES_PER_TICK: usize = 1500;

/// The longest one tick spends on those updates.
const UPDATE_BUDGET: std::time::Duration = std::time::Duration::from_millis(12);

/// A seed for a new world: not secret, just different each time.
fn random_seed() -> u64 {
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |d| d.as_nanos() as u64);
    (nanos ^ (u64::from(std::process::id()) << 40)).wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 1
}

/// Somebody in a bed, and where its head is.
pub type InBed = (uuid::Uuid, (i32, i32, i32));

/// Everything about one dimension (the overworld or the nether), and what all
/// dimensions share (the settings, the clock, the players, the plugins).
pub struct Shared {
    /// Which dimension: 0 the overworld, 1 the nether.
    pub dim: u8,
    like: u8,
    pub config: Arc<Config>,
    /// The settings that can change while the server runs.
    pub live: Arc<crate::live::Live>,
    pub config_data: Arc<ConfigData>,
    pub conduct: Arc<crate::conduct::Conduct>,
    pub world: World,
    pub timing: PlayTiming,
    /// Index of the overworld in the `dimension_type` registry.
    pub overworld_type: i32,
    /// Index of the nether in the `dimension_type` registry.
    pub nether_type: i32,
    /// Index of the end in the `dimension_type` registry.
    pub end_type: i32,
    /// Every dimension of the server, the overworld first, once it has them all.
    all: OnceLock<Vec<Weak<Shared>>>,
    /// The overworld keeps the others alive (they hold it only weakly).
    kept: OnceLock<Vec<Arc<Shared>>>,
    /// The nether portals of this dimension.
    pub portals: crate::portal::Portals,
    pub crossings: crate::crossing::Crossings,
    /// Who was in which bed (its head) when last looked at.
    pub beds: std::sync::Mutex<Vec<InBed>>,
    /// The fight with the dragon (in the end).
    pub fight: crate::dragon::Fight,
    pub redstone: crate::redstone::Redstone,
    /// The beds, bells and workstations villagers live by.
    pub places: crate::places::Places,
    /// What there is to be heard.
    pub vibrations: crate::vibrations::Vibrations,
    /// Who is writing on which sign.
    writers: std::sync::Mutex<std::collections::HashMap<(i32, i32, i32), uuid::Uuid>>,
    /// Blocks that may have lost what held them.
    pub loose: crate::support::Loose,
    /// Chunks whose light is to be sent to players on the next tick, at most a few at a time.
    light_dirty: std::sync::Mutex<std::collections::HashSet<(i32, i32)>>,
    /// Game tests under way.
    pub trials: crate::trials::Trials,
    pub conduits: crate::conduit::Conduits,
    pub vehicles: crate::vehicles::Vehicles,
    pub brewing: crate::brewing::Brewing,
    pub hoppers: crate::hopper::Hoppers,
    pub splashes: crate::effects::Splashes,
    /// The clouds of effects lying about.
    pub clouds: crate::clouds::Clouds,
    /// What hangs over players in ominous trials.
    pub omens: crate::omens::Omens,
    /// Snowballs, eggs, ender pearls and bottles o' enchanting in flight.
    pub throws: crate::throwables::Throwables,
    /// Experience orbs lying about.
    pub orbs: crate::orbs::Orbs,
    pub fishing: crate::fishing::Fishing,
    pub eyes: crate::portal::Eyes,
    pub props: crate::props::Props,
    pub rockets: crate::rockets::Rockets,
    pub vaults: crate::vaults::Vaults,
    /// Fireballs and shulker bullets in flight.
    pub shots: crate::shots::Shots,
    /// What is too far from which player to be shown to them here.
    pub sight: crate::sight::Sight,
    /// Who shows on whose locator bar, in every dimension.
    pub locator: Arc<crate::locator::Locator>,
    /// Sculk shriekers, their warnings, and the warden they call.
    pub sculk: crate::sculk::Sculk,
    pub geysers: crate::nature::changing::Geysers,
    /// Suspicious sand and gravel half brushed.
    pub dusted: crate::archaeology::Dusted,
    pub creeping: crate::nature::creeping::Creeping,
    /// A raid on a village, if one is on.
    pub raids: crate::raids::Raids,
    /// The game rules and difficulty, the same in every dimension.
    pub rules: Arc<crate::gamerules::Rules>,
    /// Every map, the same in each dimension.
    pub maps: Arc<crate::maps::Maps>,
    /// Players' statistics, the same in each dimension.
    pub statistics: Arc<crate::statistics::Statistics>,
    /// The enchantments that go by where their wearers are.
    pub powers: Arc<crate::powers::Powers>,
    /// The bows, crossbows, tridents and spears held in use.
    pub weapons: Arc<crate::weapons::Weapons>,
    /// Players' advancements, the same in each dimension.
    pub advancements: Arc<crate::advancements::Advancements>,
    /// Index of the overworld clock in the `world_clock` registry.
    overworld_clock: i32,
    /// And the others' (the End's, and data packs'), with their numbers among [`Self::clocks`].
    other_clocks: Arc<Vec<(usize, i32)>>,
    /// The world's clocks, which `/time` moves.
    pub clocks: Arc<crate::clock::Clocks>,
    pub players: Players,
    pub drops: crate::drops::Drops,
    /// The chests somebody has open, and how many do.
    pub lids: std::sync::Mutex<std::collections::HashMap<(i32, i32, i32), u32>>,
    pub mobs: crate::mobs::Mobs,
    world_ticks: Arc<AtomicI64>,
    /// 0 clear, 1 rain, 2 thunder.
    /// The weather, and lightning on its way.
    pub skies: Arc<crate::weather::Skies>,
    next_entity_id: Arc<AtomicI32>,
    pub stats: Arc<crate::stats::Stats>,
    /// The address the server is published on, once `/publish` names it.
    pub published: std::sync::Mutex<Option<std::net::SocketAddr>>,
    /// Present when `online_mode` is on.
    #[cfg(feature = "online")]
    pub auth: Option<crate::online::Authenticator>,
    /// Block changes waiting for a later tick: `(due tick, block)`.
    scheduled: std::sync::Mutex<Schedule>,
    /// Sand, gravel and the like on their way down.
    pub falling: crate::gravity::Falling,
    /// Arrows in flight.
    pub arrows: std::sync::Mutex<Vec<crate::arrows::Arrow>>,
    /// TNT that has been lit.
    pub primed: crate::explosion::Primed,
    /// Held while things in flight are out of their lists, being moved.
    pub flight: std::sync::Mutex<()>,
    /// Where all the loose things are kept over a restart.
    pub keep: crate::things::Keep,
    /// Leaves that have lost their tree, and when each goes.
    pub decaying: std::sync::Mutex<Vec<crate::leaves::Decaying>>,
    /// The WebAssembly plugins loaded from the `plugins` folder.
    pub plugins: Arc<crate::plugins::Plugins>,
    /// The world border, and the boss bars made with `/bossbar` (the same in every dimension).
    pub border: Arc<crate::world_border::Border>,
    pub bossbars: Arc<crate::bossbars::BossBars>,
    /// Scoreboard objectives, scores and teams (the same in every dimension).
    pub scoreboard: Arc<crate::scoreboard::Scoreboard>,
    /// What commands keep, and how fast the world runs (the same in every dimension).
    pub script: Arc<crate::script::Script>,
    /// Set by `/stop`: the server saves and stops.
    pub stop_requested: Arc<tokio::sync::Notify>,
    /// Set by `/save-all`: the world and players are saved now.
    pub save_requested: Arc<tokio::sync::Notify>,
}

impl Shared {
    pub fn new(config: Config, timing: PlayTiming) -> std::io::Result<Self> {
        let conduct = Arc::new(crate::conduct::Conduct::load(config.code_of_conduct, std::path::Path::new("codeofconduct")));
        let config_data = ConfigData::load().expect("embedded registry data is valid");
        crate::genstore::set_limit_mb(config.generated_cache_mb);
        let most = config.max_world_size;
        let kind = config.world_kind();
        crate::nbt::set_packing(crate::nbt::packing_of(&config.region_compression).unwrap_or(2));
        crate::storage::set_waits(config.sync_writes);
        // A single-biome world is flat in the biome it names.
        let biome = match &kind {
            crate::terrain::Kind::SingleBiome(name) => registry_entry_id("worldgen/biome", name).unwrap_or_else(|| registry_entry_id("worldgen/biome", "plains").expect("plains biome exists")),
            _ => registry_entry_id("worldgen/biome", "plains").expect("plains biome exists"),
        };
        let overworld_type =
            registry_entry_id("dimension_type", "overworld").expect("overworld dimension exists");
        let overworld_clock =
            registry_entry_id("world_clock", "overworld").expect("overworld clock exists");
        let nether_type = registry_entry_id("dimension_type", "the_nether").expect("nether dimension exists");
        let end_type = registry_entry_id("dimension_type", "the_end").expect("end dimension exists");
        let seed = match config.seed {
            0 => random_seed(),
            fixed => fixed as u64,
        };
        crate::world::set_generation_threads(config.generation_threads);
        crate::status::load_icon();
        let world = if config.world_dir.as_os_str().is_empty() {
            let mut world = World::with_generator(biome, WorldBlocks::load(), kind, seed);
            if !config.generate_structures {
                world.leave_out_structures();
            }
            world
        } else {
            crate::script::packs::start_without(&config.world_dir, &config.disabled_packs);
            World::open_as(biome, WorldBlocks::load(), &config.world_dir, kind, seed, config.generate_structures)?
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
        let players = Players::with_spawn(config.max_players as usize, world.spawn());
        players.set_default_game_mode(config.default_game_mode().unwrap_or(1));
        players.force_game_mode(config.force_gamemode);
        players.set_world_seed(world.seed() as i64);
        let plugins = Arc::new(if config.plugins { crate::plugins::Plugins::load(std::path::Path::new("plugins"), &config) } else { crate::plugins::Plugins::none() });
        let next_id = Arc::new(AtomicI32::new(1));
        let world_folder = (!config.world_dir.as_os_str().is_empty()).then(|| config.world_dir.clone());
        let mobs = crate::mobs::Mobs::default();
        if !config.world_dir.as_os_str().is_empty() {
            players.set_data_dir(config.world_dir.join("players/data"));
            mobs.load(&config.world_dir);
        }
        Ok(Self {
            #[cfg(feature = "online")]
            auth,
            dim: 0,
            like: crate::land::like(0),
            all: OnceLock::new(),
            kept: OnceLock::new(),
            fight: crate::dragon::Fight::default(),
            redstone: crate::redstone::Redstone::default(),
            places: Default::default(),
            vibrations: Default::default(),
            loose: Default::default(),
            light_dirty: Default::default(),
            trials: Default::default(),
            conduits: Default::default(),
            writers: Default::default(),
            brewing: Default::default(),
            hoppers: Default::default(),
            splashes: Default::default(),
            clouds: Default::default(),
            omens: Default::default(),
            throws: Default::default(),
            orbs: Default::default(),
            fishing: Default::default(),
            eyes: Default::default(),
            vehicles: Default::default(),
            keep: {
                let keep = crate::things::Keep::default();
                if !config.world_dir.as_os_str().is_empty() {
                    keep.set_folder(&config.world_dir);
                }
                keep
            },
            rockets: Default::default(),
            props: {
                let props = crate::props::Props::default();
                if !config.world_dir.as_os_str().is_empty() {
                    props.set_folder(&config.world_dir);
                }
                props
            },
            shots: Default::default(),
            sight: Default::default(),
            locator: Default::default(),
            sculk: Default::default(),
            geysers: Default::default(),
            dusted: Default::default(),
            creeping: Default::default(),
            raids: crate::raids::Raids::load(world_folder.clone()),
            vaults: {
                let vaults = crate::vaults::Vaults::default();
                if !config.world_dir.as_os_str().is_empty() {
                    vaults.set_folder(&config.world_dir);
                }
                vaults
            },
            powers: Arc::default(),
            weapons: Arc::default(),
            statistics: {
                let statistics = crate::statistics::Statistics::default();
                if !config.world_dir.as_os_str().is_empty() {
                    statistics.set_folder(&config.world_dir);
                }
                Arc::new(statistics)
            },
            advancements: {
                let advancements = crate::advancements::Advancements::default();
                if !config.world_dir.as_os_str().is_empty() {
                    advancements.set_folder(&config.world_dir);
                }
                Arc::new(advancements)
            },
            maps: {
                let maps = crate::maps::Maps::default();
                if !config.world_dir.as_os_str().is_empty() {
                    maps.set_folder(&config.world_dir);
                }
                Arc::new(maps)
            },
            rules: Arc::new(crate::gamerules::Rules::load((!config.world_dir.as_os_str().is_empty()).then_some(config.world_dir.as_path()), &config)),
            portals: crate::portal::Portals::load((!config.world_dir.as_os_str().is_empty()).then(|| config.world_dir.clone())),
            crossings: Default::default(),
            beds: Default::default(),
            players,
            drops: crate::drops::Drops::default(),
            lids: std::sync::Mutex::default(),
            mobs,
            live: Arc::new(crate::live::Live::of(&config)),
            config: Arc::new(config),
            config_data: Arc::new(config_data),
            conduct,
            world,
            timing,
            overworld_type,
            nether_type,
            end_type,
            overworld_clock,
            other_clocks: Arc::new(crate::clock::names().iter().enumerate().skip(1).filter_map(|(i, name)| Some((i, registry_entry_id("world_clock", crate::script::bare(name))?))).collect()),
            clocks: Arc::new(crate::clock::Clocks::load(world_folder.clone())),
            world_ticks: Arc::default(),
            skies: Arc::new(crate::weather::Skies::load(world_folder.clone())),
            scheduled: std::sync::Mutex::default(),
            falling: Default::default(),
            flight: std::sync::Mutex::default(),
            decaying: std::sync::Mutex::default(),
            primed: Default::default(),
            arrows: std::sync::Mutex::default(),
            stats: Arc::new(crate::stats::Stats::new()),
            published: Default::default(),
            next_entity_id: next_id.clone(),
            border: {
                let border = crate::world_border::Border::load(world_folder.clone());
                border.set_most(most);
                Arc::new(border)
            },
            bossbars: Arc::new(crate::bossbars::BossBars::load(world_folder.clone())),
            scoreboard: Arc::new(crate::scoreboard::Scoreboard::load(world_folder.clone())),
            plugins,
            script: Arc::new(crate::script::Script::load(world_folder.clone(), &|| next_id.fetch_add(1, Ordering::Relaxed))),
            stop_requested: Arc::default(),
            save_requested: Arc::default(),
        })
    }

    /// The overworld, with the nether and the end made beside it: what the server runs.
    pub fn with_nether(self) -> std::io::Result<Arc<Self>> {
        let nether = Arc::new(self.sibling(1, crate::terrain::Kind::Nether, crate::layout::NETHER, "nether_wastes")?);
        let end = Arc::new(self.sibling(2, crate::terrain::Kind::End, crate::layout::END, "the_end")?);
        let mut kept = vec![nether, end];
        for (dim, name) in crate::land::worlds() {
            kept.push(Arc::new(self.sibling(dim, crate::land::kind_of(dim), &pack_folder(name), "plains")?));
        }
        let overworld = Arc::new(self);
        // Each in the place of its number; a number whose world is gone leaves a gap.
        let mut all: Vec<Weak<Self>> = (0..=kept.iter().map(|d| d.dim).max().unwrap_or(0)).map(|_| Weak::new()).collect();
        for dim in kept.iter().chain([&overworld]) {
            all[usize::from(dim.dim)] = Arc::downgrade(dim);
        }
        for dim in kept.iter().chain([&overworld]) {
            let _ = dim.all.set(all.clone());
        }
        let _ = overworld.kept.set(kept);
        crate::script::reload(&overworld);
        Ok(overworld)
    }

    /// Another dimension sharing this one's settings, clock, players and plugins,
    /// kept in its own folder of the world (as the game keeps it).
    fn sibling(&self, dim: u8, kind: crate::terrain::Kind, folder: &str, biome: &str) -> std::io::Result<Self> {
        let blocks = WorldBlocks::load();
        let biome = registry_entry_id("worldgen/biome", biome).unwrap_or(0);
        let seed = self.world.seed();
        let saved = !self.config.world_dir.as_os_str().is_empty();
        let structures = self.world.has_structures();
        let mut world = if saved { World::open_as(biome, blocks, &dimension_dir(&self.config.world_dir, folder), kind, seed, structures)? } else { World::with_generator(biome, blocks, kind, seed) };
        if !structures {
            world.leave_out_structures();
        }
        let fight = crate::dragon::Fight::default();
        if saved {
            fight.set_folder(dimension_dir(&self.config.world_dir, folder), world.seed() as i64);
        }
        Ok(Self {
            fight,
            redstone: crate::redstone::Redstone::default(),
            places: Default::default(),
            vibrations: Default::default(),
            loose: Default::default(),
            light_dirty: Default::default(),
            trials: Default::default(),
            conduits: Default::default(),
            writers: Default::default(),
            brewing: Default::default(),
            hoppers: Default::default(),
            splashes: Default::default(),
            clouds: Default::default(),
            omens: Default::default(),
            throws: Default::default(),
            orbs: Default::default(),
            fishing: Default::default(),
            eyes: Default::default(),
            vehicles: Default::default(),
            keep: {
                let keep = crate::things::Keep::default();
                if saved {
                    keep.set_folder(&dimension_dir(&self.config.world_dir, folder));
                }
                keep
            },
            rockets: Default::default(),
            props: {
                let props = crate::props::Props::default();
                if saved {
                    props.set_folder(&dimension_dir(&self.config.world_dir, folder));
                }
                props
            },
            shots: Default::default(),
            sight: Default::default(),
            locator: self.locator.clone(),
            sculk: Default::default(),
            geysers: Default::default(),
            dusted: Default::default(),
            creeping: Default::default(),
            raids: Default::default(),
            vaults: {
                let vaults = crate::vaults::Vaults::default();
                if saved {
                    vaults.set_folder(&dimension_dir(&self.config.world_dir, folder));
                }
                vaults
            },
            rules: self.rules.clone(),
            maps: self.maps.clone(),
            statistics: self.statistics.clone(),
            powers: self.powers.clone(),
            weapons: self.weapons.clone(),
            advancements: self.advancements.clone(),
            #[cfg(feature = "online")]
            auth: None,
            dim,
            like: crate::land::like(dim),
            all: OnceLock::new(),
            kept: OnceLock::new(),
            portals: crate::portal::Portals::load(saved.then(|| dimension_dir(&self.config.world_dir, folder))),
            crossings: Default::default(),
            beds: Default::default(),
            players: self.players.in_dim(dim),
            drops: crate::drops::Drops::default(),
            lids: std::sync::Mutex::default(),
            mobs: {
                // The creatures of fortresses, bastions and end cities, as they were left.
                let mobs = crate::mobs::Mobs::default();
                if saved {
                    mobs.load(&dimension_dir(&self.config.world_dir, folder));
                }
                mobs
            },
            config: self.config.clone(),
            live: self.live.clone(),
            config_data: self.config_data.clone(),
            conduct: self.conduct.clone(),
            world,
            timing: self.timing,
            overworld_type: self.overworld_type,
            nether_type: self.nether_type,
            end_type: self.end_type,
            overworld_clock: self.overworld_clock,
            other_clocks: self.other_clocks.clone(),
            clocks: self.clocks.clone(),
            world_ticks: self.world_ticks.clone(),
            skies: self.skies.clone(),
            scheduled: std::sync::Mutex::default(),
            falling: Default::default(),
            flight: std::sync::Mutex::default(),
            decaying: std::sync::Mutex::default(),
            primed: Default::default(),
            arrows: std::sync::Mutex::default(),
            stats: self.stats.clone(),
            published: Default::default(),
            next_entity_id: self.next_entity_id.clone(),
            plugins: self.plugins.clone(),
            border: self.border.clone(),
            bossbars: self.bossbars.clone(),
            scoreboard: self.scoreboard.clone(),
            script: self.script.clone(),
            stop_requested: self.stop_requested.clone(),
            save_requested: self.save_requested.clone(),
        })
    }

    /// The dimension a nether portal leads to from this one (the nether from the
    /// overworld and back), if the server has it; none from the end.
    pub fn other(&self) -> Option<Arc<Self>> {
        match self.dim {
            0 => self.find(1),
            1 => self.find(0),
            _ => None,
        }
    }

    /// What a player rides, if anything: its entity id, and its kind where that is a creature.
    pub fn mount_of(&self, who: uuid::Uuid) -> Option<(i32, Option<&'static str>)> {
        self.vehicles.mount_id(who).or_else(|| self.props.mount_id(who)).map(|id| (id, None)).or_else(|| self.mobs.mount_id(who).map(|(id, kind)| (id, Some(kind))))
    }

    /// Takes the players who ride something to where it is now.
    pub fn carry_riders(&self) {
        let mut carried = Vec::new();
        self.vehicles.all_riders(&mut carried);
        self.props.all_riders(&mut carried);
        self.mobs.all_riders(&mut carried);
        if !carried.is_empty() {
            self.players.carry(self.dim, &carried);
        }
    }

    /// This dimension, to be kept hold of, once the server has them all.
    pub fn arc(&self) -> Option<Arc<Self>> {
        self.find(self.dim)
    }

    fn find(&self, dim: u8) -> Option<Arc<Self>> {
        self.all.get()?.get(usize::from(dim)).and_then(Weak::upgrade)
    }

    /// The dimension with this number (this one if the server does not have it).
    pub fn dimension(self: &Arc<Self>, dim: u8) -> Arc<Self> {
        if dim == self.dim { self.clone() } else { self.find(dim).unwrap_or_else(|| self.clone()) }
    }

    /// Every dimension, the overworld first.
    pub fn dimensions(self: &Arc<Self>) -> Vec<Arc<Self>> {
        match self.all.get() {
            Some(all) => all.iter().filter_map(Weak::upgrade).collect(),
            None => vec![self.clone()],
        }
    }

    /// The game's name for this dimension.
    pub fn dimension_name(&self) -> &'static str {
        crate::playerdata::dimension_name(self.dim)
    }

    /// This dimension's index in the `dimension_type` registry.
    pub fn dimension_type(&self) -> i32 {
        crate::land::type_id(self.dim).unwrap_or(match self.dim {
            1 => self.nether_type,
            2 => self.end_type,
            _ => self.overworld_type,
        })
    }

    /// Which of the game's worlds this one is like, by its type: the overworld (0), the nether (1) or the end (2).
    /// The lowest and the highest layer that may be built in here.
    pub fn limits(&self) -> (i32, i32) {
        crate::land::limits(self.dim)
    }

    /// Whether a place is within this world, up to the height that may be built to.
    pub fn in_world(&self, (x, y, z): (i32, i32, i32)) -> bool {
        crate::world::World::in_bounds(x, y, z) && (self.limits().0..=self.limits().1).contains(&y)
    }

    /// Where the void begins to hurt, or takes what falls into it.
    pub fn void_y(&self) -> f64 {
        f64::from(self.limits().0) - 64.0
    }

    pub fn like(&self) -> u8 {
        self.like
    }

    pub fn writers(&self) -> std::sync::MutexGuard<'_, std::collections::HashMap<(i32, i32, i32), uuid::Uuid>> {
        self.writers.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Asks the server to save and stop.
    pub fn request_stop(&self) {
        self.stop_requested.notify_one();
    }

    /// Asks the server to save everything now.
    pub fn request_save(&self) {
        self.save_requested.notify_one();
    }

    pub fn next_entity_id(&self) -> i32 {
        self.next_entity_id.fetch_add(1, Ordering::Relaxed)
    }

    /// `count` entity ids one after another (a dragon's parts follow its own), the first returned.
    pub fn reserve_entity_ids(&self, count: i32) -> i32 {
        self.next_entity_id.fetch_add(count, Ordering::Relaxed)
    }

    /// Ticks the world has run, which only advances while players are online.
    /// Changes many blocks at once, sending one packet per 16x16x16 section
    /// instead of one per block. Returns how many actually changed.
    pub fn edit_many(&self, edits: &[((i32, i32, i32), u16)]) -> usize {
        let changed: Vec<_> = edits
            .iter()
            .copied()
            .filter_map(|(pos, state)| {
                let mut old = state;
                matches!(self.world.set_block(pos, state, |was| old = was), Ok(true)).then_some((pos, state, old))
            })
            .collect();
        let triples: Vec<_> = changed.iter().map(|&(pos, state, old)| (pos, old, state)).collect();
        let olds: Vec<u16> = changed.iter().map(|c| c.2).collect();
        let changed: Vec<_> = changed.into_iter().map(|(pos, state, _)| (pos, state)).collect();
        self.announce(&changed);
        self.announce_light(&triples);
        for (&(pos, state), &old) in changed.iter().zip(&olds) {
            crate::fluid::touch(self, pos);
            self.redstone.changed_from(self, pos, old, state);
            crate::support::changed(self, pos, old, state);
            crate::conduit::placed(self, pos, state);
            crate::vibrations::block(self, pos, old, state);
            self.places.changed(self, pos, old, state);
        }
        changed.len()
    }

    /// Changes blocks without telling the players, who are told another way (a piston's
    /// move, which their games work out for themselves). What the changes set off is the same.
    pub fn edit_unseen(&self, edits: &[((i32, i32, i32), u16)]) {
        let mut lit = Vec::new();
        for &(pos, state) in edits {
            let mut old = state;
            if matches!(self.world.set_block(pos, state, |was| old = was), Ok(true)) {
                crate::fluid::touch(self, pos);
                self.redstone.changed_from(self, pos, old, state);
                crate::support::changed(self, pos, old, state);
                crate::vibrations::block(self, pos, old, state);
                self.places.changed(self, pos, old, state);
                if self.world.light_changed(old, state) {
                    lit.push(pos);
                }
            }
        }
        // One Light Update per chunk even when a piston moves many blocks at once.
        self.announce_light_at(&lit);
    }

    /// Tells every player about blocks that have already been changed.
    pub fn announce(&self, changed: &[((i32, i32, i32), u16)]) {
        let mut sections: std::collections::HashMap<(i32, i32, i32), Vec<SectionEntry>> = Default::default();
        for &((x, y, z), state) in changed {
            sections
                .entry((x >> 4, y >> 4, z >> 4))
                .or_default()
                .push(((x & 15) as u8, (y & 15) as u8, (z & 15) as u8, i32::from(state)));
        }
        for (section, blocks) in sections {
            self.players.broadcast_near(frame(&titan_protocol::packets::play::SectionBlocksUpdate { section, blocks }), section.0 * 16, section.2 * 16);
        }
    }

    /// Tells nearby players about light changes from blocks whose dampening,
    /// emission or light shape changed, using the game's `Light Update` packet.
    pub fn announce_light(&self, changed: &[((i32, i32, i32), u16, u16)]) {
        let positions: Vec<_> = changed
            .iter()
            .filter(|&&(_, old, state)| self.world.light_changed(old, state))
            .map(|&(pos, _, _)| pos)
            .collect();
        self.announce_light_at(&positions);
    }

    /// Queues light updates for `positions` when the old block states were not
    /// kept (as with flowing fluids); the actual frames are sent on the next tick.
    pub fn announce_light_at(&self, positions: &[(i32, i32, i32)]) {
        if positions.is_empty() {
            return;
        }
        let mut dirty = crate::stats::locked("the light updates due", &self.light_dirty);
        for &pos in positions {
            dirty.extend(light_update_chunks(pos));
        }
    }

    /// Sends a few of the queued light updates to the players who can see them.
    /// Working out light for a chunk and its margin can take many milliseconds, so it is
    /// done off the tick, a handful of chunks at a time: a big edit spreads over ticks,
    /// and the tick never waits for it.
    pub fn send_light_updates(self: &Arc<Self>) {
        const PER_TICK: usize = 4;
        /// Whether the last handful is still being worked out (then this one waits its turn,
        /// so updates for a chunk go out in the order its blocks changed).
        static BUSY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
        if self.light_dirty.lock().unwrap_or_else(|e| e.into_inner()).is_empty() || BUSY.swap(true, std::sync::atomic::Ordering::AcqRel) {
            return;
        }
        let due: Vec<(i32, i32)> = {
            let mut dirty = crate::stats::locked("the light updates due", &self.light_dirty);
            if dirty.is_empty() {
                return;
            }
            dirty.drain().collect()
        };
        let watchers = self.players.positions();
        if watchers.is_empty() {
            BUSY.store(false, std::sync::atomic::Ordering::Release);
            return;
        }
        let reach = f64::from(i32::from(self.live.view_distance()) + 2) * 16.0;
        let mut sent = 0;
        let mut now = Vec::new();
        for (cx, cz) in due {
            let (px, pz) = (f64::from(cx * 16 + 8), f64::from(cz * 16 + 8));
            if !watchers.iter().any(|p| (p.0 - px).abs() <= reach && (p.2 - pz).abs() <= reach) {
                continue;
            }
            if sent >= PER_TICK {
                self.light_dirty.lock().unwrap_or_else(|e| e.into_inner()).insert((cx, cz));
                continue;
            }
            now.push((cx, cz));
            sent += 1;
        }
        let there = Arc::clone(self);
        let work = move || {
            for (cx, cz) in now {
                there.players.broadcast_near(there.world.light_update_frame(cx, cz), cx * 16, cz * 16);
            }
            BUSY.store(false, std::sync::atomic::Ordering::Release);
        };
        // (Tests look for the update straight away.)
        if cfg!(test) {
            work();
        } else if let Err(err) = std::thread::Builder::new().name("light".to_owned()).stack_size(512 << 10).spawn(move || {
            crate::stats::background_thread();
            work();
        }) {
            tracing::warn!(%err, "could not start working out light");
            BUSY.store(false, std::sync::atomic::Ordering::Release);
        }
    }

    /// Asks for the block at `pos` to be looked at again after `delay` ticks.
    pub fn schedule(&self, delay: i64, pos: (i32, i32, i32)) {
        let due = self.world_ticks() + delay;
        let mut schedule = self.scheduled.lock().unwrap_or_else(|e| e.into_inner());
        if schedule.pending.insert(pos) {
            schedule.queue.push(std::cmp::Reverse((due, pos)));
        }
    }

    /// Whether the land up to `reach` blocks from `pos` is in memory. If not, it is asked
    /// for (`make_wanted`): making it takes far longer than a tick has.
    pub fn land_round(&self, (x, _, z): (i32, i32, i32), reach: i32) -> bool {
        // (Tests have no background to make land in.)
        if cfg!(test) {
            return true;
        }
        let mut there = true;
        for cx in (x - reach) >> 4..=(x + reach) >> 4 {
            for cz in (z - reach) >> 4..=(z + reach) >> 4 {
                if !self.world.is_resident(cx, cz) {
                    there = false;
                    self.scheduled.lock().unwrap_or_else(|e| e.into_inner()).wanted.insert((cx, cz));
                }
            }
        }
        there
    }

    /// Makes, in the background, the chunks `land_round` asked for; one batch at a time.
    pub fn make_wanted(self: &Arc<Self>) {
        let chunks: Vec<(i32, i32)> = {
            let mut schedule = self.scheduled.lock().unwrap_or_else(|e| e.into_inner());
            if schedule.making || schedule.wanted.is_empty() {
                return;
            }
            schedule.making = true;
            schedule.wanted.drain().collect()
        };
        let there = Arc::clone(self);
        tokio::task::spawn_blocking(move || {
            crate::stats::background_thread();
            for (cx, cz) in chunks {
                there.world.block_at(cx * 16, 64, cz * 16);
            }
            there.scheduled.lock().unwrap_or_else(|e| e.into_inner()).making = false;
        });
    }

    /// Whether the block at `pos` is waiting to be looked at again.
    pub fn awaits(&self, pos: (i32, i32, i32)) -> bool {
        self.scheduled.lock().unwrap_or_else(|e| e.into_inner()).pending.contains(&pos)
    }

    /// Cooks in every furnace one tick and lights or darkens the ones that changed.
    pub fn tick_furnaces(&self) {
        let middle = |p: (i32, i32, i32)| (f64::from(p.0) + 0.5, f64::from(p.1) + 0.5, f64::from(p.2) + 0.5);
        // (What the furnace keeps is not to be asked for: they are held while they burn.)
        let fuel = |p: (i32, i32, i32), stack: &[u8]| {
            let case = crate::script::loot::Case { state: self.world.block_at_resident(p.0, p.1, p.2), kept: Some(crate::nbt::Tag::Compound(Vec::new())), ..crate::script::loot::Case::at(self, middle(p)) };
            crate::smelting::fuel(&crate::menu::Stack::from_raw(stack), &case)
        };
        let (changed, spilt) = self.world.entities().tick_furnaces(self.dim, |p| self.world.is_resident(p.0 >> 4, p.2 >> 4), &fuel);
        for (pos, stack) in spilt {
            self.drops.spawn(&self.players, self.next_entity_id(), middle(pos), stack);
        }
        for (pos, lit) in changed {
            if let Some(state) = self.world.block_at(pos.0, pos.1, pos.2) {
                if let Some(def) = self.world.blocks().def_of(state).filter(|d| crate::container::furnace_kind(&d.name).is_some()) {
                    let _ = self.edit_block(pos, def.with(state, &[("lit", if lit { "true" } else { "false" })]));
                }
            }
        }
    }

    /// Runs everything that has come due: buttons pop back out and fluids flow.
    pub fn run_scheduled(&self, now: i64) {
        let blocks = self.world.blocks();
        let mut changed = Vec::new();
        // Work through what is due for a few milliseconds at most, so a flood
        // spreads over several ticks instead of stalling the server.
        let started = std::time::Instant::now();
        for _ in 0..UPDATES_PER_TICK {
            if started.elapsed() > UPDATE_BUDGET {
                break;
            }
            let pos = {
                let mut schedule = self.scheduled.lock().unwrap_or_else(|e| e.into_inner());
                if !schedule.queue.peek().is_some_and(|e| e.0.0 <= now) {
                    break;
                }
                let Some(std::cmp::Reverse((_, pos))) = schedule.queue.pop() else { break };
                schedule.pending.remove(&pos);
                pos
            };
            // Chunks already let go of are left alone: reading them would mean making them again.
            // (What waits there is found again when somebody comes back.)
            if !self.world.is_resident(pos.0 >> 4, pos.2 >> 4) {
                self.sculk.forget((pos.0 >> 4, pos.2 >> 4));
                continue;
            }
            let Some(state) = self.world.block_at(pos.0, pos.1, pos.2) else { continue };
            // (A fluid looks for a way down up to four blocks from the next.)
            if blocks.fluid_of(state).is_some() && !self.land_round(pos, 5) {
                self.schedule(5, pos);
                continue;
            }
            if blocks.liquid_of(state).is_some() {
                crate::fluid::tick(self, pos, &mut changed);
                continue;
            }
            // (Water round a block flows from it, whatever else the block has to do.)
            if blocks.fluid_of(state).is_some() {
                crate::fluid::tick(self, pos, &mut changed);
            }
            if crate::gravity::falls(blocks.name_of(state)) {
                crate::gravity::check(self, pos);
            } else if crate::script::blocks::is_command_block(blocks.name_of(state)) {
                if let Some(shared) = self.arc() {
                    crate::script::blocks::tick(&shared, pos);
                }
            } else if blocks.name_of(state) == "structure_block" {
                if let Some(shared) = self.arc() {
                    crate::mapmaker::tick(&shared, pos);
                }
            } else if crate::redstone::scheduled(self, pos) {
                // A redstone part's time came.
            } else if crate::fire::burns(state) {
                crate::fire::tick(self, pos, state);
            } else if blocks.name_of(state) == "composter" {
                crate::farming::composter_ready(self, pos);
            } else if blocks.name_of(state) == "frosted_ice" {
                crate::nature::frosted_ice(self, pos, state);
            } else if crate::nature::changing::due(self, pos, state) {
                // It hatched, died, tipped or faded.
            }
        }
        // (What changed more than once is told as it is now.)
        for (pos, state) in &mut changed {
            *state = self.world.block_at_resident(pos.0, pos.1, pos.2).unwrap_or(*state);
            if crate::fluid::holds_water(blocks, *state) {
                crate::gravity::wetted(self, *pos);
            }
        }
        self.announce(&changed);
        // Fluids flow by writing to the world directly (with no old state kept), and
        // rising lava or spreading water can change the light around them.
        self.announce_light_at(&changed.iter().map(|&(pos, _)| pos).collect::<Vec<_>>());
        crate::support::settle(self);
    }

    #[cfg(test)]
    pub fn age_for_tests(&self, ticks: i64) {
        self.world_ticks.store(ticks, Ordering::Relaxed);
    }

    pub fn world_ticks(&self) -> i64 {
        self.world_ticks.load(Ordering::Relaxed)
    }

    /// Advances the world by one tick and returns the new tick count.
    /// With `advance_time` off the time of day stays where it is.
    pub fn advance_world(&self) -> i64 {
        self.clocks.tick(self.rules.on(crate::gamerules::rule::ADVANCE_TIME));
        self.world_ticks.fetch_add(1, Ordering::Relaxed) + 1
    }

    /// Takes a block away, as breaking it does: water that was round it stays.
    pub fn take_block(&self, pos: (i32, i32, i32)) -> Result<bool, EditError> {
        let left = self.world.block_at(pos.0, pos.1, pos.2).map_or(0, |s| crate::fluid::left_behind(self.world.blocks(), s));
        self.edit_block(pos, left)
    }

    /// Changes a block and tells every player about it. Returns whether the
    /// block actually changed.
    pub fn edit_block(&self, pos: (i32, i32, i32), state: u16) -> Result<bool, EditError> {
        if !(self.limits().0..=self.limits().1).contains(&pos.1) {
            return Err(EditError::OutOfWorld);
        }
        if crate::java::heard::grows(self, pos, state) {
            return Ok(false);
        }
        // Whether a log is being taken away (leaves may then have nothing to hang on).
        let log_before = self.world.is_resident(pos.0 >> 4, pos.2 >> 4) && self.world.block_at(pos.0, pos.1, pos.2).is_some_and(|s| crate::leaves::is_log(self.world.blocks().name_of(s)));
        let mut old = state;
        let changed = self.world.set_block(pos, state, |was| {
            old = was;
            self.players.broadcast_near(frame(&BlockUpdate { pos, state: i32::from(state) }), pos.0, pos.2);
        })?;
        if changed {
            crate::happen::later(crate::happen::Of::Block, || about![self.dim, pos.0, pos.1, pos.2, self.world.blocks().describe(old), self.world.blocks().describe(state)]);
            crate::fluid::touch(self, pos);
            self.redstone.changed_from(self, pos, old, state);
            crate::vibrations::block(self, pos, old, state);
            self.places.changed(self, pos, old, state);
            crate::support::changed(self, pos, old, state);
            crate::conduit::placed(self, pos, state);
            crate::portal::neighbour_changed(self, pos);
            crate::fire::neighbour_changed(self, pos, state);
            crate::nature::changing::changed(self, pos, old, state);
            if self.world.blocks().name_of(old) == "frosted_ice" && self.world.blocks().name_of(state) != "frosted_ice" {
                crate::nature::frost_gone(self, pos);
            }
            if log_before && !crate::leaves::is_log(self.world.blocks().name_of(state)) {
                crate::leaves::log_removed(self, pos);
            }
            // Concrete powder hardens when water comes to it, or it to water.
            if self.world.blocks().name_of(state).ends_with("_concrete_powder") {
                crate::gravity::harden(self, pos);
            }
            if crate::fluid::holds_water(self.world.blocks(), state) {
                crate::gravity::wetted(self, pos);
            }
            // A spike hanging from what is gone falls.
            let under = (pos.0, pos.1 - 1, pos.2);
            if self.world.block_at_resident(under.0, under.1, under.2).is_some_and(|s| crate::gravity::hangs(self.world.blocks(), s)) {
                self.schedule(2, under);
            }
            // Sand and gravel fall when put over nothing, or when what held them goes.
            for p in [pos, (pos.0, pos.1 + 1, pos.2)] {
                if self.world.is_resident(p.0 >> 4, p.2 >> 4) && self.world.block_at(p.0, p.1, p.2).is_some_and(|s| crate::gravity::falls(self.world.blocks().name_of(s))) {
                    self.schedule(2, p);
                }
            }
            // A sign or chest that is no longer there loses its data.
            let entities = self.world.entities();
            let kind = Some(self.world.blocks().name_of(state));
            let sign_gone = entities.get(pos).is_some() && !kind.is_some_and(|n| n.ends_with("_sign"));
            let chest_gone = entities.chest(pos).is_some() && !kind.is_some_and(crate::container::holds_items);
            let furnace_gone = entities.furnace(pos).is_some() && !kind.is_some_and(|n| crate::container::furnace_kind(n).is_some());
            if furnace_gone {
                crate::container::furnace_experience(self, pos, (f64::from(pos.0) + 0.5, f64::from(pos.1) + 0.5, f64::from(pos.2) + 0.5), None);
            }
            if crate::books::is_shelf(self.world.blocks().name_of(old)) && !kind.is_some_and(crate::books::is_shelf) {
                crate::books::shelf_gone(self, pos, old);
            }
            let shown_gone = entities.shows(pos).is_some_and(|had| kind.and_then(crate::blockentity::kind_of) != Some(had));
            let fire_gone = entities.campfire(pos).is_some() && !kind.is_some_and(|n| n.ends_with("campfire"));
            if entities.jukebox(pos).is_some_and(|j| j.since.is_some()) && kind != Some("jukebox") {
                self.players.broadcast_near(frame(&titan_protocol::packets::play::LevelEvent { event: 1011, pos, data: 0 }), pos.0, pos.2);
            }
            let bees_gone = !matches!(kind, Some("bee_nest" | "beehive")) && entities.bees_in(pos) > 0;
            if bees_gone || sign_gone || chest_gone || furnace_gone || shown_gone || fire_gone {
                self.world.entities().remove(pos);
                self.world.forget_encoding((pos.0 >> 4, pos.2 >> 4));
            }
            self.announce_light(&[(pos, old, state)]);
        }
        Ok(changed)
    }

    /// The current clock state, ready to broadcast or send to a new player.
    pub fn time_frame(&self) -> Frame {
        let ticks = self.world_ticks();
        use crate::clock::OVERWORLD;
        // The client runs its own clocks on between updates, at the rate it is told.
        let advance = self.rules.on(crate::gamerules::rule::ADVANCE_TIME);
        let (partial, rate) = self.clocks.shown(OVERWORLD, advance);
        let others = self.other_clocks.iter().map(|&(clock, id)| {
            let (partial, rate) = self.clocks.shown(clock, advance);
            (id, self.clocks.total(clock, ticks), partial, rate)
        }).collect();
        frame(&SetTime { game_time: ticks, clock: self.overworld_clock, clock_ticks: self.clocks.total(OVERWORLD, ticks), rate, partial, others })
    }

    /// The time as one player is shown it, whatever it is: so many ticks, standing still or going on.
    pub fn time_frame_of(&self, clock_ticks: i64, still: bool) -> Frame {
        let advance = !still && self.rules.on(crate::gamerules::rule::ADVANCE_TIME);
        let (partial, rate) = self.clocks.shown(crate::clock::OVERWORLD, advance);
        frame(&SetTime { game_time: self.world_ticks(), clock: self.overworld_clock, clock_ticks, rate: if still { 0.0 } else { rate }, partial, others: Vec::new() })
    }

    /// The ticks on a clock (`crate::clock::OVERWORLD` or `END`).
    pub fn clock_total(&self, clock: usize) -> i64 {
        self.clocks.total(clock, self.world_ticks())
    }

    /// Sets a clock to so many ticks and tells every player.
    pub fn set_clock_total(&self, clock: usize, total: i64) {
        self.clocks.set(clock, self.world_ticks(), total);
        self.tell_time();
    }

    /// Tells every player the time as it now is (a clock was moved, paused or set to another rate).
    pub fn tell_time(&self) {
        self.players.broadcast_everywhere(self.time_frame());
    }

    /// The time of day, 0 to 23999.
    pub fn day_time(&self) -> i64 {
        self.clock_total(crate::clock::OVERWORLD).rem_euclid(24_000)
    }

    /// Moves the overworld's clock on to a time of day (the next time it comes round, as the
    /// game goes to a marker: the days that have passed are kept) and tells every player.
    pub fn set_day_time(&self, time: i64) {
        self.add_day_time((time.rem_euclid(24_000) - self.day_time()).rem_euclid(24_000));
    }

    pub fn add_day_time(&self, ticks: i64) {
        self.clocks.add(crate::clock::OVERWORLD, self.world_ticks(), ticks);
        self.tell_time();
    }

    /// Whether it is raining (or thundering).
    pub fn raining(&self) -> bool {
        self.weather() > 0
    }

    pub fn weather(&self) -> u8 {
        self.skies.shown()
    }

    /// What a client must be told to show the weather as it is.
    pub fn weather_frames(&self) -> Vec<Frame> {
        use titan_protocol::packets::play::GameEvent;
        let (rain, thunder) = self.skies.levels();
        let mut frames = Vec::new();
        if self.weather() > 0 {
            frames.push(frame(&GameEvent { event: GameEvent::BEGIN_RAINING, value: 0.0 }));
        }
        frames.push(frame(&GameEvent { event: GameEvent::RAIN_LEVEL, value: rain }));
        frames.push(frame(&GameEvent { event: GameEvent::THUNDER_LEVEL, value: thunder }));
        frames
    }
}

impl Shared {
    /// This dimension's folder, if the world is saved: the world folder for the overworld.
    pub fn folder(&self) -> Option<std::path::PathBuf> {
        if self.config.world_dir.as_os_str().is_empty() {
            return None;
        }
        Some(folder_of(&self.config.world_dir, self.dim))
    }
}

/// The folder of a dimension's own files: the world folder for the overworld.
pub fn folder_of(world: &std::path::Path, dim: u8) -> std::path::PathBuf {
    match dim {
        0 => world.to_owned(),
        1 => dimension_dir(world, crate::layout::NETHER),
        2 => dimension_dir(world, crate::layout::END),
        n => world.join(pack_folder(crate::land::name_of(n))),
    }
}

/// The folder of a data pack's world within the world's.
fn pack_folder(name: &str) -> String {
    let (space, path) = name.split_once(':').unwrap_or(("minecraft", name));
    // (A pack's names come from its files; none may lead out of the folder.)
    let safe = |t: &str| t.split('/').filter(|p| !p.is_empty() && *p != "." && *p != "..").collect::<Vec<_>>().join("/");
    format!("dimensions/{}/{}", safe(space), safe(path))
}

/// Where a dimension's folder is: inside the world folder, as the game keeps them; or, for a
/// world that came from an older Paper, which kept them in folders beside it
/// (`world_nether/DIM-1`, `world_the_end/DIM1`), there.
pub fn dimension_dir(world: &std::path::Path, folder: &str) -> std::path::PathBuf {
    let ours = world.join(folder);
    let (beside, inside) = match folder {
        crate::layout::NETHER => ("nether", "DIM-1"),
        crate::layout::END => ("the_end", "DIM1"),
        _ => return ours,
    };
    let name = world.file_name().map_or_else(|| "world".to_owned(), |n| n.to_string_lossy().into_owned());
    let paper = world.with_file_name(format!("{name}_{beside}")).join(inside);
    if !ours.join("region").exists() && paper.join("region").exists() { paper } else { ours }
}

/// The chunks whose light a light-changing edit at `pos` can reach: light
/// travels 14 blocks, so only edits near a border reach the next chunk.
fn light_update_chunks(pos: (i32, i32, i32)) -> impl Iterator<Item = (i32, i32)> {
    let (cx, cz, lx, lz) = (pos.0 >> 4, pos.2 >> 4, pos.0 & 15, pos.2 & 15);
    (-1..=1).flat_map(move |dx| {
        let x_ok = (dx != -1 || lx < 14) && (dx != 1 || lx >= 2);
        (-1..=1).filter_map(move |dz| {
            let z_ok = (dz != -1 || lz < 14) && (dz != 1 || lz >= 2);
            (x_ok && z_ok).then_some((cx + dx, cz + dz))
        })
    })
}

#[cfg(test)]
mod dimension_tests {
    use super::*;
    use crate::layout::{END, NETHER};

    #[test]
    fn a_papers_nether_and_end_are_found_beside_the_world() {
        let base = std::env::temp_dir().join(format!("titan-dims-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let world = base.join("world");
        assert_eq!(dimension_dir(&world, NETHER), world.join(NETHER), "a new world keeps them inside, as the game does");
        std::fs::create_dir_all(base.join("world_nether").join("DIM-1").join("region")).unwrap();
        std::fs::create_dir_all(base.join("world_the_end").join("DIM1").join("region")).unwrap();
        assert_eq!(dimension_dir(&world, NETHER), base.join("world_nether").join("DIM-1"));
        assert_eq!(dimension_dir(&world, END), base.join("world_the_end").join("DIM1"));
        // Once the game's own layout has regions, that is the one used.
        std::fs::create_dir_all(world.join(NETHER).join("region")).unwrap();
        assert_eq!(dimension_dir(&world, NETHER), world.join(NETHER));
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn light_updates_reach_nearby_chunks_within_fourteen_blocks() {
        use std::collections::HashSet;
        // Local x/z in chunk (0, 0); light reaches all eight neighbours from the middle.
        let set = |lx: i32, lz: i32| light_update_chunks((lx, -60, lz)).collect::<HashSet<_>>();
        let square = |xs: &[i32], zs: &[i32]| xs.iter().flat_map(|&x| zs.iter().map(move |&z| (x, z))).collect::<HashSet<_>>();
        assert_eq!(set(8, 8), square(&[-1, 0, 1], &[-1, 0, 1]));
        // Fourteen blocks from the far edges: those two directions are out of reach.
        assert_eq!(set(14, 14), square(&[0, 1], &[0, 1]));
        assert_eq!(set(1, 1), square(&[-1, 0], &[-1, 0]));
        // Thirteen blocks from an edge still reaches it.
        assert_eq!(set(13, 13), square(&[-1, 0, 1], &[-1, 0, 1]));
    }
}
