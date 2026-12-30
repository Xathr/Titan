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
    match shared.players.default_game_mode() {
        3 => return standing(middle),
        2 => return standing(settle(shared, middle)),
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

/// Where a player who comes back to a bed or a respawn anchor stands, if it is still there and
/// there is room; `died` takes a charge from the anchor. `forced` is a spot set by a command: it
/// needs neither, only room (`ServerPlayer.findRespawnAndUseSpawnBlock`). `yaw` is how they
/// looked as they lay down.
pub fn beside(shared: &Shared, at: (f64, f64, f64), yaw: f32, forced: bool, died: bool) -> Option<(f64, f64, f64)> {
    let pos = (at.0.floor() as i32, at.1.floor() as i32, at.2.floor() as i32);
    let blocks = shared.world.blocks();
    let state = shared.world.block_at(pos.0, pos.1, pos.2)?;
    let name = blocks.name_of(state);
    if name.ends_with("_bed") && crate::environment::bed_rule(shared, name == "straw_bed", pos).set_spawn {
        return stand_up(shared, pos, yaw);
    }
    let charges: i32 = blocks.property(state, "charges").filter(|_| name == "respawn_anchor").and_then(|c| c.parse().ok()).unwrap_or(0);
    if name != "respawn_anchor" || charges == 0 && !forced || !crate::environment::flag_at(shared, "gameplay/respawn_anchor_works", pos) {
        let open = |y: i32| shared.world.block_at(pos.0, y, pos.2).is_some_and(|s| crate::physics::bounds_of(s).is_none() && blocks.liquid_of(s).is_none());
        return (forced && open(pos.1) && open(pos.1 + 1)).then(|| (f64::from(pos.0) + 0.5, f64::from(pos.1) + 0.1, f64::from(pos.2) + 0.5));
    }
    // `RespawnAnchorBlock.findStandUpPosition`: round it, then a block down, a block up, and on top.
    const ROUND: [(i32, i32); 8] = [(0, -1), (-1, 0), (0, 1), (1, 0), (-1, -1), (1, -1), (-1, 1), (1, 1)];
    let spot = [0, -1, 1].into_iter().flat_map(|dy| ROUND.map(|(dx, dz)| (pos.0 + dx, pos.1 + dy, pos.2 + dz))).chain([(pos.0, pos.1 + 1, pos.2)]).find(|&(x, y, z)| {
        let open = |y: i32| shared.world.block_at(x, y, z).is_some_and(|s| crate::physics::bounds_of(s).is_none() && blocks.liquid_of(s).is_none() && !blocks.name_of(s).ends_with("fire"));
        shared.world.block_at(x, y - 1, z).is_some_and(|s| crate::physics::face_full(s, (0, 1, 0)) && blocks.name_of(s) != "magma_block") && open(y) && open(y + 1)
    })?;
    if died && !forced {
        let _ = shared.edit_block(pos, blocks.changed(state, &[("charges", &(charges - 1).to_string())]));
        if let Some(sound) = crate::sounds::id("block.respawn_anchor.deplete") {
            shared.players.broadcast_near(crate::players::frame(&titan_protocol::packets::play::Sound { sound, source: titan_protocol::packets::play::sound_source::BLOCKS, pos: standing(pos), volume: 1.0, pitch: 1.0 }), pos.0, pos.2);
        }
    }
    Some(standing(spot))
}

/// Where somebody who was in the bed at `head` (its head half), looking `yaw`, stands up: beside
/// it on the side they do not face, then all round it, then on it; first where nothing would
/// hurt them (`AbstractBedBlock.findStandUpPosition`).
pub fn stand_up(shared: &Shared, head: Pos, yaw: f32) -> Option<(f64, f64, f64)> {
    let blocks = shared.world.blocks();
    let ((fx, fz), _) = crate::farming::lies(blocks, shared.world.block_at(head.0, head.1, head.2)?);
    // Clockwise from the way the bed lies, or the other side if they look that way.
    let (mut sx, mut sz) = (-fz, fx);
    if -yaw.to_radians().sin() * sx as f32 + yaw.to_radians().cos() * sz as f32 > 0.0 {
        (sx, sz) = (-sx, -sz);
    }
    let round = [(sx, sz), (sx - fx, sz - fz), (sx - fx * 2, sz - fz * 2), (-fx * 2, -fz * 2), (-sx - fx * 2, -sz - fz * 2), (-sx - fx, -sz - fz), (-sx, -sz), (-sx + fx, -sz + fz), (fx, fz), (sx + fx, sz + fz)];
    let above = [(0, 0), (-fx, -fz)];
    let under = (head.0, head.1 - 1, head.2);
    let bunk = shared.world.block_at(under.0, under.1, under.2).is_some_and(|s| blocks.name_of(s).ends_with("_bed"));
    let look = |at: Pos, among: &[(i32, i32)], careful: bool| among.iter().find_map(|(x, z)| beside_bed(shared, (at.0 + x, at.1, at.2 + z), careful));
    [true, false].into_iter().find_map(|careful| look(head, &round, careful).or_else(|| if bunk { look(under, &round, careful) } else { None }).or_else(|| look(head, &above, careful)))
}

/// Where a player can stand in the block at `pos`, on what is in it or under it
/// (`DismountHelper.findSafeDismountLocation`).
fn beside_bed(shared: &Shared, pos: Pos, careful: bool) -> Option<(f64, f64, f64)> {
    let blocks = shared.world.blocks();
    let state = shared.world.block_at(pos.0, pos.1, pos.2)?;
    let below = shared.world.block_at(pos.0, pos.1 - 1, pos.2)?;
    let harms = |s: u16| {
        let name = blocks.name_of(s);
        matches!(name, "fire" | "soul_fire" | "lava" | "magma_block" | "lava_cauldron" | "wither_rose" | "sweet_berry_bush" | "cactus" | "powder_snow") || name.ends_with("campfire") && blocks.property(s, "lit") == Some("true")
    };
    // (What can be climbed, an open trapdoor too, is no floor.)
    let top = |s: u16| {
        let climbed = matches!(blocks.name_of(s), "ladder" | "vine" | "scaffolding" | "twisting_vines" | "twisting_vines_plant" | "weeping_vines" | "weeping_vines_plant" | "cave_vines" | "cave_vines_plant") || blocks.name_of(s).ends_with("trapdoor") && blocks.property(s, "open") == Some("true");
        crate::physics::boxes_of(s).iter().filter(|_| !climbed).map(|b| f64::from(b[4]) / 64.0).reduce(f64::max)
    };
    let floor = top(state).or_else(|| top(below).filter(|t| *t >= 1.0).map(|t| t - 1.0)).filter(|f| *f < 1.0)?;
    if careful && (harms(state) || floor <= 0.0 && harms(below)) {
        return None;
    }
    let at = (f64::from(pos.0) + 0.5, f64::from(pos.1) + floor, f64::from(pos.2) + 0.5);
    let world = crate::physics::World { shared, on_lava: false };
    let gate = |y: i32| shared.world.block_at(pos.0, y, pos.2).is_some_and(|s| matches!(blocks.name_of(s), "end_portal" | "end_gateway"));
    let outside = shared.border.shape().outside_by((at.0, at.2), shared.world_ticks()) > 0.0;
    (!world.collides(&crate::physics::Aabb::of(at, 0.6, 1.8)) && !gate(pos.1) && !gate(pos.1 + 1) && !outside).then_some(at)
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
    for y in (crate::world::low_y()..=top).rev() {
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
    let (low, high) = (crate::world::low_y(), crate::world::low_y() + crate::world::tall() - 1);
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

    #[test]
    fn an_anchor_brings_a_player_back_while_it_has_a_charge() {
        let shared = crate::script::tests::flat(None).dimension(0);
        let blocks = shared.world.blocks();
        let nether = shared.dimension(1);
        assert_eq!(nether.dim, 1);
        let anchor = blocks.state_of("respawn_anchor").unwrap();
        let stone = blocks.state_of("stone").unwrap();
        for x in -2..=2 {
            for z in -2..=2 {
                let _ = nether.edit_block((x, 99, z), stone);
                for y in 100..104 {
                    let _ = nether.edit_block((x, y, z), 0);
                }
            }
        }
        let _ = nether.edit_block((0, 100, 0), blocks.changed(anchor, &[("charges", "1")]));
        let at = (0.5, 100.0, 0.5);
        assert_eq!(beside(&nether, at, 0.0, false, false), Some((0.5, 100.0, -0.5)));
        assert_eq!(beside(&nether, at, 0.0, false, true), Some((0.5, 100.0, -0.5)));
        assert_eq!(beside(&nether, at, 0.0, false, true), None, "its one charge is spent");
        // It does not work in the overworld.
        let _ = shared.edit_block((0, 100, 0), blocks.changed(anchor, &[("charges", "4")]));
        assert_eq!(beside(&shared, at, 0.0, false, true), None);
    }

    #[test]
    fn a_player_stands_up_beside_their_bed() {
        let shared = crate::script::tests::flat(None);
        let blocks = shared.world.blocks();
        let put = |p: Pos, name: &str| shared.edit_unseen(&[(p, blocks.parse_state(name).unwrap())]);
        // A bed facing north, its head at (0, -60, -1).
        put((0, -60, 0), "red_bed[facing=north,part=foot]");
        put((0, -60, -1), "red_bed[facing=north,part=head]");
        let head = (0, -60, -1);
        // Looking south, or west: up on the east side; looking east, on the west.
        assert_eq!(stand_up(&shared, head, 90.0), Some((1.5, -60.0, -0.5)));
        assert_eq!(stand_up(&shared, head, -90.0), Some((-0.5, -60.0, -0.5)));
        // Not into a cactus, nor through a wall, nor over a hole.
        put((1, -60, -1), "cactus");
        put((1, -60, 0), "stone");
        put((1, -60, 1), "air");
        put((1, -61, 1), "air");
        assert_eq!(stand_up(&shared, head, 90.0), Some((0.5, -60.0, 1.5)), "at its foot");
        // Shut in, on the bed itself; with nothing over it either, nowhere.
        for (x, z) in [(0, 1), (-1, 1), (-1, 0), (-1, -1), (-1, -2), (0, -2), (1, -2), (1, 1), (1, -1)] {
            for y in [-60, -59] {
                put((x, y, z), "stone");
            }
        }
        let bed = (0.5, -60.0, -0.5);
        assert_eq!(beside(&shared, bed, 0.0, false, true), Some((0.5, -60.0 + 0.5625, -0.5)));
        put((0, -58, -1), "stone");
        put((0, -58, 0), "stone");
        assert_eq!(beside(&shared, bed, 0.0, false, true), None);
        // A spot a command set needs no bed, only room.
        assert_eq!(beside(&shared, (5.5, -60.0, 5.5), 0.0, true, true), Some((5.5, -59.9, 5.5)));
        assert_eq!(beside(&shared, (5.5, -60.0, 5.5), 0.0, false, true), None);
        put((5, -59, 5), "stone");
        assert_eq!(beside(&shared, (5.5, -60.0, 5.5), 0.0, true, true), None);
    }
}
