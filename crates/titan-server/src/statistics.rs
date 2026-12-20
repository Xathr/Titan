//! Players' statistics (the Statistics screen of the game's menu): time
//! played, distances walked, sprinted, swum, flown and fallen, jumps,
//! deaths, creatures and players killed (and what killed them), damage dealt
//! and taken, blocks mined, cake eaten, nights slept. Kept as the game keeps
//! them, in `stats/<uuid>.json` in the world folder.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Mutex, OnceLock};

use uuid::Uuid;

/// The kinds of statistic (`minecraft:stat_type`).
pub mod kind {
    pub const MINED: u8 = 0;
    pub const KILLED: u8 = 6;
    pub const KILLED_BY: u8 = 7;
    pub const CUSTOM: u8 = 8;
}

/// The plain statistics (`minecraft:custom_stat`), by their numbers.
pub mod custom {
    pub const LEAVE_GAME: i32 = 0;
    pub const PLAY_TIME: i32 = 1;
    pub const TOTAL_WORLD_TIME: i32 = 2;
    pub const TIME_SINCE_DEATH: i32 = 3;
    pub const WALK_ONE_CM: i32 = 6;
    pub const CROUCH_ONE_CM: i32 = 7;
    pub const SPRINT_ONE_CM: i32 = 8;
    pub const WALK_ON_WATER_ONE_CM: i32 = 9;
    pub const FALL_ONE_CM: i32 = 10;
    pub const CLIMB_ONE_CM: i32 = 11;
    pub const FLY_ONE_CM: i32 = 12;
    pub const WALK_UNDER_WATER_ONE_CM: i32 = 13;
    pub const AVIATE_ONE_CM: i32 = 19;
    pub const SWIM_ONE_CM: i32 = 20;
    pub const JUMP: i32 = 23;
    pub const DAMAGE_DEALT: i32 = 25;
    pub const DAMAGE_TAKEN: i32 = 28;
    pub const DEATHS: i32 = 32;
    pub const MOB_KILLS: i32 = 33;
    pub const PLAYER_KILLS: i32 = 35;
    pub const EAT_CAKE_SLICE: i32 = 39;
    pub const SLEEP_IN_BED: i32 = 60;
}

/// Each player's statistics: (kind, what) to how many.
type Sheet = BTreeMap<(u8, i32), i32>;

#[derive(Default)]
pub struct Statistics {
    folder: Mutex<Option<std::path::PathBuf>>,
    sheets: Mutex<HashMap<Uuid, Sheet>>,
}

/// The game's names for the statistics kept here, for the file.
fn names() -> &'static [(&'static str, u8)] {
    &[("minecraft:mined", kind::MINED), ("minecraft:killed", kind::KILLED), ("minecraft:killed_by", kind::KILLED_BY), ("minecraft:custom", kind::CUSTOM)]
}

/// The block registry's number for a block state: blocks are numbered in the
/// order of their states.
pub fn block_id(state: u16) -> Option<i32> {
    static FIRSTS: OnceLock<Vec<u16>> = OnceLock::new();
    let firsts = FIRSTS.get_or_init(|| {
        let mut firsts: Vec<u16> = include_str!("../data/block_states.txt").lines().filter_map(|l| l.split(' ').nth(2)?.parse().ok()).collect();
        firsts.sort_unstable();
        firsts
    });
    match firsts.binary_search(&state) {
        Ok(i) => Some(i as i32),
        Err(0) => None,
        Err(i) => Some(i as i32 - 1),
    }
}

impl Statistics {
    pub fn set_folder(&self, world: &std::path::Path) {
        *self.folder.lock().unwrap_or_else(|e| e.into_inner()) = Some(world.join("stats"));
    }

    fn sheets(&self) -> std::sync::MutexGuard<'_, HashMap<Uuid, Sheet>> {
        self.sheets.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Adds to one of a player's statistics.
    pub fn add(&self, player: Uuid, kind: u8, what: i32, amount: i32) {
        if amount == 0 {
            return;
        }
        let mut sheets = self.sheets();
        let sheet = sheets.entry(player).or_insert_with(|| self.read(player));
        let v = sheet.entry((kind, what)).or_default();
        *v = v.saturating_add(amount);
    }

    /// Sets one of a player's statistics (the time since they died).
    pub fn set(&self, player: Uuid, kind: u8, what: i32, value: i32) {
        let mut sheets = self.sheets();
        let sheet = sheets.entry(player).or_insert_with(|| self.read(player));
        sheet.insert((kind, what), value);
    }

    /// Everything a player has, as the award packet lists it.
    pub fn all(&self, player: Uuid) -> Vec<(i32, i32, i32)> {
        let mut sheets = self.sheets();
        let sheet = sheets.entry(player).or_insert_with(|| self.read(player));
        sheet.iter().map(|(&(kind, what), &v)| (i32::from(kind), what, v)).collect()
    }

    fn read(&self, player: Uuid) -> Sheet {
        let mut sheet = Sheet::new();
        let Some(dir) = self.folder.lock().unwrap_or_else(|e| e.into_inner()).clone() else { return sheet };
        let Ok(text) = std::fs::read_to_string(dir.join(format!("{player}.json"))) else { return sheet };
        let Ok(root) = serde_json::from_str::<serde_json::Value>(&text) else { return sheet };
        for &(name, kind) in names() {
            for (what, value) in root["stats"][name].as_object().into_iter().flatten() {
                let id = match kind {
                    kind::CUSTOM => crate::config_data::registry_entry_id("custom_stat", what).or_else(|| custom_id(what)),
                    kind::MINED => what.strip_prefix("minecraft:").and_then(block_id_by_name),
                    _ => what.strip_prefix("minecraft:").and_then(entity_id),
                };
                if let (Some(id), Some(v)) = (id, value.as_i64()) {
                    sheet.insert((kind, id), v as i32);
                }
            }
        }
        sheet
    }

    /// Writes every player's statistics (those who have any).
    pub fn save(&self) {
        let Some(dir) = self.folder.lock().unwrap_or_else(|e| e.into_inner()).clone() else { return };
        let sheets = self.sheets();
        if sheets.is_empty() {
            return;
        }
        let _ = std::fs::create_dir_all(&dir);
        for (player, sheet) in sheets.iter() {
            let mut stats = serde_json::Map::new();
            for &(name, kind) in names() {
                let mut group = serde_json::Map::new();
                for (&(_, what), &v) in sheet.iter().filter(|((k, _), _)| *k == kind) {
                    let key = match kind {
                        kind::CUSTOM => custom_name(what).map(str::to_owned),
                        kind::MINED => block_name(what),
                        _ => entity_name(what),
                    };
                    if let Some(key) = key {
                        group.insert(format!("minecraft:{key}"), serde_json::json!(v));
                    }
                }
                if !group.is_empty() {
                    stats.insert(name.to_owned(), serde_json::Value::Object(group));
                }
            }
            let root = serde_json::json!({ "stats": stats, "DataVersion": crate::anvil::DATA_VERSION });
            if let Err(err) = std::fs::write(dir.join(format!("{player}.json")), root.to_string()) {
                tracing::warn!(%err, "could not save statistics");
            }
        }
    }
}

/// The plain statistics kept here, by name.
const CUSTOM_NAMES: [(&str, i32); 22] = [
    ("leave_game", custom::LEAVE_GAME),
    ("play_time", custom::PLAY_TIME),
    ("total_world_time", custom::TOTAL_WORLD_TIME),
    ("time_since_death", custom::TIME_SINCE_DEATH),
    ("walk_one_cm", custom::WALK_ONE_CM),
    ("crouch_one_cm", custom::CROUCH_ONE_CM),
    ("sprint_one_cm", custom::SPRINT_ONE_CM),
    ("walk_on_water_one_cm", custom::WALK_ON_WATER_ONE_CM),
    ("fall_one_cm", custom::FALL_ONE_CM),
    ("climb_one_cm", custom::CLIMB_ONE_CM),
    ("fly_one_cm", custom::FLY_ONE_CM),
    ("walk_under_water_one_cm", custom::WALK_UNDER_WATER_ONE_CM),
    ("aviate_one_cm", custom::AVIATE_ONE_CM),
    ("swim_one_cm", custom::SWIM_ONE_CM),
    ("jump", custom::JUMP),
    ("damage_dealt", custom::DAMAGE_DEALT),
    ("damage_taken", custom::DAMAGE_TAKEN),
    ("deaths", custom::DEATHS),
    ("mob_kills", custom::MOB_KILLS),
    ("player_kills", custom::PLAYER_KILLS),
    ("eat_cake_slice", custom::EAT_CAKE_SLICE),
    ("sleep_in_bed", custom::SLEEP_IN_BED),
];

fn custom_name(id: i32) -> Option<&'static str> {
    CUSTOM_NAMES.iter().find(|c| c.1 == id).map(|c| c.0)
}

fn custom_id(name: &str) -> Option<i32> {
    let name = name.trim_start_matches("minecraft:");
    CUSTOM_NAMES.iter().find(|c| c.0 == name).map(|c| c.1)
}

fn block_id_by_name(name: &str) -> Option<i32> {
    let first: u16 = include_str!("../data/block_states.txt").lines().find_map(|l| {
        let mut p = l.split(' ');
        let _ = p.next();
        (p.next()? == name).then(|| p.next()?.parse().ok()).flatten()
    })?;
    block_id(first)
}

fn block_name(id: i32) -> Option<String> {
    let mut lines: Vec<(u16, &str)> = include_str!("../data/block_states.txt").lines().filter_map(|l| {
        let mut p = l.split(' ');
        let _ = p.next();
        let name = p.next()?;
        Some((p.next()?.parse().ok()?, name))
    }).collect();
    lines.sort_unstable();
    lines.get(usize::try_from(id).ok()?).map(|(_, n)| (*n).to_owned())
}

/// The entity type registry's numbers for creatures, by name (from the creatures Titan has).
fn entity_id(name: &str) -> Option<i32> {
    crate::mobs::entity_type_of(name)
}

fn entity_name(id: i32) -> Option<String> {
    crate::mobs::entity_name_of(id).map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_are_numbered_by_their_states_and_statistics_are_kept() {
        assert_eq!(block_id_by_name("stone"), Some(1));
        assert_eq!(block_id_by_name("grass_block"), Some(8));
        assert_eq!(block_name(8).as_deref(), Some("grass_block"));
        let dir = std::env::temp_dir().join(format!("titan-stats-{}", std::process::id()));
        let stats = Statistics::default();
        stats.set_folder(&dir);
        let p = Uuid::from_u128(4);
        stats.add(p, kind::CUSTOM, custom::JUMP, 3);
        stats.add(p, kind::MINED, 1, 2);
        stats.add(p, kind::KILLED, 156, 1);
        stats.save();
        let again = Statistics::default();
        again.set_folder(&dir);
        let all = again.all(p);
        assert!(all.contains(&(8, custom::JUMP, 3)) && all.contains(&(0, 1, 2)) && all.contains(&(6, 156, 1)), "{all:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
