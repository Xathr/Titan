//! Where the beds, bells and workstations are that villagers live by (the game's `PoiManager`).
//! A chunk is looked through once, when a villager first wants to know of it, and again only
//! after one of these came or went there.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

use crate::state::Shared;

type Pos = (i32, i32, i32);

type Chunks = HashMap<(i32, i32), Box<[(Pos, u8)]>>;

/// What a place is: a workstation by the number of its job, a bed (its head half) or a bell.
pub const BED: u8 = 100;
pub const BELL: u8 = 101;

/// How far villagers look for one (`AcquirePoi.SCAN_RANGE`).
pub const REACH: i32 = 48;

/// Chunks remembered at most.
const MOST: usize = 4096;

#[derive(Default)]
pub struct Places {
    chunks: Mutex<Chunks>,
    /// How often one has come or gone, so that what was read before that is not kept.
    changes: AtomicU64,
}

fn named(name: &str) -> u8 {
    match name {
        "bell" => BELL,
        n if n.ends_with("_bed") => BED,
        n => crate::trades::profession_of_workstation(n).unwrap_or(0),
    }
}

/// What a block is to a villager, 0 for nothing.
pub fn kind_of(shared: &Shared, state: u16) -> u8 {
    static KINDS: OnceLock<Vec<u8>> = OnceLock::new();
    let kinds = KINDS.get_or_init(|| {
        let blocks = shared.world.blocks();
        (0..blocks.states())
            .map(|s| match named(blocks.name_of(s as u16)) {
                BED if blocks.property(s as u16, "part") != Some("head") => 0,
                kind => kind,
            })
            .collect()
    });
    kinds.get(usize::from(state)).copied().unwrap_or(0)
}

/// What is at a place now; `None` where the land is not in memory.
pub fn at(shared: &Shared, p: Pos) -> Option<u8> {
    shared.world.block_at_resident(p.0, p.1, p.2).map(|s| kind_of(shared, s))
}

impl Places {
    /// A block changed.
    pub fn changed(&self, shared: &Shared, pos: Pos, old: u16, new: u16) {
        if kind_of(shared, old) != kind_of(shared, new) {
            self.changes.fetch_add(1, Ordering::SeqCst);
            self.chunks.lock().unwrap_or_else(|e| e.into_inner()).remove(&(pos.0 >> 4, pos.2 >> 4));
        }
    }

    /// The places within reach of `from` that pass `test`, nearest first.
    pub fn near(&self, shared: &Shared, from: Pos, test: impl Fn(Pos, u8) -> bool) -> Vec<(Pos, u8)> {
        let far = |p: Pos| (p.0 - from.0).pow(2) + (p.1 - from.1).pow(2) + (p.2 - from.2).pow(2);
        let mut found = Vec::new();
        for cx in (from.0 - REACH) >> 4..=(from.0 + REACH) >> 4 {
            for cz in (from.2 - REACH) >> 4..=(from.2 + REACH) >> 4 {
                let mut add = |all: &[(Pos, u8)]| found.extend(all.iter().filter(|(p, k)| far(*p) <= REACH * REACH && test(*p, *k)));
                if let Some(all) = self.chunks.lock().unwrap_or_else(|e| e.into_inner()).get(&(cx, cz)) {
                    add(all);
                    continue;
                }
                if !shared.world.is_resident(cx, cz) {
                    continue;
                }
                let before = self.changes.load(Ordering::SeqCst);
                let all: Box<[(Pos, u8)]> = shared.world.find_in_chunk(cx, cz, |n| named(n) != 0).into_iter().filter_map(|p| Some((p, at(shared, p).filter(|k| *k != 0)?))).collect();
                add(&all);
                let mut chunks = self.chunks.lock().unwrap_or_else(|e| e.into_inner());
                if self.changes.load(Ordering::SeqCst) == before {
                    if chunks.len() >= MOST {
                        chunks.clear();
                    }
                    chunks.insert((cx, cz), all);
                }
            }
        }
        found.sort_by_key(|(p, _)| far(*p));
        found
    }
}
