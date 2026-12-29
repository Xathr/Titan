//! The world's clocks: the overworld's, which the day and the moon go by, and the End's.
//!
//! Each runs on with the world's ticks unless it is paused or set to another rate, and
//! `/time` moves them. They are kept in the world folder as the game keeps them
//! (`data/minecraft/world_clocks.dat`), so the time of day is the same after a restart.

use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};

use crate::nbt::{self, Tag, compound};

/// The clocks, by number.
pub const OVERWORLD: usize = 0;
pub const END: usize = 1;
/// The names of the clocks: the game's two, and then those of data packs.
pub fn names() -> &'static [&'static str] {
    static NAMES: std::sync::OnceLock<Vec<&'static str>> = std::sync::OnceLock::new();
    NAMES.get_or_init(|| {
        let mut names = vec!["minecraft:overworld", "minecraft:the_end"];
        for (name, _) in crate::extras::of("world_clock") {
            if named_in(&names, name).is_none() {
                names.push(Box::leak(crate::script::full(name).into_boxed_str()));
            }
        }
        names
    })
}

fn named_in(names: &[&str], name: &str) -> Option<usize> {
    let name = crate::script::bare(name);
    names.iter().position(|n| crate::script::bare(n) == name)
}

/// A new world wakes at this time on the overworld's clock (the others start at nothing).
const FRESH: i64 = 1000;
const FILE: &str = "data/minecraft/world_clocks.dat";

/// How a clock runs.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Pace {
    /// The part of a tick it has run on that is not yet a whole one.
    partial: f32,
    rate: f32,
    paused: bool,
}

impl Default for Pace {
    fn default() -> Self {
        Self { partial: 0.0, rate: 1.0, paused: false }
    }
}

pub struct Clocks {
    /// How far each clock is ahead of the world's ticks.
    ahead: Vec<AtomicI64>,
    pace: Mutex<Vec<Pace>>,
    /// Whether either is paused or runs at another rate (a tick need not look, otherwise).
    odd: AtomicBool,
    file: Option<PathBuf>,
}

impl Default for Clocks {
    fn default() -> Self {
        let count = names().len();
        Self { ahead: (0..count).map(|i| AtomicI64::new(if i == OVERWORLD { FRESH } else { 0 })).collect(), pace: Mutex::new(vec![Pace::default(); count]), odd: AtomicBool::new(false), file: None }
    }
}

/// Which clock a name means (`overworld`, `minecraft:the_end`).
pub fn named(name: &str) -> Option<usize> {
    named_in(names(), name)
}

/// The clock a dimension goes by, if it has one (the nether has none): the one a pack's type
/// for it names (`default_clock`), or the game's.
pub fn of_dimension(dim: u8) -> Option<usize> {
    if let Some(theirs) = crate::land::type_written(dim) {
        return named(theirs["default_clock"].as_str()?);
    }
    match dim {
        0 => Some(OVERWORLD),
        2 => Some(END),
        _ => None,
    }
}

impl Clocks {
    /// The clocks kept in a world folder (the world's ticks start again at nothing), or new ones.
    pub fn load(dir: Option<PathBuf>) -> Self {
        let mut clocks = Self { file: dir.map(|d| d.join(FILE)), ..Self::default() };
        let kept = clocks.file.as_ref().and_then(|f| std::fs::read(f).ok()).and_then(|b| nbt::read_root(&nbt::ungzip(&b).ok()?).ok());
        let Some(data) = kept.as_ref().and_then(|tag| tag.get("data")) else { return clocks };
        let mut pace = vec![Pace::default(); names().len()];
        for (i, name) in names().iter().enumerate() {
            let Some(one) = data.get(name) else { continue };
            if let Some(Tag::Long(total)) = one.get("total_ticks") {
                clocks.ahead[i] = AtomicI64::new((*total).max(0));
            }
            let float = |key: &str| match one.get(key) {
                Some(Tag::Float(f)) => Some(*f),
                _ => None,
            };
            pace[i] = Pace { partial: float("partial_tick").unwrap_or(0.0), rate: float("rate").unwrap_or(1.0), paused: one.get("paused").and_then(Tag::as_int).unwrap_or(0) != 0 };
        }
        clocks.odd = AtomicBool::new(pace.iter().any(|p| *p != Pace { partial: p.partial, ..Pace::default() }));
        clocks.pace = Mutex::new(pace);
        clocks
    }

    fn paces(&self) -> std::sync::MutexGuard<'_, Vec<Pace>> {
        self.pace.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Writes the clocks to the world folder, as the game keeps them.
    pub fn save(&self, world_ticks: i64) {
        let Some(file) = &self.file else { return };
        let pace = self.paces().clone();
        let data = Tag::Compound(pace.iter().enumerate().map(|(i, p)| {
            (names()[i].to_owned(), compound([("total_ticks", Tag::Long(self.total(i, world_ticks))), ("partial_tick", Tag::Float(p.partial)), ("rate", Tag::Float(p.rate)), ("paused", Tag::Byte(i8::from(p.paused)))]))
        }).collect());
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
            tracing::error!(%err, "could not save the world's clocks");
        }
    }

    /// The ticks on a clock, the world having run for `world_ticks`.
    pub fn total(&self, clock: usize, world_ticks: i64) -> i64 {
        (world_ticks + self.ahead[clock].load(Ordering::Relaxed)).max(0)
    }

    /// Before the world's ticks go up by one: each clock goes on by its rate, or stays
    /// (`ServerClockInstance.tick`). With `advance` off (the game rule) none of them moves.
    pub fn tick(&self, advance: bool) {
        if !advance {
            for ahead in &self.ahead {
                ahead.fetch_sub(1, Ordering::Relaxed);
            }
        } else if self.odd.load(Ordering::Relaxed) {
            let mut pace = self.paces();
            for (p, ahead) in pace.iter_mut().zip(&self.ahead) {
                let whole = if p.paused {
                    0
                } else {
                    p.partial += p.rate;
                    let whole = p.partial.floor();
                    p.partial -= whole;
                    whole as i64
                };
                ahead.fetch_add(whole - 1, Ordering::Relaxed);
            }
        }
    }

    /// Sets a clock to so many ticks.
    pub fn set(&self, clock: usize, world_ticks: i64, total: i64) {
        self.ahead[clock].store(total.max(0) - world_ticks, Ordering::Relaxed);
        self.paces()[clock].partial = 0.0;
    }

    /// Moves a clock on (or back, never before its start).
    pub fn add(&self, clock: usize, world_ticks: i64, ticks: i64) {
        let total = (self.total(clock, world_ticks) + ticks).max(0);
        self.ahead[clock].store(total - world_ticks, Ordering::Relaxed);
    }

    pub fn paused(&self, clock: usize) -> bool {
        self.paces()[clock].paused
    }

    pub fn rate(&self, clock: usize) -> f32 {
        self.paces()[clock].rate
    }

    pub fn set_paused(&self, clock: usize, paused: bool) {
        self.change(clock, |p| p.paused = paused);
    }

    pub fn set_rate(&self, clock: usize, rate: f32) {
        self.change(clock, |p| p.rate = rate);
    }

    fn change(&self, clock: usize, how: impl FnOnce(&mut Pace)) {
        let mut pace = self.paces();
        how(&mut pace[clock]);
        self.odd.store(pace.iter().any(|p| p.paused || p.rate != 1.0), Ordering::Relaxed);
    }

    /// What a game is told of a clock: the part of a tick it is on, and how fast it runs
    /// (not at all while paused, or with the game rule off).
    pub fn shown(&self, clock: usize, advance: bool) -> (f32, f32) {
        let p = self.paces()[clock];
        (p.partial, if p.paused || !advance { 0.0 } else { p.rate })
    }
}

/// A marker on a clock that `/time set` can go to: its ticks, and how often it comes round.
#[derive(Debug, Clone, PartialEq)]
pub struct Marker {
    pub name: String,
    pub clock: usize,
    pub ticks: i64,
    pub period: Option<i64>,
}

impl Marker {
    /// Whether a clock at `total` is at it (`ClockTimeMarker.occursAt`).
    pub fn is_at(&self, total: i64) -> bool {
        self.ticks == self.period.map_or(total, |period| total % period)
    }

    /// Where a clock at `total` goes to reach it: on to the next time it comes round
    /// (`ClockTimeMarker.resolveTimeToMoveTo`).
    pub fn from(&self, total: i64) -> i64 {
        match self.period {
            None => self.ticks,
            Some(period) => {
                let wait = self.ticks - total % period;
                total + if wait <= 0 { wait + period } else { wait }
            }
        }
    }
}

/// A timeline: the clock it goes by, and how long before it comes round again (if it does).
#[derive(Debug, Clone, PartialEq)]
pub struct Timeline {
    pub name: String,
    pub clock: usize,
    pub period: Option<i64>,
}

/// The game's own timelines and the markers on them that commands may name.
pub fn builtin() -> (Vec<Timeline>, Vec<Marker>) {
    let timeline = |name: &str, period| Timeline { name: format!("minecraft:{name}"), clock: OVERWORLD, period };
    let marker = |name: &str, ticks| Marker { name: format!("minecraft:{name}"), clock: OVERWORLD, ticks, period: Some(24_000) };
    (
        vec![timeline("day", Some(24_000)), timeline("early_game", None), timeline("moon", Some(192_000)), timeline("villager_schedule", Some(24_000))],
        vec![marker("day", 1000), marker("noon", 6000), marker("night", 13_000), marker("midnight", 18_000)],
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clocks_run_pause_and_keep_their_rate() {
        let clocks = Clocks::default();
        assert_eq!((clocks.total(OVERWORLD, 0), clocks.total(END, 0)), (1000, 0));
        // An ordinary tick: the world's ticks go up and the clocks with them.
        clocks.tick(true);
        assert_eq!(clocks.total(OVERWORLD, 1), 1001);
        // Paused, it stays; the End's clock runs on.
        clocks.set_paused(OVERWORLD, true);
        clocks.tick(true);
        assert_eq!((clocks.total(OVERWORLD, 2), clocks.total(END, 2)), (1001, 2));
        assert_eq!(clocks.shown(OVERWORLD, true).1, 0.0);
        // At two and a half times the rate, two ticks and then three.
        clocks.set_paused(OVERWORLD, false);
        clocks.set_rate(OVERWORLD, 2.5);
        clocks.tick(true);
        assert_eq!(clocks.total(OVERWORLD, 3), 1003);
        clocks.tick(true);
        assert_eq!(clocks.total(OVERWORLD, 4), 1006);
        assert_eq!(clocks.shown(OVERWORLD, true).1, 2.5);
        // With the game rule off nothing moves.
        clocks.tick(false);
        assert_eq!((clocks.total(OVERWORLD, 5), clocks.total(END, 5)), (1006, 4));
        // Set and moved; never before its start.
        clocks.set(END, 5, 700);
        clocks.add(END, 5, -900);
        assert_eq!(clocks.total(END, 5), 0);
    }

    #[test]
    fn clocks_are_kept_in_the_world_folder() {
        let dir = std::env::temp_dir().join(format!("titan-clocks-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let clocks = Clocks::load(Some(dir.clone()));
        clocks.set(OVERWORLD, 40, 54_321);
        clocks.set_rate(END, 3.0);
        clocks.set_paused(END, true);
        clocks.save(40);
        // Read again by a server just started, whose ticks begin at nothing.
        let again = Clocks::load(Some(dir.clone()));
        assert_eq!(again.total(OVERWORLD, 0), 54_321);
        assert_eq!((again.rate(END), again.paused(END), again.rate(OVERWORLD)), (3.0, true, 1.0));
        again.tick(true);
        assert_eq!((again.total(OVERWORLD, 1), again.total(END, 1)), (54_322, 40), "the paused one stays");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn markers_are_gone_to_the_next_time_they_come_round() {
        let (_, markers) = builtin();
        let noon = markers.iter().find(|m| m.name == "minecraft:noon").unwrap();
        assert_eq!(noon.from(1000), 6000);
        assert_eq!(noon.from(7000), 30_000, "the next day's");
        assert!(noon.is_at(54_000) && !noon.is_at(54_001));
        assert_eq!((named("the_end"), named("minecraft:overworld"), named("moon")), (Some(END), Some(OVERWORLD), None));
        assert_eq!((of_dimension(0), of_dimension(1), of_dimension(2)), (Some(OVERWORLD), None, Some(END)));
    }
}
