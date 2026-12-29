//! Brushing suspicious sand and gravel.
//!
//! Brushing a suspicious block dusts it off in four strokes, half a second
//! each; then it gives up what was buried in it (from the archaeology table of
//! the structure it is in) and turns back to plain sand or gravel.

use crate::players::frame;
use crate::state::Shared;

type Pos = (i32, i32, i32);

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
