//! Raids (`Raid`, `Raids`). A player who comes into a village with the bad
//! omen sets one off: waves of illagers come at the village from outside it,
//! as many waves as the difficulty says (three on easy, five on normal, seven
//! on hard), each made as the game's table has it. A bar shows how much of the
//! wave is left. When every wave is beaten the players near have the hero of
//! the village; if no villager is left, the raid is lost.

use std::sync::Mutex;

use titan_protocol::packets::play::{BossChange, BossEvent};
use uuid::Uuid;

use crate::nbt::{Tag, compound};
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

/// Where the game keeps the overworld's raids, in its folder.
const FILE: &str = "data/minecraft/raids.dat";

/// Ticks between waves (the bar fills meanwhile), how far out a wave comes
/// from, how far round the village counts, how long a raid may last at most,
/// and how long the bar shows the outcome.
const BETWEEN: i64 = 300;
const OUT: f64 = 32.0;
const REACH: f64 = 64.0;
const LONGEST: i64 = 48_000;
const CELEBRATION: i64 = 600;
/// The raid bar is red and cut into ten.
const RED: i32 = 2;
const NOTCHED_10: i32 = 2;

struct Raid {
    center: (f64, f64, f64),
    /// The wave on now (one up), and how many there will be (one more for a strong omen).
    wave: u32,
    waves: u32,
    /// How strong the omen that brought it was (1 to 5): above 1 there is a bonus wave,
    /// and the heroes' reward is stronger.
    omen: u8,
    raiders: Vec<i32>,
    in_wave: usize,
    bar: Uuid,
    /// The tick it began, the tick the next wave comes if one is waiting, and the
    /// tick the last raider fell (victory comes two seconds after).
    began: i64,
    next: Option<i64>,
    cleared: Option<i64>,
    /// The tick the raid's bar goes, once it is won or lost.
    over: Option<i64>,
    /// What the bar says now, so it is only sent when it changes.
    title: String,
}

#[derive(Default)]
pub struct Raids {
    raid: Mutex<Option<Raid>>,
    /// Where a raid under way is kept, so a restart does not end it.
    file: Option<std::path::PathBuf>,
}

/// Set as a raid's start tick when it was read back from disk: it carries on from the next tick.
const RESUMED: i64 = i64::MIN;

impl Raids {
    fn raid(&self) -> std::sync::MutexGuard<'_, Option<Raid>> {
        self.raid.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The middle of the raid under way, if one is.
    pub fn center(&self) -> Option<(i32, i32, i32)> {
        self.raid().as_ref().filter(|r| r.over.is_none()).map(|r| (r.center.0.floor() as i32, r.center.1.floor() as i32, r.center.2.floor() as i32))
    }

    /// The creatures fighting in the raid under way, if one is.
    pub fn raider_ids(&self) -> Vec<i32> {
        self.raid().as_ref().filter(|r| r.over.is_none()).map(|r| r.raiders.clone()).unwrap_or_default()
    }

    /// The raid kept in a world folder (as the game keeps it), if one was under way. The wave
    /// that was on comes again: its raiders were not kept.
    pub fn load(dir: Option<std::path::PathBuf>) -> Self {
        let old = dir.as_ref().map(|d| d.join("raid.txt"));
        let file = dir.map(|d| crate::layout::land(&d).join(FILE));
        // Titan's older file, read once.
        let from_old = || {
            let path = old.as_ref()?;
            let n: Vec<f64> = std::fs::read_to_string(path).ok()?.split_whitespace().filter_map(|v| v.parse().ok()).collect();
            let _ = std::fs::remove_file(path);
            let [x, y, z, wave, waves, omen] = n[..] else { return None };
            Some(((x, y, z), wave as u32, waves as u32, omen as u8))
        };
        let from_game = || {
            let data = crate::nbt::read_data(file.as_ref()?)?;
            let on = |r: &&Tag| r.get("active").and_then(Tag::as_number) == Some(1.0) && r.get("status").and_then(Tag::as_str) == Some("ongoing");
            let r = data.get("raids")?.as_list()?.iter().find(on)?;
            let n = |k: &str| r.get(k).and_then(Tag::as_number).unwrap_or(0.0).max(0.0) as u32;
            let Some(Tag::IntArray(at)) = r.get("center") else { return None };
            let &[x, y, z] = &at[..] else { return None };
            let omen = n("raid_omen_level").min(5);
            // (Between two waves the game counts down to the next; the one before is beaten.)
            let wave = n("groups_spawned") + u32::from(n("cooldown_ticks") > 0);
            Some(((f64::from(x) + 0.5, f64::from(y), f64::from(z) + 0.5), wave, n("group_count") + u32::from(omen > 1), omen as u8))
        };
        let raid = from_old().or_else(from_game).map(|(center, wave, waves, omen)| {
            Raid { center, wave: wave.saturating_sub(1), waves, omen, raiders: Vec::new(), in_wave: 0, bar: Uuid::new_v4(), began: RESUMED, next: None, cleared: None, over: None, title: "Raid".to_owned() }
        });
        if raid.is_some() {
            tracing::info!("A raid was under way: it carries on");
        }
        Self { raid: Mutex::new(raid), file }
    }

    /// Writes the raid under way, or forgets it once it is over.
    fn keep(&self, raid: Option<&Raid>) {
        let Some(file) = &self.file else { return };
        let raid = raid.filter(|r| r.over.is_none());
        if raid.is_none() && !file.exists() {
            return;
        }
        // Its raiders are not kept, so it is told as waiting for the wave that was on to come.
        let one = |r: &Raid| {
            let at = [r.center.0, r.center.1, r.center.2].map(|n| n.floor() as i32).to_vec();
            let flag = |on| Tag::Byte(i8::from(on));
            compound([("id", Tag::Int(1)), ("started", flag(true)), ("active", flag(true)), ("ticks_active", Tag::Long(0)), ("raid_omen_level", Tag::Int(i32::from(r.omen))), ("groups_spawned", Tag::Int(r.wave.saturating_sub(1) as i32)), ("cooldown_ticks", Tag::Int(BETWEEN as i32)), ("post_raid_ticks", Tag::Int(0)), ("total_health", Tag::Float(0.0)), ("group_count", Tag::Int((r.waves - u32::from(r.omen > 1 && r.waves > 0)) as i32)), ("status", Tag::String("ongoing".to_owned())), ("center", Tag::IntArray(at)), ("heroes_of_the_village", Tag::List(Vec::new()))])
        };
        if let Err(err) = crate::nbt::save_data(file, compound([("raids", Tag::List(raid.into_iter().map(one).collect())), ("next_id", Tag::Int(2)), ("tick", Tag::Int(0))])) {
            tracing::warn!(%err, "could not save the raid");
        }
    }

    /// A raid omen ran out on a player who brought it into the village at `at`:
    /// a raid begins there (or, with one on, grows no stronger). `omen` is the
    /// omen's level (its amplifier plus one). Returns whether a raid began.
    pub fn start(&self, shared: &Shared, at: (f64, f64, f64), omen: u8) -> bool {
        let mut raid = self.raid();
        if raid.is_some() || shared.rules.difficulty() == 0 || !shared.rules.on(crate::gamerules::rule::RAIDS) {
            return false;
        }
        if !crate::environment::flag_at(shared, "gameplay/can_start_raid", (at.0.floor() as i32, at.1.floor() as i32, at.2.floor() as i32)) {
            return false;
        }
        let groups = match shared.rules.difficulty() {
            1 => 3,
            2 => 5,
            _ => 7,
        };
        let omen = omen.clamp(1, 5);
        let waves = groups + u32::from(omen > 1);
        let now = shared.world_ticks();
        let r = Raid { center: at, wave: 0, waves, omen, raiders: Vec::new(), in_wave: 0, bar: Uuid::new_v4(), began: now, next: Some(now + BETWEEN), cleared: None, over: None, title: "Raid".to_owned() };
        shared.players.broadcast(frame(&BossEvent { id: r.bar, change: BossChange::Add { title: r.title.clone(), progress: 0.0, color: RED, notches: NOTCHED_10, flags: 0 } }));
        self.keep(Some(&r));
        *raid = Some(r);
        true
    }

    /// The raid's bar, for a player who joins while one is on.
    pub fn join_packets(&self) -> Option<BossEvent> {
        let raid = self.raid();
        let r = raid.as_ref()?;
        let progress = if r.in_wave == 0 { 0.0 } else { r.raiders.len() as f32 / r.in_wave as f32 };
        Some(BossEvent { id: r.bar, change: BossChange::Add { title: r.title.clone(), progress, color: RED, notches: NOTCHED_10, flags: 0 } })
    }

    pub fn tick(&self, shared: &Shared, now: i64) {
        let mut guard = self.raid();
        let Some(r) = guard.as_mut() else { return };
        // Read back from disk: it carries on, the bar shown again.
        if r.began == RESUMED {
            r.began = now;
            r.next = Some(now + BETWEEN);
            shared.players.broadcast(frame(&BossEvent { id: r.bar, change: BossChange::Add { title: r.title.clone(), progress: 0.0, color: RED, notches: NOTCHED_10, flags: 0 } }));
        }
        let retitle = |r: &mut Raid, title: String| {
            if r.title != title {
                shared.players.broadcast(frame(&BossEvent { id: r.bar, change: BossChange::Title(title.clone()) }));
                r.title = title;
            }
        };
        if let Some(end) = r.over {
            if now >= end {
                shared.players.broadcast(frame(&BossEvent { id: r.bar, change: BossChange::Remove }));
                *guard = None;
                self.keep(None);
            }
            return;
        }
        // A raid nobody finishes in two days and a half is called off, as is one the rules no longer allow.
        if now - r.began > LONGEST || !shared.rules.on(crate::gamerules::rule::RAIDS) {
            shared.players.broadcast(frame(&BossEvent { id: r.bar, change: BossChange::Remove }));
            *guard = None;
            self.keep(None);
            return;
        }
        // Before a wave the bar fills up over fifteen seconds.
        if let Some(t) = r.next.filter(|_| r.raiders.is_empty()) {
            if now % 5 == 0 {
                let progress = (1.0 - (t - now) as f32 / BETWEEN as f32).clamp(0.0, 1.0);
                shared.players.broadcast(frame(&BossEvent { id: r.bar, change: BossChange::Progress(progress) }));
            }
        }
        if now % 20 != 0 && r.next.is_none_or(|t| now < t) && r.cleared.is_none_or(|t| now < t + 40) {
            return;
        }
        // The raiders still standing; a smaller bar for each that falls.
        let before = r.raiders.len();
        r.raiders.retain(|id| shared.mobs.alive(*id));
        if r.raiders.len() != before && r.in_wave > 0 {
            shared.players.broadcast(frame(&BossEvent { id: r.bar, change: BossChange::Progress(r.raiders.len() as f32 / r.in_wave as f32) }));
        }
        // With two or fewer left, the bar says how many.
        let left = r.raiders.len();
        retitle(r, if (1..=2).contains(&left) { format!("Raid - Raiders Remaining: {left}") } else { "Raid".to_owned() });
        // No villager left: lost.
        if r.wave > 0 && !shared.mobs.villagers_near(r.center, REACH) {
            r.title = "Raid - Defeat".to_owned();
            shared.players.broadcast(frame(&BossEvent { id: r.bar, change: BossChange::Title(r.title.clone()) }));
            r.over = Some(now + CELEBRATION);
            self.keep(None);
            return;
        }
        if !r.raiders.is_empty() {
            return;
        }
        match r.next {
            None if r.wave >= r.waves => {
                // Every wave beaten, and two seconds on: the players about are heroes of the village.
                let cleared = *r.cleared.get_or_insert(now);
                if now < cleared + 40 {
                    return;
                }
                r.title = "Raid - Victory".to_owned();
                shared.players.broadcast(frame(&BossEvent { id: r.bar, change: BossChange::Title(r.title.clone()) }));
                shared.players.broadcast(frame(&BossEvent { id: r.bar, change: BossChange::Progress(0.0) }));
                if let Some(hero) = crate::effects::effect_id("hero_of_the_village") {
                    for (uuid, p) in shared.players.targets_all() {
                        if (p.0 - r.center.0).powi(2) + (p.2 - r.center.2).powi(2) < REACH * REACH {
                            shared.players.give_effect(uuid, crate::effects::Effect { id: hero, amplifier: r.omen - 1, ticks: 48_000, how: crate::effects::Effect::UNSEEN });
                            shared.statistics.one(uuid, "raid_win");
                            crate::advancements::award(shared, uuid, "hero_of_the_village", &crate::advancements::Event::default());
                        }
                    }
                }
                sound(shared, "event.raid.horn", r.center);
                r.over = Some(now + CELEBRATION);
                self.keep(None);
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
                // The bonus wave is the last of the table's (a seventh-wave muster), as the game makes it.
                let index = (wave as usize).min(7);
                // Stronger omens enchant more of them; one of them leads.
                let odds = [0.0, 0.0, 0.1, 0.25, 0.5, 0.75][usize::from(r.omen.min(5))];
                let mut led = false;
                for (name, counts) in WAVES {
                    for _ in 0..counts[index] {
                        let at = (spot.0 + f64::from(r.raiders.len() as i32 % 3) - 1.0, spot.1, spot.2 + f64::from(r.raiders.len() as i32 / 3 % 3) - 1.0);
                        if let Some((id, leads)) = shared.mobs.summon_toward(shared, name, at, (r.center.0, r.center.2), (wave, odds, !led)) {
                            led |= leads;
                            r.raiders.push(id);
                        }
                    }
                }
                r.wave = wave;
                r.in_wave = r.raiders.len().max(1);
                r.next = None;
                self.keep(Some(r));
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
    fn a_raid_under_way_lasts_through_a_restart() {
        let dir = std::env::temp_dir().join(format!("titan-raid-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let config = crate::config::Config { world_dir: std::path::PathBuf::new(), world_type: "flat".to_owned(), online_mode: false, spawn_monsters: false, spawn_animals: false, ..Default::default() };
        let shared = std::sync::Arc::new(Shared::new(config, Default::default()).unwrap());
        shared.rules.set_difficulty("normal").unwrap();
        let raids = Raids::load(Some(dir.clone()));
        assert!(raids.start(&shared, (8.5, -60.0, 8.5), 1));
        assert!(crate::layout::land(&dir).join(FILE).exists());
        // Read back: the same raid, from the wave before the one that was on, carrying on soon after.
        if let Some(r) = raids.raid().as_mut() {
            r.wave = 3;
        }
        raids.keep(raids.raid().as_ref());
        if let Some(to) = std::env::var_os("TITAN_KEEP_SAVED") {
            let _ = std::fs::copy(crate::layout::land(&dir).join(FILE), std::path::Path::new(&to).join("raids.dat"));
        }
        let again = Raids::load(Some(dir.clone()));
        {
            let r = again.raid();
            let r = r.as_ref().unwrap();
            assert_eq!((r.center, r.wave, r.waves, r.began), ((8.5, -60.0, 8.5), 2, 5, RESUMED));
        }
        again.tick(&shared, 1000);
        assert!(again.raid().as_ref().is_some_and(|r| r.began == 1000 && r.next == Some(1000 + BETWEEN)));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_raid_comes_in_waves_and_is_won_when_they_are_beaten() {
        let config = crate::config::Config { world_dir: std::path::PathBuf::new(), world_type: "flat".to_owned(), online_mode: false, spawn_monsters: false, spawn_animals: false, ..Default::default() };
        let shared = std::sync::Arc::new(Shared::new(config, Default::default()).unwrap());
        shared.rules.set_difficulty("easy").unwrap();
        shared.mobs.summon(&shared, "villager", (0.5, -60.0, 0.5));
        assert!(shared.raids.start(&shared, (0.5, -60.0, 0.5), 2));
        assert!(!shared.raids.start(&shared, (0.5, -60.0, 0.5), 1), "one at a time");
        let mut now = 0;
        // Three waves on easy, and a fourth for an omen of level two.
        for wave in 1..=4 {
            for _ in 0..800 {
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
        for _ in 0..80 {
            now += 1;
            shared.raids.tick(&shared, now);
        }
        assert!(shared.raids.raid().as_ref().is_some_and(|r| r.over.is_some() && r.wave == 4 && r.title == "Raid - Victory"), "won");
    }
}
