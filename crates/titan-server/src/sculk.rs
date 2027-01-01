//! Sculk shriekers and the warden (`SculkShriekerBlockEntity`,
//! `WardenSpawnTracker`). A shrieker is set off by a player stepping on it,
//! or by a sculk sensor near it that a player made go off. One of an ancient
//! city's (those that can summon) warns the players near it, darkens their
//! sight, and on the fourth warning a warden climbs out of the ground beside
//! it. Generated sensors and shriekers are found by looking through the
//! chunks near players once.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::Mutex;

use uuid::Uuid;

use crate::players::frame;
use crate::state::Shared;

type Pos = (i32, i32, i32);

/// Ticks a shrieker shrieks for (and cannot again), and between a player's warnings.
const SHRIEK_TICKS: i64 = 90;
const WARNING_GAP: i64 = 200;
/// A warning is forgotten after ten minutes without another.
const FORGET_TICKS: i64 = 12_000;
/// How near the sensor that heard a player a shrieker must be.
const REACH: f64 = 8.0;

#[derive(Default)]
pub struct Sculk {
    /// Chunks already looked through for sensors and shriekers.
    scanned: Mutex<HashSet<(i32, i32)>>,
    shriekers: Mutex<BTreeSet<Pos>>,
    /// Sensors that went off since the last tick.
    heard: Mutex<Vec<(Pos, Option<Uuid>)>>,
    /// Each player's warning level (0 to 4) and the tick of their last warning.
    warnings: Mutex<HashMap<Uuid, (u8, i64)>>,
    /// Shriekers shrieking, until when.
    shrieking: Mutex<HashMap<Pos, i64>>,
    /// The player, warning level and tick a shriek will answer when it ends.
    responses: Mutex<HashMap<Pos, (Uuid, u8, i64)>>,
}

impl Sculk {
    /// A sculk sensor went off, by a player's doing or not.
    pub fn heard(&self, sensor: Pos, by: Option<Uuid>) {
        self.heard.lock().unwrap_or_else(|e| e.into_inner()).push((sensor, by));
    }

    /// A chunk is to be looked through again.
    pub fn forget(&self, chunk: (i32, i32)) {
        self.scanned.lock().unwrap_or_else(|e| e.into_inner()).remove(&chunk);
    }

    /// A sensor or shrieker grew somewhere.
    pub fn look_again(&self, at: Pos) {
        self.forget((at.0 >> 4, at.2 >> 4));
    }

    pub fn tick(&self, shared: &Shared, now: i64) {
        // Look through new chunks near players for sensors and shriekers.
        if now % 40 == 0 {
            let (mut waiting, mut hearts) = (Vec::new(), Vec::new());
            let players = shared.players.positions();
            let mut scanned = self.scanned.lock().unwrap_or_else(|e| e.into_inner());
            for p in &players {
                let (pcx, pcz) = ((p.0.floor() as i32) >> 4, (p.2.floor() as i32) >> 4);
                for cx in pcx - 2..=pcx + 2 {
                    for cz in pcz - 2..=pcz + 2 {
                        if scanned.contains(&(cx, cz)) || !shared.world.is_resident(cx, cz) {
                            continue;
                        }
                        scanned.insert((cx, cz));
                        for pos in shared.world.find_in_chunk(cx, cz, |n| matches!(n, "sculk_sensor" | "calibrated_sculk_sensor" | "sculk_shrieker" | "creaking_heart") || crate::nature::changing::waits(n)) {
                            let name = shared.world.block_at(pos.0, pos.1, pos.2).map_or("", |s| shared.world.blocks().name_of(s));
                            if name == "sculk_shrieker" {
                                self.shriekers.lock().unwrap_or_else(|e| e.into_inner()).insert(pos);
                            } else if name == "creaking_heart" {
                                hearts.push(pos);
                            } else if crate::nature::changing::waits(name) {
                                waiting.push(pos);
                            } else {
                                crate::redstone::add_sensor(shared, pos);
                            }
                        }
                    }
                }
            }
            if scanned.len() > 20_000 {
                scanned.clear();
            }
            drop(scanned);
            for pos in hearts {
                shared.mobs.heart_found(shared, pos);
            }
            for pos in waiting {
                crate::nature::changing::found(shared, pos);
            }
        }
        // Shrieks end, in time or with the shrieker broken (it is answered then too).
        let blocks = shared.world.blocks();
        let gone = |p: &Pos| shared.world.block_at_resident(p.0, p.1, p.2).is_some_and(|s| blocks.name_of(s) != "sculk_shrieker");
        let ended: Vec<Pos> = {
            let mut shrieking = self.shrieking.lock().unwrap_or_else(|e| e.into_inner());
            let ended: Vec<Pos> = shrieking.iter().filter(|(p, until)| **until <= now || gone(p)).map(|(p, _)| *p).collect();
            for p in &ended {
                shrieking.remove(p);
            }
            ended
        };
        for p in ended {
            if !gone(&p) {
                set(shared, p, "shrieking", "false");
            }
            let response = self.responses.lock().unwrap_or_else(|e| e.into_inner()).remove(&p);
            if let Some((player, level, when)) = response {
                self.respond(shared, p, player, level, when);
            }
        }
        let heard = std::mem::take(&mut *self.heard.lock().unwrap_or_else(|e| e.into_inner()));
        let shriekers: Vec<Pos> = self.shriekers.lock().unwrap_or_else(|e| e.into_inner()).iter().copied().collect();
        // Commands may put shrieking or can_summon in a shrieker directly.
        let mut stopped = Vec::new();
        {
            let mut shrieking = self.shrieking.lock().unwrap_or_else(|e| e.into_inner());
            for pos in &shriekers {
                if gone(pos) {
                    continue;
                }
                if flag(shared, *pos, "shrieking").unwrap_or(false) {
                    shrieking.entry(*pos).or_insert(now + SHRIEK_TICKS);
                } else if shrieking.remove(pos).is_some() {
                    stopped.push(*pos);
                }
            }
        }
        for pos in stopped {
            set(shared, pos, "shrieking", "false");
            self.responses.lock().unwrap_or_else(|e| e.into_inner()).remove(&pos);
        }
        if shriekers.is_empty() {
            return;
        }
        let targets = shared.players.targets();
        // A player standing on a shrieker, or whom a sensor heard, sets off the shriekers near it.
        let mut set_off: Vec<(Pos, Uuid)> = Vec::new();
        for (uuid, p) in &targets {
            let below = (p.0.floor() as i32, (p.1 - 0.1).floor() as i32, p.2.floor() as i32);
            if shriekers.contains(&below) {
                set_off.push((below, *uuid));
            }
        }
        for (sensor, by) in heard {
            if let Some(player) = by {
                let from = middle(sensor);
                set_off.extend(shriekers.iter().filter(|s| dist_blocks(**s, sensor) <= REACH && !crate::vibrations::muffled(shared, from, middle(**s))).map(|s| (*s, player)));
            }
        }
        for (shrieker, player) in set_off {
            self.shriek(shared, shrieker, player, now);
        }
    }

    fn shriek(&self, shared: &Shared, pos: Pos, player: Uuid, now: i64) {
        let Some(state) = shared.world.block_at_resident(pos.0, pos.1, pos.2) else { return };
        let blocks = shared.world.blocks();
        if blocks.name_of(state) != "sculk_shrieker" {
            self.shriekers.lock().unwrap_or_else(|e| e.into_inner()).remove(&pos);
            return;
        }
        {
            let mut shrieking = self.shrieking.lock().unwrap_or_else(|e| e.into_inner());
            if shrieking.contains_key(&pos) {
                return;
            }
            shrieking.insert(pos, now + SHRIEK_TICKS);
        }
        set(shared, pos, "shrieking", "true");
        let centre = (f64::from(pos.0) + 0.5, f64::from(pos.1) + 0.5, f64::from(pos.2) + 0.5);
        sound(shared, "block.sculk_shrieker.shriek", centre);
        crate::vibrations::emit(shared, "shriek", centre, crate::vibrations::Who::Player(player));
        crate::particles::show(shared, "sculk_soul", (centre.0, centre.1 + 0.6, centre.2), (0.2, 0.2, 0.2), 0.02, 6);
        // Only an ancient city's shriekers warn, and call the warden.
        if !flag(shared, pos, "can_summon").unwrap_or(false) || shared.rules.difficulty() == 0 || !shared.rules.on(crate::gamerules::rule::SPAWN_WARDENS) {
            return;
        }
        let level = {
            let mut warnings = self.warnings.lock().unwrap_or_else(|e| e.into_inner());
            let entry = warnings.entry(player).or_insert((0, -WARNING_GAP));
            if now - entry.1 >= FORGET_TICKS {
                entry.0 = entry.0.saturating_sub(((now - entry.1) / FORGET_TICKS) as u8);
            }
            if now - entry.1 < WARNING_GAP {
                return;
            }
            entry.0 = (entry.0 + 1).min(4);
            entry.1 = now;
            entry.0
        };
        self.responses.lock().unwrap_or_else(|e| e.into_inner()).insert(pos, (player, level, now));
    }

    /// When the shriek ends, the warden replies with darkness, its sound, and on the
    /// fourth warning a warden (`SculkShriekerBlockEntity.tryRespond`).
    fn respond(&self, shared: &Shared, pos: Pos, player: Uuid, level: u8, now: i64) {
        // (Only one that can summon has an answer waiting.)
        if shared.rules.difficulty() == 0 || !shared.rules.on(crate::gamerules::rule::SPAWN_WARDENS) {
            return;
        }
        let centre = (f64::from(pos.0) + 0.5, f64::from(pos.1) + 0.5, f64::from(pos.2) + 0.5);
        // Everyone near has their sight darkened.
        if let Some(darkness) = crate::effects::effect_id("darkness") {
            for (uuid, p) in shared.players.targets() {
                if dist(pos, p) < 40.0 {
                    shared.players.give_effect(uuid, crate::effects::Effect { id: darkness, amplifier: 0, ticks: 260, how: crate::effects::Effect::UNSEEN | crate::effects::Effect::NO_ICON });
                }
            }
        }
        match level {
            1 => sound(shared, "entity.warden.nearby_close", centre),
            2 => sound(shared, "entity.warden.nearby_closer", centre),
            3 => sound(shared, "entity.warden.nearby_closest", centre),
            _ => {
                // The fourth: the warden climbs out beside the shrieker, unless one is about already.
                self.warnings.lock().unwrap_or_else(|e| e.into_inner()).insert(player, (0, now));
                if shared.mobs.warden_near(centre, 48.0) {
                    return;
                }
                let spot = (-5..=5).flat_map(|dx| (-5..=5).map(move |dz| (dx, dz))).flat_map(|(dx, dz)| (-6..=6).map(move |dy| (pos.0 + dx, pos.1 + dy, pos.2 + dz))).find(|&(x, y, z)| {
                    (0..3).all(|h| crate::mobs::passable(shared, x, y + h, z)) && crate::mobs::firm(shared, x, y - 1, z)
                });
                if let Some((x, y, z)) = spot {
                    shared.mobs.summon(shared, "warden", (f64::from(x) + 0.5, f64::from(y), f64::from(z) + 0.5));
                    sound(shared, "entity.warden.emerge", (f64::from(x) + 0.5, f64::from(y), f64::from(z) + 0.5));
                    crate::particles::show(shared, "block", (f64::from(x) + 0.5, f64::from(y), f64::from(z) + 0.5), (0.5, 0.1, 0.5), 0.0, 20);
                }
            }
        }
    }
}

fn dist(a: Pos, p: (f64, f64, f64)) -> f64 {
    ((f64::from(a.0) + 0.5 - p.0).powi(2) + (f64::from(a.1) + 0.5 - p.1).powi(2) + (f64::from(a.2) + 0.5 - p.2).powi(2)).sqrt()
}

fn dist_blocks(a: Pos, b: Pos) -> f64 {
    f64::from((a.0 - b.0).pow(2) + (a.1 - b.1).pow(2) + (a.2 - b.2).pow(2)).sqrt()
}

fn middle(a: Pos) -> (f64, f64, f64) {
    (f64::from(a.0) + 0.5, f64::from(a.1) + 0.5, f64::from(a.2) + 0.5)
}

/// What a command put in a shrieker, if anything.
fn told(shared: &Shared, pos: Pos) -> Option<crate::blockentity::Shown> {
    let shown = shared.world.entities().shown(pos)?;
    (shown.kind == crate::blockentity::kind_number("sculk_shrieker")? as i32).then_some(shown)
}

/// A flag of a shrieker, from what a command put in it or from the block's state.
fn flag(shared: &Shared, pos: Pos, property: &str) -> Option<bool> {
    if let Some(tag) = told(shared, pos).and_then(|s| s.data.into_iter().find(|(k, _)| k == property).map(|(_, v)| v)) {
        return Some(match tag {
            crate::nbt::Tag::Byte(n) => n != 0,
            crate::nbt::Tag::Int(n) => n != 0,
            crate::nbt::Tag::String(s) => s == "true",
            _ => false,
        });
    }
    shared.world.block_at_resident(pos.0, pos.1, pos.2).and_then(|s| shared.world.blocks().property(s, property)).map(|v| v == "true")
}

fn set(shared: &Shared, pos: Pos, property: &str, value: &str) {
    if let Some(s) = shared.world.block_at_resident(pos.0, pos.1, pos.2) {
        let _ = shared.edit_block(pos, shared.world.blocks().changed(s, &[(property, value)]));
    }
    let entities = shared.world.entities();
    if let Some(mut shown) = told(shared, pos) {
        crate::script::snbt::put(&mut shown.data, property, crate::nbt::Tag::Byte(i8::from(value == "true")));
        entities.set_shown(pos, shown);
    }
}

fn sound(shared: &Shared, name: &str, at: (f64, f64, f64)) {
    if let Some(sound) = crate::sounds::id(name) {
        shared.players.broadcast_near(frame(&titan_protocol::packets::play::Sound { sound, source: titan_protocol::packets::play::sound_source::BLOCKS, pos: at, volume: 2.0, pitch: 1.0 }), at.0.floor() as i32, at.2.floor() as i32);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn four_warnings_call_the_warden() {
        let config = crate::config::Config { world_dir: std::path::PathBuf::new(), world_type: "flat".to_owned(), online_mode: false, ..Default::default() };
        let shared = std::sync::Arc::new(Shared::new(config, Default::default()).unwrap());
        let blocks = shared.world.blocks();
        shared.edit_block((0, -61, 0), blocks.parse_state("sculk_shrieker[can_summon=true,shrieking=false,waterlogged=false]").unwrap()).unwrap();
        shared.sculk.shriekers.lock().unwrap().insert((0, -61, 0));
        let player = Uuid::from_u128(5);
        let mut now = 1000;
        for warning in 1..=4 {
            shared.sculk.shriek(&shared, (0, -61, 0), player, now);
            assert!(blocks.describe(shared.world.block_at(0, -61, 0).unwrap()).contains("shrieking=true"));
            assert_eq!(shared.sculk.warnings.lock().unwrap()[&player].0, warning);
            assert!(!shared.mobs.warden_near((0.5, -60.0, 0.5), 48.0), "the warden waits for the shriek to end");
            now += 300;
            shared.sculk.tick(&shared, now);
        }
        assert!(shared.mobs.warden_near((0.5, -60.0, 0.5), 48.0), "the warden came");
    }

    #[test]
    fn the_warden_replies_only_when_the_shriek_ends() {
        let config = crate::config::Config { world_dir: std::path::PathBuf::new(), world_type: "flat".to_owned(), online_mode: false, ..Default::default() };
        let shared = std::sync::Arc::new(Shared::new(config, Default::default()).unwrap());
        let blocks = shared.world.blocks();
        shared.edit_block((0, -61, 0), blocks.parse_state("sculk_shrieker[can_summon=true,shrieking=false,waterlogged=false]").unwrap()).unwrap();
        shared.sculk.shriekers.lock().unwrap().insert((0, -61, 0));
        let now = 1000;
        shared.sculk.shriek(&shared, (0, -61, 0), Uuid::from_u128(5), now);
        assert!(blocks.describe(shared.world.block_at(0, -61, 0).unwrap()).contains("shrieking=true"));
        assert!(shared.sculk.responses.lock().unwrap().contains_key(&(0, -61, 0)));
        shared.sculk.tick(&shared, now + SHRIEK_TICKS - 1);
        assert!(blocks.describe(shared.world.block_at(0, -61, 0).unwrap()).contains("shrieking=true"));
        assert!(shared.sculk.responses.lock().unwrap().contains_key(&(0, -61, 0)), "no reply before the shriek ends");
        shared.sculk.tick(&shared, now + SHRIEK_TICKS);
        assert!(!blocks.describe(shared.world.block_at(0, -61, 0).unwrap()).contains("shrieking=true"));
        assert!(shared.sculk.responses.lock().unwrap().is_empty(), "the reply is given when the shriek ends");
        // Broken while it shrieks, it is answered at once, and what is there now is left alone.
        let now = now + 300;
        shared.sculk.shriek(&shared, (0, -61, 0), Uuid::from_u128(5), now);
        assert!(shared.sculk.responses.lock().unwrap().contains_key(&(0, -61, 0)));
        shared.edit_block((0, -61, 0), blocks.parse_state("stone").unwrap()).unwrap();
        shared.sculk.tick(&shared, now + 1);
        assert!(shared.sculk.responses.lock().unwrap().is_empty() && shared.sculk.shrieking.lock().unwrap().is_empty());
        assert!(blocks.describe(shared.world.block_at(0, -61, 0).unwrap()).contains("stone"));
    }

    #[test]
    fn wool_between_a_sensor_and_a_shrieker_stops_the_shriek() {
        let config = crate::config::Config { world_dir: std::path::PathBuf::new(), world_type: "flat".to_owned(), online_mode: false, ..Default::default() };
        let shared = std::sync::Arc::new(Shared::new(config, Default::default()).unwrap());
        let blocks = shared.world.blocks();
        let shrieker = (0, -61, 0);
        let sensor = (4, -61, 0);
        shared.edit_block(shrieker, blocks.parse_state("sculk_shrieker[can_summon=true,shrieking=false,waterlogged=false]").unwrap()).unwrap();
        shared.sculk.shriekers.lock().unwrap().insert(shrieker);
        let player = Uuid::from_u128(7);
        shared.sculk.heard(sensor, Some(player));
        shared.sculk.tick(&shared, 1000);
        assert!(shared.sculk.shrieking.lock().unwrap().contains_key(&shrieker), "an unoccluded sensor sets off the shrieker");
        set(&shared, shrieker, "shrieking", "false");
        shared.sculk.shrieking.lock().unwrap().clear();
        shared.edit_block((2, -61, 0), blocks.parse_state("white_wool").unwrap()).unwrap();
        shared.sculk.heard(sensor, Some(player));
        shared.sculk.tick(&shared, 1100);
        assert!(shared.sculk.shrieking.lock().unwrap().is_empty(), "wool between them stops the vibration");
    }

    #[test]
    fn commands_put_shrieking_and_can_summon_in_a_shrieker() {
        let shared = crate::script::tests::flat(None);
        let say = |line: &str| crate::script::tests::say(&shared, line).unwrap_or_else(|e| panic!("{line}: {e}"));
        let shrieker = (0, -61, 0);
        say("setblock 0 -61 0 sculk_shrieker");
        say("data modify block 0 -61 0 shrieking set value 1b");
        say("data modify block 0 -61 0 can_summon set value 1b");
        assert_eq!(say("data get block 0 -61 0 shrieking"), 1);
        assert_eq!(say("data get block 0 -61 0 can_summon"), 1);
        shared.sculk.shriekers.lock().unwrap().insert(shrieker);
        shared.sculk.tick(&shared, 1000);
        assert!(shared.sculk.shrieking.lock().unwrap().contains_key(&shrieker), "command-set shrieking is remembered");
        shared.sculk.tick(&shared, 1000 + SHRIEK_TICKS);
        assert!(shared.sculk.shrieking.lock().unwrap().is_empty(), "the shriek ends");
        assert_eq!(say("data get block 0 -61 0 shrieking"), 0);
        shared.sculk.shriek(&shared, shrieker, Uuid::from_u128(5), 1400);
        assert!(shared.sculk.responses.lock().unwrap().contains_key(&shrieker), "command-set can_summon is honoured");
        say("data modify block 0 -61 0 shrieking set value 0b");
        shared.sculk.tick(&shared, 1401);
        assert!(shared.sculk.shrieking.lock().unwrap().is_empty(), "a command stops the shriek");
        assert!(shared.sculk.responses.lock().unwrap().is_empty());
        assert_eq!(shared.world.blocks().property(shared.world.block_at(0, -61, 0).unwrap(), "shrieking"), Some("false"));
        // The block's own state, as `/setblock` writes it, works the same way.
        say("setblock 0 -61 0 sculk_shrieker[can_summon=true,shrieking=true]");
        shared.sculk.shriekers.lock().unwrap().insert(shrieker);
        shared.sculk.tick(&shared, 1500);
        assert!(shared.sculk.shrieking.lock().unwrap().contains_key(&shrieker));
        shared.sculk.tick(&shared, 1500 + SHRIEK_TICKS);
        assert!(shared.sculk.shrieking.lock().unwrap().is_empty());
        assert_eq!(shared.world.blocks().property(shared.world.block_at(0, -61, 0).unwrap(), "shrieking"), Some("false"));
    }
}
