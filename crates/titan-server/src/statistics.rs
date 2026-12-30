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
    pub const CRAFTED: u8 = 1;
    pub const USED: u8 = 2;
    pub const BROKEN: u8 = 3;
    pub const PICKED_UP: u8 = 4;
    pub const DROPPED: u8 = 5;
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
    pub const TIME_SINCE_REST: i32 = 4;
    pub const SNEAK_TIME: i32 = 5;
    pub const WALK_ONE_CM: i32 = 6;
    pub const CROUCH_ONE_CM: i32 = 7;
    pub const SPRINT_ONE_CM: i32 = 8;
    pub const WALK_ON_WATER_ONE_CM: i32 = 9;
    pub const FALL_ONE_CM: i32 = 10;
    pub const CLIMB_ONE_CM: i32 = 11;
    pub const FLY_ONE_CM: i32 = 12;
    pub const WALK_UNDER_WATER_ONE_CM: i32 = 13;
    pub const MINECART_ONE_CM: i32 = 14;
    pub const AVIATE_ONE_CM: i32 = 19;
    pub const SWIM_ONE_CM: i32 = 20;
    pub const JUMP: i32 = 23;
    pub const DAMAGE_DEALT: i32 = 25;
    /// What a player's blows lost to the absorption hearts of whoever they struck, and to a creature's Resistance.
    pub const DAMAGE_DEALT_ABSORBED: i32 = 26;
    pub const DAMAGE_DEALT_RESISTED: i32 = 27;
    /// What absorption hearts soaked up, and what the Resistance effect left off a hurt.
    pub const DAMAGE_ABSORBED: i32 = 30;
    pub const DAMAGE_RESISTED: i32 = 31;
    pub const DAMAGE_TAKEN: i32 = 28;
    pub const DEATHS: i32 = 32;
    pub const MOB_KILLS: i32 = 33;
    pub const PLAYER_KILLS: i32 = 35;
    pub const TRADED_WITH_VILLAGER: i32 = 38;
    pub const EAT_CAKE_SLICE: i32 = 39;
    pub const SLEEP_IN_BED: i32 = 60;
    pub const SLEEP_IN_STRAW_BED: i32 = 61;
}

/// Each player's statistics: (kind, what) to how many.
type Sheet = BTreeMap<(u8, i32), i32>;

/// Whose, which, by how much, and whether it was set to that.
type Change = (Uuid, (u8, i32), i32, bool);

#[derive(Default)]
pub struct Statistics {
    folder: Mutex<Option<std::path::PathBuf>>,
    sheets: Mutex<HashMap<Uuid, Sheet>>,
    /// What changed since the scoreboard last heard, while an objective follows a statistic:
    /// who, which, by how much, and whether it was set to that.
    changes: Mutex<Vec<Change>>,
    followed: std::sync::atomic::AtomicBool,
}

/// The game's names for the statistics kept here, for the file.
fn names() -> &'static [(&'static str, u8)] {
    &[("minecraft:mined", kind::MINED), ("minecraft:crafted", kind::CRAFTED), ("minecraft:used", kind::USED), ("minecraft:broken", kind::BROKEN), ("minecraft:picked_up", kind::PICKED_UP), ("minecraft:dropped", kind::DROPPED), ("minecraft:killed", kind::KILLED), ("minecraft:killed_by", kind::KILLED_BY), ("minecraft:custom", kind::CUSTOM)]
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
        *self.folder.lock().unwrap_or_else(|e| e.into_inner()) = Some(world.join("players/stats"));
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
        let was = *v;
        *v = v.saturating_add(amount);
        if crate::happen::wanted(crate::happen::Of::Statistic) {
            crate::happen::later(crate::happen::Of::Statistic, || about![player, criterion(kind, what).unwrap_or_default(), was, *v]);
        }
        drop(sheets);
        self.note(player, (kind, what), amount, false);
    }

    /// Adds one to a plain statistic, by its name.
    pub fn one(&self, player: Uuid, name: &str) {
        if let Some(what) = custom_id(name) {
            self.add(player, kind::CUSTOM, what, 1);
        }
    }

    /// Adds to a statistic about an item.
    pub fn item(&self, player: Uuid, kind: u8, item: Option<i32>, amount: i32) {
        if let Some(item) = item.filter(|i| *i > 0) {
            self.add(player, kind, item, amount);
        }
    }

    fn note(&self, player: Uuid, which: (u8, i32), amount: i32, set: bool) {
        if self.followed.load(std::sync::atomic::Ordering::Relaxed) {
            self.changes.lock().unwrap_or_else(|e| e.into_inner()).push((player, which, amount, set));
        }
    }

    /// Once a tick: the objectives that follow statistics hear what changed.
    pub fn tell(&self, board: &crate::scoreboard::Scoreboard, players: &crate::players::Players) {
        self.followed.store(board.follows(), std::sync::atomic::Ordering::Relaxed);
        let changes = std::mem::take(&mut *self.changes.lock().unwrap_or_else(|e| e.into_inner()));
        for (who, (kind, what), amount, set) in changes {
            if let (Some(name), Some(criterion)) = (players.name_of_uuid(who), criterion(kind, what)) {
                board.count(players, &name, &criterion, amount, set);
            }
        }
    }

    /// Sets one of a player's statistics (the time since they died).
    pub fn set(&self, player: Uuid, kind: u8, what: i32, value: i32) {
        let mut sheets = self.sheets();
        let sheet = sheets.entry(player).or_insert_with(|| self.read(player));
        sheet.insert((kind, what), value);
        drop(sheets);
        self.note(player, (kind, what), value, true);
    }

    /// Everything a player has, as the award packet lists it.
    pub fn all(&self, player: Uuid) -> Vec<(i32, i32, i32)> {
        let mut sheets = self.sheets();
        let sheet = sheets.entry(player).or_insert_with(|| self.read(player));
        sheet.iter().map(|(&(kind, what), &v)| (i32::from(kind), what, v)).collect()
    }

    /// One of a player's statistics by the name objectives call it, `minecraft.custom:minecraft.jump`.
    pub fn named(&self, player: Uuid, criterion: &str) -> Option<i32> {
        let (kind, what) = stat_named(criterion)?;
        let mut sheets = self.sheets();
        let sheet = sheets.entry(player).or_insert_with(|| self.read(player));
        Some(sheet.get(&(kind, what)).copied().unwrap_or(0))
    }

    fn read(&self, player: Uuid) -> Sheet {
        let mut sheet = Sheet::new();
        let Some(dir) = self.folder.lock().unwrap_or_else(|e| e.into_inner()).clone() else { return sheet };
        let Ok(text) = std::fs::read_to_string(dir.join(format!("{player}.json"))) else { return sheet };
        let Ok(root) = serde_json::from_str::<serde_json::Value>(&text) else { return sheet };
        for &(name, kind) in names() {
            for (what, value) in root["stats"][name].as_object().into_iter().flatten() {
                let id = what_named(kind, what);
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
                    if let Some(key) = what_name(kind, what) {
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

/// The plain statistics, by their numbers (`Stats`).
const CUSTOM_NAMES: [&str; 78] = [
    "leave_game", "play_time", "total_world_time", "time_since_death",
    "time_since_rest", "sneak_time", "walk_one_cm", "crouch_one_cm",
    "sprint_one_cm", "walk_on_water_one_cm", "fall_one_cm", "climb_one_cm",
    "fly_one_cm", "walk_under_water_one_cm", "minecart_one_cm", "boat_one_cm",
    "pig_one_cm", "happy_ghast_one_cm", "horse_one_cm", "aviate_one_cm",
    "swim_one_cm", "strider_one_cm", "nautilus_one_cm", "jump",
    "drop", "damage_dealt", "damage_dealt_absorbed", "damage_dealt_resisted",
    "damage_taken", "damage_blocked_by_shield", "damage_absorbed", "damage_resisted",
    "deaths", "mob_kills", "animals_bred", "player_kills",
    "fish_caught", "talked_to_villager", "traded_with_villager", "eat_cake_slice",
    "fill_cauldron", "use_cauldron", "clean_armor", "clean_banner",
    "clean_shulker_box", "interact_with_brewingstand", "interact_with_beacon", "inspect_dropper",
    "inspect_hopper", "inspect_dispenser", "play_noteblock", "tune_noteblock",
    "pot_flower", "trigger_trapped_chest", "open_enderchest", "enchant_item",
    "play_record", "interact_with_furnace", "interact_with_crafting_table", "open_chest",
    "sleep_in_bed", "sleep_in_straw_bed", "open_shulker_box", "open_barrel",
    "interact_with_blast_furnace", "interact_with_smoker", "interact_with_lectern", "interact_with_campfire",
    "interact_with_cartography_table", "interact_with_loom", "interact_with_stonecutter", "bell_ring",
    "raid_trigger", "raid_win", "interact_with_anvil", "interact_with_grindstone",
    "target_hit", "interact_with_smithing_table",
];

fn custom_name(id: i32) -> Option<&'static str> {
    CUSTOM_NAMES.get(usize::try_from(id).ok()?).copied()
}

pub fn custom_id(name: &str) -> Option<i32> {
    let name = name.trim_start_matches("minecraft:");
    CUSTOM_NAMES.iter().position(|c| *c == name).map(|i| i as i32)
}

/// What a statistic of a kind is about, by its number, and the other way round.
fn what_name(kind: u8, what: i32) -> Option<String> {
    match kind {
        kind::CUSTOM => custom_name(what).map(str::to_owned),
        kind::MINED => block_name(what),
        kind::KILLED | kind::KILLED_BY => entity_name(what).map(|n| n.to_string()),
        _ => crate::drops::item_name(what).map(str::to_owned),
    }
}

fn what_named(kind: u8, name: &str) -> Option<i32> {
    let name = name.strip_prefix("minecraft:").unwrap_or(name);
    match kind {
        kind::CUSTOM => custom_id(name),
        kind::MINED => block_id_by_name(name),
        kind::KILLED | kind::KILLED_BY => entity_id(name),
        _ => crate::drops::item_named(name),
    }
}

/// The statistic an objective's criterion names (`minecraft.mined:minecraft.stone`, or without the
/// `minecraft.`s).
pub fn stat_named(criterion: &str) -> Option<(u8, i32)> {
    let (kind, what) = criterion.split_once(':')?;
    let kind = kind.strip_prefix("minecraft.").unwrap_or(kind);
    let kind = names().iter().find(|n| n.0.strip_prefix("minecraft:") == Some(kind))?.1;
    Some((kind, what_named(kind, what.strip_prefix("minecraft.").unwrap_or(what))?))
}

/// How an objective calls a statistic.
pub fn criterion(kind: u8, what: i32) -> Option<String> {
    let name = names().iter().find(|n| n.1 == kind)?.0.replace(':', ".");
    Some(format!("{name}:minecraft.{}", what_name(kind, what)?))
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
pub fn entity_id(name: &str) -> Option<i32> {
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
        assert_eq!(custom_name(custom::DAMAGE_ABSORBED), Some("damage_absorbed"));
        assert_eq!(custom_name(custom::DAMAGE_RESISTED), Some("damage_resisted"));
        assert_eq!(custom_name(custom::DAMAGE_TAKEN), Some("damage_taken"));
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
