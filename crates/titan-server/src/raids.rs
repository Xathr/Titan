//! Raids (`Raid`, `Raids`). A player who comes into a village with the bad
//! omen sets one off: waves of illagers come at the village from well outside
//! it, as many waves as the difficulty says (three on easy, five on normal,
//! seven on hard), each made as the game's table has it (see `mobs::raiding`).
//! A bar shows those near how much is left of the wave. When every wave is
//! beaten, those who struck a raider down are heroes of the village; when no
//! villager has a place there any more, the raid is lost.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

use titan_protocol::packets::play::{BossChange, BossEvent, Title};
use uuid::Uuid;

use crate::mobs::raiding::{Going, Wave, in_village};
use crate::nbt::{Tag, compound};
use crate::players::frame;
use crate::state::Shared;

type Pos = (i32, i32, i32);

/// Where the game keeps the overworld's raids, in its folder.
const FILE: &str = "data/minecraft/raids.dat";

/// Ticks before each wave (the bar fills meanwhile), how long a raid may last at most, how long
/// after the last raider falls it is won, and how long the bar shows the outcome.
const BETWEEN: i32 = 300;
const LONGEST: i64 = 48_000;
const AFTER: i32 = 40;
const CELEBRATION: i32 = 600;
/// How far from its middle a raid reaches, squared.
const REACH: i64 = 96 * 96;
const STRONGEST: u8 = 5;
/// The raid bar is red and cut into ten.
const RED: i32 = 2;
const NOTCHED_10: i32 = 2;

const NAME: &str = "event.minecraft.raid";

#[derive(Clone, Copy, Debug, PartialEq)]
enum Status {
    On,
    Won,
    Lost,
}

struct Raid {
    id: i32,
    center: Pos,
    status: Status,
    /// Whether a wave has come yet, and how many have.
    started: bool,
    waves: u32,
    /// How many there will be, a bonus one aside.
    groups: u32,
    /// How strong the omens that brought it were together (1 to 5): above 1 there is a bonus
    /// wave, and the heroes' reward is stronger.
    omen: u8,
    cooldown: i32,
    ticks: i64,
    /// Ticks since the last raider fell, and since it was won or lost.
    after: i32,
    celebrating: i32,
    /// The health of the wave when it came.
    health: f32,
    heroes: HashSet<Uuid>,
    /// Where the next wave is to come from.
    spot: Option<Pos>,
    village: Arc<HashSet<Pos>>,
    beds: Option<Arc<Vec<Pos>>>,
    bar: Bar,
}

/// The raid's bar: what it says now, and who is shown it (with the body they had then).
struct Bar {
    id: Uuid,
    title: Title,
    progress: f32,
    shown: HashMap<Uuid, i32>,
}

impl Bar {
    fn new() -> Self {
        Self { id: Uuid::new_v4(), title: Title::Key(NAME.to_owned()), progress: 0.0, shown: HashMap::new() }
    }

    fn tell(&self, shared: &Shared, to: i32, change: BossChange) {
        shared.players.send_to(to, frame(&BossEvent { id: self.id, change }));
    }

    fn tell_all(&self, shared: &Shared, change: &BossChange) {
        for to in self.shown.values() {
            self.tell(shared, *to, change.clone());
        }
    }

    fn say(&mut self, shared: &Shared, title: Title) {
        if self.title != title {
            self.tell_all(shared, &BossChange::Title(title.clone()));
            self.title = title;
        }
    }

    fn fill(&mut self, shared: &Shared, progress: f32) {
        let progress = if progress.is_finite() { progress.clamp(0.0, 1.0) } else { 0.0 };
        if self.progress != progress {
            self.progress = progress;
            self.tell_all(shared, &BossChange::Progress(progress));
        }
    }

    /// Shows it to these and nobody else.
    fn show(&mut self, shared: &Shared, near: &HashMap<Uuid, i32>) {
        for (uuid, to) in &self.shown {
            if !near.contains_key(uuid) {
                self.tell(shared, *to, BossChange::Remove);
            }
        }
        for (uuid, to) in near {
            if self.shown.get(uuid) != Some(to) {
                self.tell(shared, *to, BossChange::Add { title: self.title.clone(), progress: self.progress, color: RED, notches: NOTCHED_10, flags: 0 });
            }
        }
        self.shown.clone_from(near);
    }
}

#[derive(Default)]
struct Kept {
    raids: Vec<Raid>,
    last: i32,
}

#[derive(Default)]
pub struct Raids {
    kept: Mutex<Kept>,
    /// Who struck down a raider of which raid, since the last tick.
    felled: Mutex<Vec<(i32, Uuid)>>,
    /// Where they are kept, so a restart does not end them.
    file: Option<std::path::PathBuf>,
}

impl Raids {
    fn kept(&self) -> std::sync::MutexGuard<'_, Kept> {
        self.kept.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The middles of the raids there are.
    pub fn centers(&self) -> Vec<Pos> {
        self.kept().raids.iter().map(|r| r.center).collect()
    }

    /// A player struck down a raider: they will be a hero, if the raid is won.
    pub fn felled(&self, raid: i32, by: Uuid) {
        self.felled.lock().unwrap_or_else(|e| e.into_inner()).push((raid, by));
    }

    /// Whether an omen brought here would do anything: no raid here yet, or one not at its strongest.
    pub fn may_grow(&self, at: Pos) -> bool {
        let kept = self.kept();
        nearest(&kept.raids, at).is_none_or(|i| kept.raids[i].omen < STRONGEST)
    }

    /// The raids kept in a world folder (as the game keeps them).
    pub fn load(dir: Option<std::path::PathBuf>) -> Self {
        let old = dir.as_ref().map(|d| d.join("raid.txt"));
        let file = dir.map(|d| crate::layout::land(&d).join(FILE));
        let mut kept = Kept::default();
        // Titan's older file, read once: the wave that was on comes again.
        let from_old = || {
            let path = old.as_ref()?;
            let n: Vec<f64> = std::fs::read_to_string(path).ok()?.split_whitespace().filter_map(|v| v.parse().ok()).collect();
            let _ = std::fs::remove_file(path);
            let [x, y, z, wave, waves, omen] = n[..] else { return None };
            let (omen, wave) = ((omen as u8).min(STRONGEST), (wave as u32).saturating_sub(1));
            Some(Raid { started: wave > 0, waves: wave, groups: (waves as u32).saturating_sub(u32::from(omen > 1)), omen, ..Raid::new(1, (x.floor() as i32, y.floor() as i32, z.floor() as i32)) })
        };
        if let Some(data) = file.as_ref().and_then(|f| crate::nbt::read_data(f)) {
            kept.last = data.get("next_id").and_then(Tag::as_int).unwrap_or(1);
            kept.raids = data.get("raids").and_then(Tag::as_list).unwrap_or(&[]).iter().filter_map(Raid::from_game).collect();
        }
        kept.raids.extend(from_old());
        kept.last = kept.raids.iter().map(|r| r.id).max().unwrap_or(1).max(kept.last);
        if !kept.raids.is_empty() {
            tracing::info!("A raid was under way: it carries on");
        }
        Self { kept: Mutex::new(kept), felled: Mutex::default(), file }
    }

    fn write(&self, kept: &Kept) {
        let Some(file) = &self.file else { return };
        if kept.raids.is_empty() && !file.exists() {
            return;
        }
        let raids = kept.raids.iter().map(Raid::to_game).collect();
        if let Err(err) = crate::nbt::save_data(file, compound([("raids", Tag::List(raids)), ("next_id", Tag::Int(kept.last)), ("tick", Tag::Int(0))])) {
            tracing::warn!(%err, "could not save the raids");
        }
    }

    /// Writes the raids under way, with the world.
    pub fn save(&self) {
        let kept = self.kept();
        if !kept.raids.is_empty() {
            self.write(&kept);
        }
    }

    /// A raid omen ran out on a player who brought it into the village at `at`
    /// (`Raids.createOrExtendRaid`): a raid begins there, or the one there grows stronger.
    /// `omen` is the omen's level (its amplifier plus one). Returns whether it was theirs to set off.
    pub fn start(&self, shared: &Shared, at: (f64, f64, f64), omen: u8) -> bool {
        let at = (at.0.floor() as i32, at.1.floor() as i32, at.2.floor() as i32);
        if shared.rules.difficulty() == 0 || !shared.rules.on(crate::gamerules::rule::RAIDS) || !crate::environment::flag_at(shared, "gameplay/can_start_raid", at) {
            return false;
        }
        let center = shared.mobs.village_middle(at).unwrap_or(at);
        let mut kept = self.kept();
        let i = nearest(&kept.raids, center).unwrap_or_else(|| {
            kept.last += 1;
            let groups = match shared.rules.difficulty() {
                1 => 3,
                2 => 5,
                _ => 7,
            };
            let raid = Raid { groups, ..Raid::new(kept.last, center) };
            kept.raids.push(raid);
            kept.raids.len() - 1
        });
        let r = &mut kept.raids[i];
        if r.started && r.omen >= STRONGEST {
            return false;
        }
        r.omen = (r.omen + omen).min(STRONGEST);
        let first = r.waves == 0;
        if !r.started {
            crate::happen::later(crate::happen::Of::Raid, || about![shared.dim, center.0, center.1, center.2, "start", 0]);
        }
        self.write(&kept);
        first
    }

    pub fn tick(&self, shared: &Shared, now: i64) {
        let mut kept = self.kept();
        let felled = std::mem::take(&mut *self.felled.lock().unwrap_or_else(|e| e.into_inner()));
        if kept.raids.is_empty() {
            return;
        }
        for (raid, who) in felled {
            if let Some(r) = kept.raids.iter_mut().find(|r| r.id == raid) {
                r.heroes.insert(who);
            }
        }
        let allowed = shared.rules.on(crate::gamerules::rule::RAIDS);
        // Who stands in which raid: the nearest, where two reach.
        let players = shared.players.targets_all();
        let mut near: HashMap<i32, HashMap<Uuid, i32>> = HashMap::new();
        for (uuid, p) in &players {
            let at = (p.0.floor() as i32, p.1.floor() as i32, p.2.floor() as i32);
            if let (Some(i), Some(to)) = (nearest(&kept.raids, at), shared.players.entity_id_of(*uuid)) {
                near.entry(kept.raids[i].id).or_default().insert(*uuid, to);
            }
        }
        let mut changed = false;
        kept.raids.retain_mut(|r| {
            let was = (r.status, r.waves);
            let stays = allowed && r.turn(shared, now, near.get(&r.id).unwrap_or(&HashMap::new()), &players);
            if !stays {
                r.bar.show(shared, &HashMap::new());
                shared.mobs.raiders_disband(shared, r.id);
            }
            changed |= !stays || was != (r.status, r.waves);
            stays
        });
        shared.mobs.brief(kept.raids.iter().map(|r| Going { id: r.id, center: r.center, over: r.status != Status::On, lost: r.status == Status::Lost, beds: r.beds.clone().unwrap_or_default(), village: r.village.clone() }).collect());
        if changed {
            self.write(&kept);
        }
    }
}

fn far(a: Pos, b: Pos) -> i64 {
    let d = |a: i32, b: i32| i64::from(a - b).pow(2);
    d(a.0, b.0) + d(a.1, b.1) + d(a.2, b.2)
}

/// The raid a place is in, if one reaches there (`Raids.getNearbyRaid`).
fn nearest(raids: &[Raid], at: Pos) -> Option<usize> {
    raids.iter().enumerate().map(|(i, r)| (far(r.center, at), i)).filter(|(d, _)| *d < REACH).min().map(|(_, i)| i)
}

impl Raid {
    fn new(id: i32, center: Pos) -> Self {
        Self { id, center, status: Status::On, started: false, waves: 0, groups: 0, omen: 0, cooldown: BETWEEN, ticks: 0, after: 0, celebrating: 0, health: 0.0, heroes: HashSet::new(), spot: None, village: Arc::default(), beds: None, bar: Bar::new() }
    }

    fn to_game(&self) -> Tag {
        let flag = |on| Tag::Byte(i8::from(on));
        let status = match self.status {
            Status::On => "ongoing",
            Status::Won => "victory",
            Status::Lost => "loss",
        };
        let heroes = self.heroes.iter().map(|u| u.as_u128()).map(|v| Tag::IntArray(vec![(v >> 96) as i32, (v >> 64) as i32, (v >> 32) as i32, v as i32])).collect();
        compound([("id", Tag::Int(self.id)), ("started", flag(self.started)), ("active", flag(true)), ("ticks_active", Tag::Long(self.ticks)), ("raid_omen_level", Tag::Int(i32::from(self.omen))), ("groups_spawned", Tag::Int(self.waves as i32)), ("cooldown_ticks", Tag::Int(self.cooldown)), ("post_raid_ticks", Tag::Int(self.after)), ("total_health", Tag::Float(self.health)), ("group_count", Tag::Int(self.groups as i32)), ("status", Tag::String(status.to_owned())), ("center", Tag::IntArray(vec![self.center.0, self.center.1, self.center.2])), ("heroes_of_the_village", Tag::List(heroes))])
    }

    fn from_game(r: &Tag) -> Option<Self> {
        let number = |k: &str| r.get(k).and_then(Tag::as_number).unwrap_or(0.0);
        let status = match r.get("status").and_then(Tag::as_str)? {
            "ongoing" => Status::On,
            "victory" => Status::Won,
            "loss" => Status::Lost,
            _ => return None,
        };
        let Some(Tag::IntArray(at)) = r.get("center") else { return None };
        let &[x, y, z] = &at[..] else { return None };
        let heroes = r.get("heroes_of_the_village").and_then(Tag::as_list).unwrap_or(&[]).iter().filter_map(|t| match t {
            Tag::IntArray(v) if v.len() == 4 => Some(Uuid::from_u128(v.iter().fold(0u128, |a, &p| (a << 32) | u128::from(p as u32)))),
            _ => None,
        });
        Some(Self {
            status,
            started: number("started") != 0.0,
            waves: number("groups_spawned").max(0.0) as u32,
            groups: number("group_count").max(0.0) as u32,
            omen: number("raid_omen_level").clamp(0.0, f64::from(STRONGEST)) as u8,
            cooldown: number("cooldown_ticks") as i32,
            ticks: number("ticks_active") as i64,
            after: number("post_raid_ticks") as i32,
            health: number("total_health") as f32,
            heroes: heroes.collect(),
            ..Self::new(number("id") as i32, (x, y, z))
        })
    }

    /// Whether more waves are to come: up to a bonus one, for a strong omen.
    fn more(&self) -> bool {
        if self.omen > 1 { self.waves <= self.groups } else { self.waves != self.groups }
    }

    /// One tick (`Raid.tick`). Returns whether it goes on.
    fn turn(&mut self, shared: &Shared, now: i64, near: &HashMap<Uuid, i32>, players: &[(Uuid, (f64, f64, f64))]) -> bool {
        if self.status != Status::On {
            self.celebrating += 1;
            if self.celebrating % 20 == 0 {
                self.bar.show(shared, near);
                if self.status == Status::Won {
                    self.bar.fill(shared, 0.0);
                    self.bar.say(shared, Title::Key("event.minecraft.raid.victory.full".to_owned()));
                } else {
                    self.bar.say(shared, Title::Key("event.minecraft.raid.defeat.full".to_owned()));
                }
            }
            return self.celebrating < CELEBRATION;
        }
        if shared.rules.difficulty() == 0 {
            return false;
        }
        // It waits while nobody is about.
        let (cx, cy, cz) = self.center;
        let about = players.iter().any(|(_, p)| (p.0 - f64::from(cx)).hypot(p.2 - f64::from(cz)) < 128.0);
        if !about || !shared.world.is_resident(cx >> 4, cz >> 4) {
            self.bar.show(shared, &HashMap::new());
            return true;
        }
        if now % 20 == 0 || self.village.is_empty() {
            self.village = Arc::new(shared.mobs.villages());
            if !in_village(&self.village, self.center) {
                // The village has moved on a little: so does the raid.
                let s = (cx >> 4, cy >> 4, cz >> 4);
                let sections = (0..125).map(|i| (s.0 + i % 5 - 2, s.1 + i / 5 % 5 - 2, s.2 + i / 25 - 2)).map(|s| (s.0 * 16 + 8, s.1 * 16 + 8, s.2 * 16 + 8));
                if let Some(center) = sections.filter(|p| in_village(&self.village, *p)).min_by_key(|p| far(*p, self.center)) {
                    self.center = center;
                } else if self.waves > 0 {
                    self.status = Status::Lost;
                    crate::happen::later(crate::happen::Of::Raid, || about![shared.dim, self.center.0, self.center.1, self.center.2, "lost", self.waves]);
                    return true;
                } else {
                    return false;
                }
            }
        }
        if self.beds.is_none() {
            self.beds = Some(Arc::new(beds(shared, self.center)));
        }
        self.ticks += 1;
        if self.ticks >= LONGEST {
            return false;
        }
        let (mut left, mut health) = shared.mobs.raiders_left(self.id);
        if left == 0 && self.more() {
            if self.cooldown > 0 {
                let stale = self.spot.is_some_and(|s| now % 20 == 0 && !watched(players, s));
                if stale || (self.spot.is_none() && self.cooldown % 5 == 0) {
                    self.spot = self.find_spot(shared, players, 8);
                }
                if self.cooldown == BETWEEN {
                    self.bar.show(shared, near);
                }
                self.cooldown -= 1;
                self.bar.fill(shared, (BETWEEN - self.cooldown) as f32 / BETWEEN as f32);
            } else if self.waves > 0 {
                self.cooldown = BETWEEN;
                self.bar.say(shared, Title::Key(NAME.to_owned()));
                return true;
            }
        }
        if self.ticks % 20 == 0 {
            self.bar.show(shared, near);
            if self.waves > 0 {
                let going = Going { id: self.id, center: self.center, over: false, lost: false, beds: Arc::default(), village: self.village.clone() };
                self.health += shared.mobs.raiders_gather(&going, self.waves as i32);
                (left, health) = shared.mobs.raiders_left(self.id);
            }
            // With two or fewer left, the bar says how many.
            self.bar.say(shared, if (1..=2).contains(&left) { Title::Count(NAME, "event.minecraft.raid.raiders_remaining", left) } else { Title::Key(NAME.to_owned()) });
        }
        if left > 0 {
            self.bar.fill(shared, health / self.health);
        } else if self.cooldown == 0 && self.more() {
            let Some(at) = self.spot.take().or_else(|| (0..6).find_map(|_| self.find_spot(shared, players, 20))) else { return false };
            self.beds = Some(Arc::new(beds(shared, self.center)));
            let bonus = self.waves == self.groups;
            self.started = true;
            self.health = shared.mobs.raiders_come(shared, &Wave { raid: self.id, number: self.waves + 1, groups: self.groups, bonus, omen: self.omen, at });
            self.waves += 1;
            crate::happen::later(crate::happen::Of::Raid, || about![shared.dim, self.center.0, self.center.1, self.center.2, "wave", self.waves]);
            self.bar.fill(shared, 1.0);
            self.horn(shared, at, players);
            return true;
        }
        if self.started && left == 0 && !self.more() {
            self.bar.fill(shared, 0.0);
            if self.after < AFTER {
                self.after += 1;
            } else {
                self.status = Status::Won;
                crate::happen::later(crate::happen::Of::Raid, || about![shared.dim, self.center.0, self.center.1, self.center.2, "won", self.waves]);
                self.reward(shared, players);
            }
        }
        true
    }

    /// Those who struck raiders down are heroes of the village.
    fn reward(&self, shared: &Shared, players: &[(Uuid, (f64, f64, f64))]) {
        let Some(hero) = crate::effects::effect_id("hero_of_the_village") else { return };
        for (uuid, _) in players.iter().filter(|(uuid, _)| self.heroes.contains(uuid) && shared.players.game_mode_of(*uuid) != Some(3)) {
            shared.players.give_effect(*uuid, crate::effects::Effect { id: hero, amplifier: self.omen.max(1) - 1, ticks: 48_000, how: crate::effects::Effect::UNSEEN });
            shared.statistics.one(*uuid, "raid_win");
            crate::advancements::award(shared, *uuid, "hero_of_the_village", &crate::advancements::Event::default());
        }
    }

    /// The horn, for each player from where the wave comes: thirteen blocks off that way (`Raid.playSound`).
    fn horn(&self, shared: &Shared, from: Pos, players: &[(Uuid, (f64, f64, f64))]) {
        let Some(sound) = crate::sounds::id("event.raid.horn") else { return };
        for (uuid, p) in players {
            let (dx, dz) = (f64::from(from.0) + 0.5 - p.0, f64::from(from.2) + 0.5 - p.2);
            let gap = dx.hypot(dz);
            if gap > 64.0 && !self.bar.shown.contains_key(uuid) {
                continue;
            }
            let Some(to) = shared.players.entity_id_of(*uuid) else { continue };
            let gap = gap.max(1e-3);
            let pos = (p.0 + 13.0 / gap * dx, p.1, p.2 + 13.0 / gap * dz);
            shared.players.send_to(to, frame(&titan_protocol::packets::play::Sound { sound, source: titan_protocol::packets::play::sound_source::NEUTRAL, pos, volume: 64.0, pitch: 1.0 }));
        }
    }

    /// Somewhere for a wave to come from (`Raid.findRandomSpawnPos`): the nearer to its coming,
    /// the closer in, from some hundred blocks out to the village itself.
    fn find_spot(&self, shared: &Shared, players: &[(Uuid, (f64, f64, f64))], tries: i32) -> Option<Pos> {
        let seconds = self.cooldown / 20;
        let out = 0.22 * f64::from(seconds) - 0.24;
        let start = shared.drops.roll() * std::f64::consts::TAU;
        (0..tries).find_map(|i| {
            let angle = start + std::f64::consts::PI * f64::from(i) / 8.0;
            let along = |way: f64| (way * 32.0 * out).floor() as i32 + ((shared.drops.roll() * 3.0) as i32).min(2) * out.floor() as i32;
            let (x, z) = (self.center.0 + along(angle.cos()), self.center.2 + along(angle.sin()));
            let (top, below) = shared.world.top_block(x, z)?;
            let at = (x, top + 1, z);
            if (at.1 - self.center.1).abs() > 96 || (seconds > 7 && in_village(&self.village, at)) || !watched(players, at) {
                return None;
            }
            let loaded = [(-10, -10), (-10, 10), (10, -10), (10, 10)].iter().all(|(dx, dz)| shared.world.is_resident((x + dx) >> 4, (z + dz) >> 4));
            let name = shared.world.blocks().name_of(below);
            let stands = name == "snow" || (crate::mobs::firm(shared, x, top, z) && !name.ends_with("_leaves") && crate::mobs::passable(shared, x, top + 1, z) && crate::mobs::passable(shared, x, top + 2, z));
            (loaded && stands).then_some(at)
        })
    }
}

/// Whether creatures at a place would be awake, a player being near enough.
fn watched(players: &[(Uuid, (f64, f64, f64))], at: Pos) -> bool {
    players.iter().any(|(_, p)| (p.0 - f64::from(at.0)).powi(2) + (p.1 - f64::from(at.1)).powi(2) + (p.2 - f64::from(at.2)).powi(2) < 120.0 * 120.0)
}

/// The beds of a village and round it, by their heads.
fn beds(shared: &Shared, center: Pos) -> Vec<Pos> {
    let blocks = shared.world.blocks();
    let chunks = (-5..=5).flat_map(|x| (-5..=5).map(move |z| ((center.0 >> 4) + x, (center.2 >> 4) + z)));
    let found = chunks.filter(|c| shared.world.is_resident(c.0, c.1)).flat_map(|c| shared.world.find_in_chunk(c.0, c.1, |name| name.ends_with("_bed")));
    found.filter(|at| shared.world.block_at_resident(at.0, at.1, at.2).is_some_and(|s| blocks.property(s, "part") == Some("head"))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mobs::tests::flat_with_a_player;

    #[test]
    fn raids_last_through_a_restart() {
        let dir = std::env::temp_dir().join(format!("titan-raid-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let shared = flat_with_a_player();
        shared.rules.set_difficulty("normal").unwrap();
        let raids = Raids::load(Some(dir.clone()));
        assert!(raids.start(&shared, (8.5, -60.0, 8.5), 1));
        let hero = Uuid::from_u128(0xF00D);
        {
            let mut kept = raids.kept();
            let r = &mut kept.raids[0];
            (r.waves, r.started, r.cooldown, r.health) = (3, true, 120, 88.0);
            r.heroes.insert(hero);
        }
        raids.save();
        assert!(crate::layout::land(&dir).join(FILE).exists());
        if let Some(to) = std::env::var_os("TITAN_KEEP_SAVED") {
            let _ = std::fs::copy(crate::layout::land(&dir).join(FILE), std::path::Path::new(&to).join("raids.dat"));
        }
        let again = Raids::load(Some(dir.clone()));
        let kept = again.kept();
        let r = &kept.raids[0];
        assert_eq!((r.id, r.center, r.waves, r.groups, r.omen, r.cooldown, r.health), (2, (8, -60, 8), 3, 5, 1, 120, 88.0));
        assert!(r.started && r.heroes.contains(&hero));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_raid_comes_in_waves_and_is_won_when_they_are_beaten() {
        let shared = flat_with_a_player();
        shared.rules.set_difficulty("easy").unwrap();
        let player = shared.players.targets_all()[0].0;
        shared.mobs.summon(&shared, "villager", (0.5, -60.0, 0.5));
        assert!(shared.raids.start(&shared, (0.5, -60.0, 0.5), 1));
        assert!(shared.raids.start(&shared, (0.5, -60.0, 0.5), 1), "another omen makes it stronger");
        assert_eq!(shared.raids.kept().raids.iter().map(|r| r.omen).collect::<Vec<_>>(), [2]);
        let id = shared.raids.kept().raids[0].id;
        let mut now = 0;
        // Three waves on easy, and a fourth for an omen of level two.
        for wave in 1..=4 {
            for _ in 0..800 {
                now += 1;
                shared.raids.tick(&shared, now);
                if shared.raids.kept().raids[0].waves == wave {
                    break;
                }
            }
            let raiders = shared.mobs.raiders_for_tests(id);
            let of = |kind: &str| raiders.iter().filter(|r| r.1 == kind).count();
            let usual = [(0, 4, 0), (2, 3, 0), (0, 3, 1), (0, 3, 1)][wave as usize - 1];
            assert!((usual.0..=usual.0 + 1).contains(&of("vindicator")) && (usual.1..=usual.1 + 1).contains(&of("pillager")) && of("ravager") == usual.2, "wave {wave}: {raiders:?}");
            for r in raiders {
                shared.raids.felled(id, player);
                shared.mobs.kill_for_tests(r.0);
            }
        }
        for _ in 0..80 {
            now += 1;
            shared.raids.tick(&shared, now);
        }
        {
            let kept = shared.raids.kept();
            let r = &kept.raids[0];
            assert!(r.status == Status::Won && r.waves == 4 && r.bar.title == Title::Key("event.minecraft.raid.victory.full".to_owned()), "won: {:?} {:?}", r.status, r.bar.title);
            assert!(r.heroes.contains(&player));
        }
        for _ in 0..600 {
            now += 1;
            shared.raids.tick(&shared, now);
        }
        assert!(shared.raids.centers().is_empty(), "and in the end forgotten");
    }

    #[test]
    fn later_ravagers_have_riders_and_a_village_with_nobody_left_is_lost() {
        let shared = flat_with_a_player();
        shared.rules.set_difficulty("hard").unwrap();
        shared.mobs.summon(&shared, "villager", (0.5, -60.0, 0.5));
        assert!(shared.raids.start(&shared, (0.5, -60.0, 0.5), 1));
        let id = shared.raids.kept().raids[0].id;
        {
            let mut kept = shared.raids.kept();
            (kept.raids[0].waves, kept.raids[0].started, kept.raids[0].cooldown) = (6, true, 1);
        }
        shared.raids.tick(&shared, 1);
        shared.raids.tick(&shared, 2);
        let raiders = shared.mobs.raiders_for_tests(id);
        let ravagers: Vec<i32> = raiders.iter().filter(|r| r.1 == "ravager").map(|r| r.0).collect();
        assert_eq!(ravagers.len(), 2);
        let riders: Vec<&str> = raiders.iter().filter(|r| r.2.is_some_and(|m| ravagers.contains(&m))).map(|r| r.1).collect();
        assert_eq!(riders, ["evoker", "vindicator"]);
        for v in shared.mobs.seen().iter().filter(|m| m.kind == "villager") {
            shared.mobs.kill_for_tests(v.id);
        }
        for now in 3..=60 {
            shared.raids.tick(&shared, now);
        }
        assert_eq!(shared.raids.kept().raids[0].status, Status::Lost);
        shared.mobs.tick(&shared, 61);
    }

    #[test]
    fn raiders_from_far_off_walk_to_the_village() {
        let shared = flat_with_a_player();
        shared.set_day_time(6_000);
        shared.rules.set_difficulty("easy").unwrap();
        shared.mobs.summon(&shared, "villager", (0.5, -60.0, 0.5));
        assert!(shared.raids.start(&shared, (0.5, -60.0, 0.5), 1));
        shared.raids.tick(&shared, 0);
        let id = shared.raids.kept().raids[0].id;
        shared.mobs.raiders_come(&shared, &Wave { raid: id, number: 1, groups: 3, bonus: false, omen: 1, at: (70, -60, 0) });
        let gap = |shared: &Shared| shared.mobs.seen().iter().filter(|m| m.kind == "pillager").map(|m| m.pos.0.hypot(m.pos.2)).fold(f64::MAX, f64::min);
        assert!(gap(&shared) > 60.0);
        for now in 1..=600 {
            shared.mobs.tick(&shared, now);
            shared.raids.tick(&shared, now);
        }
        assert!(gap(&shared) < 45.0, "{}", gap(&shared));
    }
}
