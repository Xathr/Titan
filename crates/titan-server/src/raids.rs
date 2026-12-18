//! Raids (`Raid`, `Raids`). A player who comes into a village with the bad
//! omen sets one off: waves of illagers come at the village from outside it,
//! as many waves as the difficulty says (three on easy, five on normal, seven
//! on hard), each made as the game's table has it. A bar shows how much of the
//! wave is left. When every wave is beaten the players near have the hero of
//! the village; if no villager is left, the raid is lost.

use std::sync::Mutex;

use titan_protocol::packets::play::{BossChange, BossEvent};
use uuid::Uuid;

use crate::players::frame;
use crate::state::Shared;

/// Each raider and how many of it come in waves one to seven (`Raid.RaiderType`).
const WAVES: [(&str, [u32; 8]); 5] = [
    ("vindicator", [0, 0, 2, 0, 1, 4, 2, 5]),
    ("evoker", [0, 0, 0, 0, 0, 1, 1, 2]),
    ("pillager", [0, 4, 3, 3, 4, 4, 4, 2]),
    ("witch", [0, 0, 0, 0, 3, 0, 0, 1]),
    ("ravager", [0, 0, 0, 1, 0, 1, 0, 2]),
];

/// Ticks between waves, how far out a wave comes from, and how far round the village counts.
const BETWEEN: i64 = 300;
const OUT: f64 = 32.0;
const REACH: f64 = 64.0;

struct Raid {
    center: (f64, f64, f64),
    /// The wave on now (one up), and how many there will be.
    wave: u32,
    waves: u32,
    raiders: Vec<i32>,
    in_wave: usize,
    bar: Uuid,
    /// The tick the next wave comes, if one is waiting.
    next: Option<i64>,
    /// The tick the raid's bar goes, once it is won or lost.
    over: Option<i64>,
}

#[derive(Default)]
pub struct Raids(Mutex<Option<Raid>>);

impl Raids {
    fn raid(&self) -> std::sync::MutexGuard<'_, Option<Raid>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// A player with the bad omen came into a village at `at`. Returns whether a raid began.
    pub fn start(&self, shared: &Shared, at: (f64, f64, f64)) -> bool {
        let mut raid = self.raid();
        if raid.is_some() || shared.rules.difficulty() == 0 {
            return false;
        }
        let waves = match shared.rules.difficulty() {
            1 => 3,
            2 => 5,
            _ => 7,
        };
        let r = Raid { center: at, wave: 0, waves, raiders: Vec::new(), in_wave: 0, bar: Uuid::new_v4(), next: Some(shared.world_ticks() + 20), over: None };
        shared.players.broadcast(frame(&BossEvent { id: r.bar, change: BossChange::Add { title: "Raid".to_owned(), progress: 0.0, color: 2, flags: 0 } }));
        *raid = Some(r);
        true
    }

    /// The raid's bar, for a player who joins while one is on.
    pub fn join_packets(&self) -> Option<BossEvent> {
        let raid = self.raid();
        let r = raid.as_ref()?;
        let progress = if r.in_wave == 0 { 0.0 } else { r.raiders.len() as f32 / r.in_wave as f32 };
        Some(BossEvent { id: r.bar, change: BossChange::Add { title: "Raid".to_owned(), progress, color: 2, flags: 0 } })
    }

    pub fn tick(&self, shared: &Shared, now: i64) {
        let mut guard = self.raid();
        let Some(r) = guard.as_mut() else { return };
        if let Some(end) = r.over {
            if now >= end {
                shared.players.broadcast(frame(&BossEvent { id: r.bar, change: BossChange::Remove }));
                *guard = None;
            }
            return;
        }
        if now % 20 != 0 && r.next.is_none_or(|t| now < t) {
            return;
        }
        // The raiders still standing; a smaller bar for each that falls.
        let before = r.raiders.len();
        r.raiders.retain(|id| shared.mobs.alive(*id));
        if r.raiders.len() != before && r.in_wave > 0 {
            shared.players.broadcast(frame(&BossEvent { id: r.bar, change: BossChange::Progress(r.raiders.len() as f32 / r.in_wave as f32) }));
        }
        // No villager left: lost.
        if r.wave > 0 && !shared.mobs.villagers_near(r.center, REACH) {
            shared.players.broadcast(frame(&BossEvent { id: r.bar, change: BossChange::Remove }));
            r.bar = Uuid::new_v4();
            shared.players.broadcast(frame(&BossEvent { id: r.bar, change: BossChange::Add { title: "Raid - Defeat".to_owned(), progress: 0.0, color: 2, flags: 0 } }));
            r.over = Some(now + 100);
            return;
        }
        if !r.raiders.is_empty() {
            return;
        }
        match r.next {
            None if r.wave >= r.waves => {
                // Every wave beaten: the players about are heroes of the village.
                shared.players.broadcast(frame(&BossEvent { id: r.bar, change: BossChange::Remove }));
                r.bar = Uuid::new_v4();
                shared.players.broadcast(frame(&BossEvent { id: r.bar, change: BossChange::Add { title: "Raid - Victory".to_owned(), progress: 1.0, color: 2, flags: 0 } }));
                if let Some(hero) = crate::effects::effect_id("hero_of_the_village") {
                    for (uuid, p) in shared.players.targets_all() {
                        if (p.0 - r.center.0).powi(2) + (p.2 - r.center.2).powi(2) < REACH * REACH {
                            shared.players.give_effect(uuid, crate::effects::Effect { id: hero, amplifier: 0, ticks: 48_000 });
                            crate::advancements::award(shared, uuid, "hero_of_the_village", &crate::advancements::Event::default());
                        }
                    }
                }
                sound(shared, "event.raid.horn", r.center);
                r.over = Some(now + 100);
            }
            None => r.next = Some(now + BETWEEN),
            Some(t) if now >= t => {
                // The next wave, from a place outside the village with ground to stand on.
                let wave = r.wave + 1;
                let spot = (0..8).find_map(|i| {
                    let angle = f64::from(i) * std::f64::consts::TAU / 8.0 + (now % 97) as f64 * 0.1;
                    let (x, z) = ((r.center.0 + angle.cos() * OUT).floor() as i32, (r.center.2 + angle.sin() * OUT).floor() as i32);
                    let (top, _) = shared.world.top_block(x, z)?;
                    (crate::mobs::passable(shared, x, top + 1, z) && crate::mobs::passable(shared, x, top + 2, z)).then_some((f64::from(x) + 0.5, f64::from(top + 1), f64::from(z) + 0.5))
                });
                let Some(spot) = spot else {
                    // Nowhere to come from yet (the land out there not in memory): try again soon.
                    r.next = Some(now + 40);
                    return;
                };
                let index = (wave as usize).min(7);
                for (name, counts) in WAVES {
                    for _ in 0..counts[index] {
                        let at = (spot.0 + f64::from(r.raiders.len() as i32 % 3) - 1.0, spot.1, spot.2 + f64::from(r.raiders.len() as i32 / 3 % 3) - 1.0);
                        if let Some(id) = shared.mobs.summon_toward(shared, name, at, (r.center.0, r.center.2)) {
                            r.raiders.push(id);
                        }
                    }
                }
                r.wave = wave;
                r.in_wave = r.raiders.len().max(1);
                r.next = None;
                shared.players.broadcast(frame(&BossEvent { id: r.bar, change: BossChange::Progress(1.0) }));
                sound(shared, "event.raid.horn", spot);
            }
            Some(_) => {}
        }
    }
}

fn sound(shared: &Shared, name: &str, at: (f64, f64, f64)) {
    if let Some(sound) = crate::sounds::id(name) {
        shared.players.broadcast_near(frame(&titan_protocol::packets::play::Sound { sound, source: titan_protocol::packets::play::sound_source::NEUTRAL, pos: at, volume: 64.0, pitch: 1.0 }), at.0.floor() as i32, at.2.floor() as i32);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_raid_comes_in_waves_and_is_won_when_they_are_beaten() {
        let config = crate::config::Config { world_dir: std::path::PathBuf::new(), world_type: "flat".to_owned(), online_mode: false, spawn_monsters: false, spawn_animals: false, ..Default::default() };
        let shared = std::sync::Arc::new(Shared::new(config, Default::default()).unwrap());
        shared.rules.set_difficulty("easy").unwrap();
        shared.mobs.summon(&shared, "villager", (0.5, -60.0, 0.5));
        assert!(shared.raids.start(&shared, (0.5, -60.0, 0.5)));
        assert!(!shared.raids.start(&shared, (0.5, -60.0, 0.5)), "one at a time");
        let mut now = 0;
        for wave in 1..=3 {
            for _ in 0..400 {
                now += 1;
                shared.raids.tick(&shared, now);
                if shared.raids.raid().as_ref().is_some_and(|r| r.wave == wave && !r.raiders.is_empty()) {
                    break;
                }
            }
            let raiders = shared.raids.raid().as_ref().unwrap().raiders.clone();
            assert!(!raiders.is_empty(), "wave {wave} came");
            for id in raiders {
                shared.mobs.kill_for_tests(id);
            }
        }
        for _ in 0..40 {
            now += 1;
            shared.raids.tick(&shared, now);
        }
        assert!(shared.raids.raid().as_ref().is_some_and(|r| r.over.is_some() && r.wave == 3), "won");
    }
}
