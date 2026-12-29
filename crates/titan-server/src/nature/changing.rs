//! Blocks that change by themselves some time after they are put down or stepped on:
//! coral dies out of water, frogspawn and sniffer eggs hatch, big dripleaves tip, brittle
//! ice cracks, turtle eggs are trampled, and potent sulfur turns to a geyser.

use std::collections::HashMap;
use std::sync::Mutex;

use super::growing::Here;
use crate::enchant::chance;
use crate::players::frame;
use crate::redstone::sound;
use crate::state::Shared;

type Pos = (i32, i32, i32);

const ROUND: [Pos; 6] = [(0, -1, 0), (0, 1, 0), (0, 0, -1), (0, 0, 1), (-1, 0, 0), (1, 0, 0)];
/// How many blocks of water a geyser rises through.
const GEYSER_WATER: i32 = 4;

fn add(a: Pos, b: Pos) -> Pos {
    (a.0 + b.0, a.1 + b.1, a.2 + b.2)
}

fn event(shared: &Shared, event: i32, pos: Pos, data: i32) {
    shared.players.broadcast_near(frame(&titan_protocol::packets::play::LevelEvent { event, pos, data }), pos.0, pos.2);
}

fn pitch() -> f32 {
    0.9 + chance(1000) as f32 / 5000.0
}

/// Goes without a drop, its pieces flying.
pub(super) fn shatter(shared: &Shared, pos: Pos, state: u16) {
    event(shared, titan_protocol::packets::play::LevelEvent::BLOCK_BROKEN, pos, i32::from(state));
    let _ = shared.take_block(pos);
}

fn watered(here: &Here<'_>, p: Pos) -> bool {
    here.state(p).is_some_and(|s| crate::fluid::holds_water(here.shared.world.blocks(), s))
}

fn water_source(here: &Here<'_>, p: Pos) -> bool {
    here.state(p).is_some_and(|s| {
        let blocks = here.shared.world.blocks();
        crate::fluid::holds_water(blocks, s) && (blocks.liquid_of(s).is_none() || blocks.property(s, "level").is_none_or(|l| l == "0"))
    })
}

fn is_coral(name: &str) -> bool {
    !name.starts_with("dead_") && name.contains("_coral")
}

/// Whether one of these waits for something, and so must be looked for in land that was saved.
pub fn waits(name: &str) -> bool {
    matches!(name, "frogspawn" | "sniffer_egg" | "potent_sulfur" | "big_dripleaf" | "composter")
}

/// One of these was found in land just come to: its time runs again.
pub fn found(shared: &Shared, pos: Pos) {
    let here = Here { shared };
    match here.name(pos) {
        "frogspawn" => shared.schedule(3600 + i64::from(chance(8400)), pos),
        "sniffer_egg" => shared.schedule(egg_wait(&here, pos), pos),
        "big_dripleaf" if here.state(pos).and_then(|s| shared.world.blocks().property(s, "tilt")) != Some("none") => shared.schedule(10, pos),
        "composter" if here.state(pos).is_some_and(|s| here.number(s, "level") == 7) => shared.schedule(20, pos),
        "potent_sulfur" => shared.geysers.add(pos),
        _ => {}
    }
}

fn egg_wait(here: &Here<'_>, pos: Pos) -> i64 {
    let quick = here.tagged(add(pos, (0, -1, 0)), "sniffer_egg_hatch_boost");
    (if quick { 4000 } else { 8000 }) + i64::from(chance(300))
}

/// A block was put where another stood: it and those beside it look round.
pub fn changed(shared: &Shared, pos: Pos, old: u16, state: u16) {
    let here = Here { shared };
    let blocks = shared.world.blocks();
    let name = blocks.name_of(state);
    if name != blocks.name_of(old) {
        match name {
            "frogspawn" => shared.schedule(3600 + i64::from(chance(8400)), pos),
            "sniffer_egg" => {
                if here.tagged(add(pos, (0, -1, 0)), "sniffer_egg_hatch_boost") {
                    event(shared, 3009, pos, 0);
                }
                shared.schedule(egg_wait(&here, pos), pos);
            }
            "potent_sulfur" => shared.geysers.add(pos),
            _ => {}
        }
    }
    for p in [pos].into_iter().chain(ROUND.map(|d| add(pos, d))) {
        let Some(s) = here.state(p).filter(|s| *s != 0) else { continue };
        let name = blocks.name_of(s);
        if is_coral(name) {
            if !wet(&here, p) {
                shared.schedule(60 + i64::from(chance(40)), p);
            }
        } else if matches!(here.name(p), "brown_mushroom_block" | "red_mushroom_block" | "mushroom_stem") {
            // A huge mushroom block loses its skin on a side where another of its own kind comes
            // to be; it does not grow it back when that one goes, nor change for any other block
            // (`HugeMushroomBlock.updateShape`).
            const FACES: [((i32, i32, i32), &str); 6] = [((0, -1, 0), "down"), ((0, 1, 0), "up"), ((0, 0, -1), "north"), ((0, 0, 1), "south"), ((-1, 0, 0), "west"), ((1, 0, 0), "east")];
            let changes: Vec<(&str, &str)> = FACES.iter().filter(|(d, face)| blocks.property(s, face) == Some("true") && here.name(add(p, *d)) == name).map(|(_, face)| (*face, "false")).collect();
            if !changes.is_empty() {
                here.set(p, here.with(s, &changes));
            }
        } else if name == "wet_sponge" && crate::environment::flag_at(shared, "gameplay/water_evaporates", p) {
            // A wet sponge dries out where water boils away, as in the Nether (any block update by it sets it off).
            here.set(p, here.plain("sponge"));
            crate::particles::show(shared, "cloud", (f64::from(p.0) + 0.5, f64::from(p.1) + 1.0, f64::from(p.2) + 0.5), (0.3, 0.1, 0.3), 0.05, 8);
        } else if name == "potent_sulfur" {
            let new = sulfur_state(&here, p, s);
            if new != s {
                turn_geyser(shared, p, new);
            }
        }
    }
}

fn wet(here: &Here<'_>, pos: Pos) -> bool {
    // (A block of coral has no water of its own.)
    let own = here.state(pos).and_then(|s| here.shared.world.blocks().property(s, "waterlogged")) == Some("true");
    own || ROUND.iter().any(|d| watered(here, add(pos, *d)))
}

/// Its time came. True if it was one of these.
pub fn due(shared: &Shared, pos: Pos, state: u16) -> bool {
    let here = Here { shared };
    let blocks = shared.world.blocks();
    let name = blocks.name_of(state);
    match name {
        _ if is_coral(name) => {
            if !wet(&here, pos)
                && let Some(dead) = crate::hands::like(shared, &format!("dead_{name}"), state)
            {
                here.set(pos, dead);
            }
        }
        "frogspawn" => {
            shatter(shared, pos, state);
            let under = add(pos, (0, -1, 0));
            if !water_source(&here, under) && !here.tagged(under, "supports_frogspawn") {
                return true;
            }
            sound(shared, "block.frogspawn.hatch", pos, 1.0, 1.0);
            let off = || 0.2 + f64::from(chance(601)) / 1000.0;
            for _ in 0..2 + chance(4) {
                shared.mobs.summon(shared, "tadpole", (f64::from(pos.0) + off(), f64::from(pos.1) - 0.5, f64::from(pos.2) + off()));
            }
        }
        "dried_ghast" => {
            let wetness = here.number(state, "hydration");
            let soaks = blocks.property(state, "waterlogged") == Some("true");
            if soaks && wetness == 3 {
                // The ghastling: a baby happy ghast, where the block was (now water).
                let _ = shared.take_block(pos);
                shared.mobs.summon_baby(shared, "happy_ghast", (f64::from(pos.0) + 0.5, f64::from(pos.1), f64::from(pos.2) + 0.5), None);
                sound(shared, "entity.ghastling.spawn", pos, 1.0, 1.0);
            } else if soaks {
                sound(shared, "block.dried_ghast.transition", pos, 1.0, 1.0);
                here.set(pos, here.with(state, &[("hydration", &(wetness + 1).to_string())]));
            } else if wetness > 0 {
                here.set(pos, here.with(state, &[("hydration", &(wetness - 1).to_string())]));
            }
        }
        "sniffer_egg" => {
            let hatch = here.number(state, "hatch");
            if hatch < 2 {
                sound(shared, "block.sniffer_egg.crack", pos, 0.7, pitch());
                here.set(pos, here.with(state, &[("hatch", &(hatch + 1).to_string())]));
                shared.schedule(egg_wait(&here, pos), pos);
                return true;
            }
            sound(shared, "block.sniffer_egg.hatch", pos, 0.7, pitch());
            shatter(shared, pos, state);
            shared.mobs.summon_baby(shared, "sniffer", (f64::from(pos.0) + 0.5, f64::from(pos.1) + 0.5, f64::from(pos.2) + 0.5), None);
        }
        "big_dripleaf" => {
            let tilt = blocks.property(state, "tilt").unwrap_or("none");
            match tilt {
                _ if tilt != "none" && crate::redstone::fed(shared, pos) => tip(shared, pos, state, "none"),
                "unstable" => tip(shared, pos, state, "partial"),
                "partial" => tip(shared, pos, state, "full"),
                "full" => tip(shared, pos, state, "none"),
                _ => {}
            }
        }
        // (Cracks no further till somebody steps on it again.)
        "brittle_ice" => {}
        "sculk_catalyst" => here.set(pos, here.with(state, &[("bloom", "false")])),
        _ => return false,
    }
    true
}

/// A big dripleaf tips so far, and goes on (or springs back) after a while.
pub fn tip(shared: &Shared, pos: Pos, state: u16, tilt: &str) {
    let blocks = shared.world.blocks();
    if blocks.property(state, "tilt") == Some(tilt) {
        return;
    }
    let _ = shared.edit_block(pos, blocks.changed(state, &[("tilt", tilt)]));
    let (heard, wait) = match tilt {
        "unstable" => (None, 10),
        "partial" => (Some("block.big_dripleaf.tilt_down"), 10),
        "full" => (Some("block.big_dripleaf.tilt_down"), 100),
        _ => (Some("block.big_dripleaf.tilt_up"), 0),
    };
    if let Some(name) = heard {
        sound(shared, name, pos, 1.0, 0.8 + chance(1000) as f32 / 2500.0);
    }
    if wait > 0 {
        shared.schedule(wait, pos);
    }
}

/// Somebody stands on something (`player`: whether it is a player, else what creature).
pub fn stood_on(shared: &Shared, at: (f64, f64, f64), who: Option<&str>) {
    let cell = |v: f64| v.floor() as i32;
    let here = Here { shared };
    let within = (cell(at.0), cell(at.1), cell(at.2));
    let under = (within.0, cell(at.1 - 0.2), within.2);
    let Some(state) = here.state(under) else { return };
    let blocks = shared.world.blocks();
    match blocks.name_of(state) {
        "big_dripleaf" if blocks.property(state, "tilt") == Some("none") && at.1 > f64::from(under.1) + 0.6875 && !crate::redstone::fed(shared, under) => tip(shared, under, state, "unstable"),
        "brittle_ice" => {
            let may = match who {
                None => true,
                Some(kind) => shared.rules.on(crate::gamerules::rule::MOB_GRIEFING) && !crate::script::packs::in_tag("entity_type", "does_not_break_brittle_ice", kind),
            };
            if !may || shared.awaits(under) {
                return;
            }
            if crack(shared, under, state) {
                for p in ROUND.map(|d| add(under, d)) {
                    if let Some(s) = here.state(p).filter(|s| blocks.name_of(*s) == "brittle_ice")
                        && !crack(shared, p, s)
                    {
                        shared.schedule(24, p);
                    }
                }
            } else {
                shared.schedule(24, under);
            }
        }
        // (Players light it as they move: see `play.rs`.)
        "redstone_ore" | "deepslate_redstone_ore" if who.is_some() => crate::redstone::lit_ore(shared, under),
        // Turtle eggs break under feet now and then (not under a turtle's or a bat's).
        "turtle_egg" if chance(100) == 0 => {
            let may = match who {
                None => true,
                Some(kind) => !matches!(kind, "turtle" | "bat") && shared.rules.on(crate::gamerules::rule::MOB_GRIEFING),
            };
            if may {
                break_egg(shared, under, state);
            }
        }
        _ => {}
    }
}

/// Something came down on a place: turtle eggs there break one time in three (not under a
/// zombie, which has its own way with them, nor a turtle or a bat). `who`: as for `stood_on`.
pub fn fell_on(shared: &Shared, at: Pos, who: Option<&str>) {
    let Some(state) = (Here { shared }).state(at).filter(|s| shared.world.blocks().name_of(*s) == "turtle_egg") else { return };
    let may = match who {
        None => true,
        Some(kind) => !matches!(kind, "turtle" | "bat" | "zombie" | "husk" | "drowned" | "zombie_villager" | "zombified_piglin" | "frostbite") && shared.rules.on(crate::gamerules::rule::MOB_GRIEFING),
    };
    if may && chance(3) == 0 {
        break_egg(shared, at, state);
    }
}

/// One of the turtle eggs of a clutch breaks.
pub fn break_egg(shared: &Shared, pos: Pos, state: u16) {
    let here = Here { shared };
    sound(shared, "entity.turtle.egg_break", pos, 0.7, pitch());
    let eggs = here.number(state, "eggs");
    if eggs <= 1 {
        // (By hand, it is gone already.)
        if here.state(pos) == Some(state) {
            shatter(shared, pos, state);
        }
    } else {
        here.set(pos, here.with(state, &[("eggs", &(eggs - 1).to_string())]));
        event(shared, titan_protocol::packets::play::LevelEvent::BLOCK_BROKEN, pos, i32::from(state));
    }
}

/// Brittle ice cracks a step; after the last it is gone, and this is true.
fn crack(shared: &Shared, pos: Pos, state: u16) -> bool {
    let here = Here { shared };
    let age = here.number(state, "age");
    if age >= 3 {
        shatter(shared, pos, state);
        return true;
    }
    here.set(pos, here.with(state, &[("age", &(age + 1).to_string())]));
    sound(shared, "block.brittle_ice.crack", pos, 1.0, 1.0);
    if age == 0 {
        event(shared, 2014, pos, i32::from(state));
    }
    false
}

/// The potent sulfur there is about, and how long until each geyser starts or stops.
#[derive(Default)]
pub struct Geysers(Mutex<HashMap<Pos, i32>>);

impl Geysers {
    fn all(&self) -> std::sync::MutexGuard<'_, HashMap<Pos, i32>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn add(&self, pos: Pos) {
        self.all().entry(pos).or_insert(-1);
    }

    pub fn tick(&self, shared: &Shared, now: i64) {
        let here = Here { shared };
        let blocks = shared.world.blocks();
        let mut turns = Vec::new();
        let mut live = Vec::new();
        self.all().retain(|pos, left| {
            let Some(state) = here.state(*pos) else { return shared.world.is_resident(pos.0 >> 4, pos.2 >> 4) };
            if blocks.name_of(state) != "potent_sulfur" {
                return false;
            }
            let kind = blocks.property(state, "potent_sulfur_state").unwrap_or("dry");
            if kind == "dry" {
                return true;
            }
            let Some(top) = surface(&here, *pos) else { return true };
            let water = top.1 - pos.1 - 1;
            if now % 20 == 0 && matches!(kind, "dormant" | "erupting") {
                if *left <= 0 {
                    // (How long is the place's own, the same each time.)
                    let spot = (pos.0 as u32).wrapping_mul(73_856_093) ^ (pos.1 as u32).wrapping_mul(19_349_663) ^ (pos.2 as u32).wrapping_mul(83_492_791);
                    *left = if kind == "dormant" { 10 * (water - 1) + 15 + (spot >> 4) as i32 % 16 } else { water - 1 + 1 + (spot >> 9) as i32 % 2 };
                }
                *left = (*left - 1).max(0);
                if *left == 0 {
                    turns.push((*pos, here.with(state, &[("potent_sulfur_state", if kind == "dormant" { "erupting" } else { "dormant" })])));
                }
            }
            live.push((*pos, top, water, matches!(kind, "erupting" | "continuous")));
            true
        });
        for (pos, state) in turns {
            turn_geyser(shared, pos, state);
        }
        for (pos, top, water, erupting) in live {
            if erupting {
                // Everything over it is thrown up. (A player's own game throws them.)
                let from = add(pos, (0, 1, 0));
                let high = (0..6 * water).take_while(|i| passes(&here, add(from, (0, *i, 0)))).count() as i32;
                let most = 0.3 + f64::from(water) * 0.1;
                shared.mobs.lift(shared, from, high, most, 0.2);
                shared.drops.lift(from, high, most, 0.2);
            } else if now % 10 == 0 {
                gas(shared, &here, top);
            }
        }
    }
}

/// The gas over still potent sulfur makes those in it feel sick.
fn gas(shared: &Shared, here: &Here<'_>, top: Pos) {
    let Some(id) = crate::effects::effect_id("nausea") else { return };
    let sick = crate::effects::Effect { id, amplifier: 0, ticks: 80, how: 0 };
    let middle = (f64::from(top.0) + 0.5, f64::from(top.1) + 0.5, f64::from(top.2) + 0.5);
    let reached = |feet: (f64, f64, f64), eyes: f64| {
        let eye = (feet.0, feet.1 + eyes, feet.2);
        let cell = (eye.0.floor() as i32, eye.1.floor() as i32, eye.2.floor() as i32);
        let far = (eye.0 - middle.0).powi(2) + (eye.1 - middle.1).powi(2) + (eye.2 - middle.2).powi(2);
        (feet.0 - middle.0).abs() < 3.3 && (feet.2 - middle.2).abs() < 3.3 && far <= 9.0 && passes(here, cell) && water_source(here, add(cell, (0, -1, 0)))
    };
    for (uuid, at) in shared.players.targets() {
        if reached(at, 1.62) {
            shared.players.give_effect(uuid, sick);
        }
    }
    for (id, _, at) in shared.mobs.nearby(middle, 5.0) {
        if reached(at, 0.8) {
            shared.mobs.give_effect(shared, id, sick);
        }
    }
}

fn passes(here: &Here<'_>, p: Pos) -> bool {
    here.state(p).is_some_and(|s| crate::physics::boxes_of(s).is_empty())
}

/// The first place over potent sulfur that is not water, where the gas or the geyser comes out.
fn surface(here: &Here<'_>, pos: Pos) -> Option<Pos> {
    for y in 1..=GEYSER_WATER + 1 {
        let p = add(pos, (0, y, 0));
        if !water_source(here, p) || !passes(here, p) {
            return passes(here, p).then_some(p);
        }
    }
    None
}

/// What potent sulfur is, going by the water on it and what is under it.
fn sulfur_state(here: &Here<'_>, pos: Pos, state: u16) -> u16 {
    let under = add(pos, (0, -1, 0));
    let blocks = here.shared.world.blocks();
    let source = here.state(under).is_some_and(|s| blocks.liquid_of(s).is_none() || blocks.property(s, "level").is_none_or(|l| l == "0"));
    let now = blocks.property(state, "potent_sulfur_state").unwrap_or("dry");
    let kind = if !water_source(here, add(pos, (0, 1, 0))) {
        "dry"
    } else if source && here.tagged(under, "causes_continuous_geyser_eruptions") {
        "continuous"
    } else if source && here.tagged(under, "causes_periodic_geyser_eruptions") {
        if now == "erupting" { now } else { "dormant" }
    } else {
        "wet"
    };
    here.with(state, &[("potent_sulfur_state", kind)])
}

fn turn_geyser(shared: &Shared, pos: Pos, state: u16) {
    let kind = shared.world.blocks().property(state, "potent_sulfur_state").unwrap_or("dry");
    let _ = shared.edit_block(pos, state);
    if matches!(kind, "erupting" | "continuous") {
        let block = crate::statistics::block_id(state).unwrap_or(0);
        shared.players.broadcast_near(frame(&titan_protocol::packets::play::BlockEvent { pos, action: 0, param: 0, block }), pos.0, pos.2);
        sound(shared, if kind == "continuous" { "block.potent_sulfur.geyser_continuous_eruption" } else { "block.potent_sulfur.geyser_eruption" }, pos, 1.0, 1.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put(shared: &Shared, p: Pos, what: &str) {
        shared.edit_block(p, shared.world.blocks().parse_state(what).unwrap()).unwrap();
    }

    fn pass(shared: &Shared, ticks: i64) {
        for _ in 0..ticks {
            let now = shared.advance_world();
            shared.run_scheduled(now);
        }
    }

    #[test]
    fn coral_dies_out_of_water_and_eggs_hatch() {
        let shared = crate::mobs::tests::flat_with_a_player();
        let here = Here { shared: &shared };
        put(&shared, (3, -60, 3), "tube_coral_block");
        put(&shared, (5, -60, 5), "fire_coral[waterlogged=false]");
        put(&shared, (7, -61, 7), "brain_coral[waterlogged=true]");
        put(&shared, (9, -60, 3), "sniffer_egg");
        put(&shared, (12, -61, 12), "water");
        put(&shared, (12, -60, 12), "frogspawn");
        pass(&shared, 101);
        assert_eq!((here.name((3, -60, 3)), here.name((5, -60, 5)), here.name((7, -61, 7))), ("dead_tube_coral_block", "dead_fire_coral", "brain_coral"));
        pass(&shared, 12_100);
        assert_eq!(here.name((12, -60, 12)), "air");
        let tadpoles = shared.mobs.nearby((12.5, -60.5, 12.5), 3.0).len();
        assert!((2..=5).contains(&tadpoles), "{tadpoles}");
        assert_eq!(here.name((9, -60, 3)), "sniffer_egg");
        pass(&shared, 13_000);
        assert_eq!(here.name((9, -60, 3)), "air");
        assert_eq!(shared.mobs.nearby((9.5, -60.0, 3.5), 3.0)[0].1, "sniffer");
    }

    #[test]
    fn leaves_tip_ice_cracks_and_geysers_blow() {
        let shared = crate::mobs::tests::flat_with_a_player();
        let here = Here { shared: &shared };
        let tilt = || here.state((3, -60, 3)).and_then(|s| shared.world.blocks().property(s, "tilt")).unwrap_or("");
        put(&shared, (3, -61, 3), "clay");
        put(&shared, (3, -60, 3), "big_dripleaf");
        stood_on(&shared, (3.5, -60.0 + 0.9375, 3.5), None);
        assert_eq!(tilt(), "unstable");
        pass(&shared, 21);
        assert_eq!(tilt(), "full");
        pass(&shared, 101);
        assert_eq!(tilt(), "none");
        put(&shared, (6, -60, 6), "brittle_ice");
        for _ in 0..4 {
            stood_on(&shared, (6.5, -59.0, 6.5), None);
            pass(&shared, 25);
        }
        assert_eq!(here.name((6, -60, 6)), "air");
        // Over a magma block potent sulfur blows now and then.
        let kind = || here.state((9, -61, 9)).and_then(|s| shared.world.blocks().property(s, "potent_sulfur_state")).unwrap_or("");
        put(&shared, (9, -61, 9), "potent_sulfur");
        assert_eq!(kind(), "dry");
        put(&shared, (9, -60, 9), "water");
        assert_eq!(kind(), "wet");
        put(&shared, (9, -62, 9), "magma_block");
        assert_eq!(kind(), "dormant");
        for now in 0..20 * 40 {
            shared.geysers.tick(&shared, now);
            if kind() == "erupting" {
                break;
            }
        }
        assert_eq!(kind(), "erupting");
        shared.mobs.summon(&shared, "pig", (9.5, -59.0, 9.5));
        shared.geysers.tick(&shared, 1);
        assert_eq!(shared.mobs.speed_for_tests("pig").map(|v| v > 0.1), Some(true));
    }

    #[test]
    fn eggs_break_one_at_a_time() {
        let shared = crate::script::tests::flat(None);
        let blocks = shared.world.blocks();
        let at = (4, -60, 4);
        let four = blocks.changed(blocks.state_of("turtle_egg").unwrap(), &[("eggs", "4")]);
        shared.edit_block(at, four).unwrap();
        for _ in 0..60 {
            fell_on(&shared, at, Some("zombie"));
            fell_on(&shared, at, Some("turtle"));
        }
        assert_eq!(shared.world.block_at(at.0, at.1, at.2), Some(four));
        let mut seen = Vec::new();
        for _ in 0..200 {
            fell_on(&shared, at, None);
            let left = shared.world.block_at(at.0, at.1, at.2).unwrap();
            seen.push(blocks.property(left, "eggs").map(str::to_owned));
        }
        seen.dedup();
        assert_eq!(seen.last(), Some(&None));
        assert!(seen.contains(&Some("3".to_owned())) && seen.contains(&Some("1".to_owned())), "{seen:?}");
    }
}
