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

/// A block on its way down: when it lands, its entity, where, and what it is.
pub type Falling = (i64, i32, Pos, u16);

/// Whether a block of this name falls.
pub fn falls(name: &str) -> bool {
    matches!(name, "sand" | "red_sand" | "gravel" | "suspicious_sand" | "suspicious_gravel" | "anvil" | "chipped_anvil" | "damaged_anvil" | "dragon_egg") || name.ends_with("_concrete_powder")
}

/// Whether a falling block passes through (and lands in place of) this block.
fn open(shared: &Shared, pos: Pos) -> bool {
    let blocks = shared.world.blocks();
    shared.world.block_at(pos.0, pos.1, pos.2).is_some_and(|s| blocks.is_air(s) || blocks.fluid_of(s).is_some() || crate::mobs::walk_through(blocks.name_of(s)))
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
    if !falls(shared.world.blocks().name_of(state)) || pos.1 <= MIN_Y || !open(shared, (pos.0, pos.1 - 1, pos.2)) {
        return;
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
    shared.falling.lock().unwrap_or_else(|e| e.into_inner()).push((due, id, (pos.0, land, pos.2), state));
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
    for (_, _, mut pos, state) in landed {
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
    fn the_right_blocks_fall_and_a_long_drop_takes_longer() {
        assert!(falls("sand") && falls("gravel") && falls("red_concrete_powder") && falls("anvil"));
        assert!(!falls("sandstone") && !falls("stone") && !falls("red_concrete"));
        assert_eq!(fall_ticks(1), 7);
        assert!(fall_ticks(10) > fall_ticks(1) && fall_ticks(10) < 40);
    }
}
