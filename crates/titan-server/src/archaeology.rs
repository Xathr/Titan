//! Trial chamber vaults, and brushing suspicious sand and gravel.
//!
//! A vault opens to a trial key (an ominous vault to an ominous one) and
//! throws out a reward from the game's tables; each vault rewards a player
//! once. Which players a vault has rewarded is kept in `vaults.txt`.
//!
//! Brushing a suspicious block dusts it off in four strokes, half a second
//! each; then it gives up what was buried in it (from the archaeology table of
//! the structure it is in) and turns back to plain sand or gravel.

use std::collections::{HashMap, HashSet};
use std::sync::Mutex;

use uuid::Uuid;

use crate::players::frame;
use crate::state::Shared;

type Pos = (i32, i32, i32);

#[derive(Default)]
pub struct Vaults {
    rewarded: Mutex<HashMap<Pos, HashSet<Uuid>>>,
    /// Vaults throwing out their reward, and when they settle again.
    busy: Mutex<Vec<(Pos, i64)>>,
    file: Mutex<Option<std::path::PathBuf>>,
    loaded: std::sync::atomic::AtomicBool,
}

impl Vaults {
    pub fn set_folder(&self, dir: &std::path::Path) {
        *self.file.lock().unwrap_or_else(|e| e.into_inner()) = Some(dir.join("vaults.txt"));
    }

    fn load(&self) {
        if self.loaded.swap(true, std::sync::atomic::Ordering::Relaxed) {
            return;
        }
        let Some(file) = self.file.lock().unwrap_or_else(|e| e.into_inner()).clone() else { return };
        let Ok(text) = std::fs::read_to_string(file) else { return };
        let mut rewarded = self.rewarded.lock().unwrap_or_else(|e| e.into_inner());
        for line in text.lines() {
            let p: Vec<&str> = line.split_whitespace().collect();
            let n = |i: usize| p.get(i).and_then(|v| v.parse::<i32>().ok());
            if let (Some(x), Some(y), Some(z)) = (n(0), n(1), n(2)) {
                let players = p.get(3).map(|list| list.split(',').filter_map(|u| u.parse().ok()).collect()).unwrap_or_default();
                rewarded.insert((x, y, z), players);
            }
        }
    }

    fn save(&self) {
        let Some(file) = self.file.lock().unwrap_or_else(|e| e.into_inner()).clone() else { return };
        let text: String = self
            .rewarded
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .map(|((x, y, z), players)| format!("{x} {y} {z} {}\n", players.iter().map(Uuid::to_string).collect::<Vec<_>>().join(",")))
            .collect();
        if let Err(err) = std::fs::write(file, text) {
            tracing::warn!(%err, "could not save the vaults");
        }
    }

    /// A player used `key` on the vault at `pos`. Returns whether the key was taken.
    pub fn open(&self, shared: &Shared, pos: Pos, player: Uuid, key: &str) -> bool {
        self.load();
        let blocks = shared.world.blocks();
        let Some(state) = shared.world.block_at(pos.0, pos.1, pos.2).filter(|s| blocks.name_of(*s) == "vault") else { return false };
        let ominous = blocks.property(state, "ominous") == Some("true");
        let fits = if ominous { key == "ominous_trial_key" } else { key == "trial_key" };
        let busy = blocks.property(state, "vault_state").is_some_and(|v| matches!(v, "unlocking" | "ejecting"));
        if !fits || busy || self.rewarded.lock().unwrap_or_else(|e| e.into_inner()).get(&pos).is_some_and(|p| p.contains(&player)) {
            sound(shared, "block.vault.insert_item_fail", pos);
            return false;
        }
        self.rewarded.lock().unwrap_or_else(|e| e.into_inner()).entry(pos).or_default().insert(player);
        self.save();
        let _ = shared.edit_block(pos, blocks.changed(state, &[("vault_state", "ejecting")]));
        sound(shared, "block.vault.open_shutter", pos);
        let table = if ominous { "chests/trial_chambers/reward_ominous" } else { "chests/trial_chambers/reward" };
        let at = (f64::from(pos.0) + 0.5, f64::from(pos.1) + 1.1, f64::from(pos.2) + 0.5);
        for stack in crate::script::loot::gift(shared, table, at) {
            shared.drops.spawn_moving(&shared.players, shared.next_entity_id(), at, ((shared.drops.roll() - 0.5) * 0.1, 0.25, (shared.drops.roll() - 0.5) * 0.1), stack, 10);
        }
        sound(shared, "block.vault.eject_item", pos);
        self.busy.lock().unwrap_or_else(|e| e.into_inner()).push((pos, shared.world_ticks() + 40));
        true
    }

    /// Vaults that have thrown out their reward settle back.
    pub fn tick(&self, shared: &Shared) {
        let mut busy = self.busy.lock().unwrap_or_else(|e| e.into_inner());
        if busy.is_empty() {
            return;
        }
        let now = shared.world_ticks();
        let done: Vec<Pos> = busy.iter().filter(|(_, t)| *t <= now).map(|(p, _)| *p).collect();
        busy.retain(|(_, t)| *t > now);
        drop(busy);
        let blocks = shared.world.blocks();
        for pos in done {
            if let Some(state) = shared.world.block_at(pos.0, pos.1, pos.2).filter(|s| blocks.name_of(*s) == "vault") {
                let _ = shared.edit_block(pos, blocks.changed(state, &[("vault_state", "inactive")]));
                sound(shared, "block.vault.close_shutter", pos);
            }
        }
    }
}

/// How far along brushing a block is after `elapsed` of brushing: its dust
/// (0 to 3), or `None` once it is done.
pub fn brush_stage(elapsed: std::time::Duration) -> Option<u8> {
    let strokes = (elapsed.as_millis() / 500) as u8;
    (strokes < 4).then_some(strokes.min(3))
}

/// A suspicious block brushed: shows its dust, or (when done) gives up what
/// was in it and turns back to sand or gravel. Returns whether it is done.
pub fn brush(shared: &Shared, who: uuid::Uuid, pos: Pos, stage: Option<u8>) -> bool {
    let blocks = shared.world.blocks();
    let Some(state) = shared.world.block_at(pos.0, pos.1, pos.2) else { return true };
    let name = blocks.name_of(state);
    let plain = match name {
        "suspicious_sand" => "sand",
        "suspicious_gravel" => "gravel",
        _ => return true,
    };
    match stage {
        Some(dust) => {
            let _ = shared.edit_block(pos, blocks.changed(state, &[("dusted", &dust.to_string())]));
            sound(shared, if plain == "sand" { "item.brush.brushing.sand" } else { "item.brush.brushing.gravel" }, pos);
            false
        }
        None => {
            // What was buried, by the place it was buried in.
            // (A pack's structure says so itself.)
            let own = if crate::extras::get().templates().is_empty() { None } else { shared.world.loot_table_at(pos) };
            let place = shared.world.structure_at(pos);
            let table = match place.as_deref() {
                _ if own.is_some() => own.as_deref().unwrap_or_default(),
                Some("desert_pyramid") => "archaeology/desert_pyramid",
                Some("ocean_ruin_cold") => "archaeology/ocean_ruin_cold",
                Some("ocean_ruin_warm") => "archaeology/ocean_ruin_warm",
                Some("trail_ruins") => {
                    if shared.drops.roll() < 0.25 {
                        "archaeology/trail_ruins_rare"
                    } else {
                        "archaeology/trail_ruins_common"
                    }
                }
                _ if plain == "sand" => "archaeology/desert_well",
                _ => "archaeology/trail_ruins_common",
            };
            let at = (f64::from(pos.0) + 0.5, f64::from(pos.1) + 1.0, f64::from(pos.2) + 0.5);
            crate::advancements::award(shared, who, "player_generates_container_loot", &crate::advancements::Event { table: Some(table.trim_start_matches("minecraft:")), ..Default::default() });
            for stack in crate::script::loot::gift(shared, table, at) {
                shared.drops.spawn(&shared.players, shared.next_entity_id(), at, stack);
            }
            if let Some(plain) = blocks.state_of(plain) {
                let _ = shared.edit_block(pos, plain);
            }
            sound(shared, if plain == "sand" { "item.brush.brushing.sand.complete" } else { "item.brush.brushing.gravel.complete" }, pos);
            true
        }
    }
}

fn sound(shared: &Shared, name: &str, at: Pos) {
    if let Some(sound) = crate::sounds::id(name) {
        let pos = (f64::from(at.0) + 0.5, f64::from(at.1) + 0.5, f64::from(at.2) + 0.5);
        shared.players.broadcast_near(frame(&titan_protocol::packets::play::Sound { sound, source: titan_protocol::packets::play::sound_source::BLOCKS, pos, volume: 1.0, pitch: 1.0 }), at.0, at.2);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flat() -> Shared {
        let config = crate::config::Config { world_dir: std::path::PathBuf::new(), world_type: "flat".to_owned(), online_mode: false, ..Default::default() };
        Shared::new(config, Default::default()).unwrap()
    }

    #[test]
    fn a_vault_opens_once_for_each_player_and_only_to_its_key() {
        let shared = flat();
        let pos = (0, -60, 0);
        shared.edit_block(pos, shared.world.blocks().parse_state("vault[facing=north,ominous=false,vault_state=active]").unwrap()).unwrap();
        let (a, b) = (Uuid::from_u128(1), Uuid::from_u128(2));
        assert!(!shared.vaults.open(&shared, pos, a, "ominous_trial_key"), "the wrong key");
        assert!(shared.vaults.open(&shared, pos, a, "trial_key"));
        assert!(!shared.drops.positions().is_empty(), "a reward came out");
        assert!(!shared.vaults.open(&shared, pos, b, "trial_key"), "busy throwing it out");
        for _ in 0..50 {
            shared.advance_world();
        }
        shared.vaults.tick(&shared);
        assert!(!shared.vaults.open(&shared, pos, a, "trial_key"), "once for each player");
        assert!(shared.vaults.open(&shared, pos, b, "trial_key"));
    }

    #[test]
    fn brushing_takes_four_strokes_and_leaves_plain_sand() {
        let shared = flat();
        let pos = (2, -60, 2);
        shared.edit_block(pos, shared.world.blocks().state_of("suspicious_sand").unwrap()).unwrap();
        assert_eq!(brush_stage(std::time::Duration::from_millis(1200)), Some(2));
        assert!(!brush(&shared, uuid::Uuid::nil(), pos, Some(2)));
        assert!(shared.world.blocks().describe(shared.world.block_at(2, -60, 2).unwrap()).contains("dusted=2"));
        assert_eq!(brush_stage(std::time::Duration::from_millis(2100)), None);
        assert!(brush(&shared, uuid::Uuid::nil(), pos, None));
        assert_eq!(shared.world.blocks().name_of(shared.world.block_at(2, -60, 2).unwrap()), "sand");
        assert!(!shared.drops.positions().is_empty(), "something was buried in it");
    }
}
