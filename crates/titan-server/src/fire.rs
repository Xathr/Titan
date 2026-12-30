//! Fire: it burns on what will burn, eats it away, and jumps to what is near
//! until there is nothing left or the rain puts it out.
//!
//! How likely each block is to catch and to burn away, and how the odds
//! change as a fire ages, are the game's (`data/flammable.txt`).

use std::sync::OnceLock;

use crate::enchant::chance;
use crate::state::Shared;
use crate::weather::rain_on;

type Pos = (i32, i32, i32);

const SIDES: [(Pos, &str); 6] = [((0, -1, 0), "down"), ((0, 1, 0), "up"), ((0, 0, -1), "north"), ((0, 0, 1), "south"), ((-1, 0, 0), "west"), ((1, 0, 0), "east")];

/// How a block burns: how easily it catches, how fast it is eaten, and whether lava sets it alight.
#[derive(Clone, Copy, Default)]
struct Burns {
    catches: u8,
    eaten: u8,
    by_lava: bool,
}

fn burning(state: u16) -> Burns {
    static ALL: OnceLock<Vec<Burns>> = OnceLock::new();
    let all = ALL.get_or_init(|| {
        let odds: std::collections::HashMap<&str, Burns> = include_str!("../data/flammable.txt")
            .lines()
            .filter_map(|l| {
                let mut w = l.split(' ');
                Some((w.next()?, Burns { catches: w.next()?.parse().ok()?, eaten: w.next()?.parse().ok()?, by_lava: w.next()? == "1" }))
            })
            .collect();
        let states = crate::anvil::States::get();
        let of = |s: u16| {
            let b = odds.get(states.name(s)).copied().unwrap_or_default();
            // With water round it nothing burns (though lava's heat does not ask).
            if states.property(s, "waterlogged") == Some("true") { Burns { by_lava: b.by_lava, ..Burns::default() } } else { b }
        };
        (0..states.count()).map(of).collect()
    });
    all.get(usize::from(state)).copied().unwrap_or_default()
}

/// Whether a block state is fire (soul fire needs no looking after).
pub fn burns(state: u16) -> bool {
    static FIRE: OnceLock<(u16, u16)> = OnceLock::new();
    let (first, last) = *FIRE.get_or_init(|| {
        let states = crate::anvil::States::get();
        let all = |s: &u16| states.name(*s) == "fire";
        let first = (0..states.count()).find(all).unwrap_or(0);
        (first, (first..states.count()).take_while(all).last().unwrap_or(0))
    });
    (first..=last).contains(&state)
}

fn at(shared: &Shared, p: Pos) -> Option<u16> {
    shared.world.block_at_resident(p.0, p.1, p.2)
}

fn near(p: Pos, d: Pos) -> Pos {
    (p.0 + d.0, p.1 + d.1, p.2 + d.2)
}

/// Whether fire at `pos` would have something to stand on.
fn has_floor(shared: &Shared, pos: Pos) -> bool {
    at(shared, near(pos, (0, -1, 0))).is_some_and(|s| crate::support::sturdy(s, (0, 1, 0)))
}

/// Whether something next to `pos` would burn.
fn has_fuel(shared: &Shared, pos: Pos) -> bool {
    SIDES.iter().any(|(d, _)| at(shared, near(pos, *d)).is_some_and(|s| burning(s).catches > 0))
}

/// The fire that would burn at `pos`: soul fire on soul sand, fire on whatever holds it, or
/// fire clinging to what burns beside it. Nothing if it has neither.
fn fire_for(shared: &Shared, pos: Pos) -> Option<u16> {
    let blocks = shared.world.blocks();
    let below = at(shared, near(pos, (0, -1, 0)));
    if below.is_some_and(|s| matches!(blocks.name_of(s), "soul_sand" | "soul_soil")) {
        return blocks.state_of("soul_fire");
    }
    let fire = blocks.state_of("fire")?;
    if has_floor(shared, pos) || below.is_some_and(|s| burning(s).catches > 0) {
        return Some(fire);
    }
    let sides: Vec<(&str, &str)> = SIDES.iter().filter(|(d, side)| *side != "down" && at(shared, near(pos, *d)).is_some_and(|s| burning(s).catches > 0)).map(|(_, side)| (*side, "true")).collect();
    (!sides.is_empty()).then(|| blocks.changed(fire, &sides))
}

/// Puts fire in an empty spot, if it can burn there. `cause` is what lit it, as plugins know it.
pub fn put(shared: &Shared, pos: Pos, cause: &str) -> bool {
    at(shared, pos).is_some_and(|s| shared.world.blocks().is_air(s)) && fire_for(shared, pos).is_some_and(|f| !crate::java::ignited(shared.dim, cause, pos, pos, None) && shared.edit_block(pos, f).unwrap_or(false))
}

/// Lights `pos`: in a frame of obsidian that opens a portal, elsewhere it puts fire there.
pub fn light(shared: &Shared, pos: Pos, cause: &str, who: Option<uuid::Uuid>) -> bool {
    if !at(shared, pos).is_some_and(|s| shared.world.blocks().is_air(s)) || crate::java::ignited(shared.dim, cause, pos, pos, who) {
        return false;
    }
    crate::portal::light(shared, pos) || fire_for(shared, pos).is_some_and(|f| shared.edit_block(pos, f).unwrap_or(false))
}

/// Fire has come to be at `pos`, by whatever way: in a frame of obsidian it opens a portal, and
/// where nothing holds it, it is gone at once (`BaseFireBlock.onPlace`).
pub fn lit(shared: &Shared, pos: Pos, state: u16) {
    if at(shared, pos) != Some(state) || crate::portal::light(shared, pos) {
        return;
    }
    let soul = !burns(state);
    if fire_for(shared, pos).is_none_or(|f| soul && burns(f)) {
        let _ = shared.edit_block(pos, 0);
    }
}

/// Flint and steel or a fire charge used on the `face` of the block at `clicked`.
pub fn ignite(shared: &Shared, held: &str, clicked: Pos, face: u8, who: Option<uuid::Uuid>) -> bool {
    if !matches!(held, "flint_and_steel" | "fire_charge") {
        return false;
    }
    let Some(d) = titan_protocol::packets::play::face_offset(face) else { return false };
    let blocks = shared.world.blocks();
    let state = shared.world.block_at(clicked.0, clicked.1, clicked.2).unwrap_or(0);
    let name = blocks.name_of(state);
    // A campfire or candle that is out is lit itself.
    let relit = (name.ends_with("campfire") || name.ends_with("candle") || name.ends_with("candle_cake")) && blocks.property(state, "lit") == Some("false") && blocks.property(state, "waterlogged") != Some("true");
    if relit {
        if crate::java::ignited(shared.dim, "FLINT_AND_STEEL", clicked, clicked, who) {
            return false;
        }
        let _ = shared.edit_block(clicked, blocks.changed(state, &[("lit", "true")]));
    }
    if relit || light(shared, (clicked.0 + d.0, clicked.1 + d.1, clicked.2 + d.2), "FLINT_AND_STEEL", who) {
        if let Some(sound) = crate::sounds::id("item.flintandsteel.use") {
            let at = (f64::from(clicked.0) + 0.5, f64::from(clicked.1) + 0.5, f64::from(clicked.2) + 0.5);
            shared.players.broadcast_near(crate::players::frame(&titan_protocol::packets::play::Sound { sound, source: titan_protocol::packets::play::sound_source::BLOCKS, pos: at, volume: 1.0, pitch: 1.0 }), clicked.0, clicked.2);
        }
    }
    true
}

/// Whether fire may move at `pos`: with someone near enough (`fire_spread_radius_around_player`).
pub fn may_spread(shared: &Shared, pos: Pos) -> bool {
    let radius = shared.rules.number(crate::gamerules::rule::FIRE_SPREAD_RADIUS);
    let reach = f64::from(radius).powi(2);
    radius == -1 || shared.players.lively().iter().any(|p| (p.0 - f64::from(pos.0) - 0.5).powi(2) + (p.1 - f64::from(pos.1) - 0.5).powi(2) + (p.2 - f64::from(pos.2) - 0.5).powi(2) < reach)
}

/// A block changed at `pos`: new fire there will need looking after, and fire beside it may
/// have lost what it burnt on or gained something to cling to.
pub fn neighbour_changed(shared: &Shared, pos: Pos, state: u16) {
    if burns(state) {
        shared.schedule(30 + i64::from(chance(10)), pos);
    }
    for (d, _) in SIDES {
        let p = near(pos, d);
        let Some(fire) = at(shared, p).filter(|s| burns(*s)) else { continue };
        let blocks = shared.world.blocks();
        let age = blocks.property(fire, "age").unwrap_or("0");
        let next = if has_floor(shared, p) || has_fuel(shared, p) { fire_for(shared, p).map_or(0, |f| blocks.changed(f, &[("age", age)])) } else { 0 };
        if next != fire {
            let _ = shared.edit_block(p, next);
        }
    }
}

/// Whether rain falls on a place or right beside it.
fn near_rain(shared: &Shared, pos: Pos) -> bool {
    shared.raining() && [(0, 0, 0), (-1, 0, 0), (1, 0, 0), (0, 0, -1), (0, 0, 1)].iter().any(|d| rain_on(shared, near(pos, *d)))
}

/// Fire of an age at `pos`, or soul fire.
fn aged(shared: &Shared, pos: Pos, age: u32) -> Option<u16> {
    let blocks = shared.world.blocks();
    // With nothing round it to say how, it burns as on the ground.
    let fire = fire_for(shared, pos).or_else(|| blocks.state_of("fire"))?;
    Some(blocks.changed(fire, &[("age", &age.to_string())]))
}

/// A fire's turn: it ages, may go out, eats at what it touches and jumps to what is near.
pub fn tick(shared: &Shared, pos: Pos, state: u16) {
    shared.schedule(30 + i64::from(chance(10)), pos);
    if !may_spread(shared, pos) {
        return;
    }
    let blocks = shared.world.blocks();
    let floor = has_floor(shared, pos);
    let out = || {
        let _ = shared.edit_block(pos, 0);
    };
    if !floor && !has_fuel(shared, pos) {
        return out();
    }
    let below = at(shared, near(pos, (0, -1, 0)));
    let forever = below.is_some_and(|s| crate::environment::place(shared).burns_for_ever(blocks.name_of(s)));
    let age: u32 = blocks.property(state, "age").and_then(|a| a.parse().ok()).unwrap_or(0);
    if !forever && near_rain(shared, pos) && f64::from(chance(1000)) < 200.0 + f64::from(age) * 30.0 {
        return out();
    }
    let older = (age + chance(3) / 2).min(15);
    if older != age {
        let _ = shared.edit_block(pos, blocks.changed(state, &[("age", &older.to_string())]));
    }
    if !forever {
        if !has_fuel(shared, pos) {
            if !floor || age > 3 {
                out();
            }
            return;
        }
        if age == 15 && chance(4) == 0 && !below.is_some_and(|s| burning(s).catches > 0) {
            return out();
        }
    }
    let damp = crate::environment::flag_at(shared, "gameplay/increased_fire_burnout", pos);
    let sooner = if damp { 50 } else { 0 };
    for (d, side) in SIDES {
        eat(shared, pos, near(pos, d), if matches!(side, "up" | "down") { 250 } else { 300 } - sooner, age);
    }
    let difficulty = u32::from(shared.rules.difficulty());
    for dx in -1..=1 {
        for dz in -1..=1 {
            for dy in -1..=4 {
                let p = near(pos, (dx, dy, dz));
                if p == pos || !at(shared, p).is_some_and(|s| blocks.is_air(s)) {
                    continue;
                }
                let rate = if dy > 1 { dy as u32 * 100 } else { 100 };
                let catches = SIDES.iter().filter_map(|(d, _)| at(shared, near(p, *d))).map(|s| u32::from(burning(s).catches)).max().unwrap_or(0);
                if catches == 0 {
                    continue;
                }
                let odds = (catches + 40 + difficulty * 7) / (age + 30) / if damp { 2 } else { 1 };
                if odds == 0 || chance(rate) > odds || near_rain(shared, p) {
                    continue;
                }
                if let Some(fire) = aged(shared, p, (age + chance(5) / 4).min(15))
                    && !crate::java::ignited(shared.dim, "SPREAD", p, pos, None)
                {
                    let _ = shared.edit_block(p, fire);
                }
            }
        }
    }
}

/// A block beside a fire may be eaten: fire takes its place, or it is just gone.
fn eat(shared: &Shared, from: Pos, pos: Pos, odds: u32, age: u32) {
    let Some(state) = at(shared, pos) else { return };
    if chance(odds) >= u32::from(burning(state).eaten) || crate::java::ignited(shared.dim, "BURN", pos, from, None) {
        return;
    }
    let fire = if chance(age + 10) < 5 && !rain_on(shared, pos) { aged(shared, pos, (age + chance(5) / 4).min(15)) } else { None };
    let _ = shared.edit_block(pos, fire.unwrap_or(0));
    if shared.world.blocks().name_of(state) == "tnt" && shared.rules.on(crate::gamerules::rule::TNT_EXPLODES) {
        crate::explosion::prime_by(shared, pos, 80, 0, Some("fire"));
    }
}

/// Whether a block stops lava's sparks.
fn in_the_way(name: &str) -> bool {
    static SOLID: OnceLock<std::collections::HashSet<String>> = OnceLock::new();
    SOLID.get_or_init(|| crate::script::game_block_tag("blocks_motion")).contains(name)
}

/// Lava now and then sets light to what is over it or beside it.
pub fn lava_spits(shared: &Shared, pos: Pos) {
    if !may_spread(shared, pos) {
        return;
    }
    let off = || chance(3) as i32 - 1;
    let lights = |p: Pos| at(shared, p).is_some_and(|s| burning(s).by_lava);
    let empty = |p: Pos| at(shared, p).is_some_and(|s| shared.world.blocks().is_air(s));
    let fire = |p: Pos| {
        if let Some(fire) = aged(shared, p, 0)
            && !crate::java::ignited(shared.dim, "LAVA", p, pos, None)
        {
            let _ = shared.edit_block(p, fire);
        }
    };
    let passes = chance(3);
    if passes == 0 {
        for _ in 0..3 {
            let p = near(pos, (off(), 0, off()));
            if empty(near(p, (0, 1, 0))) && lights(p) {
                fire(near(p, (0, 1, 0)));
            }
        }
        return;
    }
    let mut p = pos;
    for _ in 0..passes {
        p = near(p, (off(), 1, off()));
        let Some(state) = at(shared, p) else { return };
        if empty(p) {
            if SIDES.iter().any(|(d, _)| lights(near(p, *d))) {
                return fire(p);
            }
        } else if in_the_way(shared.world.blocks().name_of(state)) {
            return;
        }
    }
}

/// How much standing at `feet` burns a player each half second: fire a little, lava a lot.
pub fn heat(shared: &Shared, feet: Pos) -> f32 {
    let blocks = shared.world.blocks();
    let mut worst: f32 = 0.0;
    for p in [feet, (feet.0, feet.1 + 1, feet.2)] {
        let Some(state) = shared.world.block_at(p.0, p.1, p.2) else { continue };
        if blocks.liquid_of(state).is_some_and(|f| f.0 == crate::fluid::Fluid::Lava) {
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

    fn odds(name: &str) -> (u8, u8) {
        let b = burning(crate::anvil::States::get().default_of(name).unwrap());
        (b.catches, b.eaten)
    }

    #[test]
    fn wood_and_wool_burn_and_stone_does_not() {
        assert_eq!((odds("oak_planks"), odds("oak_log"), odds("white_wool"), odds("tnt")), ((5, 20), (5, 5), (30, 60), (15, 100)));
        assert_eq!((odds("stone"), odds("stone_stairs"), odds("dirt"), odds("chest")), ((0, 0), (0, 0), (0, 0), (0, 0)));
        let states = crate::anvil::States::get();
        let wet = states.with(states.default_of("oak_stairs").unwrap(), &[("waterlogged", "true")]);
        assert_eq!(burning(wet).catches, 0, "not under water");
        assert!(burning(states.default_of("chest").unwrap()).by_lava, "lava sets light round a chest all the same");
        assert!(burns(states.default_of("fire").unwrap()) && !burns(states.default_of("soul_fire").unwrap()));
    }

    #[test]
    fn a_fire_eats_a_wooden_wall_and_goes_out_on_stone_when_left_alone() {
        let shared = crate::script::tests::flat(None);
        let _ = shared.rules.set("fire_spread_radius_around_player", "-1");
        let blocks = shared.world.blocks();
        let (planks, stone) = (blocks.state_of("oak_planks").unwrap(), blocks.state_of("stone").unwrap());
        let mut wall = Vec::new();
        for x in 0..6 {
            for y in -60..-55 {
                wall.push(((x, y, 5), planks));
            }
        }
        wall.push(((20, -61, 5), stone));
        shared.edit_many(&wall);
        assert!(light(&shared, (2, -58, 4), "FLINT_AND_STEEL", None), "it clings to the wall");
        assert_eq!(blocks.property(shared.world.block_at(2, -58, 4).unwrap(), "south"), Some("true"));
        // (One flame alone now and then dies before anything catches; three never all do.)
        assert!(light(&shared, (0, -58, 4), "FLINT_AND_STEEL", None) && light(&shared, (4, -58, 4), "FLINT_AND_STEEL", None));
        assert!(light(&shared, (20, -60, 5), "FLINT_AND_STEEL", None));
        for now in 1..20_000 {
            shared.advance_world();
            shared.run_scheduled(now);
        }
        let left = wall[..30].iter().filter(|(p, _)| shared.world.block_at(p.0, p.1, p.2) == Some(planks)).count();
        assert!(left < 20, "{left} of 30 left");
        assert_eq!(shared.world.block_at(20, -60, 5), Some(0), "nothing to burn");
    }

    #[test]
    fn fire_goes_with_what_held_it_and_stays_on_netherrack() {
        let shared = crate::script::tests::flat(None);
        let _ = shared.rules.set("fire_spread_radius_around_player", "-1");
        let blocks = shared.world.blocks();
        shared.edit_block((0, -58, 0), blocks.state_of("stone").unwrap()).unwrap();
        assert!(light(&shared, (0, -57, 0), "FLINT_AND_STEEL", None));
        shared.edit_block((0, -58, 0), 0).unwrap();
        assert_eq!(shared.world.block_at(0, -57, 0), Some(0));
        shared.edit_block((8, -61, 0), blocks.state_of("netherrack").unwrap()).unwrap();
        shared.edit_block((9, -61, 0), blocks.state_of("soul_sand").unwrap()).unwrap();
        assert!(light(&shared, (8, -60, 0), "FLINT_AND_STEEL", None) && light(&shared, (9, -60, 0), "FLINT_AND_STEEL", None));
        for now in 1..5_000 {
            shared.advance_world();
            shared.run_scheduled(now);
        }
        let name = |x| blocks.name_of(shared.world.block_at(x, -60, 0).unwrap());
        assert_eq!((name(8), name(9)), ("fire", "soul_fire"));
    }
}
