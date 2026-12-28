//! How long players have spent in each part of a world (the game's `InhabitedTime`), and what
//! that makes of the difficulty there (`DifficultyInstance`).
//!
//! The game counts ticks in every chunk with a player within 128 blocks. Here they are counted
//! by the hundred, two bytes a chunk, and only for regions somebody has been in.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::state::Shared;

/// Ticks counted as one.
pub const EACH: i64 = 100;
/// Where counting ends: fifty hours, past which the game makes no more of it.
const MOST: u16 = 36_000;
const MAGIC: &[u8; 4] = b"TDW1";
const REGION: usize = 32 * 32;

type Key = (i32, i32);

#[derive(Default)]
pub struct Dwell {
    regions: Mutex<HashMap<Key, Box<[u16; REGION]>>>,
    changed: AtomicBool,
    path: Option<PathBuf>,
}

fn place((x, z): Key) -> (Key, usize) {
    ((x >> 5, z >> 5), ((x & 31) + (z & 31) * 32) as usize)
}

impl Dwell {
    pub fn open(path: PathBuf) -> Self {
        let regions = std::fs::read(&path).ok().and_then(|b| crate::nbt::unzlib(&b).ok()).map(|b| parse(&b)).unwrap_or_default();
        Self { regions: Mutex::new(regions), changed: AtomicBool::new(false), path: Some(path) }
    }

    fn regions(&self) -> std::sync::MutexGuard<'_, HashMap<Key, Box<[u16; REGION]>>> {
        self.regions.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The ticks spent in a chunk.
    pub fn ticks(&self, chunk: Key) -> i64 {
        let (region, i) = place(chunk);
        self.regions().get(&region).map_or(0, |r| i64::from(r[i]) * EACH)
    }

    /// Another [`EACH`] ticks went by in each of these.
    pub fn pass(&self, chunks: impl IntoIterator<Item = Key>) {
        let mut regions = self.regions();
        for chunk in chunks {
            let (region, i) = place(chunk);
            let n = &mut regions.entry(region).or_insert_with(|| Box::new([0; REGION]))[i];
            *n = (*n + 1).min(MOST);
            self.changed.store(true, Ordering::Relaxed);
        }
    }

    /// What a world from the game says of a chunk, where that is more than is known here.
    pub fn told(&self, chunk: Key, ticks: i64) {
        let units = (ticks / EACH).clamp(0, i64::from(MOST)) as u16;
        if units > 0 {
            let (region, i) = place(chunk);
            let mut regions = self.regions();
            let n = &mut regions.entry(region).or_insert_with(|| Box::new([0; REGION]))[i];
            *n = units.max(*n);
        }
    }

    pub fn save(&self) -> std::io::Result<()> {
        let Some(path) = self.path.as_ref().filter(|_| self.changed.swap(false, Ordering::Relaxed)) else { return Ok(()) };
        let mut out = MAGIC.to_vec();
        for ((x, z), counts) in self.regions().iter() {
            out.extend(x.to_le_bytes());
            out.extend(z.to_le_bytes());
            out.extend(counts.iter().flat_map(|n| n.to_le_bytes()));
        }
        let new = path.with_extension("tmp");
        std::fs::write(&new, crate::nbt::zlib(&out)).and_then(|()| std::fs::rename(&new, path)).inspect_err(|_| self.changed.store(true, Ordering::Relaxed))
    }
}

fn parse(bytes: &[u8]) -> HashMap<Key, Box<[u16; REGION]>> {
    let Some(rest) = bytes.strip_prefix(MAGIC) else { return HashMap::new() };
    let whole = |b: &[u8]| i32::from_le_bytes([b[0], b[1], b[2], b[3]]);
    rest.chunks_exact(8 + REGION * 2)
        .map(|r| {
            let mut counts = Box::new([0u16; REGION]);
            for (n, b) in counts.iter_mut().zip(r[8..].chunks_exact(2)) {
                *n = u16::from_le_bytes([b[0], b[1]]).min(MOST);
            }
            ((whole(r), whole(&r[4..])), counts)
        })
        .collect()
}

/// Counts the time gone by round the players, every [`EACH`] ticks.
pub fn tick(shared: &Shared, ticks: i64) {
    if ticks % EACH != 0 {
        return;
    }
    let players: Vec<(f64, f64, f64)> = shared.players.solid_bodies().into_iter().map(|p| p.1).collect();
    if players.is_empty() {
        return;
    }
    let near = |(x, z): Key| {
        let (x, z) = (f64::from(x * 16 + 8), f64::from(z * 16 + 8));
        players.iter().any(|p| (p.0 - x).powi(2) + (p.2 - z).powi(2) < 128.0 * 128.0)
    };
    shared.world.dwell().pass(shared.world.residents(&shared.world.chunks_near(&players, 8.min(i32::from(shared.config.simulation_distance)))).into_iter().filter(|c| near(*c)));
}

/// How hard the game is at a spot (`getEffectiveDifficulty`): from nothing in peaceful to 6.75,
/// more the older the world, the longer players have been about there and the fuller the moon.
pub fn hard_at(shared: &Shared, x: f64, z: f64) -> f64 {
    let difficulty = shared.rules.difficulty();
    if difficulty == 0 {
        return 0.0;
    }
    // (By the overworld's clock, which is kept: the world's own count of ticks starts again with the server.)
    let ticks = shared.clock_total(crate::clock::OVERWORLD);
    let age = ((ticks as f64 - 72_000.0) / 1_440_000.0).clamp(0.0, 1.0) * 0.25;
    let here = shared.world.dwell().ticks(((x.floor() as i32) >> 4, (z.floor() as i32) >> 4));
    let local = (here as f64 / 3_600_000.0).min(1.0) * if difficulty == 3 { 1.0 } else { 0.75 } + (crate::environment::moon_light(shared, None) * 0.25).clamp(0.0, age);
    f64::from(difficulty) * (0.75 + age + local * if difficulty == 1 { 0.5 } else { 1.0 })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn time_is_counted_kept_and_makes_it_harder() {
        let dir = std::env::temp_dir().join(format!("titan-dwell-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("dwell.dat");
        let dwell = Dwell::open(path.clone());
        dwell.pass([(-1, 40), (-1, 40), (3, 3)]);
        dwell.told((3, 3), 4_000);
        dwell.told((3, 3), 50);
        dwell.save().unwrap();
        let again = Dwell::open(path);
        assert_eq!((again.ticks((-1, 40)), again.ticks((3, 3)), again.ticks((4, 3))), (200, 4_000, 0));
        std::fs::remove_dir_all(dir).unwrap();

        let shared = crate::script::tests::flat(None);
        shared.rules.set_difficulty("hard").unwrap();
        assert!((hard_at(&shared, 8.0, 8.0) - 2.25).abs() < 1e-9);
        shared.world.dwell().told((0, 0), 1_800_000);
        assert!((hard_at(&shared, 8.0, 8.0) - 3.75).abs() < 1e-9);
        assert!((hard_at(&shared, 18.0, 8.0) - 2.25).abs() < 1e-9);
    }
}
