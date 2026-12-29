//! What comes of a death or a blow besides loot: sculk creeping out from a catalyst, the
//! silverfish, slimes, cobwebs and gusts of the infested, oozing, weaving and wind charged,
//! and the silverfish that live in stone.

use std::collections::HashMap;
use std::sync::Mutex;

use super::growing::Here;
use crate::enchant::chance;
use crate::players::frame;
use crate::state::Shared;

type Pos = (i32, i32, i32);
type Spot = (f64, f64, f64);

/// Down, up, north, south, west, east: a side's opposite is its number with the last bit turned.
const SIDES: [Pos; 6] = [(0, -1, 0), (0, 1, 0), (0, 0, -1), (0, 0, 1), (-1, 0, 0), (1, 0, 0)];
const NAMES: [&str; 6] = ["down", "up", "north", "south", "west", "east"];
/// How far a catalyst feels a death.
const FELT: f64 = 8.0;
const MOST_CURSORS: usize = 32;
const MOST_CHARGE: i32 = 1000;
/// What a sensor or shrieker costs a charge.
const GROWTH_COST: i32 = 10;
const DECAY: u32 = 10;
const MORE_DECAY: u32 = 5;
/// How near the catalyst nothing grows, and how far off a charge wastes away.
const BARE: i32 = 4;
const FAR: i32 = 24;

fn add(a: Pos, b: Pos) -> Pos {
    (a.0 + b.0, a.1 + b.1, a.2 + b.2)
}

fn cell(p: Spot) -> Pos {
    (p.0.floor() as i32, p.1.floor() as i32, p.2.floor() as i32)
}

fn centre(p: Pos) -> Spot {
    (f64::from(p.0) + 0.5, f64::from(p.1) + 0.5, f64::from(p.2) + 0.5)
}

fn event(shared: &Shared, event: i32, pos: Pos, data: i32) {
    shared.players.broadcast_near(frame(&titan_protocol::packets::play::LevelEvent { event, pos, data }), pos.0, pos.2);
}

fn shuffled<T>(mut of: Vec<T>) -> Vec<T> {
    for i in (1..of.len()).rev() {
        of.swap(i, chance(i as u32 + 1) as usize);
    }
    of
}

/// One charge creeping through sculk.
#[derive(Debug, Clone)]
struct Cursor {
    at: Pos,
    charge: i32,
    wait: i32,
    decay: i32,
    /// The sides of the vein it stands in, once it has stood in sculk.
    sides: Option<u8>,
}

#[derive(Clone, Copy, PartialEq)]
enum Ground {
    Sculk,
    Vein,
    Other,
}

#[derive(Default)]
pub struct Creeping {
    /// The charges out from each catalyst.
    cursors: Mutex<HashMap<Pos, Vec<Cursor>>>,
    /// Silverfish that were hurt: when they call, and from where.
    calls: Mutex<Vec<(i64, Pos)>>,
}

impl Creeping {
    fn out(&self) -> std::sync::MutexGuard<'_, HashMap<Pos, Vec<Cursor>>> {
        self.cursors.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// A silverfish hurt at a place calls those in the stone round it in a second.
    pub fn call(&self, shared: &Shared, at: Spot) {
        self.calls.lock().unwrap_or_else(|e| e.into_inner()).push((shared.world_ticks() + 20, cell(at)));
    }

    /// A creature died and would have dropped so much experience. True if a catalyst took it.
    pub fn fed(&self, shared: &Shared, at: Spot, experience: u32) -> bool {
        let from = cell(at);
        let far = |p: Pos| {
            let c = centre(p);
            ((c.0 - at.0).powi(2) + (c.1 - at.1).powi(2) + (c.2 - at.2).powi(2)).sqrt()
        };
        let mut found = Vec::new();
        for cx in (from.0 - 8) >> 4..=(from.0 + 8) >> 4 {
            for cz in (from.2 - 8) >> 4..=(from.2 + 8) >> 4 {
                if shared.world.is_resident(cx, cz) {
                    found.extend(shared.world.find_in_chunk(cx, cz, |n| n == "sculk_catalyst").into_iter().filter(|p| far(*p) <= FELT));
                }
            }
        }
        let Some(catalyst) = found.into_iter().min_by(|a, b| far(*a).total_cmp(&far(*b))) else { return false };
        let start = cell((at.0, at.1 + 0.5, at.2));
        let mut left = experience as i32;
        {
            let mut out = self.out();
            let cursors = out.entry(catalyst).or_default();
            while left > 0 && cursors.len() < MOST_CURSORS {
                let charge = left.min(MOST_CHARGE);
                cursors.push(Cursor { at: start, charge, wait: 0, decay: 1, sides: None });
                left -= charge;
            }
        }
        let here = Here { shared };
        if let Some(state) = here.state(catalyst) {
            here.set(catalyst, here.with(state, &[("bloom", "true")]));
            shared.schedule(8, catalyst);
        }
        let top = centre(catalyst);
        crate::particles::show(shared, "sculk_soul", (top.0, top.1 + 0.65, top.2), (0.2, 0.0, 0.2), 0.0, 2);
        crate::redstone::sound(shared, "block.sculk_catalyst.bloom", catalyst, 2.0, 0.6 + chance(1000) as f32 / 2500.0);
        true
    }

    pub fn tick(&self, shared: &Shared, now: i64) {
        let due: Vec<Pos> = {
            let mut calls = self.calls.lock().unwrap_or_else(|e| e.into_inner());
            let due = calls.iter().filter(|c| c.0 <= now).map(|c| c.1).collect();
            calls.retain(|c| c.0 > now);
            due
        };
        for from in due {
            wake(shared, from);
        }
        let all = std::mem::take(&mut *self.out());
        if all.is_empty() {
            return;
        }
        let mut kept = HashMap::new();
        for (catalyst, cursors) in all {
            // (A charge does not go on without its catalyst, and waits while nobody is near.)
            if !shared.world.is_resident(catalyst.0 >> 4, catalyst.2 >> 4) {
                kept.insert(catalyst, cursors);
            } else if (Here { shared }).name(catalyst) == "sculk_catalyst" {
                let left = Creep { here: Here { shared }, from: catalyst }.step(cursors);
                if !left.is_empty() {
                    kept.insert(catalyst, left);
                }
            }
        }
        let mut out = self.out();
        for (catalyst, cursors) in kept {
            out.entry(catalyst).or_default().extend(cursors);
        }
    }
}

struct Creep<'a> {
    here: Here<'a>,
    from: Pos,
}

impl Creep<'_> {
    /// Every charge goes on a step (`SculkSpreader.updateCursors`).
    fn step(&self, cursors: Vec<Cursor>) -> Vec<Cursor> {
        let shared = self.here.shared;
        let mut left: Vec<Cursor> = Vec::new();
        for mut c in cursors {
            if !shared.world.is_resident(c.at.0 >> 4, c.at.2 >> 4) {
                left.push(c);
                continue;
            }
            self.creep(&mut c);
            if c.charge <= 0 {
                event(shared, 3006, c.at, 0);
                continue;
            }
            match left.iter_mut().find(|o| o.at == c.at && o.charge + c.charge <= MOST_CHARGE) {
                Some(other) => {
                    other.charge += c.charge;
                    other.wait = other.wait.min(c.wait);
                }
                None => left.push(c),
            }
        }
        for c in left.iter().filter(|c| c.wait == 1) {
            if let Some(sides) = c.sides {
                let motes = (f64::from(c.charge).ln_1p() / 2.3) as i32 + 1;
                event(shared, 3006, c.at, (motes << 6) + i32::from(sides));
            }
        }
        left
    }

    fn ground(&self, state: u16) -> Ground {
        match self.here.shared.world.blocks().name_of(state) {
            "sculk" => Ground::Sculk,
            "sculk_vein" => Ground::Vein,
            _ => Ground::Other,
        }
    }

    fn at(&self, p: Pos) -> u16 {
        self.here.state(p).unwrap_or(0)
    }

    /// The sides a vein is on, by bit.
    fn sides(&self, state: u16) -> u8 {
        let blocks = self.here.shared.world.blocks();
        if blocks.name_of(state) != "sculk_vein" {
            return 0;
        }
        (0..6).filter(|d| blocks.property(state, NAMES[*d]) == Some("true")).fold(0, |m, d| m | 1 << d)
    }

    fn vein(&self, sides: u8, wet: bool) -> u16 {
        let flag = |on: bool| if on { "true" } else { "false" };
        let mut set: Vec<(&str, &str)> = (0..6).map(|d| (NAMES[d], flag(sides & 1 << d != 0))).collect();
        set.push(("waterlogged", flag(wet)));
        self.here.with(self.here.plain("sculk_vein"), &set)
    }

    fn wet(&self, p: Pos) -> bool {
        crate::fluid::holds_water(self.here.shared.world.blocks(), self.at(p))
    }

    /// Whether the side of a block that looks to `d` is whole.
    fn whole(&self, p: Pos, d: usize) -> bool {
        self.here.state(p).is_some_and(|s| !self.here.shared.world.blocks().is_air(s) && crate::physics::face_full(s, SIDES[d]))
    }

    /// `ChargeCursor.update`.
    fn creep(&self, c: &mut Cursor) {
        if c.wait > 0 {
            c.wait -= 1;
            return;
        }
        let mut state = self.at(c.at);
        let mut ground = self.ground(state);
        if self.spread(ground, c.at, state, c.sides) {
            if ground != Ground::Sculk {
                state = self.at(c.at);
                ground = self.ground(state);
            }
            crate::redstone::sound(self.here.shared, "block.sculk.spread", c.at, 1.0, 1.0);
        }
        c.charge = self.spend(ground, c);
        if c.charge <= 0 {
            self.leave(ground, state, c.at);
            return;
        }
        if let Some(to) = self.next(c.at) {
            self.leave(ground, state, c.at);
            c.at = to;
            state = self.at(to);
        }
        if self.ground(state) != Ground::Other {
            c.sides = Some(self.sides(state));
        }
        c.decay = if ground == Ground::Other { (c.decay - 1).max(0) } else { 1 };
        c.wait = 1;
    }

    fn spread(&self, ground: Ground, p: Pos, state: u16, sides: Option<u8>) -> bool {
        if ground != Ground::Other {
            return self.spread_all(p, state, false);
        }
        match sides {
            None => self.spread_all(p, state, true),
            Some(0) => self.spread_all(p, state, false),
            Some(sides) => {
                let blocks = self.here.shared.world.blocks();
                let open = blocks.is_air(state) || blocks.liquid_of(state).is_some() && self.wet(p);
                let held = (0..6).filter(|d| sides & 1 << d != 0 && self.whole(add(p, SIDES[*d]), d ^ 1)).fold(0, |m, d| m | 1 << d);
                if open && held != 0 {
                    self.here.set(p, self.vein(held, self.wet(p)));
                }
                open && held != 0
            }
        }
    }

    /// Veins go out from every side of a block toward every other (`MultifaceSpreader.spreadAll`).
    fn spread_all(&self, p: Pos, state: u16, same_place: bool) -> bool {
        let own = (self.ground(state) == Ground::Vein).then(|| self.sides(state));
        let mut spread = false;
        for (side, way) in SIDES.into_iter().enumerate() {
            if own.is_some_and(|m| m & 1 << side == 0) {
                continue;
            }
            for (toward, to) in SIDES.into_iter().enumerate() {
                if toward / 2 == side / 2 || own.is_some_and(|m| m & 1 << toward != 0) {
                    continue;
                }
                let beside = add(p, to);
                let ways = [(p, toward), (beside, side), (add(beside, way), toward ^ 1)];
                let Some(&(at, on)) = ways[..if same_place { 1 } else { 3 }].iter().find(|(at, on)| self.takes_vein(p, *at, *on)) else { continue };
                let old = self.at(at);
                self.here.set(at, self.vein(self.sides(old) | 1 << on, self.wet(at)));
                spread = true;
            }
        }
        spread
    }

    /// Whether a vein can come from `from` to the side `on` of `at`.
    fn takes_vein(&self, from: Pos, at: Pos, on: usize) -> bool {
        let Some(old) = self.here.state(at) else { return false };
        let against = add(at, SIDES[on]);
        if matches!(self.here.name(against), "sculk" | "sculk_catalyst" | "moving_piston") {
            return false;
        }
        let far = (from.0 - at.0).abs() + (from.1 - at.1).abs() + (from.2 - at.2).abs();
        if far == 2 && self.whole(add(from, SIDES[on ^ 1]), on) {
            return false;
        }
        let blocks = self.here.shared.world.blocks();
        let name = blocks.name_of(old);
        let water = blocks.liquid_of(old).is_some() && self.wet(at) && blocks.property(old, "level").is_none_or(|l| l == "0");
        if name.ends_with("fire") || name == "lava" || blocks.liquid_of(old).is_some() && !water {
            return false;
        }
        let open = blocks.is_air(old) || name == "sculk_vein" || water || crate::building::replaceable(name);
        open && self.sides(old) & 1 << on == 0 && self.whole(against, on ^ 1)
    }

    /// A charge moves on: a vein lets go of the sculk it was on.
    fn leave(&self, ground: Ground, state: u16, p: Pos) {
        if ground != Ground::Vein {
            return;
        }
        let kept = (0..6).filter(|d| self.sides(state) & 1 << d != 0 && self.here.name(add(p, SIDES[*d])) != "sculk").fold(0u8, |m, d| m | 1 << d);
        let wet = self.wet(p);
        let new = if kept != 0 { self.vein(kept, wet) } else if wet { self.here.plain("water") } else { 0 };
        self.here.set(p, new);
    }

    /// What a charge has left after a step (`attemptUseCharge`).
    fn spend(&self, ground: Ground, c: &Cursor) -> i32 {
        match ground {
            Ground::Other => if c.decay > 0 { c.charge } else { 0 },
            Ground::Vein => {
                if self.turn_to_sculk(c.at) {
                    c.charge - 1
                } else if chance(DECAY) == 0 {
                    (c.charge as f32 * 0.5).floor() as i32
                } else {
                    c.charge
                }
            }
            Ground::Sculk => {
                if chance(DECAY) != 0 {
                    return c.charge;
                }
                let d = (c.at.0 - self.from.0, c.at.1 - self.from.1, c.at.2 - self.from.2);
                let far = f64::from(d.0 * d.0 + d.1 * d.1 + d.2 * d.2).sqrt();
                let near = far < f64::from(BARE);
                if near || !self.may_grow(c.at) {
                    if chance(MORE_DECAY) != 0 {
                        return c.charge;
                    }
                    let out = (far - f64::from(BARE)).powi(2) / f64::from((FAR - BARE).pow(2));
                    return c.charge - if near { 1 } else { ((f64::from(c.charge) * out.min(1.0) * 0.5) as i32).max(1) };
                }
                if (chance(GROWTH_COST as u32) as i32) < c.charge {
                    let above = add(c.at, SIDES[1]);
                    let kind = if chance(11) == 0 { "sculk_shrieker" } else { "sculk_sensor" };
                    let wet = if self.wet(above) { "true" } else { "false" };
                    self.here.set(above, self.here.with(self.here.plain(kind), &[("waterlogged", wet)]));
                    crate::redstone::sound(self.here.shared, &format!("block.{kind}.place"), c.at, 1.0, 1.0);
                    self.here.shared.sculk.look_again(above);
                }
                (c.charge - GROWTH_COST).max(0)
            }
        }
    }

    /// Room above, and no more than two sensors or shriekers about.
    fn may_grow(&self, p: Pos) -> bool {
        let above = self.at(add(p, SIDES[1]));
        let blocks = self.here.shared.world.blocks();
        if !(blocks.is_air(above) || blocks.name_of(above) == "water" && blocks.property(above, "level") == Some("0")) {
            return false;
        }
        let round = (-4..=4).flat_map(|x| (0..=2).flat_map(move |y| (-4..=4).map(move |z| (x, y, z))));
        round.filter(|d| self.here.tagged(add(p, *d), "sculk_growth_inhibitors")).take(3).count() <= 2
    }

    /// One of the blocks a vein is on turns to sculk (`SculkVeinBlock.attemptPlaceSculk`).
    fn turn_to_sculk(&self, p: Pos) -> bool {
        let sides = self.sides(self.at(p));
        for d in shuffled((0..6).collect::<Vec<usize>>()) {
            let on = add(p, SIDES[d]);
            if sides & 1 << d == 0 || !self.here.tagged(on, "sculk_replaceable") {
                continue;
            }
            let sculk = self.here.plain("sculk");
            self.here.set(on, sculk);
            crate::redstone::sound(self.here.shared, "block.sculk.spread", on, 1.0, 1.0);
            self.spread_all(on, sculk, false);
            for side in (0..6).filter(|s| *s != d ^ 1) {
                let beside = add(on, SIDES[side]);
                let state = self.at(beside);
                self.leave(self.ground(state), state, beside);
            }
            return true;
        }
        false
    }

    /// Where a charge goes: the first vein beside it with something to turn, else any sculk.
    fn next(&self, p: Pos) -> Option<Pos> {
        let mut round = Vec::with_capacity(18);
        for x in -1..=1 {
            for y in -1..=1 {
                for z in -1..=1 {
                    if (x == 0 || y == 0 || z == 0) && (x, y, z) != (0, 0, 0) {
                        round.push((x, y, z));
                    }
                }
            }
        }
        let mut chosen = None;
        for d in shuffled(round) {
            let to = add(p, d);
            let state = self.at(to);
            if self.ground(state) == Ground::Other || !self.open_way(p, d) {
                continue;
            }
            chosen = Some(to);
            let sides = self.sides(state);
            if (0..6).any(|s| sides & 1 << s != 0 && self.here.tagged(add(to, SIDES[s]), "sculk_replaceable")) {
                break;
            }
        }
        chosen
    }

    /// Whether a charge can slip to a neighbour round an edge.
    fn open_way(&self, p: Pos, d: Pos) -> bool {
        if d.0.abs() + d.1.abs() + d.2.abs() == 1 {
            return true;
        }
        let ways = [(d.0, 4), (d.1, 0), (d.2, 2)];
        ways.iter().filter(|w| w.0 != 0).any(|(way, side)| {
            let side = side + usize::from(*way > 0);
            !self.whole(add(p, SIDES[side]), side ^ 1)
        })
    }
}

/// The silverfish in the stone round a place come out (`SilverfishWakeUpFriendsGoal`).
fn wake(shared: &Shared, from: Pos) {
    let here = Here { shared };
    let out_from = |most: i32| (0..=most).flat_map(|i| if i == 0 { vec![0] } else { vec![i, -i] }).collect::<Vec<_>>();
    for y in out_from(5) {
        for x in out_from(10) {
            for z in out_from(10) {
                let p = add(from, (x, y, z));
                let Some(state) = here.state(p) else { continue };
                let name = shared.world.blocks().name_of(state);
                if !name.starts_with("infested_") {
                    continue;
                }
                if shared.rules.on(crate::gamerules::rule::MOB_GRIEFING) {
                    crate::building::smash(shared, p, state);
                } else if let Some(host) = crate::hands::like(shared, name.trim_start_matches("infested_"), state) {
                    here.set(p, host);
                }
                if chance(2) == 0 {
                    return;
                }
            }
        }
    }
}

/// An infested block was broken: out comes its silverfish, unless the tool took it whole.
pub fn broken_open(shared: &Shared, pos: Pos, name: &str, tool: Option<&crate::menu::Stack>) {
    if !name.starts_with("infested_") || !shared.rules.on(crate::gamerules::rule::BLOCK_DROPS) || tool.is_some_and(|t| crate::enchant::level(t, "silk_touch") > 0) {
        return;
    }
    let at = (f64::from(pos.0) + 0.5, f64::from(pos.1), f64::from(pos.2) + 0.5);
    shared.mobs.summon(shared, "silverfish", at);
    crate::particles::show(shared, "poof", (at.0, at.1 + 0.15, at.2), (0.2, 0.15, 0.2), 0.02, 20);
}

/// The block beside it a silverfish is about to creep into, and what that becomes.
pub fn hides(shared: &Shared, at: Spot) -> Option<(Pos, u16)> {
    if chance(10) != 0 || !shared.rules.on(crate::gamerules::rule::MOB_GRIEFING) {
        return None;
    }
    let here = Here { shared };
    let p = add(cell((at.0, at.1 + 0.5, at.2)), SIDES[chance(6) as usize]);
    let state = here.state(p)?;
    Some((p, crate::hands::like(shared, &format!("infested_{}", here.name(p)), state)?))
}

/// A silverfish creeps into the block at `spot`, and is gone.
pub fn hid(shared: &Shared, id: i32, at: Spot, spot: Pos, new: u16) {
    if shared.edit_block(spot, new).unwrap_or(false) {
        crate::particles::show(shared, "poof", (at.0, at.1 + 0.15, at.2), (0.2, 0.15, 0.2), 0.02, 20);
        shared.mobs.despawn(shared, id);
    }
}

/// One that is infested was hurt: now and then silverfish fall off it.
pub fn hurt(shared: &Shared, effects: &[crate::effects::Effect], at: Spot, height: f64, kind: &str) {
    let infested = crate::effects::effect_id("infested");
    if !effects.iter().any(|e| Some(e.id) == infested) || kind == "silverfish" || chance(10) != 0 {
        return;
    }
    for _ in 0..1 + chance(2) {
        shared.mobs.summon(shared, "silverfish", (at.0, at.1 + height / 2.0, at.2));
        crate::redstone::sound(shared, "entity.silverfish.hurt", cell(at), 1.0, 1.0);
    }
}

/// One died with effects on it that do something then.
pub fn died(shared: &Shared, effects: &[crate::effects::Effect], at: Spot, height: f64, player: bool) {
    let has = |name: &str| crate::effects::effect_id(name).is_some_and(|id| effects.iter().any(|e| e.id == id));
    if has("oozing") {
        // No more slimes than may crowd together.
        let most = shared.rules.number(crate::gamerules::rule::MAX_ENTITY_CRAMMING);
        let about = shared.mobs.nearby(at, 3.0).iter().filter(|m| m.1 == "slime").count() as i32;
        for _ in 0..if most < 1 { 2 } else { (most - about).clamp(0, 2) } {
            shared.mobs.summon_slime(shared, (at.0, at.1 + 0.5, at.2), 2);
        }
    }
    if has("weaving") && (player || shared.rules.on(crate::gamerules::rule::MOB_GRIEFING)) {
        let here = Here { shared };
        let blocks = shared.world.blocks();
        let mut left = 2 + chance(2);
        for _ in 0..15 {
            let p = add(cell(at), (chance(3) as i32 - 1, chance(3) as i32 - 1, chance(3) as i32 - 1));
            let under = add(p, SIDES[0]);
            let open = here.state(p).is_some_and(|s| blocks.is_air(s) || blocks.liquid_of(s).is_some() || crate::building::replaceable(blocks.name_of(s)));
            let firm = here.state(under).is_some_and(|s| crate::support::sturdy(s, SIDES[1]));
            if left > 0 && open && firm {
                here.set(p, here.plain("cobweb"));
                event(shared, 3018, p, 0);
                left -= 1;
            }
        }
    }
    if has("wind_charged") {
        crate::explosion::burst(shared, (at.0, at.1 + height / 2.0, at.2), 3.0 + chance(1000) as f32 / 500.0, &crate::explosion::Burst::of_wind(1.0, "entity.breeze.wind_burst"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put(shared: &Shared, p: Pos, what: &str) {
        shared.edit_block(p, shared.world.blocks().parse_state(what).unwrap()).unwrap();
    }

    #[test]
    fn sculk_creeps_out_from_a_catalyst_that_felt_a_death() {
        let shared = crate::mobs::tests::flat_with_a_player();
        for x in 0..12 {
            for z in 0..12 {
                put(&shared, (x, -61, z), "stone");
            }
        }
        assert!(!shared.creeping.fed(&shared, (5.5, -60.0, 5.5), 5), "no catalyst about");
        put(&shared, (3, -61, 3), "sculk_catalyst");
        assert!(shared.creeping.fed(&shared, (5.5, -60.0, 5.5), 40));
        assert_eq!(shared.world.blocks().property(shared.world.block_at(3, -61, 3).unwrap(), "bloom"), Some("true"));
        for now in 0..2000 {
            shared.creeping.tick(&shared, now);
        }
        let here = Here { shared: &shared };
        let count = |name: &str| (0..12).flat_map(|x| (0..12).flat_map(move |z| (-62..=-59).map(move |y| (x, y, z)))).filter(|p| here.name(*p) == name).count();
        assert!(count("sculk") >= 5, "{} sculk", count("sculk"));
        assert!(count("sculk_vein") >= 3, "{} veins", count("sculk_vein"));
        assert!(shared.creeping.out().is_empty(), "the charges run out: {:?}", shared.creeping.out());
    }

    #[test]
    fn what_a_death_leaves_goes_by_the_effects_on_the_dead() {
        let shared = crate::mobs::tests::flat_with_a_player();
        let under = |name: &str| [crate::effects::Effect { id: crate::effects::effect_id(name).unwrap(), amplifier: 0, ticks: 100, how: 0 }];
        let at = (5.5, -60.0, 5.5);
        died(&shared, &under("oozing"), at, 1.0, false);
        assert_eq!(shared.mobs.nearby(at, 2.0).iter().filter(|m| m.1 == "slime").count(), 2);
        died(&shared, &under("weaving"), at, 1.0, false);
        let here = Here { shared: &shared };
        assert!((4..=6).any(|x| (4..=6).any(|z| here.name((x, -60, z)) == "cobweb")));
        // An infested block lets its silverfish out, but not to a tool with silk touch.
        broken_open(&shared, (9, -60, 9), "infested_stone", None);
        assert_eq!(shared.mobs.nearby((9.5, -60.0, 9.5), 1.0).iter().filter(|m| m.1 == "silverfish").count(), 1);
        put(&shared, (8, -60, 9), "stone");
        let (spot, new) = (0..2000).find_map(|_| hides(&shared, (9.5, -60.0, 9.5))).unwrap();
        hid(&shared, -1, (9.5, -60.0, 9.5), spot, new);
        shared.rules.set("mob_griefing", "true").unwrap();
        wake(&shared, (9, -60, 9));
        assert_eq!(here.name((8, -60, 9)), "air");
    }
}
