//! Fire: lit with flint and steel, it burns for a few seconds, may catch
//! what is next to it, and goes out.

use crate::state::Shared;

type Pos = (i32, i32, i32);

/// A fire that is burning: when it is next looked at, and where it is.
pub type Burning = (i64, Pos);

const SIDES: [(Pos, &str); 6] = [((0, -1, 0), "down"), ((0, 1, 0), "up"), ((0, 0, -1), "north"), ((0, 0, 1), "south"), ((-1, 0, 0), "west"), ((1, 0, 0), "east")];

/// Whether fire can take hold of a block of this name.
pub fn flammable(name: &str) -> bool {
    name.ends_with("_planks") || name.ends_with("_log") || name.ends_with("_wood") || name.ends_with("_leaves") || name.ends_with("_wool") || name.ends_with("_carpet") || name.ends_with("_fence") || name.ends_with("_stairs") && !name.contains("stone") && !name.contains("brick") || matches!(name, "bookshelf" | "hay_block" | "tnt" | "short_grass" | "fern" | "tall_grass" | "large_fern" | "dead_bush" | "vine" | "dried_kelp_block" | "bamboo" | "scaffolding" | "lectern" | "composter" | "target" | "bee_nest" | "beehive")
}

/// Blocks fire never goes out on.
fn burns_forever(name: &str) -> bool {
    matches!(name, "netherrack" | "magma_block" | "soul_sand" | "soul_soil")
}

fn name_at(shared: &Shared, p: Pos) -> &'static str {
    shared.world.block_at(p.0, p.1, p.2).map_or("", |s| shared.world.blocks().name_of(s))
}

/// Puts fire at `pos` if it is empty and there is something for it to sit on or cling to.
pub fn light(shared: &Shared, pos: Pos) -> bool {
    let blocks = shared.world.blocks();
    if !shared.world.block_at(pos.0, pos.1, pos.2).is_some_and(|s| blocks.is_air(s)) {
        return false;
    }
    // Fire in a frame of obsidian opens a portal.
    if crate::portal::light(shared, pos) {
        return true;
    }
    let Some(fire) = blocks.state_of("fire") else { return false };
    let below = name_at(shared, (pos.0, pos.1 - 1, pos.2));
    let state = if !below.is_empty() && below != "air" && below != "fire" && shared.world.block_at(pos.0, pos.1 - 1, pos.2).is_some_and(|s| blocks.fluid_of(s).is_none()) {
        fire
    } else {
        // Not on anything: it clings to whatever beside or above it will burn.
        let sides: Vec<(&str, &str)> = SIDES.iter().filter(|(_, side)| *side != "down").filter(|(d, _)| flammable(name_at(shared, (pos.0 + d.0, pos.1 + d.1, pos.2 + d.2)))).map(|(_, side)| (*side, "true")).collect();
        if sides.is_empty() {
            return false;
        }
        blocks.changed(fire, &sides)
    };
    if shared.edit_block(pos, state).is_err() {
        return false;
    }
    let wait = 30 + (shared.drops.roll() * 90.0) as i64;
    shared.burning.lock().unwrap_or_else(|e| e.into_inner()).push((shared.world_ticks() + wait, pos));
    true
}

/// Flint and steel or a fire charge used on the `face` of the block at `clicked`.
pub fn ignite(shared: &Shared, held: &str, clicked: Pos, face: u8) -> bool {
    if !matches!(held, "flint_and_steel" | "fire_charge") {
        return false;
    }
    let Some(d) = titan_protocol::packets::play::face_offset(face) else { return false };
    if light(shared, (clicked.0 + d.0, clicked.1 + d.1, clicked.2 + d.2)) {
        if let Some(sound) = crate::sounds::id("item.flintandsteel.use") {
            let at = (f64::from(clicked.0) + 0.5, f64::from(clicked.1) + 0.5, f64::from(clicked.2) + 0.5);
            shared.players.broadcast_near(crate::players::frame(&titan_protocol::packets::play::Sound { sound, source: titan_protocol::packets::play::sound_source::BLOCKS, pos: at, volume: 1.0, pitch: 1.0 }), clicked.0, clicked.2);
        }
    }
    true
}

/// Looks at every fire whose time has come: it may catch a neighbour, then goes out.
pub fn tick(shared: &Shared, now: i64) {
    let due: Vec<Pos> = {
        let mut burning = shared.burning.lock().unwrap_or_else(|e| e.into_inner());
        if burning.is_empty() {
            return;
        }
        let (done, still): (Vec<Burning>, Vec<Burning>) = burning.drain(..).partition(|b| b.0 <= now);
        *burning = still;
        done.into_iter().map(|b| b.1).collect()
    };
    for pos in due {
        if !shared.world.is_resident(pos.0 >> 4, pos.2 >> 4) || name_at(shared, pos) != "fire" {
            continue;
        }
        for (d, _) in SIDES {
            let next = (pos.0 + d.0, pos.1 + d.1, pos.2 + d.2);
            let name = name_at(shared, next);
            if !flammable(name) || shared.drops.roll() > 0.2 {
                continue;
            }
            // What burns is gone, and the fire moves into its place.
            if shared.edit_block(next, 0).is_ok() {
                if name == "tnt" {
                    crate::explosion::prime(shared, next, 80);
                } else {
                    light(shared, next);
                }
            }
        }
        if burns_forever(name_at(shared, (pos.0, pos.1 - 1, pos.2))) {
            shared.burning.lock().unwrap_or_else(|e| e.into_inner()).push((now + 200, pos));
        } else {
            let _ = shared.edit_block(pos, 0);
        }
    }
}

/// How much standing at `feet` burns a player each half second: fire a little, lava a lot.
pub fn heat(shared: &Shared, feet: Pos) -> f32 {
    let blocks = shared.world.blocks();
    let mut worst: f32 = 0.0;
    for p in [feet, (feet.0, feet.1 + 1, feet.2)] {
        let Some(state) = shared.world.block_at(p.0, p.1, p.2) else { continue };
        if blocks.fluid_of(state).is_some_and(|f| f.0 == crate::fluid::Fluid::Lava) {
            worst = worst.max(4.0);
        } else if matches!(blocks.name_of(state), "fire" | "soul_fire") {
            worst = worst.max(1.0);
        }
    }
    worst
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wood_and_wool_burn_and_stone_does_not() {
        assert!(flammable("oak_planks") && flammable("birch_log") && flammable("white_wool") && flammable("oak_leaves") && flammable("oak_stairs") && flammable("tnt"));
        assert!(!flammable("stone") && !flammable("stone_stairs") && !flammable("brick_stairs") && !flammable("dirt") && !flammable("glass"));
    }
}
