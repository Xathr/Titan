//! The weather: rain and thunder that come and go by themselves, the snow
//! and ice they leave, cauldrons filling, and lightning.
//!
//! Only the overworld has weather. How long each spell lasts, and how fast
//! the sky darkens (a hundredth a tick), are the game's.

use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, OnceLock};

use titan_protocol::packets::play::{GameEvent, LevelEvent, RemoveEntities, SpawnObject};
use titan_worldgen::legacy_noise::{FrozenTemperature, Simplex};

use crate::enchant::chance;
use crate::gamerules::rule;
use crate::nbt::{self, Tag, compound};
use crate::players::frame;
use crate::state::Shared;

type Pos = (i32, i32, i32);
type V3 = (f64, f64, f64);

/// Where the game keeps the weather, in the world folder.
const FILE: &str = "data/minecraft/weather.dat";
const RAIN_DELAY: (i32, i32) = (12_000, 180_000);
const RAIN_DURATION: (i32, i32) = (12_000, 24_000);
const THUNDER_DELAY: (i32, i32) = (12_000, 180_000);
const THUNDER_DURATION: (i32, i32) = (3_600, 15_600);
const SEA_LEVEL: i32 = 63;
/// Lightning in the entity type registry.
const LIGHTNING_BOLT: i32 = 80;
/// How many chunks round a player things happen in by themselves.
const NEAR: i32 = 8;

fn between((low, high): (i32, i32)) -> i32 {
    low + chance((high - low + 1) as u32) as i32
}

/// How long each spell still lasts, and how dark the sky is now.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct Times {
    clear: i32,
    rain: i32,
    thunder: i32,
    raining: bool,
    thundering: bool,
    rain_level: f32,
    thunder_level: f32,
}

impl Times {
    /// One tick: with `runs`, the time left runs down and the weather turns when it is up.
    fn tick(&mut self, runs: bool) {
        if runs {
            if self.clear > 0 {
                self.clear -= 1;
                self.thunder = i32::from(!self.thundering);
                self.rain = i32::from(!self.raining);
                (self.thundering, self.raining) = (false, false);
            } else {
                if self.thunder > 0 {
                    self.thunder -= 1;
                    self.thundering ^= self.thunder == 0;
                } else {
                    self.thunder = between(if self.thundering { THUNDER_DURATION } else { THUNDER_DELAY });
                }
                if self.rain > 0 {
                    self.rain -= 1;
                    self.raining ^= self.rain == 0;
                } else {
                    self.rain = between(if self.raining { RAIN_DURATION } else { RAIN_DELAY });
                }
            }
        }
        let toward = |level: f32, on: bool| (if on { level + 0.01 } else { level - 0.01 }).clamp(0.0, 1.0);
        self.thunder_level = toward(self.thunder_level, self.thundering);
        self.rain_level = toward(self.rain_level, self.raining);
    }

    /// 0 clear, 1 rain, 2 thunder.
    fn shown(&self) -> u8 {
        if self.rain_level <= 0.2 {
            0
        } else if self.thunder_level * self.rain_level > 0.9 {
            2
        } else {
            1
        }
    }
}

/// Lightning that has struck: its flashes still to come and who it has hit.
struct Bolt {
    dim: u8,
    id: i32,
    at: V3,
    life: i32,
    flashes: u32,
    /// Only for show: it lights and hurts nothing.
    harmless: bool,
    hit: Vec<i32>,
    /// How many blocks it set alight.
    blocks_set_on_fire: i32,
}

/// The weather of the overworld, and the lightning of every dimension.
#[derive(Default)]
pub struct Skies {
    times: Mutex<Times>,
    bolts: Mutex<Vec<Bolt>>,
    file: Option<PathBuf>,
}

fn locked<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(|e| e.into_inner())
}

impl Skies {
    /// The weather kept in a world folder, or clear skies.
    pub fn load(dir: Option<PathBuf>) -> Self {
        let file = dir.map(|d| d.join(FILE));
        let times = file.as_ref().and_then(|f| std::fs::read(f).ok()).and_then(|b| nbt::read_root(&nbt::ungzip(&b).ok()?).ok()).and_then(|tag| {
            let data = tag.get("data")?;
            let number = |key: &str| data.get(key).and_then(Tag::as_int).unwrap_or(0);
            let (raining, thundering) = (number("raining") != 0, number("thundering") != 0);
            Some(Times { clear: number("clear_weather_time"), rain: number("rain_time"), thunder: number("thunder_time"), raining, thundering, rain_level: f32::from(u8::from(raining)), thunder_level: f32::from(u8::from(raining && thundering)) })
        });
        Self { times: Mutex::new(times.unwrap_or_default()), file, ..Self::default() }
    }

    /// Writes the weather to the world folder, as the game keeps it.
    pub fn save(&self) {
        let Some(file) = &self.file else { return };
        let t = *locked(&self.times);
        let data = compound([
            ("clear_weather_time", Tag::Int(t.clear)),
            ("rain_time", Tag::Int(t.rain)),
            ("thunder_time", Tag::Int(t.thunder)),
            ("raining", Tag::Byte(i8::from(t.raining))),
            ("thundering", Tag::Byte(i8::from(t.thundering))),
        ]);
        let tag = compound([("DataVersion", Tag::Int(crate::anvil::DATA_VERSION)), ("data", data)]);
        let write = || {
            if let Some(dir) = file.parent() {
                std::fs::create_dir_all(dir)?;
            }
            let temp = file.with_extension("dat_new");
            std::fs::write(&temp, nbt::gzip(&nbt::write_root(&tag)))?;
            std::fs::rename(temp, file)
        };
        if let Err(err) = write() {
            tracing::error!(%err, "could not save the weather");
        }
    }

    /// The weather as it is now: 0 clear, 1 rain, 2 thunder.
    pub fn shown(&self) -> u8 {
        locked(&self.times).shown()
    }

    /// The weather it is set to (0 clear, 1 rain, 2 thunder), which the sky takes a few
    /// seconds to follow: what the game calls raining and thundering.
    pub fn meant(&self) -> u8 {
        let t = locked(&self.times);
        if !t.raining {
            0
        } else if t.thundering {
            2
        } else {
            1
        }
    }

    /// How dark the rain and the thunder make it, 0 to 1.
    pub fn levels(&self) -> (f32, f32) {
        let t = locked(&self.times);
        (t.rain_level, t.thunder_level)
    }

    /// Turns the weather (0 clear, 1 rain, 2 thunder), for `ticks` or as long as the game
    /// would pick. The sky takes a few seconds to follow.
    pub fn set(&self, weather: u8, ticks: Option<i32>) {
        let was = *locked(&self.times);
        if was.raining != (weather > 0) && crate::java::heard::sky(false, weather > 0) || was.thundering != (weather > 1) && crate::java::heard::sky(true, weather > 1) {
            return;
        }
        let mut t = locked(&self.times);
        let last = ticks.unwrap_or_else(|| between([RAIN_DELAY, RAIN_DURATION, THUNDER_DURATION][usize::from(weather.min(2))]));
        t.clear = if weather == 0 { last } else { 0 };
        t.rain = if weather == 0 { 0 } else { last };
        t.thunder = t.rain;
        t.raining = weather > 0;
        t.thundering = weather > 1;
    }

    /// Clear skies, with new times to be picked, as after a night slept through.
    pub fn reset(&self) {
        let mut t = locked(&self.times);
        *t = Times { rain_level: t.rain_level, thunder_level: t.thunder_level, ..Times::default() };
    }

    /// Ticks of clear weather to come, to the rain's next change, and to the thunder's.
    pub fn left(&self) -> (i32, i32, i32) {
        let t = locked(&self.times);
        (t.clear, t.rain, t.thunder)
    }

    /// Sets one of those (0 clear, 1 rain, 2 thunder).
    pub fn put_left(&self, which: u8, ticks: i32) {
        let mut t = locked(&self.times);
        match which {
            0 => t.clear = ticks,
            1 => t.rain = ticks,
            _ => t.thunder = ticks,
        }
    }

    /// Puts the sky at once where the weather is heading (for tests).
    #[cfg(test)]
    pub fn settle(&self) {
        let mut t = locked(&self.times);
        t.rain_level = f32::from(u8::from(t.raining));
        t.thunder_level = f32::from(u8::from(t.thundering));
    }
}

/// How warm a biome is and what falls there.
pub struct Climate {
    temperature: f32,
    falls: bool,
    /// Ice in patches, as in the frozen oceans.
    frozen: bool,
}

/// What comes down at a place while it rains.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Falls {
    Rain,
    Snow,
}

impl Climate {
    /// A biome's climate, by its name.
    pub fn of(biome: &str) -> Option<&'static Climate> {
        // (Data packs' biomes, and those of the game's they write over, after the game's.)
        static ALL: OnceLock<std::collections::HashMap<&'static str, Climate>> = OnceLock::new();
        let theirs = || crate::extras::of("worldgen/biome").map(|(name, v)| (name, Climate { temperature: v["temperature"].as_f64().unwrap_or(0.5) as f32, falls: v["has_precipitation"] == true, frozen: v["temperature_modifier"] == "frozen" }));
        ALL.get_or_init(|| {
            let line = |l: &'static str| {
                let mut w = l.split(' ');
                let name = w.next()?;
                let temperature = w.next()?.parse().ok()?;
                let mut yes = || w.next() == Some("1");
                Some((name, Climate { temperature, falls: yes(), frozen: yes() }))
            };
            include_str!("../data/climate.txt").lines().filter_map(line).chain(theirs()).collect()
        })
        .get(biome)
    }

    /// How warm it is at a place: colder the higher it is.
    fn at(&self, (x, y, z): Pos) -> f32 {
        static NOISE: OnceLock<(Simplex, FrozenTemperature)> = OnceLock::new();
        let (noise, frozen) = NOISE.get_or_init(|| (Simplex::new(&mut titan_worldgen::random::LegacyRandom::new(1234)), FrozenTemperature::new()));
        let base = if self.frozen { frozen.modify(x, z, self.temperature) } else { self.temperature };
        let snow_level = SEA_LEVEL + 17;
        if y <= snow_level {
            return base;
        }
        let v = noise.get_2d(f64::from(x as f32 / 8.0), f64::from(z as f32 / 8.0)) * 8.0;
        base - (v + y as f32 - snow_level as f32) * 0.05 / 40.0
    }

    pub fn warm(&self, at: Pos) -> bool {
        self.at(at) >= 0.15
    }

    /// What falls at a place, if anything does there.
    pub fn falls(&self, at: Pos) -> Option<Falls> {
        self.falls.then(|| if self.warm(at) { Falls::Rain } else { Falls::Snow })
    }
}

/// The climate at a place, if its biomes are known already (they are asked for if not).
pub fn climate(shared: &Shared, (x, y, z): Pos) -> Option<&'static Climate> {
    if !shared.mobs.biomes_ready(shared, (x >> 4, z >> 4)) {
        return None;
    }
    Climate::of(&shared.world.biome_at(x, y, z))
}

/// The lowest layer of a column with nothing over it that stops rain: the first above
/// the highest block that is solid, leaves or a fluid.
pub fn open_from(shared: &Shared, x: i32, z: i32) -> Option<i32> {
    static STOPS: OnceLock<Vec<bool>> = OnceLock::new();
    let blocks = shared.world.blocks();
    let stops = STOPS.get_or_init(|| {
        let named = crate::script::game_block_tag("blocks_motion_in_heightmap");
        let states = crate::anvil::States::get();
        (0..blocks.states() as u16).map(|s| blocks.fluid_of(s).is_some() || states.property(s, "waterlogged") == Some("true") || matches!(states.name(s), "seagrass" | "tall_seagrass" | "kelp" | "kelp_plant" | "bubble_column") || named.contains(states.name(s))).collect()
    });
    let (mut y, mut state) = shared.world.top_block(x, z)?;
    while !stops.get(usize::from(state)).copied().unwrap_or(false) {
        y -= 1;
        state = shared.world.block_at_resident(x, y, z)?;
    }
    Some(y + 1)
}

/// What is falling on a place just now: nothing under a roof, in fair weather or in a desert.
pub fn falling_on(shared: &Shared, at: Pos) -> Option<Falls> {
    if !crate::environment::weathers(shared) || !shared.raining() || open_from(shared, at.0, at.2)? > at.1 {
        return None;
    }
    climate(shared, at)?.falls(at)
}

/// Whether rain falls on a place.
pub fn rain_on(shared: &Shared, at: Pos) -> bool {
    falling_on(shared, at) == Some(Falls::Rain)
}

/// One tick of a dimension's sky.
pub fn tick(shared: &Shared) {
    if shared.dim == 0 {
        turn(shared);
        near_players(shared);
        spring_traps(shared);
    }
    flash(shared);
}

/// The weather moves on, and everyone is told.
fn turn(shared: &Shared) {
    let runs = shared.rules.on(rule::ADVANCE_WEATHER);
    let (before, after) = {
        let mut t = locked(&shared.skies.times);
        let before = *t;
        t.tick(runs);
        (before, *t)
    };
    // (Asked once the lock is let go: a plugin may look at the weather. One it stopped is tried for again later.)
    if before.raining != after.raining && crate::java::heard::sky(false, after.raining) {
        locked(&shared.skies.times).raining = before.raining;
    }
    if before.thundering != after.thundering && crate::java::heard::sky(true, after.thundering) {
        locked(&shared.skies.times).thundering = before.thundering;
    }
    let tell = |event: u8, value: f32| shared.players.broadcast(frame(&GameEvent { event, value }));
    if before.rain_level != after.rain_level {
        tell(GameEvent::RAIN_LEVEL, after.rain_level);
    }
    if before.thunder_level != after.thunder_level {
        tell(GameEvent::THUNDER_LEVEL, after.thunder_level);
    }
    if (before.shown() > 0) != (after.shown() > 0) {
        tell(if after.shown() > 0 { GameEvent::BEGIN_RAINING } else { GameEvent::END_RAINING }, 0.0);
        tell(GameEvent::RAIN_LEVEL, after.rain_level);
        tell(GameEvent::THUNDER_LEVEL, after.thunder_level);
    }
}

/// How many times something with one chance in `odds` for each of `n` tries happens, near enough.
fn times(n: u32, odds: u32) -> u32 {
    n / odds + u32::from(chance(odds) < n % odds)
}

/// Snow, ice and lightning in the chunks round each player.
fn near_players(shared: &Shared) {
    let speed = shared.rules.number(rule::RANDOM_TICK_SPEED).clamp(0, 4096) as u32;
    let reach = i32::from(shared.config.view_distance).clamp(2, NEAR);
    let wide = (2 * reach + 1) as u32;
    let thunder = shared.weather() == 2;
    let chunks: Vec<(i32, i32)> = shared.players.positions().iter().map(|p| (p.0.floor() as i32 >> 4, p.2.floor() as i32 >> 4)).collect();
    for (i, home) in chunks.iter().enumerate() {
        // A random column round them, unless it belongs to someone before them.
        let column = || {
            let c = (home.0 + chance(wide) as i32 - reach, home.1 + chance(wide) as i32 - reach);
            let theirs = chunks[..i].iter().any(|o| (o.0 - c.0).abs() <= reach && (o.1 - c.1).abs() <= reach);
            (!theirs && shared.world.is_resident(c.0, c.1)).then(|| (c.0 * 16 + chance(16) as i32, c.1 * 16 + chance(16) as i32))
        };
        for _ in 0..times(wide * wide * speed, 48) {
            if let Some((x, z)) = column() {
                settle(shared, x, z);
            }
        }
        if thunder {
            for _ in 0..times(wide * wide, 100_000) {
                if let Some((x, z)) = column() {
                    thunderclap(shared, x, z);
                }
            }
        }
    }
}

/// How bright the blocks' light is at a place, if known (it is asked for if not).
fn block_light(shared: &Shared, at: Pos) -> Option<u8> {
    shared.mobs.light_ready(shared, (at.0 >> 4, at.2 >> 4)).then(|| shared.world.light_kept(at.0, at.1, at.2)).flatten().map(|l| l.1)
}

/// The top of one column: water freezes, snow lies deeper, a cauldron fills.
pub fn settle(shared: &Shared, x: i32, z: i32) {
    let blocks = shared.world.blocks();
    let Some(y) = open_from(shared, x, z) else { return };
    let (top, below) = ((x, y, z), (x, y - 1, z));
    let Some(climate) = climate(shared, top) else { return };
    let at = |p: Pos| shared.world.block_at_resident(p.0, p.1, p.2);
    let dark = |p: Pos| block_light(shared, p).is_some_and(|l| l < 10);
    let water = blocks.state_of("water");
    if at(below) == water && !climate.warm(below) {
        let open_water = [(1, 0), (-1, 0), (0, 1), (0, -1)].iter().all(|d| at((x + d.0, y - 1, z + d.1)).is_some_and(|s| crate::fluid::holds_water(blocks, s)));
        if !open_water && dark(below) {
            if let Some(ice) = blocks.state_of("ice").filter(|ice| !crate::java::heard::forms(shared, below, *ice)) {
                let _ = shared.edit_block(below, ice);
            }
        }
    }
    if !shared.raining() {
        return;
    }
    let deepest = shared.rules.number(rule::MAX_SNOW).clamp(0, 8);
    let (Some(here), Some(snow)) = (at(top), blocks.state_of("snow")) else { return };
    if deepest > 0 && climate.falls(top) == Some(Falls::Snow) && dark(top) {
        if blocks.name_of(here) == "snow" {
            let layers: i32 = blocks.property(here, "layers").and_then(|l| l.parse().ok()).unwrap_or(8);
            let deeper = blocks.changed(here, &[("layers", &(layers + 1).to_string())]);
            if layers < deepest && !crate::java::heard::forms(shared, top, deeper) {
                let _ = shared.edit_block(top, deeper);
            }
        } else if blocks.is_air(here) && at((x, y - 1, z)).is_some_and(|s| bears_snow(shared, s)) && !crate::java::heard::forms(shared, top, snow) {
            let _ = shared.edit_block(top, snow);
        }
    }
    // As in `CauldronBlock.shouldHandlePrecipitation`, rain and snow only reach the
    // contents when the block right above the cauldron is air.
    if blocks.is_air(here)
        && let (Some(falls), Some(state)) = (climate.falls(below), at(below))
    {
        fill_cauldron(shared, below, state, falls);
    }
}

/// Whether a layer of snow can lie on a block.
fn bears_snow(shared: &Shared, state: u16) -> bool {
    match shared.world.blocks().name_of(state) {
        "ice" | "barrier" => false,
        "honey_block" | "soul_sand" | "mud" => true,
        "snow" => shared.world.blocks().property(state, "layers") == Some("8"),
        _ => crate::physics::face_full(state, (0, 1, 0)),
    }
}

/// Rain fills a cauldron with water one time in twenty, snow with powder snow one in ten.
fn fill_cauldron(shared: &Shared, pos: Pos, state: u16, falls: Falls) {
    let blocks = shared.world.blocks();
    let (into, odds) = if falls == Falls::Rain { ("water_cauldron", 20) } else { ("powder_snow_cauldron", 10) };
    let name = blocks.name_of(state);
    if !(name == "cauldron" || name == into) || chance(odds) != 0 {
        return;
    }
    let next = match blocks.property(state, "level") {
        None => blocks.state_of(into).map(|s| blocks.changed(s, &[("level", "1")])),
        Some("1") => Some(blocks.changed(state, &[("level", "2")])),
        Some("2") => Some(blocks.changed(state, &[("level", "3")])),
        _ => None,
    };
    if let Some(next) = next {
        let _ = shared.edit_block(pos, next);
    }
}

/// Lightning wants to strike a column: a rod nearby draws it, then someone standing
/// under the open sky, and otherwise it hits the ground.
fn thunderclap(shared: &Shared, x: i32, z: i32) {
    let Some(top) = open_from(shared, x, z) else { return };
    let mut at = (x, top, z);
    if let Some(rod) = rod_near(shared, at) {
        at = (rod.0, rod.1 + 1, rod.2);
    } else {
        let near = |p: &V3| (p.0 - f64::from(x) - 0.5).abs() <= 3.8 && (p.2 - f64::from(z) - 0.5).abs() <= 3.8 && p.1 >= f64::from(top) - 4.8;
        let feet = |p: V3| (p.0.floor() as i32, p.1.floor() as i32, p.2.floor() as i32);
        let mut under: Vec<Pos> = shared.players.lively().into_iter().chain(shared.mobs.nearby((f64::from(x) + 0.5, f64::from(top), f64::from(z) + 0.5), 48.0).into_iter().map(|m| m.2)).filter(near).map(feet).collect();
        under.retain(|p| open_from(shared, p.0, p.2).is_some_and(|o| o <= p.1));
        if !under.is_empty() {
            at = under[chance(under.len() as u32) as usize];
        }
    }
    if !rain_on(shared, at) {
        return;
    }
    let spot = (f64::from(at.0) + 0.5, f64::from(at.1), f64::from(at.2) + 0.5);
    let on_rod = shared.world.block_at_resident(at.0, at.1 - 1, at.2).is_some_and(|s| shared.world.blocks().name_of(s).ends_with("lightning_rod"));
    // Now and then it brings a skeleton horse, waiting for someone to come near.
    let trap = shared.rules.on(rule::SPAWN_MOBS) && !on_rod && f64::from(chance(1 << 24)) / f64::from(1 << 24) < crate::dwell::hard_at(shared, spot.0, spot.2) * 0.01;
    if trap {
        if let Some(id) = shared.mobs.summon_with(shared, "skeleton_horse", spot, None) {
            shared.mobs.set_trap(id);
        }
    }
    strike(shared, spot, trap);
}

/// The nearest lightning rod standing under the open sky, within 128 blocks.
fn rod_near(shared: &Shared, at: Pos) -> Option<Pos> {
    let (cx, cz) = (at.0 >> 4, at.2 >> 4);
    let far = |p: &Pos| i64::from(p.0 - at.0).pow(2) + i64::from(p.1 - at.1).pow(2) + i64::from(p.2 - at.2).pow(2);
    (-8..=8)
        .flat_map(|dx| (-8..=8).map(move |dz| (cx + dx, cz + dz)))
        .flat_map(|(x, z)| shared.world.find_in_chunk(x, z, |n| n.ends_with("lightning_rod")))
        .filter(|p| far(p) <= 128 * 128 && shared.world.top_block(p.0, p.2).is_some_and(|t| t.0 == p.1))
        .min_by_key(far)
}

/// Lightning strikes a spot. A `harmless` one is only for show. Returns its entity's id.
pub fn strike(shared: &Shared, at: V3, harmless: bool) -> i32 {
    let id = shared.next_entity_id();
    if crate::happen::tell(crate::happen::Of::Lightning, || about![shared.dim, at.0, at.1, at.2, harmless]).no() {
        return id;
    }
    shared.players.broadcast(frame(&SpawnObject { entity_id: id, uuid: uuid::Uuid::new_v4(), kind: LIGHTNING_BOLT, x: at.0, y: at.1, z: at.2, data: 0, velocity: (0.0, 0.0, 0.0), yaw: 0.0, pitch: 0.0 }));
    locked(&shared.skies.bolts).push(Bolt { dim: shared.dim, id, at, life: 2, flashes: chance(3) + 1, harmless, hit: Vec::new(), blocks_set_on_fire: 0 });
    id
}

/// One tick of the lightning of this dimension.
fn flash(shared: &Shared) {
    let mut mine: Vec<Bolt> = {
        let mut bolts = locked(&shared.skies.bolts);
        if bolts.is_empty() {
            return;
        }
        let (mine, others) = bolts.drain(..).partition(|b| b.dim == shared.dim);
        *bolts = others;
        mine
    };
    mine.retain_mut(|b| {
        if b.life == 2 {
            if shared.rules.difficulty() >= 2 {
                scorch(shared, b, 4);
            }
            // What it struck: a rod gives power, copper is cleaned of its rust.
            let under = (b.at.0.floor() as i32, (b.at.1 - 1.0e-6).floor() as i32, b.at.2.floor() as i32);
            power_rod(shared, under);
            clean_copper(shared, under);
        }
        b.life -= 1;
        if b.life < 0 {
            if b.flashes == 0 {
                if !b.harmless {
                    lightning_struck(shared, b);
                }
                shared.players.broadcast(frame(&RemoveEntities { entity_ids: vec![b.id] }));
                return false;
            }
            if b.life < -(chance(10) as i32) {
                b.flashes -= 1;
                b.life = 1;
                scorch(shared, b, 0);
            }
        }
        if b.life >= 0 && !b.harmless {
            hurt_near(shared, b);
        }
        true
    });
    locked(&shared.skies.bolts).append(&mut mine);
}

/// Everything within three blocks is hurt and set alight, once.
fn hurt_near(shared: &Shared, b: &mut Bolt) {
    let at = b.at;
    for (uuid, p) in shared.players.targets() {
        let id = shared.players.entity_id_of(uuid).unwrap_or(0);
        if (p.0 - at.0).abs() < 3.3 && (p.2 - at.2).abs() < 3.3 && p.1 > at.1 - 4.8 && p.1 < at.1 + 9.0 && !b.hit.contains(&id) {
            b.hit.push(id);
            shared.players.harm_player(uuid, 5.0, "lightning_bolt");
            shared.players.ignite(uuid, 8);
        }
    }
    shared.mobs.struck_by_lightning(shared, at, &mut b.hit);
}

/// Sets the spot and a few round it on fire, counting what caught.
fn scorch(shared: &Shared, b: &mut Bolt, more: u32) {
    let at = (b.at.0.floor() as i32, b.at.1.floor() as i32, b.at.2.floor() as i32);
    if b.harmless || !crate::fire::may_spread(shared, at) {
        return;
    }
    if crate::fire::put(shared, at, "LIGHTNING") {
        b.blocks_set_on_fire += 1;
    }
    for _ in 0..more {
        let off = || chance(3) as i32 - 1;
        if crate::fire::put(shared, (at.0 + off(), at.1 + off(), at.2 + off()), "LIGHTNING") {
            b.blocks_set_on_fire += 1;
        }
    }
}

/// The end of a bolt: players near a strike with a villager standing by
/// who was not struck hear of it (`lightning_strike`, for Surge Protector).
fn lightning_struck(shared: &Shared, b: &Bolt) {
    if b.blocks_set_on_fire > 0 {
        return;
    }
    let bystander = shared.mobs.nearby(b.at, 30.0).into_iter().any(|(id, kind, pos)| {
        kind == "villager"
            && !b.hit.contains(&id)
            && (pos.0 - b.at.0).abs() <= 15.0
            && (pos.2 - b.at.2).abs() <= 15.0
            && pos.1 >= b.at.1 - 15.0
            && pos.1 <= b.at.1 + 21.0
    });
    if !bystander {
        return;
    }
    for (uuid, p) in shared.players.targets() {
        let (dx, dy, dz) = (p.0 - b.at.0, p.1 - b.at.1, p.2 - b.at.2);
        if dx * dx + dy * dy + dz * dz <= 30.0 * 30.0 {
            crate::advancements::award(shared, uuid, "lightning_strike", &crate::advancements::Event { entity: Some("villager"), ..Default::default() });
        }
    }
}

fn power_rod(shared: &Shared, pos: Pos) {
    let blocks = shared.world.blocks();
    let Some(state) = shared.world.block_at_resident(pos.0, pos.1, pos.2).filter(|s| blocks.name_of(*s).ends_with("lightning_rod")) else { return };
    let _ = shared.edit_block(pos, blocks.changed(state, &[("powered", "true")]));
    shared.schedule(8, pos);
    let axis = match blocks.property(state, "facing") {
        Some("east" | "west") => 0,
        Some("north" | "south") => 2,
        _ => 1,
    };
    shared.players.broadcast_near(frame(&LevelEvent { event: 3002, pos, data: axis }), pos.0, pos.2);
}

/// The same block with a step (or `all`) of its rust gone, if it has any.
fn cleaner(shared: &Shared, state: u16, all: bool) -> Option<u16> {
    let name = shared.world.blocks().name_of(state);
    let (rest, step) = [("exposed_", ""), ("weathered_", "exposed_"), ("oxidized_", "weathered_")].iter().find_map(|(p, to)| Some((name.strip_prefix(p)?, *to)))?;
    // The full block of clean copper has a name of its own.
    let into = match (if all { "" } else { step }, rest) {
        ("", "copper") => "copper_block".to_owned(),
        (step, rest) => format!("{step}{rest}"),
    };
    crate::anvil::States::get().same_with_name(state, &into)
}

/// Struck copper loses all its rust, and copper round it some.
fn clean_copper(shared: &Shared, struck: Pos) {
    let blocks = shared.world.blocks();
    let at = |p: Pos| shared.world.block_at_resident(p.0, p.1, p.2);
    let Some(state) = at(struck) else { return };
    let name = blocks.name_of(state);
    if !name.contains("copper") && !name.ends_with("lightning_rod") || name.ends_with("_ore") || name == "raw_copper_block" {
        return;
    }
    if let Some(clean) = cleaner(shared, state, true) {
        let _ = shared.edit_block(struck, clean);
    }
    for _ in 0..chance(3) + 3 {
        let mut spot = struck;
        for _ in 0..=chance(8) {
            let copper = (0..10).find_map(|_| {
                let off = || chance(3) as i32 - 1;
                let p = (spot.0 + off(), spot.1 + off(), spot.2 + off());
                let s = at(p)?;
                let n = blocks.name_of(s);
                let rusts = !n.starts_with("waxed_") && !n.ends_with("_ore") && n != "raw_copper_block" && (n.contains("copper") || n.ends_with("lightning_rod"));
                rusts.then_some((p, s))
            });
            let Some((p, s)) = copper else { break };
            if let Some(clean) = cleaner(shared, s, false) {
                let _ = shared.edit_block(p, clean);
            }
            shared.players.broadcast_near(frame(&LevelEvent { event: 3002, pos: p, data: -1 }), p.0, p.2);
            spot = p;
        }
    }
}

/// A skeleton horse waiting for someone: once a player is within ten blocks, lightning
/// brings its rider and three more like it.
fn spring_traps(shared: &Shared) {
    for (id, at) in shared.mobs.sprung(shared, &shared.players.lively()) {
        strike(shared, at, true);
        for n in 0..4 {
            let horse = if n == 0 { Some(id) } else { shared.mobs.summon_with(shared, "skeleton_horse", at, None) };
            let rider = shared.mobs.summon_with(shared, "skeleton", at, None);
            if let (Some(horse), Some(rider)) = (horse, rider) {
                shared.mobs.trap_riders(shared, horse, rider);
                shared.mobs.seat(shared, None, Some(rider), horse);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_weather_turns_when_its_time_is_up_and_the_sky_follows() {
        let mut t = Times { rain: 2, thunder: 500, ..Times::default() };
        t.tick(true);
        assert!(!t.raining && t.rain == 1);
        t.tick(true);
        assert!(t.raining && t.shown() == 0, "the sky has only begun to darken");
        t.tick(true);
        assert!((RAIN_DURATION.0..=RAIN_DURATION.1).contains(&t.rain), "a new time is picked: {}", t.rain);
        for _ in 0..30 {
            t.tick(true);
        }
        assert_eq!(t.shown(), 1);
        // With the rule off nothing runs down, but the sky still follows.
        let rain = t.rain;
        (t.raining, t.thundering) = (true, true);
        for _ in 0..100 {
            t.tick(false);
        }
        assert_eq!((t.rain, t.shown()), (rain, 2));
        // Cleared by a command: it stays clear for as long as was asked, then the wait begins.
        (t.clear, t.raining, t.thundering) = (3, false, false);
        for _ in 0..3 {
            t.tick(true);
        }
        assert_eq!((t.clear, t.rain, t.thunder), (0, 1, 1));
    }

    #[test]
    fn it_snows_where_it_is_cold_and_never_rains_in_a_desert() {
        let at = |b: &str, y: i32| Climate::of(b).unwrap().falls((100, y, 100));
        assert_eq!(at("plains", 70), Some(Falls::Rain));
        assert_eq!(at("snowy_plains", 70), Some(Falls::Snow));
        assert_eq!(at("desert", 70), None);
        assert_eq!(at("taiga", 70), Some(Falls::Rain));
        assert_eq!(at("taiga", 250), Some(Falls::Snow), "high up it is colder");
    }

    #[test]
    fn snow_lies_deeper_the_more_the_rule_allows_and_cauldrons_fill() {
        let shared = crate::script::tests::flat(None);
        let blocks = shared.world.blocks();
        let name = |p: Pos| blocks.name_of(shared.world.block_at(p.0, p.1, p.2).unwrap()).to_owned();
        shared.edit_block((3, -61, 3), blocks.state_of("water").unwrap()).unwrap();
        shared.edit_block((4, -60, 3), blocks.state_of("cauldron").unwrap()).unwrap();
        shared.edit_block((5, -58, 3), blocks.state_of("glass_pane").unwrap()).unwrap();
        // The flat world is plains, where it only rains.
        shared.skies.set(1, None);
        shared.skies.settle();
        assert_eq!(shared.weather(), 1);
        assert!(rain_on(&shared, (0, -60, 0)) && !rain_on(&shared, (0, -61, 0)) && !rain_on(&shared, (5, -60, 3)), "not under a roof");
        for _ in 0..400 {
            settle(&shared, 3, 3);
            settle(&shared, 4, 3);
        }
        assert_eq!((name((3, -61, 3)), name((4, -60, 3))), ("water".to_owned(), "water_cauldron".to_owned()));
        // Made snowy, water freezes and snow piles up.
        let snowy = crate::config_data::registry_entry_id("worldgen/biome", "snowy_plains").unwrap();
        shared.world.fill_biome((0, -64, 0), (15, 100, 15), snowy, None);
        let _ = shared.rules.set("max_snow_accumulation_height", "3");
        for _ in 0..20 {
            settle(&shared, 3, 3);
            settle(&shared, 6, 3);
        }
        let snow = shared.world.block_at(6, -60, 3).unwrap();
        assert_eq!((name((3, -61, 3)), blocks.name_of(snow), blocks.property(snow, "layers")), ("ice".to_owned(), "snow", Some("3")));
        assert_eq!(name((3, -60, 3)), "air", "none on ice");
    }

    #[test]
    fn a_cauldron_does_not_fill_when_a_flower_is_right_above_it() {
        let shared = crate::script::tests::flat(None);
        let blocks = shared.world.blocks();
        let cauldron = (4, -60, 3);
        shared.edit_block(cauldron, blocks.state_of("cauldron").unwrap()).unwrap();
        shared.edit_block((4, -59, 3), blocks.state_of("dandelion").unwrap()).unwrap();
        shared.skies.set(1, None);
        shared.skies.settle();
        assert_eq!(shared.weather(), 1);
        for _ in 0..400 {
            settle(&shared, 4, 3);
        }
        assert_eq!(blocks.name_of(shared.world.block_at(cauldron.0, cauldron.1, cauldron.2).unwrap()), "cauldron");
        shared.edit_block((4, -59, 3), 0).unwrap();
        for _ in 0..400 {
            settle(&shared, 4, 3);
        }
        assert_eq!(blocks.name_of(shared.world.block_at(cauldron.0, cauldron.1, cauldron.2).unwrap()), "water_cauldron");
    }

    #[test]
    fn lightning_powers_a_rod_cleans_copper_and_changes_creatures() {
        let shared = crate::script::tests::flat(None);
        let blocks = shared.world.blocks();
        let copper = blocks.state_of("oxidized_copper").unwrap();
        shared.edit_block((2, -60, 2), copper).unwrap();
        shared.edit_block((2, -59, 2), blocks.state_of("lightning_rod").unwrap()).unwrap();
        let near = (3.5, -60.0, 2.5);
        for (kind, x) in [("pig", 3.5), ("creeper", 4.5), ("villager", 1.5)] {
            shared.mobs.summon(&shared, kind, (x, near.1, near.2));
        }
        strike(&shared, (2.5, -58.0, 2.5), false);
        tick(&shared);
        let rod = shared.world.block_at(2, -59, 2).unwrap();
        assert_eq!(blocks.property(rod, "powered"), Some("true"));
        let mut kinds: Vec<&str> = shared.mobs.nearby(near, 8.0).into_iter().map(|m| m.1).collect();
        kinds.sort_unstable();
        assert_eq!(kinds, ["creeper", "witch", "zombified_piglin"]);
        for _ in 1..200 {
            tick(&shared);
        }
        assert!(locked(&shared.skies.bolts).is_empty(), "it is over");
        assert_eq!(cleaner(&shared, copper, false).map(|s| blocks.name_of(s)), Some("weathered_copper"));
        assert_eq!(cleaner(&shared, copper, true).map(|s| blocks.name_of(s)), Some("copper_block"));
    }

    #[test]
    fn the_weather_is_kept_with_the_world() {
        let dir = std::env::temp_dir().join(format!("titan-weather-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let skies = Skies::load(Some(dir.clone()));
        skies.set(2, Some(777));
        skies.save();
        let again = Skies::load(Some(dir.clone()));
        assert_eq!(again.shown(), 2);
        assert_eq!(*locked(&again.times), Times { rain: 777, thunder: 777, raining: true, thundering: true, rain_level: 1.0, thunder_level: 1.0, clear: 0 });
        std::fs::remove_dir_all(dir).unwrap();
    }
}
