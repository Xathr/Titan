//! Sand, gravel and the other blocks that fall when nothing holds them up.
//!
//! A block that starts to fall is taken out of the world and shown to
//! players as a falling block, which their own games move. When it would
//! have reached the ground the server puts the block there.

use titan_protocol::packets::play::{RemoveEntities, SpawnObject};

use crate::players::frame;
use crate::state::Shared;
use crate::world::MIN_Y;

type Pos = (i32, i32, i32);

/// The falling block in the `minecraft:entity_type` registry.
const FALLING_BLOCK: i32 = 52;

/// A block on its way down: when it lands, its entity, where, what it is, and how far it fell.
pub type Falling = (i64, i32, Pos, u16, i32);

/// Whether a block of this name falls.
pub fn falls(name: &str) -> bool {
    matches!(name, "sand" | "red_sand" | "gravel" | "suspicious_sand" | "suspicious_gravel" | "anvil" | "chipped_anvil" | "damaged_anvil" | "dragon_egg" | "pointed_dripstone") || name.ends_with("_concrete_powder")
}

/// Whether a falling block passes through (and lands in place of) this block.
fn open(shared: &Shared, pos: Pos) -> bool {
    let blocks = shared.world.blocks();
    shared.world.block_at(pos.0, pos.1, pos.2).is_some_and(|s| blocks.is_air(s) || blocks.liquid_of(s).is_some() || crate::mobs::walk_through(blocks.name_of(s)))
}

/// How many ticks a block takes to fall `blocks` blocks, as the game moves it.
fn fall_ticks(blocks: i32) -> i64 {
    let (mut fallen, mut speed, mut ticks) = (0.0f64, 0.0f64, 0);
    while fallen < f64::from(blocks) && ticks < 400 {
        speed = (speed + 0.04) * 0.98;
        fallen += speed;
        ticks += 1;
    }
    ticks
}

/// Lets the block at `pos` fall if it is one that does and nothing is under it.
pub fn check(shared: &Shared, pos: Pos) {
    let Some(state) = shared.world.block_at(pos.0, pos.1, pos.2) else { return };
    let blocks = shared.world.blocks();
    let name = blocks.name_of(state);
    if !falls(name) || pos.1 <= MIN_Y || !open(shared, (pos.0, pos.1 - 1, pos.2)) {
        return;
    }
    // Pointed dripstone falls only as a stalactite (pointing down) with nothing left holding it up.
    if name == "pointed_dripstone" {
        let above = shared.world.block_at(pos.0, pos.1 + 1, pos.2);
        let held = above.is_some_and(|s| !blocks.is_air(s) && blocks.liquid_of(s).is_none() && !(blocks.name_of(s) == "pointed_dripstone" && blocks.property(s, "vertical_direction") == Some("up")));
        if blocks.property(state, "vertical_direction") != Some("down") || held {
            return;
        }
    }
    let mut land = pos.1 - 1;
    while land > MIN_Y && open(shared, (pos.0, land - 1, pos.2)) {
        land -= 1;
    }
    if shared.edit_block(pos, 0).is_err() {
        return;
    }
    let id = shared.next_entity_id();
    shared.players.broadcast(frame(&SpawnObject { entity_id: id, uuid: uuid::Uuid::from_u128(0xFA11_0000_0000_0000_0000_0000_0000_0000 | id as u128), kind: FALLING_BLOCK, x: f64::from(pos.0) + 0.5, y: f64::from(pos.1), z: f64::from(pos.2) + 0.5, data: i32::from(state), velocity: (0.0, 0.0, 0.0), yaw: 0.0, pitch: 0.0 }));
    let due = shared.world_ticks() + fall_ticks(pos.1 - land);
    shared.falling.lock().unwrap_or_else(|e| e.into_inner()).push((due, id, (pos.0, land, pos.2), state, pos.1 - land));
    // A stalactite above it, now hanging from nothing, follows it down.
    let over = (pos.0, pos.1 + 1, pos.2);
    if shared.world.block_at(over.0, over.1, over.2).is_some_and(|s| blocks.name_of(s) == "pointed_dripstone") {
        check(shared, over);
    }
}

/// Lands every block whose fall is over.
pub fn tick(shared: &Shared, now: i64) {
    let landed: Vec<Falling> = {
        let mut falling = shared.falling.lock().unwrap_or_else(|e| e.into_inner());
        if falling.is_empty() {
            return;
        }
        let (done, still): (Vec<Falling>, Vec<Falling>) = falling.drain(..).partition(|f| f.0 <= now);
        *falling = still;
        done
    };
    if landed.is_empty() {
        return;
    }
    shared.players.broadcast(frame(&RemoveEntities { entity_ids: landed.iter().map(|f| f.1).collect() }));
    for (_, _, mut pos, state, fell) in landed {
        let name = shared.world.blocks().name_of(state);
        // Anvils and stalactites hurt what they land on: per block fallen past the first, two
        // points an anvil (at most 40) and six a stalactite (at most 40).
        let (per, kind) = match name {
            "anvil" | "chipped_anvil" | "damaged_anvil" => (2.0, "falling_anvil"),
            "pointed_dripstone" => (6.0, "falling_stalactite"),
            _ => (0.0, ""),
        };
        let blocks_past = fell - 1;
        if per > 0.0 && blocks_past > 0 {
            let damage = (f64::from(blocks_past) * per).floor().min(40.0) as f32;
            let inside = |p: (f64, f64, f64), height: f64| (p.0 - f64::from(pos.0) - 0.5).abs() < 0.8 && (p.2 - f64::from(pos.2) - 0.5).abs() < 0.8 && p.1 < f64::from(pos.1 + 1) && p.1 + height > f64::from(pos.1);
            for (uuid, p) in shared.players.targets() {
                if inside(p, 1.8) {
                    shared.players.harm_player(uuid, damage, kind);
                }
            }
            for (id, p, height) in shared.mobs.bodies() {
                if inside(p, height) {
                    shared.mobs.shot(shared, id, (p.0, p.1 + height + 1.0, p.2), None, damage, (kind, "falling_block"));
                }
            }
        }
        // A stalactite shatters where it lands.
        if name == "pointed_dripstone" {
            if let Some(sound) = crate::sounds::id("block.pointed_dripstone.land") {
                let at = (f64::from(pos.0) + 0.5, f64::from(pos.1), f64::from(pos.2) + 0.5);
                shared.players.broadcast_near(frame(&titan_protocol::packets::play::Sound { sound, source: titan_protocol::packets::play::sound_source::BLOCKS, pos: at, volume: 2.0, pitch: 1.0 }), pos.0, pos.2);
            }
            shared.players.broadcast_near(frame(&titan_protocol::packets::play::LevelEvent { event: 2001, pos, data: i32::from(state) }), pos.0, pos.2);
            continue;
        }
        // An anvil lands with a clang, and now and then is chipped (or, chipped twice, breaks): a
        // chance of 5% and 5% more for each block past the first it fell.
        let state = if name.ends_with("anvil") && fell > 1 {
            let worse = match name {
                "anvil" => Some("chipped_anvil"),
                "chipped_anvil" => Some("damaged_anvil"),
                _ => None,
            };
            let roll = (pos.0.wrapping_mul(31) ^ pos.2.wrapping_mul(17) ^ now as i32).rem_euclid(100);
            let chipped = roll < 5 + 5 * blocks_past;
            if chipped {
                match worse {
                    Some(worse) => {
                        let blocks = shared.world.blocks();
                        blocks.state_of(worse).map_or(state, |w| blocks.changed(w, &[("facing", blocks.property(state, "facing").unwrap_or("north"))]))
                    }
                    None => {
                        shared.players.broadcast_near(frame(&titan_protocol::packets::play::LevelEvent { event: 1029, pos, data: 0 }), pos.0, pos.2);
                        continue;
                    }
                }
            } else {
                state
            }
        } else {
            state
        };
        if name.ends_with("anvil") {
            shared.players.broadcast_near(frame(&titan_protocol::packets::play::LevelEvent { event: 1031, pos, data: 0 }), pos.0, pos.2);
        }
        // Something that fell just before may have filled the spot: rest on top of it.
        for _ in 0..16 {
            if open(shared, pos) || !shared.world.block_at(pos.0, pos.1, pos.2).is_some_and(|s| falls(shared.world.blocks().name_of(s))) {
                break;
            }
            pos.1 += 1;
        }
        if open(shared, pos) {
            let _ = shared.edit_block(pos, state);
        } else if let Some(item) = crate::drops::item_of_block(shared.world.blocks().name_of(state)) {
            // Something got in the way: it breaks into an item.
            let at = (f64::from(pos.0) + 0.5, f64::from(pos.1) + 0.5, f64::from(pos.2) + 0.5);
            shared.drops.spawn(&shared.players, shared.next_entity_id(), at, crate::drops::stack_of(item, 1));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_anvil_hurts_what_it_lands_on_and_a_stalactite_falls_when_cut_loose() {
        let config = crate::config::Config { world_dir: std::path::PathBuf::new(), world_type: "flat".to_owned(), online_mode: false, spawn_monsters: false, spawn_animals: false, ..Default::default() };
        let shared = Shared::new(config, Default::default()).unwrap();
        let blocks = shared.world.blocks();
        let put = |p: Pos, name: &str| shared.edit_block(p, blocks.parse_state(name).unwrap()).unwrap();
        let slot = shared.players.reserve(uuid::Uuid::from_u128(1), "Under", 99).unwrap();
        let _ = slot.announce();
        slot.apply_move(&titan_protocol::packets::play::PlayerMove { position: Some((0.5, -60.0, 0.5)), rotation: None, on_ground: true });
        shared.players.set_game_mode("Under", 0);
        // An anvil dropping ten blocks: nine past the first, eighteen points.
        put((0, -50, 0), "anvil");
        check(&shared, (0, -50, 0));
        for t in 0..200 {
            tick(&shared, shared.world_ticks() + t);
        }
        assert_eq!(slot.take_harm(), Some((18.0, "falling_anvil")));
        // A stalactite hanging from stone stays; with the stone gone it falls and shatters.
        put((5, -50, 5), "stone");
        put((5, -51, 5), "pointed_dripstone[vertical_direction=down,thickness=tip]");
        check(&shared, (5, -51, 5));
        assert_eq!(shared.falling.lock().unwrap().len(), 0, "held up");
        shared.edit_block((5, -50, 5), 0).unwrap();
        check(&shared, (5, -51, 5));
        assert_eq!(shared.falling.lock().unwrap().len(), 1, "cut loose");
        for t in 0..400 {
            tick(&shared, shared.world_ticks() + 1000 + t);
        }
        assert!(blocks.is_air(shared.world.block_at(5, -60, 5).unwrap()), "it shattered rather than standing there");
        std::mem::forget(slot);
    }

    #[test]
    fn the_right_blocks_fall_and_a_long_drop_takes_longer() {
        assert!(falls("sand") && falls("gravel") && falls("red_concrete_powder") && falls("anvil"));
        assert!(!falls("sandstone") && !falls("stone") && !falls("red_concrete"));
        assert_eq!(fall_ticks(1), 7);
        assert!(fall_ticks(10) > fall_ticks(1) && fall_ticks(10) < 40);
    }
}
