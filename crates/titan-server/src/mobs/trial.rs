//! Trial spawners (`TrialSpawner`). One wakes when it sees a player, makes a number of
//! creatures that grows with the players who take part, and once all are beaten throws out a
//! reward for each of them and rests. An omen makes it ominous: other settings, better
//! rewards, and things that fall on whoever is about.
//!
//! What it does goes by its settings (`trial_spawner` in the game's data and in data packs):
//! one for ordinary trials and one for ominous ones.

use std::collections::HashMap;
use std::sync::Arc;

use serde_json::Value;

use super::*;
use crate::nbt::Tag;
use crate::script::snbt::number;
use crate::things::Fields;

type Cell = (i32, i32, i32);
pub(super) type Trials = HashMap<Cell, Trial>;

/// The settings (`TrialSpawnerConfig`).
struct Config {
    range: f64,
    total: f64,
    at_once: f64,
    total_each: f64,
    at_once_each: f64,
    between: i64,
    makes: Vec<(u64, Tag)>,
    rewards: Vec<(u64, String)>,
    /// The table of what falls in an ominous trial.
    falls: String,
}

impl Config {
    /// Settings given by name or in full. (An unknown name has the usual ones, and makes nothing.)
    fn of(v: &Value) -> Self {
        if let Some(name) = v.as_str() {
            let name = crate::script::full(name);
            let packs = crate::extras::get().rule("trial_spawner", &name).filter(|v| v.is_object());
            return packs.cloned().or_else(|| game(name.trim_start_matches("minecraft:"))).map_or_else(|| Self::of(&Value::Null), |v| Self::of(&v));
        }
        let n = |k: &str, usual: f64| v[k].as_f64().filter(|n| n.is_finite()).unwrap_or(usual).clamp(0.0, 1.0e6);
        let list = |k: &str| v[k].as_array().into_iter().flatten().map(|e| (e["weight"].as_u64().unwrap_or(1).min(1 << 30), &e["data"]));
        let rewards: Vec<_> = list("loot_tables_to_eject").filter_map(|(w, t)| Some((w, t.as_str()?.trim_start_matches("minecraft:").to_owned()))).collect();
        Self {
            range: n("spawn_range", 4.0).clamp(1.0, 128.0),
            total: n("total_mobs", 6.0),
            at_once: n("simultaneous_mobs", 2.0),
            total_each: n("total_mobs_added_per_player", 2.0),
            at_once_each: n("simultaneous_mobs_added_per_player", 1.0),
            between: n("ticks_between_spawn", 40.0) as i64,
            makes: list("spawn_potentials").map(|(w, d)| (w, crate::script::from_json(d))).collect(),
            rewards: if v["loot_tables_to_eject"].is_array() { rewards } else { vec![(1, "spawners/trial_chamber/consumables".to_owned()), (1, "spawners/trial_chamber/key".to_owned())] },
            falls: v["items_to_drop_when_ominous"].as_str().unwrap_or("spawners/trial_chamber/items_to_drop_when_ominous").trim_start_matches("minecraft:").to_owned(),
        }
    }
}

/// The game's settings by name.
fn game(name: &str) -> Option<Value> {
    let line = include_str!("../../data/trial_spawners.txt").lines().find_map(|l| l.strip_prefix(name)?.strip_prefix(' '))?;
    serde_json::from_str(line).ok()
}

/// One of some things, by weight.
fn pick<'a, T>(list: &'a [(u64, T)], rng: &mut Rng) -> Option<&'a T> {
    let mut at = rng.next().checked_rem(list.iter().map(|e| e.0).sum())?;
    list.iter().find(|e| {
        let here = at < e.0;
        at = at.saturating_sub(e.0);
        here
    }).map(|e| &e.1)
}

/// The settings of a trial spawner a structure was generated with: `melee/zombie`, say.
fn settings_of(name: &str) -> [Value; 2] {
    ["normal", "ominous"].map(|m| Value::from(if name.contains(':') { format!("{name}/{m}") } else { format!("minecraft:trial_chamber/{name}/{m}") }))
}

/// The settings of the kind the trial chambers have a spawner of. (Worlds from before those were kept by name.)
pub(super) fn where_from(kind: Kind) -> &'static str {
    match kind {
        Kind::Breeze => "breeze",
        Kind::Skeleton => "ranged/skeleton",
        Kind::Stray => "ranged/stray",
        Kind::Bogged => "ranged/poison_skeleton",
        Kind::Husk => "melee/husk",
        Kind::Spider => "melee/spider",
        Kind::CaveSpider => "small_melee/cave_spider",
        Kind::Silverfish => "small_melee/silverfish",
        Kind::Slime => "small_melee/slime",
        _ => "melee/zombie",
    }
}

/// What the game writes of a trial spawner a structure was generated with.
pub fn fields_of(name: &str) -> Fields {
    let [normal, ominous] = settings_of(name).map(|v| crate::script::from_json(&v));
    vec![("normal_config".to_owned(), normal), ("ominous_config".to_owned(), ominous)]
}

/// What players are told of one that has not begun: the creature turning inside it.
pub fn shown(name: &str) -> Vec<u8> {
    let config = Config::of(&settings_of(name)[0]);
    crate::nbt::write_network(&Tag::Compound(config.makes.into_iter().take(1).map(|(_, d)| ("spawn_data".to_owned(), d)).collect()))
}

#[derive(Debug)]
pub(super) struct Trial {
    /// The settings for ordinary trials and for ominous ones: a name each, or the settings.
    settings: [Value; 2],
    read: [Option<Arc<Config>>; 2],
    /// How near a player must come, and how long it rests.
    reach: f64,
    rest: i64,
    /// Who takes part, and the creatures made that still live.
    players: Vec<Uuid>,
    alive: Vec<Uuid>,
    /// When its rest ends (in an ominous trial, when something falls next), and when the next creature may come.
    until: i64,
    next: i64,
    made: u32,
    /// What it makes next, and the table it throws its rewards from.
    coming: Option<Tag>,
    reward: Option<String>,
    /// What falls in an ominous trial here.
    falls: Option<Vec<(u64, Vec<u8>)>>,
    /// The structure's name for it, while it has not begun.
    named: Option<String>,
}

impl std::fmt::Debug for Config {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Config")
    }
}

impl Trial {
    fn new(settings: [Value; 2]) -> Self {
        Self { settings, read: [None, None], reach: 14.0, rest: 36_000, players: Vec::new(), alive: Vec::new(), until: 0, next: 0, made: 0, coming: None, reward: None, falls: None, named: None }
    }

    /// One a structure was generated with.
    pub(super) fn generated(name: &str) -> Self {
        Self { named: Some(name.to_owned()), ..Self::new(settings_of(name)) }
    }

    /// The structure's name for it, if it has not begun.
    pub(super) fn untouched(&self) -> Option<&str> {
        self.named.as_deref()
    }

    fn from_fields(cage: &crate::blockentity::Cage) -> Self {
        let long = |k: &str| match cage.get(k) {
            Some(Tag::Long(n)) => *n,
            other => other.and_then(number).map_or(0, |n| n as i64),
        };
        let within = |k: &str, usual: f64, low: f64, high: f64| cage.get(k).and_then(number).filter(|n| (low..=high).contains(n)).unwrap_or(usual);
        let ids = |k: &str| cage.get(k).and_then(Tag::as_list).unwrap_or(&[]).iter().filter_map(crate::script::uuid_of).take(1024).collect();
        let settings = |k: &str| cage.get(k).map_or(Value::Null, crate::script::packs::to_json);
        Self {
            reach: within("required_player_range", 14.0, 1.0, 128.0),
            rest: within("target_cooldown_length", 36_000.0, 0.0, f64::from(i32::MAX)) as i64,
            players: ids("registered_players"),
            alive: ids("current_mobs"),
            until: long("cooldown_ends_at"),
            next: long("next_mob_spawns_at"),
            made: cage.get("total_mobs_spawned").and_then(number).map_or(0, |n| n.max(0.0) as u32),
            coming: cage.get("spawn_data").cloned(),
            reward: cage.get("ejecting_loot_table").and_then(Tag::as_str).map(|t| t.trim_start_matches("minecraft:").to_owned()),
            ..Self::new([settings("normal_config"), settings("ominous_config")])
        }
    }

    fn to_fields(&self) -> Fields {
        let ids = |list: &[Uuid]| Tag::List(list.iter().map(|u| crate::script::uuid_tag(*u)).collect());
        let mut out: Fields = Vec::new();
        for (k, v) in ["normal_config", "ominous_config"].iter().zip(&self.settings).filter(|(_, v)| !v.is_null()) {
            out.push(((*k).to_owned(), crate::script::from_json(v)));
        }
        out.extend([
            ("required_player_range".to_owned(), Tag::Int(self.reach as i32)),
            ("target_cooldown_length".to_owned(), Tag::Int(self.rest as i32)),
            ("registered_players".to_owned(), ids(&self.players)),
            ("current_mobs".to_owned(), ids(&self.alive)),
            ("cooldown_ends_at".to_owned(), Tag::Long(self.until)),
            ("next_mob_spawns_at".to_owned(), Tag::Long(self.next)),
            ("total_mobs_spawned".to_owned(), Tag::Int(self.made as i32)),
        ]);
        out.extend(self.coming.clone().map(|d| ("spawn_data".to_owned(), d)));
        out.extend(self.reward.as_ref().map(|t| ("ejecting_loot_table".to_owned(), Tag::String(format!("minecraft:{t}")))));
        out
    }

    fn config(&mut self, ominous: bool) -> Arc<Config> {
        let settings = &self.settings[usize::from(ominous)];
        self.read[usize::from(ominous)].get_or_insert_with(|| Arc::new(Config::of(settings))).clone()
    }

    /// Keeps it with the block, and shows it.
    fn keep(&mut self, shared: &Shared, pos: Cell) {
        self.named = None;
        shared.world.entities().set_cage(pos, true, self.to_fields(), false);
        crate::script::blocks::show(shared, pos);
    }

    /// Whether it has anything to make, having chosen what comes next.
    fn ready(&mut self, ominous: bool, rng: &mut Rng) -> bool {
        let config = self.config(ominous);
        if self.coming.is_none() {
            self.coming = pick(&config.makes, rng).cloned();
        }
        !config.makes.is_empty() || self.coming.as_ref().and_then(|d| d.get("entity")?.get("id")).is_some()
    }

    fn start_over(&mut self) {
        self.players.clear();
        (self.made, self.next, self.until) = (0, 0, 0);
    }

    /// Looks about for players (`tryDetectPlayers`). Whether somebody new takes part.
    fn look(&mut self, shared: &Shared, pos: Cell, ominous: bool, targets: &[(Uuid, (f64, f64, f64))], now: i64) -> bool {
        if (now + i64::from(pos.0) * 31 + i64::from(pos.1) * 7 + i64::from(pos.2)) % 20 != 0 {
            return false;
        }
        let first = self.players.is_empty();
        let before = self.players.len();
        for (id, at) in targets {
            if near(pos, *at, self.reach) && !self.players.contains(id) && (!first || sees(shared, pos, (at.0, at.1 + 1.62, at.2))) {
                self.players.push(*id);
            }
        }
        if self.players.len() == before {
            return false;
        }
        self.next = self.next.max(now + 40);
        event(shared, if ominous { 3019 } else { 3013 }, pos, self.players.len() as i32);
        true
    }

    /// Makes the creature that comes next, if the spot it lights on will do.
    fn make_one(&mut self, shared: &Shared, pos: Cell, ominous: bool, light: &Light, list: &mut Vec<Mob>, rng: &mut Rng) -> Option<Uuid> {
        let range = self.config(ominous).range;
        let data = self.coming.as_ref()?;
        let entity = data.get("entity")?;
        let kind = Kind::of_structure(entity.get("id")?.as_str()?.trim_start_matches("minecraft:"))?;
        let place: Option<Vec<f64>> = entity.get("Pos").and_then(Tag::as_list).map(|l| l.iter().filter_map(number).collect());
        let at = match place.as_deref() {
            Some(&[x, y, z]) if x.is_finite() && y.is_finite() && z.is_finite() => (x, y, z),
            _ => {
                let mut off = || (rng.unit() - rng.unit()) * range + 0.5;
                let (dx, dz) = (off(), off());
                (f64::from(pos.0) + dx, f64::from(pos.1 + (rng.next() % 3) as i32 - 1), f64::from(pos.2) + dz)
            }
        };
        let spot = (cell(at.0), cell(at.1), cell(at.2));
        if !shared.world.is_resident(spot.0 >> 4, spot.2 >> 4) {
            return None;
        }
        let body = physics::Aabb::of(at, kind.attr().width, kind.attr().height);
        let world = physics::World { shared, on_lava: false };
        if world.collides(&body) || !sees(shared, pos, at) {
            return None;
        }
        // (The light is nothing to a monster of a trial.)
        let wet = in_water_spawner(kind) || kind == Kind::Strider;
        if (wet || !kind.hostile()) && !own_rules(shared, kind, spot, light, true, rng) {
            return None;
        }
        if let Some([block, sky]) = spawner::light_asked(data)
            && !light.at(shared, spot.0, spot.1, spot.2).is_some_and(|(s, b)| (block.0..=block.1).contains(&i32::from(b)) && (sky.0..=sky.1).contains(&i32::from(s)))
        {
            return None;
        }
        let depths = world.fluid_depths(&body);
        if !wet && (depths.0 > 0.0 || depths.1 > 0.0) {
            return None;
        }
        let more = matches!(entity, Tag::Compound(f) if f.len() > 1).then_some(entity);
        let mut m = spawner::born(shared, kind, at, more, spawner::dressed_from(data), rng);
        m.marks.set |= STAYS;
        event(shared, 3011, pos, i32::from(ominous));
        event(shared, 3012, spot, i32::from(ominous));
        let id = m.uuid;
        list.push(m);
        Some(id)
    }

    /// Something to fall on somebody in an ominous trial, over their head.
    fn drop_something(&mut self, shared: &Shared, pos: Cell, targets: &[(Uuid, (f64, f64, f64))], list: &[Mob], rng: &mut Rng, now: i64) {
        let config = self.config(true);
        let falls = self.falls.get_or_insert_with(|| {
            // The same for all of one part of the chambers.
            let low = |n: i32, by: f32| (n as f32 / by).floor() as u64;
            let seed = shared.world.seed().wrapping_add(low(pos.0, 30.0) << 38 | (low(pos.2, 30.0) & 0x3FF_FFFF) << 12 | low(pos.1, 20.0) & 0xFFF);
            crate::script::loot::gift_of(shared, &config.falls, seed, middle(pos)).into_iter().filter_map(|s| Some((u64::from(crate::drops::count_of(&s)), crate::drops::with_count_one(&s)?))).collect()
        });
        let Some(what) = pick(falls, rng).cloned() else { return };
        if now < self.until {
            return;
        }
        let c = middle(pos);
        let close = |p: &(f64, f64, f64)| (p.0 - c.0).powi(2) + (p.1 - c.1).powi(2) + (p.2 - c.2).powi(2) <= self.reach * self.reach;
        let players: Vec<((f64, f64, f64), f64)> = targets.iter().filter(|(id, p)| self.players.contains(id) && close(p)).map(|(_, p)| (*p, 1.8)).collect();
        if players.is_empty() {
            return;
        }
        let over = if rng.next() % 2 == 0 { players } else { list.iter().filter(|m| m.dead == 0 && self.alive.contains(&m.uuid) && close(&m.pos)).map(|m| (m.pos, m.kind.attr().height)).collect() };
        if over.is_empty() {
            return;
        }
        let (at, height) = over[(rng.next() % over.len() as u64) as usize];
        // Under whatever is over them, or two to five blocks up.
        let top = at.1 + height + 2.0 + (rng.next() % 4) as f64;
        let (x, z) = (cell(at.0), cell(at.2));
        let y = (cell(at.1)..=cell(top)).find(|y| !passable(shared, x, *y, z)).unwrap_or(cell(top)) - 1;
        if !passable(shared, x, y, z) {
            return;
        }
        let spot = (f64::from(x) + 0.5, f64::from(y) + 0.5, f64::from(z) + 0.5);
        shared.omens.add(shared, spot, what);
        noise(shared, "block.trial_spawner.spawn_item_begin", spot, (1.0, (rng.unit() - rng.unit()) as f32 * 0.2 + 1.0));
        self.until = now + 160;
    }
}

fn event(shared: &Shared, event: i32, pos: Cell, data: i32) {
    shared.players.broadcast_near(frame(&titan_protocol::packets::play::LevelEvent { event, pos, data }), pos.0, pos.2);
}

fn noise(shared: &Shared, name: &str, pos: (f64, f64, f64), (volume, pitch): (f32, f32)) {
    if let Some(sound) = crate::sounds::id(name) {
        shared.players.broadcast_near(frame(&titan_protocol::packets::play::Sound { sound, source: sound_source::BLOCKS, pos, volume, pitch }), cell(pos.0), cell(pos.2));
    }
}

fn middle(c: Cell) -> (f64, f64, f64) {
    (f64::from(c.0) + 0.5, f64::from(c.1) + 0.5, f64::from(c.2) + 0.5)
}

/// Whether somebody stands in a block near enough to a spawner's.
fn near(pos: Cell, at: (f64, f64, f64), reach: f64) -> bool {
    let d = (f64::from(cell(at.0) - pos.0), f64::from(cell(at.1) - pos.1), f64::from(cell(at.2) - pos.2));
    d.0 * d.0 + d.1 * d.1 + d.2 * d.2 < reach * reach
}

/// Whether nothing stands between a spawner and a spot.
fn sees(shared: &Shared, pos: Cell, to: (f64, f64, f64)) -> bool {
    let c = middle(pos);
    let d = (to.0 - c.0, to.1 - c.1, to.2 - c.2);
    let most = d.0.abs().max(d.1.abs()).max(d.2.abs());
    if most <= 0.51 {
        return true;
    }
    // From where the line leaves the spawner's own block.
    let f = 0.501 / most;
    in_sight(shared, to, (c.0 + d.0 * f, c.1 + d.1 * f, c.2 + d.2 * f))
}

fn set_state(shared: &Shared, pos: Cell, changes: &[(&str, &str)]) {
    if let Some(s) = shared.world.block_at_resident(pos.0, pos.1, pos.2) {
        let _ = shared.edit_block(pos, shared.world.blocks().changed(s, changes));
    }
}

/// Whether trials go on at all (`canSpawnInLevel`).
fn allowed(shared: &Shared) -> bool {
    use crate::gamerules::rule;
    shared.rules.on(rule::SPAWNERS) && shared.rules.on(rule::SPAWN_MOBS) && shared.rules.difficulty() > 0
}

/// Reads what a trial spawner is in the midst of from its block, if that is one still.
fn state_of(shared: &Shared, pos: Cell) -> Option<(&'static str, bool)> {
    let blocks = shared.world.blocks();
    let s = shared.world.block_at_resident(pos.0, pos.1, pos.2).filter(|s| blocks.name_of(*s) == "trial_spawner")?;
    Some((blocks.property(s, "trial_spawner_state")?, blocks.property(s, "ominous") == Some("true")))
}

pub(super) fn run(shared: &Shared, light: &Light, list: &mut Vec<Mob>, rng: &mut Rng, trials: &mut Trials, now: i64) {
    for (pos, cage) in shared.world.entities().fresh_trials() {
        trials.insert(pos, Trial::from_fields(&cage));
    }
    if trials.is_empty() {
        return;
    }
    let targets = shared.players.targets();
    trials.retain(|&pos, t| {
        if !shared.world.is_resident(pos.0 >> 4, pos.2 >> 4) {
            return true;
        }
        let Some((state, ominous)) = state_of(shared, pos) else { return false };
        let to = t.step(shared, pos, (state, ominous), &targets, light, list, rng, now);
        if to != state {
            set_state(shared, pos, &[("trial_spawner_state", to)]);
            t.keep(shared, pos);
        }
        true
    });
}

impl Trial {
    /// One tick (`TrialSpawnerState.tickAndGetNext`): the state it goes on in.
    #[allow(clippy::too_many_arguments)]
    fn step(&mut self, shared: &Shared, pos: Cell, (state, ominous): (&'static str, bool), targets: &[(Uuid, (f64, f64, f64))], light: &Light, list: &mut Vec<Mob>, rng: &mut Rng, now: i64) -> &'static str {
        // The dead and the strayed are no longer counted.
        let before = self.alive.len();
        if before > 0 {
            let far = |p: (f64, f64, f64)| near(pos, p, 47.01);
            self.alive.retain(|id| list.iter().any(|m| m.uuid == *id && m.dead == 0 && far(m.pos)));
            if self.alive.len() != before {
                self.next = now + self.config(ominous).between;
            }
        }
        match state {
            "inactive" if self.ready(ominous, rng) => "waiting_for_players",
            "waiting_for_players" => {
                if !allowed(shared) {
                    self.start_over();
                    return state;
                }
                if self.players.is_empty() && !targets.iter().any(|t| near(pos, t.1, self.reach)) {
                    return state;
                }
                if !self.ready(ominous, rng) {
                    return "inactive";
                }
                self.look(shared, pos, ominous, targets, now);
                if self.players.is_empty() { state } else { "active" }
            }
            "active" => {
                if !allowed(shared) {
                    self.start_over();
                    return "waiting_for_players";
                }
                if !self.ready(ominous, rng) {
                    return "inactive";
                }
                let config = self.config(ominous);
                let more = self.players.len().saturating_sub(1) as f64;
                if self.look(shared, pos, ominous, targets, now) {
                    self.keep(shared, pos);
                }
                if ominous {
                    self.drop_something(shared, pos, targets, list, rng, now);
                }
                if f64::from(self.made) >= (config.total + config.total_each * more).floor() {
                    if self.alive.is_empty() {
                        self.until = now + self.rest;
                        (self.made, self.next) = (0, 0);
                        return "waiting_for_reward_ejection";
                    }
                } else if now >= self.next && (self.alive.len() as f64) < (config.at_once + config.at_once_each * more).floor() {
                    if let Some(id) = self.make_one(shared, pos, ominous, light, list, rng) {
                        self.alive.push(id);
                        self.made += 1;
                        self.next = now + config.between;
                        if let Some(next) = pick(&config.makes, rng) {
                            self.coming = Some(next.clone());
                        }
                        self.keep(shared, pos);
                    }
                }
                state
            }
            "waiting_for_reward_ejection" => {
                if now < self.until - self.rest + 40 {
                    return state;
                }
                noise(shared, "block.trial_spawner.open_shutter", middle(pos), (1.0, 1.0));
                "ejecting_reward"
            }
            "ejecting_reward" => {
                if (now - (self.until - self.rest)) % 30 != 0 {
                    return state;
                }
                if self.players.is_empty() {
                    noise(shared, "block.trial_spawner.close_shutter", middle(pos), (1.0, 1.0));
                    self.reward = None;
                    return "cooldown";
                }
                if self.reward.is_none() {
                    self.reward = pick(&self.config(ominous).rewards, rng).cloned();
                }
                let mut threw = false;
                let from = (f64::from(pos.0) + 0.5, f64::from(pos.1) + 1.2, f64::from(pos.2) + 0.5);
                for stack in self.reward.as_ref().map(|t| crate::script::loot::gift(shared, t, from)).unwrap_or_default() {
                    // (As a dispenser facing up throws, not hard.)
                    let up = 0.1 * rng.unit() + 0.2;
                    let mut stray = |by: f64| by + (rng.unit() - rng.unit()) * 0.017_227_5 * 2.0;
                    let vel = (stray(0.0), stray(up), stray(0.0));
                    shared.drops.spawn_moving(&shared.players, shared.next_entity_id(), (from.0, from.1 - 0.125, from.2), vel, stack, 10);
                    threw = true;
                }
                if threw {
                    event(shared, 3014, pos, 0);
                }
                self.players.remove(0);
                self.keep(shared, pos);
                state
            }
            "cooldown" => {
                // (One made ominous as it rests has somebody to go on with: see `omen`.)
                if !self.players.is_empty() {
                    (self.made, self.next) = (0, 0);
                    return "active";
                }
                if now < self.until {
                    return state;
                }
                if ominous {
                    set_state(shared, pos, &[("ominous", "false")]);
                }
                self.alive.clear();
                self.coming = None;
                self.start_over();
                "waiting_for_players"
            }
            _ => state,
        }
    }
}

/// Somebody with an omen is at `at`: the trial spawners that see them turn ominous. Whether any did.
pub(super) fn omen(shared: &Shared, trials: &mut Trials, list: &mut Vec<Mob>, who: Uuid, at: (f64, f64, f64)) -> bool {
    if trials.is_empty() || !allowed(shared) {
        return false;
    }
    let now = shared.world_ticks();
    let eyes = (at.0, at.1 + 1.62, at.2);
    let mut turned = false;
    for (&pos, t) in trials.iter_mut().filter(|(p, t)| near(**p, at, t.reach)) {
        let Some((state, false)) = state_of(shared, pos) else { continue };
        if !matches!(state, "waiting_for_players" | "active" | "cooldown") || !sees(shared, pos, eyes) {
            continue;
        }
        event(shared, 3020, (cell(eyes.0), cell(eyes.1), cell(eyes.2)), 0);
        set_state(shared, pos, &[("ominous", "true")]);
        event(shared, 3020, pos, 1);
        // Those it made go, and it begins anew.
        let gone: Vec<i32> = list.iter().filter(|m| t.alive.contains(&m.uuid)).map(|m| m.id).collect();
        for m in list.iter().filter(|m| gone.contains(&m.id)) {
            event(shared, 3012, (cell(m.pos.0), cell(m.pos.1), cell(m.pos.2)), 0);
        }
        if !gone.is_empty() {
            list.retain(|m| !gone.contains(&m.id));
            shared.players.broadcast(frame(&RemoveEntities { entity_ids: gone }));
        }
        let config = t.config(true);
        if !config.makes.is_empty() {
            t.coming = None;
        }
        t.alive.clear();
        t.made = 0;
        t.until = now + 160;
        if !t.players.contains(&who) {
            t.players.push(who);
        }
        t.next = (now + config.between).max(now + 40);
        t.keep(shared, pos);
        turned = true;
    }
    turned
}

/// A spawn egg used on one: from now on it makes that creature alone.
pub(super) fn hatch(shared: &Shared, trials: &mut Trials, pos: Cell, creature: &str) {
    let mut t = trials.remove(&pos).or_else(|| shared.world.entities().cage(pos).map(|c| Trial::from_fields(&c))).unwrap_or_else(|| Trial::new([Value::Null, Value::Null]));
    for v in &mut t.settings {
        if let Some(name) = v.as_str() {
            let name = crate::script::full(name);
            *v = crate::extras::get().rule("trial_spawner", &name).cloned().or_else(|| game(name.trim_start_matches("minecraft:"))).unwrap_or_default();
        }
        if !v.is_object() {
            *v = serde_json::json!({});
        }
        v["spawn_potentials"] = serde_json::json!([{ "data": { "entity": { "id": format!("minecraft:{creature}") } }, "weight": 1 }]);
    }
    (t.read, t.coming) = ([None, None], None);
    t.alive.clear();
    t.start_over();
    set_state(shared, pos, &[("trial_spawner_state", "inactive")]);
    t.keep(shared, pos);
    trials.insert(pos, t);
}

#[cfg(test)]
mod tests {
    use super::*;

    const AT: Cell = (3, -60, 3);
    const DAY: Light = Light { darken: 0, thunder: false, moon: 0.0 };

    fn with_a_player() -> (std::sync::Arc<Shared>, Uuid) {
        let shared = crate::script::tests::flat(None);
        shared.rules.set("spawn_mobs", "true").unwrap();
        let id = crate::script::tests::player(&shared, "Amy", (3.5, -60.0, 8.5));
        let blocks = shared.world.blocks();
        shared.edit_block(AT, blocks.parse_state("trial_spawner[ominous=false,trial_spawner_state=waiting_for_players]").unwrap()).unwrap();
        (shared, id)
    }

    fn state(shared: &Shared) -> (&'static str, bool) {
        state_of(shared, AT).unwrap()
    }

    /// Ticks, each creature beaten as soon as it appears. How many came.
    fn go(shared: &Shared, from: i64, ticks: i64) -> Vec<Kind> {
        let mut state = shared.mobs.state();
        let State { list, rng, trials, .. } = &mut *state;
        let mut came = Vec::new();
        for now in from..from + ticks {
            run(shared, &DAY, list, rng, trials, now);
            came.extend(list.drain(..).map(|m| m.kind));
        }
        came
    }

    #[test]
    fn a_trial_spawner_runs_a_trial() {
        let (shared, _) = with_a_player();
        shared.mobs.state().trials.insert(AT, Trial::generated("melee/zombie"));
        assert!(go(&shared, 0, 25).is_empty());
        assert_eq!(state(&shared), ("active", false));
        let came = go(&shared, 25, 1500);
        assert_eq!(came, [Kind::Zombie; 6], "six creatures for one player");
        assert_eq!(state(&shared), ("cooldown", false));
        assert!(!shared.drops.positions().is_empty(), "a reward was thrown out");
        // What it is in the midst of is kept with the block, and taken up from there.
        let kept = shared.world.entities().cage(AT).unwrap();
        assert_eq!(kept.get("normal_config").and_then(Tag::as_str), Some("minecraft:trial_chamber/melee/zombie/normal"));
        let back = Trial::from_fields(&kept);
        assert!(back.until > 30_000 && back.players.is_empty() && back.untouched().is_none());
        shared.mobs.state().trials.clear();
        shared.world.entities().set_cage(AT, true, kept.own, true);
        go(&shared, back.until - 2, 2);
        assert_eq!(state(&shared), ("cooldown", false));
        go(&shared, back.until, 1);
        assert_eq!(state(&shared), ("waiting_for_players", false));
    }

    #[test]
    fn an_omen_turns_a_trial_ominous() {
        let (shared, amy) = with_a_player();
        shared.mobs.state().trials.insert(AT, Trial::generated("breeze"));
        assert!(!shared.mobs.omen_near(&shared, amy, (60.0, -60.0, 60.0)), "too far");
        assert!(shared.mobs.omen_near(&shared, amy, (3.5, -60.0, 8.5)));
        assert!(!shared.mobs.omen_near(&shared, amy, (3.5, -60.0, 8.5)), "once is enough");
        assert_eq!(state(&shared), ("waiting_for_players", true));
        // Four breezes for one player when ominous (two otherwise), and something falls now and then.
        assert_eq!(go(&shared, 0, 1200), [Kind::Breeze; 4]);
        assert_eq!(state(&shared), ("cooldown", true));
        let ominous = Config::of(&settings_of("melee/zombie")[1]);
        assert!(ominous.rewards.iter().any(|r| r.1 == "spawners/ominous/trial_chamber/key"));
        assert_eq!(Config::of(&settings_of("slow_ranged/stray")[0]).between, 160);
        assert_eq!(Config::of(&settings_of("breeze")[0]).total, 2.0);
    }

    #[test]
    fn one_with_settings_of_its_own_and_one_hatched() {
        let (shared, _) = with_a_player();
        let tag = crate::script::snbt::parse("{normal_config: {total_mobs: 1.0f, ticks_between_spawn: 1, spawn_potentials: [{weight: 1, data: {entity: {id: \"minecraft:zombie\", IsBaby: 1b}}}]}, target_cooldown_length: 100}").unwrap();
        crate::script::data::set_block_nbt(&shared, AT, &tag);
        {
            let mut state = shared.mobs.state();
            let State { list, rng, trials, .. } = &mut *state;
            for now in 0..200 {
                run(&shared, &DAY, list, rng, trials, now);
            }
            assert!(list.len() == 1 && list[0].baby > 0 && list[0].marks.has(STAYS), "{} {} {}", list.len(), list[0].baby, list[0].marks.set);
            list.clear();
        }
        assert!(go(&shared, 200, 90).is_empty(), "it rests");
        assert_eq!(go(&shared, 290, 90), [Kind::Zombie], "and not for long");
        shared.mobs.use_egg(&shared, "spider_spawn_egg", AT, AT);
        assert_eq!(state(&shared), ("inactive", false));
        assert_eq!(go(&shared, 1000, 100), [Kind::Spider]);
    }
}
