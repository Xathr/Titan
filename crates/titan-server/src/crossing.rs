//! Creatures, carts, boats and things lying about go through portals, as in the game
//! (`Entity.handlePortal`): at once, whoever rides them with them, and not again until they
//! have been out of any portal for fifteen seconds. (Players going by themselves are in `play`.)
//!
//! Where a portal leads may have to be made first, so that is worked out aside from the tick;
//! the traveller waits where it is meanwhile, and is moved between two ticks.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, OnceLock};

use crate::state::Shared;

type V3 = (f64, f64, f64);

/// Ticks before one that came by a portal goes through another.
const REST: i64 = 300;
/// The same with a player aboard.
const REST_WITH_PLAYER: i64 = 10;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Gate {
    Nether,
    End,
    Gateway,
}

/// A traveller, the world it goes to, and where it arrives there.
type Ready = (i32, u8, V3);

#[derive(Default)]
pub struct Crossings {
    /// Who may not go through a portal yet, and until when.
    resting: Mutex<HashMap<i32, i64>>,
    /// Those whose way is being worked out.
    waiting: Mutex<HashSet<i32>>,
    ready: Mutex<Vec<Ready>>,
}

impl Crossings {
    /// One that has just come out of a portal (or was made in one) stays on this side for now.
    pub fn rest(&self, id: i32, until: i64) {
        self.resting.lock().unwrap_or_else(|e| e.into_inner()).insert(id, until);
    }
}

/// The states of portals: the kind, and for a nether portal whether it runs along x.
fn gates(shared: &Shared) -> &'static HashMap<u16, (Gate, bool)> {
    static GATES: OnceLock<HashMap<u16, (Gate, bool)>> = OnceLock::new();
    GATES.get_or_init(|| {
        [("nether_portal[axis=x]", Gate::Nether, true), ("nether_portal[axis=z]", Gate::Nether, false), ("end_portal", Gate::End, false), ("end_gateway", Gate::Gateway, false)]
            .into_iter()
            .filter_map(|(spec, gate, along_x)| Some((shared.world.blocks().parse_state(spec).ok()?, (gate, along_x))))
            .collect()
    })
}

/// The portal a body is in, and a place in it.
fn gate_at(shared: &Shared, at: V3, width: f64, height: f64) -> Option<(Gate, V3)> {
    let gates = gates(shared);
    let half = width / 2.0;
    let (lo, hi) = ((at.0 - half, at.1, at.2 - half), (at.0 + half, at.1 + height, at.2 + half));
    let cell = |v: f64| v.floor() as i32;
    for y in cell(lo.1)..=cell(hi.1) {
        for x in cell(lo.0)..=cell(hi.0) {
            for z in cell(lo.2)..=cell(hi.2) {
                let Some((gate, along_x)) = shared.world.block_at_resident(x, y, z).and_then(|s| gates.get(&s)).copied() else { continue };
                // How much of the block the portal takes up.
                let (from, to) = match gate {
                    Gate::Nether if along_x => ((0.0, 0.0, 0.375), (1.0, 1.0, 0.625)),
                    Gate::Nether => ((0.375, 0.0, 0.0), (0.625, 1.0, 1.0)),
                    Gate::End => ((0.0, 0.375, 0.0), (1.0, 0.75, 1.0)),
                    Gate::Gateway => ((0.0, 0.0, 0.0), (1.0, 1.0, 1.0)),
                };
                let (bx, by, bz) = (f64::from(x), f64::from(y), f64::from(z));
                let meets = lo.0 < bx + to.0 && hi.0 > bx + from.0 && lo.1 < by + to.1 && hi.1 > by + from.1 && lo.2 < bz + to.2 && hi.2 > bz + from.2;
                if meets {
                    return Some((gate, (bx + 0.5, by, bz + 0.5)));
                }
            }
        }
    }
    None
}

/// Every tick: sends on whoever is in a portal, and moves those whose way is ready.
pub fn tick(shared: &Arc<Shared>) {
    let here = &shared.crossings;
    let ready = std::mem::take(&mut *here.ready.lock().unwrap_or_else(|e| e.into_inner()));
    for ready in ready {
        here.waiting.lock().unwrap_or_else(|e| e.into_inner()).remove(&ready.0);
        cross(shared, ready);
    }
    shared.vehicles.seat_expected(shared, shared.world_ticks());
    if shared.dim > 2 {
        return;
    }
    let mut inside: Vec<(i32, Gate, V3)> = Vec::new();
    let mut look = |id: i32, at: V3, width: f64, height: f64| {
        if let Some((gate, spot)) = gate_at(shared, at, width, height) {
            inside.push((id, gate, spot));
        }
    };
    crate::things::each(shared, &mut |t| {
        // (A line cast, and what is only a mark for the eye, stays.)
        if !matches!(t.kind(), "fishing_bobber" | "eye_of_ender" | "ender_pearl") {
            let (width, height) = t.size();
            look(t.core().id, t.core().pos, width, height);
        }
    });
    for (id, at, width, height) in shared.mobs.travellers() {
        look(id, at, width, height);
    }
    let now = shared.world_ticks();
    let mut resting = here.resting.lock().unwrap_or_else(|e| e.into_inner());
    for (id, gate, spot) in inside {
        // Still in the portal it came by: the time it has to be out of one starts again.
        if let Some(until) = resting.get_mut(&id).filter(|u| **u > now) {
            *until = (*until).max(now + REST_WITH_PLAYER);
            if *until - now > REST_WITH_PLAYER || !crewed(shared, id) {
                *until = now + REST;
            }
            continue;
        }
        if gate == Gate::Nether && shared.dim == 0 && !shared.rules.on(crate::gamerules::rule::NETHER_PORTALS) {
            continue;
        }
        let dim = match gate {
            Gate::Nether if shared.dim < 2 => 1 - shared.dim,
            Gate::End if shared.dim == 2 => 0,
            Gate::End => 2,
            Gate::Gateway if crate::portal::by_gateway(shared, spot) => shared.dim,
            _ => continue,
        };
        if !here.waiting.lock().unwrap_or_else(|e| e.into_inner()).insert(id) {
            continue;
        }
        let (from, to) = (shared.clone(), shared.dimension(dim));
        let work = move || {
            let at = match gate {
                Gate::Nether => crate::portal::destination(&from, &to, spot),
                Gate::Gateway => crate::dragon::gateway_destination(&to, spot),
                Gate::End if dim == 2 => crate::portal::end_arrival(&to),
                Gate::End => to.world.spawn(),
            };
            from.crossings.ready.lock().unwrap_or_else(|e| e.into_inner()).push((id, dim, at));
        };
        match tokio::runtime::Handle::try_current() {
            Ok(runtime) => drop(runtime.spawn_blocking(work)),
            Err(_) => work(),
        }
    }
    if now % 200 == 0 {
        resting.retain(|_, until| *until > now);
    }
}

/// Whether a player rides it.
fn crewed(shared: &Shared, id: i32) -> bool {
    shared.vehicles.players_in(id).first().or(shared.mobs.players_on(id).first()).is_some()
}

/// Which way a nether portal at a place runs, if there is one.
fn runs_along_x(shared: &Shared, at: V3) -> Option<bool> {
    let state = shared.world.block_at(at.0.floor() as i32, at.1.floor() as i32, at.2.floor() as i32)?;
    gates(shared).get(&state).filter(|g| g.0 == Gate::Nether).map(|g| g.1)
}

/// Moves one, and whoever rides it.
fn cross(shared: &Arc<Shared>, (id, dim, to): Ready) {
    let there = shared.dimension(dim);
    let now = there.world_ticks();
    let Some(at) = shared.mobs.position_of(id).or_else(|| crate::things::with(shared, id, |t| t.core().pos)) else { return };
    // Through a portal that runs the other way, they come out turned with it.
    let from = [0.0, -0.5, 0.5].iter().flat_map(|x| [0.0, -0.5, 0.5].map(|z| (at.0 + x, at.1 + 0.1, at.2 + z))).find_map(|p| runs_along_x(shared, p));
    let turned = matches!((from, runs_along_x(&there, to)), (Some(a), Some(b)) if a != b);
    // Players go by their own connection, and get back in when they are there.
    let aboard = shared.vehicles.players_in(id).into_iter().chain(shared.mobs.players_on(id)).collect::<Vec<_>>();
    let rest = now + if aboard.is_empty() { REST } else { REST_WITH_PLAYER };
    let riders = shared.mobs.riding(id);
    let Some(new) = shared.mobs.hand_over(shared, &there, id, to, turned).or_else(|| crate::things::hand_over(shared, &there, id, to, turned)) else { return };
    for who in aboard {
        there.vehicles.expect(who, new, now + 200);
        shared.players.send_to_dimension(who, dim, to);
    }
    for rider in riders {
        if let Some(rider) = shared.mobs.hand_over(shared, &there, rider, to, turned) {
            there.crossings.rest(rider, rest);
            if !there.vehicles.seat(&there, (rider, None), new) {
                there.mobs.seat(&there, None, Some(rider), new);
            }
        }
    }
    there.crossings.rest(new, rest);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nbt::Tag;
    use crate::script::tests::flat;

    fn portal(shared: &Shared, x: i32) -> V3 {
        let set = |p, b: &str| shared.edit_block(p, shared.world.blocks().parse_state(b).unwrap()).unwrap();
        for dx in -1..=2 {
            for y in -61..=-57 {
                set((x + dx, y, 8), if (0..2).contains(&dx) && (-60..-57).contains(&y) { "air" } else { "obsidian" });
            }
        }
        assert!(crate::portal::light(shared, (x, -60, 8)));
        (f64::from(x) + 1.0, -60.0, 8.5)
    }

    #[test]
    fn they_go_through_with_what_they_hold_and_who_rides_them() {
        let shared = flat(None);
        let at = portal(&shared, 8);
        let nether = shared.other().unwrap();
        let chest = crate::things::summon(&shared, "chest_minecart", at, &Tag::Compound(vec![("Items".to_owned(), Tag::List(vec![crate::playerdata::item_tag(3, &crate::drops::stack_of(crate::drops::item_named("bread").unwrap(), 5)).unwrap()]))])).unwrap();
        let cart = crate::things::summon(&shared, "minecart", at, &Tag::Compound(Vec::new())).unwrap();
        let pig = shared.mobs.summon_with(&shared, "pig", at, None).unwrap();
        assert!(shared.vehicles.seat(&shared, (pig, None), cart));
        let cow = shared.mobs.summon_with(&shared, "cow", at, None).unwrap();
        let far = shared.mobs.summon_with(&shared, "cow", (30.5, -60.0, 8.5), None).unwrap();
        tick(&shared);
        tick(&shared);
        let there = |id: i32| crate::things::with(&nether, id, |t| t.core().pos).or(nether.mobs.position_of(id));
        for id in [chest, cart, pig, cow] {
            assert!(there(id).is_some() && shared.mobs.position_of(id).is_none() && crate::things::with(&shared, id, |_| ()).is_none(), "{id} went");
            assert!(gate_at(&nether, there(id).unwrap(), 0.9, 1.0).is_some(), "out of a portal");
        }
        assert!(there(far).is_none());
        assert_eq!(nether.mobs.riding(cart), [pig]);
        let kept = crate::things::nbt_of(&nether, chest).unwrap();
        assert_eq!(kept.get("Items").and_then(Tag::as_list).map(<[Tag]>::len), Some(1));
        assert!(crate::things::seen(&shared).is_empty(), "nothing fell out");
        // Not back at once, but once they have been out of it for a while.
        tick(&nether);
        tick(&nether);
        assert!(there(cow).is_some());
        nether.crossings.rest(cow, 0);
        tick(&nether);
        tick(&nether);
        assert!(there(cow).is_none() && shared.mobs.position_of(cow).is_some());
    }

    #[test]
    fn the_end_and_its_gateways_take_them_too() {
        let shared = flat(None);
        let end = shared.dimension(2);
        let gate = shared.world.blocks().state_of("end_portal").unwrap();
        shared.edit_block((8, -60, 8), gate).unwrap();
        let cow = shared.mobs.summon_with(&shared, "cow", (8.5, -60.0, 8.5), None).unwrap();
        tick(&shared);
        tick(&shared);
        assert_eq!(end.mobs.position_of(cow), Some((100.5, 49.0, 0.5)));
    }
}
