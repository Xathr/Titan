//! Where a player without a bed appears: a random dry spot near the world's
//! spawn, no further off than the `respawn_radius` rule (the game's
//! `PlayerSpawnFinder`).

use crate::state::Shared;

type Pos = (i32, i32, i32);

/// The most spots tried.
const TRIES: i64 = 1024;

/// Looks for a spot in the overworld, `shared`. This may have to make chunks, so it
/// is not for the server's own thread.
pub fn find(shared: &Shared) -> (f64, f64, f64) {
    let spawn = shared.world.spawn();
    let middle = (spawn.0.floor() as i32, spawn.1.floor() as i32, spawn.2.floor() as i32);
    match shared.config.default_gamemode.as_str() {
        "spectator" => return standing(middle),
        "adventure" => return standing(settle(shared, middle)),
        _ => {}
    }
    let mut radius = i64::from(shared.rules.number(crate::gamerules::rule::RESPAWN_RADIUS).max(0));
    let edge = shared.border.inside_by((f64::from(middle.0), f64::from(middle.2)), shared.world_ticks()).floor() as i64;
    radius = radius.min(edge);
    if edge <= 1 {
        radius = 1;
    }
    let side = radius * 2 + 1;
    let count = side.saturating_mul(side).min(TRIES);
    // Every spot once, in an order that jumps about.
    let step = if count <= 16 { count - 1 } else { 17 };
    let offset = i64::from(crate::enchant::chance(count as u32));
    (0..count)
        .map(|i| (offset + step * i) % count)
        .map(|n| (middle.0 + (n % side - radius) as i32, middle.2 + (n / side - radius) as i32))
        .find_map(|(x, z)| surface(shared, x, z).filter(|&at| fits(shared, at)))
        .map_or_else(|| standing(settle(shared, middle)), standing)
}

fn standing(at: Pos) -> (f64, f64, f64) {
    (f64::from(at.0) + 0.5, f64::from(at.1), f64::from(at.2) + 0.5)
}

/// The top of the ground in a column, unless there is water on it.
fn surface(shared: &Shared, x: i32, z: i32) -> Option<Pos> {
    // (Asked for so that the chunk is there.)
    shared.world.block_at(x, 0, z)?;
    let blocks = shared.world.blocks();
    let (top, state) = shared.world.top_block(x, z)?;
    let wet = |s: u16| blocks.fluid_of(s).is_some() || crate::fluid::holds_water(blocks, s);
    if wet(state) && crate::physics::bounds_of(state).is_none() {
        return None;
    }
    for y in (crate::world::MIN_Y..=top).rev() {
        let state = shared.world.block_at(x, y, z)?;
        if wet(state) {
            return None;
        }
        if crate::physics::face_full(state, (0, 1, 0)) {
            return Some((x, y + 1, z));
        }
    }
    None
}

/// Whether a player has room to stand there, out of any fluid.
fn fits(shared: &Shared, at: Pos) -> bool {
    let world = crate::physics::World { shared, on_lava: false };
    let area = crate::physics::Aabb::of(standing(at), 0.6, 1.8);
    !world.collides(&area) && world.fluid_depths(&area) == (0.0, 0.0)
}

/// Up out of whatever is there, then down to the ground.
fn settle(shared: &Shared, at: Pos) -> Pos {
    let _ = shared.world.block_at(at.0, 0, at.2);
    let (low, high) = (crate::world::MIN_Y, crate::world::MIN_Y + crate::world::HEIGHT - 1);
    let mut y = at.1;
    while y < high && !fits(shared, (at.0, y, at.2)) {
        y += 1;
    }
    y -= 1;
    while y > low && fits(shared, (at.0, y, at.2)) {
        y -= 1;
    }
    (at.0, y + 1, at.2)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn players_appear_round_the_spawn_on_dry_ground() {
        let shared = crate::script::tests::flat(None);
        let blocks = shared.world.blocks();
        let spawn = shared.world.spawn();
        // With no radius it is the spawn itself, on top of whatever is there.
        assert_eq!(find(&shared), spawn);
        let _ = shared.edit_block((spawn.0.floor() as i32, spawn.1 as i32, spawn.2.floor() as i32), blocks.state_of("stone").unwrap());
        assert_eq!(find(&shared), (spawn.0, spawn.1 + 1.0, spawn.2));
        // Water all round but for one block: that one is found.
        shared.rules.set("respawn_radius", "2").unwrap();
        let water = blocks.state_of("water").unwrap();
        for x in -2..=2 {
            for z in -2..=2 {
                let at = (spawn.0.floor() as i32 + x, spawn.1 as i32, spawn.2.floor() as i32 + z);
                let _ = shared.edit_block(at, if (x, z) == (-2, 1) { 0 } else { water });
            }
        }
        for _ in 0..20 {
            assert_eq!(find(&shared), (spawn.0 - 2.0, spawn.1, spawn.2 + 1.0));
        }
    }
}
