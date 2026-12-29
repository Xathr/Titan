//! Conduits (`ConduitBlockEntity`): in water, inside a frame of prismarine, one lets the
//! players near it breathe, see and dig under water, and a whole frame strikes at the monsters
//! that swim too close.

use std::collections::BTreeMap;
use std::sync::Mutex;

use crate::effects::{Effect, id};
use crate::state::Shared;

type Pos = (i32, i32, i32);

/// What is known of each conduit while the server runs: whether it works, and what it is after.
#[derive(Default)]
pub struct Conduits {
    known: Mutex<BTreeMap<Pos, (bool, Option<i32>)>>,
}

/// A conduit was put down: it is remembered (as a number the block keeps, so it is still
/// known after a restart).
pub fn placed(shared: &Shared, at: Pos, state: u16) {
    if shared.world.blocks().name_of(state) == "conduit" && shared.world.entities().mark(at).is_none() {
        shared.world.entities().set_mark(at, 0);
    }
}

fn water(shared: &Shared, at: Pos) -> bool {
    shared.world.block_at_resident(at.0, at.1, at.2).and_then(|s| shared.world.blocks().fluid_of(s)).is_some_and(|f| f.0 == crate::fluid::Fluid::Water)
}

/// In water, or out in the rain (`isInWaterOrRain`).
fn wet(shared: &Shared, at: (f64, f64, f64)) -> bool {
    let cell = (at.0.floor() as i32, at.1.floor() as i32, at.2.floor() as i32);
    water(shared, cell) || water(shared, (cell.0, cell.1 + 1, cell.2)) || crate::weather::rain_on(shared, cell)
}

/// The blocks of its frame that are there (`updateShape`): none unless water is all round it.
fn frame(shared: &Shared, at: Pos) -> usize {
    let near = |r: i32| (-r..=r).flat_map(move |x| (-r..=r).flat_map(move |y| (-r..=r).map(move |z| (x, y, z))));
    if !near(1).all(|(x, y, z)| water(shared, (at.0 + x, at.1 + y, at.2 + z))) {
        return 0;
    }
    let blocks = shared.world.blocks();
    near(2)
        .filter(|&(x, y, z)| {
            let (ax, ay, az) = (x.abs(), y.abs(), z.abs());
            // Three rings round it, one in each plane.
            let ring = (x == 0 && (ay == 2 || az == 2)) || (y == 0 && (ax == 2 || az == 2)) || (z == 0 && (ax == 2 || ay == 2));
            ring && (ax > 1 || ay > 1 || az > 1)
        })
        .filter(|&(x, y, z)| shared.world.block_at_resident(at.0 + x, at.1 + y, at.2 + z).is_some_and(|s| matches!(blocks.name_of(s), "prismarine" | "prismarine_bricks" | "sea_lantern" | "dark_prismarine")))
        .count()
}

/// Every two seconds, for each conduit near anybody.
pub fn tick(shared: &Shared, now: i64) {
    let blocks = shared.world.blocks();
    let all: Vec<Pos> = shared.world.entities().marked().into_iter().filter(|p| shared.world.block_at_resident(p.0, p.1, p.2).is_some_and(|s| blocks.name_of(s) == "conduit")).collect();
    let mut known = shared.conduits.known.lock().unwrap_or_else(|e| e.into_inner());
    known.retain(|p, _| all.contains(p));
    if all.is_empty() {
        return;
    }
    let players = shared.players.targets_all();
    let sound = |name: &str, at: (f64, f64, f64)| crate::sounds::play(shared, name, titan_protocol::packets::play::sound_source::BLOCKS, at, 1.0, 1.0);
    for at in all {
        let middle = (f64::from(at.0) + 0.5, f64::from(at.1) + 0.5, f64::from(at.2) + 0.5);
        let size = frame(shared, at);
        let active = size >= 16;
        let (was, target) = known.get(&at).copied().unwrap_or((false, None));
        if active != was {
            sound(if active { "block.conduit.activate" } else { "block.conduit.deactivate" }, middle);
        }
        if !active {
            known.insert(at, (false, None));
            continue;
        }
        // Its power, to players in the water or the rain (`applyEffects`).
        let reach = (size / 7 * 16) as f64;
        for (who, p) in &players {
            let feet = (p.0.floor() - f64::from(at.0), p.1.floor() - f64::from(at.1), p.2.floor() - f64::from(at.2));
            if feet.0 * feet.0 + feet.1 * feet.1 + feet.2 * feet.2 < reach * reach && wet(shared, *p) {
                shared.players.give_effect(*who, Effect { id: id::CONDUIT_POWER, amplifier: 0, ticks: 260, how: Effect::AMBIENT });
            }
        }
        // A whole frame goes for a monster within eight blocks, the same one until it is dead or gone.
        let mut after = None;
        if size >= 42 {
            let monsters = shared.mobs.monsters();
            let close = |p: &(f64, f64, f64)| (p.0.floor() - f64::from(at.0)).powi(2) + (p.1.floor() - f64::from(at.1)).powi(2) + (p.2.floor() - f64::from(at.2)).powi(2) < 64.0;
            after = match target {
                Some(id) => monsters.iter().find(|m| m.0 == id && close(&m.1)).map(|m| m.0),
                None => {
                    let within: Vec<_> = monsters.iter().filter(|m| (m.1.0 - middle.0).abs() <= 8.5 && (m.1.1 - middle.1).abs() <= 8.5 && (m.1.2 - middle.2).abs() <= 8.5 && wet(shared, m.1)).collect();
                    (!within.is_empty()).then(|| within[(shared.drops.roll() * within.len() as f64) as usize % within.len()].0)
                }
            };
            if let Some((id, pos)) = after.and_then(|id| monsters.iter().find(|m| m.0 == id)) {
                sound("block.conduit.attack.target", *pos);
                shared.mobs.harm(shared, *id, 4.0, "magic", None, None);
            }
        }
        known.insert(at, (true, after));
        if now % 80 == 0 {
            sound("block.conduit.ambient", middle);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::script::tests::{flat, player, say};

    #[test]
    fn a_conduit_in_its_frame_gives_its_power_and_strikes_monsters() {
        let shared = flat(None);
        let at = (20, -40, 20);
        // A pool of water with the conduit in the middle of it.
        say(&shared, "fill 14 -46 14 26 -34 26 glass hollow").unwrap();
        say(&shared, "fill 15 -45 15 25 -35 25 water").unwrap();
        say(&shared, "setblock 20 -40 20 conduit").unwrap();
        assert_eq!(shared.world.entities().mark(at), Some(0), "a conduit put down is remembered");
        assert_eq!(frame(&shared, at), 0);
        let ring = |block: &str| {
            for (a, b) in [(-2, -2), (-2, 2), (2, -2), (2, 2), (-2, 0), (2, 0), (0, -2), (0, 2), (-2, -1), (-2, 1), (2, -1), (2, 1), (-1, -2), (1, -2), (-1, 2), (1, 2)] {
                say(&shared, &format!("setblock {} -40 {} {block}", 20 + a, 20 + b)).unwrap();
            }
        };
        ring("prismarine");
        assert_eq!(frame(&shared, at), 16, "one ring is the least that works");
        let swimmer = player(&shared, "Swimmer", (23.5, -38.0, 20.5));
        let dry = player(&shared, "Dry", (23.5, -30.0, 20.5));
        let has = |who| shared.players.effects_waiting(who).iter().any(|e| e.id == id::CONDUIT_POWER && e.ticks == 260);
        tick(&shared, 40);
        assert!(has(swimmer) && !has(dry), "only those in the water");
        // Air beside it stops it.
        say(&shared, "setblock 21 -40 20 air").unwrap();
        assert_eq!(frame(&shared, at), 0);
        // What is not prismarine is no frame.
        say(&shared, "setblock 21 -40 20 water").unwrap();
        ring("stone");
        assert_eq!(frame(&shared, at), 0);
    }
}
