//! Flowing water and lava.
//!
//! Each fluid block has a level: 0 is a source, 1 to 7 are flowing (the higher,
//! the thinner), and 8 is water or lava falling. A block is looked at some
//! ticks after something next to it changes ([`touch`]). It first works out
//! what it should be from its neighbours (a flow dries up when its supply is
//! gone, and two water sources side by side make a third), then pushes fluid
//! down, or if it cannot fall, sideways.

use crate::state::Shared;
use crate::world::WorldBlocks;

type Pos = (i32, i32, i32);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fluid {
    Water,
    Lava,
}

impl Fluid {
    /// Ticks between a change and the fluid next to it reacting: 5 for water
    /// and 30 for lava, or 10 for lava in the nether, as in the game.
    pub fn delay(self, fast: bool) -> i64 {
        match self {
            Self::Water => 5,
            Self::Lava if fast => 10,
            Self::Lava => 30,
        }
    }

    /// How much weaker a flow gets with each block it travels: water reaches 7
    /// blocks from a source, lava 3 (7 in the nether).
    fn drop(self, fast: bool) -> i32 {
        match self {
            Self::Water => 1,
            Self::Lava if fast => 1,
            Self::Lava => 2,
        }
    }
}

/// What the flowing of water and lava needs to know of every block state, worked out once.
struct Flows {
    /// The fluid in it: 0 none, 1 and up water by level, 33 and up lava.
    fluid: Vec<u8>,
    is: Vec<u8>,
}

/// Holds water inside it, or never does but does not let any flow through either (kelp).
const HOLDS: u8 = 1;
/// One of those that can be filled with a source of water.
const FILLS: u8 = 2;
/// Flows wash it away (`washed_away_by_fluids`).
const WASHED: u8 = 4;
/// Solid enough for two sources over it to make a third.
const SOLID: u8 = 8;
const SPONGE: u8 = 16;
/// Water or lava itself, not a block with water in it.
const LIQUID: u8 = 32;
/// Air, or the like.
const AIR: u8 = 64;

fn flows(blocks: &WorldBlocks) -> &'static Flows {
    static OF: std::sync::OnceLock<Flows> = std::sync::OnceLock::new();
    OF.get_or_init(|| {
        let line = include_str!("../data/tags.txt").split("\n[").find(|s| s.starts_with("block]")).and_then(|s| s.lines().find_map(|l| l.strip_prefix("washed_away_by_fluids "))).unwrap_or("");
        let washed: std::collections::HashSet<i32> = line.split(' ').filter_map(|w| w.parse().ok()).collect();
        let n = blocks.states();
        let (mut fluid, mut is) = (Vec::with_capacity(n as usize), Vec::with_capacity(n as usize));
        for s in 0..n as u16 {
            let name = blocks.name_of(s);
            let logged = blocks.property(s, "waterlogged");
            let wet = matches!(name, "seagrass" | "tall_seagrass" | "kelp" | "kelp_plant");
            fluid.push(match blocks.liquid_of(s) {
                Some((Fluid::Water, level)) => 1 + level,
                Some((Fluid::Lava, level)) => 33 + level,
                None => u8::from(logged == Some("true") || wet || name == "bubble_column"),
            });
            let mut bits = 0;
            if logged.is_some() || wet {
                bits |= HOLDS;
            }
            if logged.is_some() && name != "barrier" && !(name.ends_with("_slab") && blocks.property(s, "type") == Some("double")) {
                bits |= FILLS;
            }
            if crate::statistics::block_id(s).is_some_and(|id| washed.contains(&id)) {
                bits |= WASHED;
            }
            let solid = crate::physics::bounds_of(s).is_some_and(|b| {
                let size = [0, 1, 2].map(|i| b.max[i] - b.min[i]);
                size.iter().sum::<f64>() / 3.0 >= 0.729_166_666_666_666_6 || size[1] >= 1.0
            });
            bits |= if solid { SOLID } else { 0 } | if name == "sponge" { SPONGE } else { 0 };
            bits |= if blocks.liquid_of(s).is_some() { LIQUID } else { 0 } | if blocks.is_air(s) { AIR } else { 0 };
            is.push(bits);
        }
        Flows { fluid, is }
    })
}

/// The fluid in a block, by itself or round something, and its level (0 a source, 8 falling).
pub fn inside(blocks: &WorldBlocks, state: u16) -> Option<(Fluid, u8)> {
    match flows(blocks).fluid.get(usize::from(state)).copied().unwrap_or(0) {
        0 => None,
        f @ 1..=32 => Some((Fluid::Water, f - 1)),
        f => Some((Fluid::Lava, f - 33)),
    }
}

/// Whether there is water in a block, by itself or round something.
pub fn holds_water(blocks: &WorldBlocks, state: u16) -> bool {
    inside(blocks, state).is_some_and(|f| f.0 == Fluid::Water)
}

/// What is left where a block is taken away: the water that was round it, or air.
pub fn left_behind(blocks: &WorldBlocks, state: u16) -> u16 {
    if blocks.liquid_of(state).is_none() && holds_water(blocks, state) { blocks.fluid_state(Fluid::Water, 0) } else { 0 }
}

/// Whether a block can be filled with water.
pub fn fills(blocks: &WorldBlocks, state: u16) -> bool {
    flows(blocks).is.get(usize::from(state)).is_some_and(|b| b & FILLS != 0)
}

/// Fills a block that can hold water with it (`placeLiquid`): a campfire or candle goes out.
pub fn fill(shared: &Shared, pos: Pos, state: u16) {
    let blocks = shared.world.blocks();
    if !fills(blocks, state) && blocks.name_of(state) != "barrier" || holds_water(blocks, state) {
        return;
    }
    let name = blocks.name_of(state);
    let burns = (name.ends_with("campfire") || name.ends_with("candle")) && blocks.property(state, "lit") == Some("true");
    if burns {
        let (sound, volume) = if name.ends_with("candle") { ("block.candle.extinguish", 1.0) } else { ("entity.generic.extinguish_fire", 1.0) };
        crate::sounds::play(shared, sound, titan_protocol::packets::play::sound_source::BLOCKS, (f64::from(pos.0) + 0.5, f64::from(pos.1) + 0.5, f64::from(pos.2) + 0.5), volume, 1.0);
    }
    let wet: &[(&str, &str)] = if burns { &[("waterlogged", "true"), ("lit", "false")] } else { &[("waterlogged", "true")] };
    let _ = shared.edit_block(pos, blocks.changed(state, wet));
}

/// How much fluid a block holds, 8 (full) down to 1.
fn strength(level: u8) -> i32 {
    if level == 0 || level >= 8 { 8 } else { 8 - i32::from(level) }
}

const DOWN: Pos = (0, -1, 0);
const UP: Pos = (0, 1, 0);
const SIDES: [Pos; 4] = [(0, 0, -1), (1, 0, 0), (0, 0, 1), (-1, 0, 0)];

fn add(p: Pos, d: Pos) -> Pos {
    (p.0 + d.0, p.1 + d.1, p.2 + d.2)
}

/// Whether a fluid can go from one block into the one a step `d` from it, for all that their
/// shapes leave open (`FlowingFluid.canPassThroughWall`).
fn passes(from: u16, to: u16, d: Pos) -> bool {
    const FULL: [u8; 6] = [0, 0, 0, 64, 64, 64];
    let (a, b) = (crate::physics::boxes_of(from), crate::physics::boxes_of(to));
    if matches!(b, [FULL]) || matches!(a, [FULL]) {
        return false;
    }
    if a.is_empty() && b.is_empty() {
        return true;
    }
    let (axis, ahead) = if d.0 != 0 { (0, d.0 > 0) } else if d.1 != 0 { (1, d.1 > 0) } else { (2, d.2 > 0) };
    let (low, high) = if ahead { (a, b) } else { (b, a) };
    // The parts of each that lie against the wall between them; nothing of one that does not reach just to it.
    let low = if low.iter().map(|s| s[axis + 3]).max() == Some(64) { low } else { &[] };
    let high = if high.iter().map(|s| s[axis]).min() == Some(0) { high } else { &[] };
    let against: Vec<&[u8; 6]> = low.iter().filter(|s| s[axis + 3] == 64).chain(high.iter().filter(|s| s[axis] == 0)).collect();
    if against.is_empty() {
        return true;
    }
    let (u, v) = [(1, 2), (0, 2), (0, 1)][axis];
    // It is shut where the two together cover all of it.
    let cuts = |i: usize| {
        let mut all: Vec<u8> = against.iter().flat_map(|s| [s[i], s[i + 3]]).chain([0, 64]).filter(|c| *c <= 64).collect();
        all.sort_unstable();
        all.dedup();
        all
    };
    let (us, vs) = (cuts(u), cuts(v));
    !us.windows(2).all(|p| vs.windows(2).all(|q| against.iter().any(|s| s[u] <= p[0] && s[u + 3] >= p[1] && s[v] <= q[0] && s[v + 3] >= q[1])))
}

/// How far from the block that flows the land is looked at.
const REACH: i32 = 5;
const ACROSS: usize = (2 * REACH + 1) as usize;
const UNREAD: u32 = u32::MAX;
const NOT_THERE: u32 = u32::MAX - 1;

/// The land round a fluid that flows, each block of it read once.
struct Land<'a> {
    shared: &'a Shared,
    kind: Fluid,
    /// Whether lava runs fast here, as in the nether.
    fast: bool,
    flows: &'static Flows,
    origin: Pos,
    /// The level the fluid is on, and the one under it.
    seen: [[u32; ACROSS * ACROSS]; 2],
    /// Whether there is a way down at a place: 0 not known yet, 1 no, 2 yes.
    holes: [u8; ACROSS * ACROSS],
}

impl Land<'_> {
    fn new<'a>(shared: &'a Shared, kind: Fluid, origin: Pos) -> Land<'a> {
        Land { shared, kind, fast: crate::environment::flag(shared, "gameplay/fast_lava"), flows: flows(shared.world.blocks()), origin, seen: [[UNREAD; ACROSS * ACROSS]; 2], holes: [0; ACROSS * ACROSS] }
    }

    fn spot(&self, p: Pos) -> Option<usize> {
        let (dx, dz) = (p.0 - self.origin.0 + REACH, p.2 - self.origin.2 + REACH);
        ((0..ACROSS as i32).contains(&dx) && (0..ACROSS as i32).contains(&dz)).then(|| dx as usize * ACROSS + dz as usize)
    }

    /// The block at a place; none where the land is not in memory (nothing flows there).
    fn at(&mut self, p: Pos) -> Option<u16> {
        let level = self.origin.1 - p.1;
        let spot = if level == 0 || level == 1 { self.spot(p) } else { None };
        if let Some(i) = spot {
            match self.seen[level as usize][i] {
                UNREAD => {}
                NOT_THERE => return None,
                s => return Some(s as u16),
            }
        }
        let found = self.shared.world.block_at_resident(p.0, p.1, p.2);
        if let Some(i) = spot {
            self.seen[level as usize][i] = found.map_or(NOT_THERE, u32::from);
        }
        found
    }

    fn is(&self, state: u16, what: u8) -> bool {
        self.flows.is.get(usize::from(state)).is_some_and(|b| b & what != 0)
    }

    fn fluid(&self, state: u16) -> Option<(Fluid, u8)> {
        match self.flows.fluid.get(usize::from(state)).copied().unwrap_or(0) {
            0 => None,
            f @ 1..=32 => Some((Fluid::Water, f - 1)),
            f => Some((Fluid::Lava, f - 33)),
        }
    }

    fn ours(&self, state: u16) -> Option<u8> {
        self.fluid(state).filter(|f| f.0 == self.kind).map(|f| f.1)
    }

    fn drop(&self) -> i32 {
        self.kind.drop(self.fast)
    }

    /// What this fluid would be at a place, going by what is round it (`getNewLiquid`): its level.
    fn level_at(&mut self, p: Pos, state: u16) -> Option<u8> {
        let (mut most, mut sources) = (0, 0);
        for d in SIDES {
            let Some(other) = self.at(add(p, d)) else { continue };
            let Some(level) = self.ours(other).filter(|_| passes(state, other, d)) else { continue };
            sources += i32::from(level == 0);
            most = most.max(strength(level));
        }
        let rule = if self.kind == Fluid::Water { crate::gamerules::rule::WATER_SOURCE_CONVERSION } else { crate::gamerules::rule::LAVA_SOURCE_CONVERSION };
        if sources >= 2
            && self.shared.rules.on(rule)
            && let Some(below) = self.at(add(p, DOWN))
            && (self.is(below, SOLID) || self.ours(below) == Some(0))
        {
            return Some(0);
        }
        if let Some(above) = self.at(add(p, UP)).filter(|s| self.ours(*s).is_some())
            && passes(state, above, UP)
        {
            return Some(8);
        }
        let left = most - self.drop();
        (left > 0).then_some((8 - left) as u8)
    }

    /// Whether this fluid may go from a block into the next, but for what it would be there (`canMaybePassThrough`).
    fn may_pass(&self, state: u16, other: u16, d: Pos) -> bool {
        self.ours(other) != Some(0) && self.is(other, HOLDS | WASHED) && passes(state, other, d)
    }

    /// Whether a block has room for this fluid at a level: those that hold water want a source of it.
    fn has_room(&self, state: u16, level: u8) -> bool {
        !self.is(state, HOLDS) || (self.is(state, FILLS) && self.kind == Fluid::Water && level == 0)
    }

    /// Whether the fluid would go down at a place (`isWaterHole`).
    fn hole(&mut self, p: Pos, state: u16) -> bool {
        let spot = self.spot(p).filter(|_| p.1 == self.origin.1);
        if let Some(i) = spot.filter(|i| self.holes[*i] != 0) {
            return self.holes[i] == 2;
        }
        let found = self.at(add(p, DOWN)).is_some_and(|below| passes(state, below, DOWN) && (self.ours(below).is_some() || (self.is(below, HOLDS | WASHED) && self.has_room(below, 8))));
        if let Some(i) = spot {
            self.holes[i] = 1 + u8::from(found);
        }
        found
    }

    /// How many steps it is to the nearest way down, 1000 if there is none near (`getSlopeDistance`).
    fn slope(&mut self, p: Pos, state: u16, steps: i32, back: Pos) -> i32 {
        let mut least = 1000;
        for d in SIDES.into_iter().filter(|d| *d != back) {
            let q = add(p, d);
            let Some(other) = self.at(q) else { continue };
            if !self.may_pass(state, other, d) || !self.has_room(other, 8) {
                continue;
            }
            if self.hole(q, other) {
                return steps;
            }
            let far = if self.kind == Fluid::Water || self.fast { 4 } else { 2 };
            if steps < far {
                least = least.min(self.slope(q, other, steps + 1, (-d.0, -d.1, -d.2)));
            }
        }
        least
    }

    /// Whether what flows at a place already gives way to this fluid (`canBeReplacedWith`).
    fn gives_way(&mut self, p: Pos, state: u16, d: Pos) -> bool {
        match self.fluid(state) {
            None => true,
            Some((Fluid::Water, _)) => d == DOWN && self.kind != Fluid::Water,
            Some((Fluid::Lava, level)) => {
                let deep = level == 0 || level <= 4 || level >= 8 || self.at(add(p, UP)).and_then(|s| self.fluid(s)).is_some_and(|f| f.0 == Fluid::Lava);
                self.kind == Fluid::Water && deep
            }
        }
    }

    /// The ways the fluid spreads, to each side nearest a way down, and its level there (`getSpread`).
    fn spreads(&mut self, p: Pos, state: u16) -> Vec<(Pos, u16, u8)> {
        let (mut least, mut out) = (1000, Vec::with_capacity(4));
        for d in SIDES {
            let q = add(p, d);
            let Some(other) = self.at(q).filter(|o| self.may_pass(state, *o, d)) else { continue };
            let level = self.level_at(q, other);
            if self.is(other, HOLDS) && level.is_none_or(|l| !self.has_room(other, l)) {
                continue;
            }
            let distance = if self.hole(q, other) { 0 } else { self.slope(q, other, 1, (-d.0, -d.1, -d.2)) };
            if distance < least {
                out.clear();
            }
            if distance <= least {
                if self.gives_way(q, other, d) && let Some(level) = level {
                    out.push((q, other, level));
                }
                least = distance;
            }
        }
        out
    }
}

/// Asks for the fluid at and around `pos` to be looked at, after `pos` changed.
pub fn touch(shared: &Shared, pos: Pos) {
    for d in [(0, 0, 0), UP, DOWN, SIDES[0], SIDES[1], SIDES[2], SIDES[3]] {
        disturbed(shared, add(pos, d));
    }
}

fn fizz(shared: &Shared, pos: Pos) {
    shared.players.broadcast_near(crate::players::frame(&titan_protocol::packets::play::LevelEvent { event: 1501, pos, data: 0 }), pos.0, pos.2);
}

/// Something changed at a place or beside it: lava there turns to rock where it meets water,
/// a sponge soaks up what it can, and any fluid will flow.
fn disturbed(shared: &Shared, pos: Pos) {
    let blocks = shared.world.blocks();
    let Some(state) = shared.world.block_at_resident(pos.0, pos.1, pos.2) else { return };
    let table = flows(blocks);
    let is = table.is.get(usize::from(state)).copied().unwrap_or(0);
    if is & SPONGE != 0 {
        soak(shared, pos);
        return;
    }
    let Some((fluid, level)) = inside(blocks, state) else { return };
    let at = |d: Pos| shared.world.block_at_resident(pos.0 + d.0, pos.1 + d.1, pos.2 + d.2);
    let turn = |name: &str| blocks.state_of(name).is_some_and(|s| shared.edit_block(pos, s).is_ok());
    if is & LIQUID != 0 && fluid == Fluid::Lava {
        let over_soul_soil = at(DOWN).is_some_and(|s| blocks.name_of(s) == "soul_soil");
        for d in [UP, SIDES[2], SIDES[0], SIDES[3], SIDES[1]] {
            let Some(other) = at(d) else { continue };
            let into = if holds_water(blocks, other) {
                if level == 0 { "obsidian" } else { "cobblestone" }
            } else if over_soul_soil && blocks.name_of(other) == "blue_ice" {
                "basalt"
            } else {
                continue;
            };
            if turn(into) {
                fizz(shared, pos);
            }
            return;
        }
    } else if is & LIQUID != 0 && SIDES.iter().any(|d| at(*d).is_some_and(|s| blocks.name_of(s) == "blue_ice")) {
        turn("brittle_ice");
        return;
    }
    shared.schedule(fluid.delay(crate::environment::flag(shared, "gameplay/fast_lava")), pos);
}

/// A sponge takes up the water within six steps of it, 64 blocks of it at most, and is wet
/// (`SpongeBlock.tryAbsorbWater`).
fn soak(shared: &Shared, sponge: Pos) {
    let blocks = shared.world.blocks();
    let mut queue = std::collections::VecDeque::from([(sponge, 0)]);
    let mut seen = std::collections::HashSet::from([sponge]);
    let mut dry: Vec<(Pos, u16)> = Vec::new();
    let mut fallen = Vec::new();
    while let Some((p, steps)) = queue.pop_front() {
        if p != sponge {
            let Some(state) = shared.world.block_at_resident(p.0, p.1, p.2).filter(|s| holds_water(blocks, *s)) else { continue };
            let left = if blocks.property(state, "waterlogged").is_some() { blocks.changed(state, &[("waterlogged", "false")]) } else { 0 };
            if matches!(blocks.name_of(state), "kelp" | "kelp_plant" | "seagrass" | "tall_seagrass") {
                fallen.push((p, state));
            }
            dry.push((p, left));
            if dry.len() >= 64 {
                break;
            }
        }
        if steps < 6 {
            queue.extend([DOWN, UP, SIDES[0], SIDES[2], SIDES[3], SIDES[1]].iter().map(|d| (add(p, *d), steps + 1)).filter(|(q, _)| seen.insert(*q)));
        }
    }
    if dry.is_empty() || crate::happen::tell(crate::happen::Of::Sponge, || about![shared.dim, sponge.0, sponge.1, sponge.2, dry.len()]).no() {
        return;
    }
    // Wet first, so that taking the water away does not set it going again.
    if let Some(wet) = blocks.state_of("wet_sponge") {
        let _ = shared.edit_block(sponge, wet);
    }
    shared.edit_many(&dry);
    for (p, state) in fallen {
        crate::building::let_fall(shared, p, state);
    }
    crate::sounds::play(shared, "block.sponge.absorb", titan_protocol::packets::play::sound_source::BLOCKS, (f64::from(sponge.0) + 0.5, f64::from(sponge.1) + 0.5, f64::from(sponge.2) + 0.5), 1.0, 1.0);
}

/// Bubbles rise over soul sand and sink over magma, all the way up (`BubbleColumnBlock.updateColumn`).
fn bubbles(shared: &Shared, pos: Pos, changed: &mut Vec<(Pos, u16)>) {
    let blocks = shared.world.blocks();
    let water = blocks.fluid_state(Fluid::Water, 0);
    let at = |p: Pos| shared.world.block_at_resident(p.0, p.1, p.2);
    let column = |s: u16| blocks.name_of(s) == "bubble_column";
    let Some(state) = at(pos).filter(|s| *s == water || column(*s)) else { return };
    let Some(below) = at(add(pos, DOWN)) else { return };
    let bubbles = |drag: &str| blocks.state_of("bubble_column").map_or(water, |s| blocks.changed(s, &[("drag", drag)]));
    let new = match blocks.name_of(below) {
        "bubble_column" => below,
        "soul_sand" => bubbles("false"),
        "magma_block" => bubbles("true"),
        _ => water,
    };
    let (mut p, mut there) = (pos, state);
    loop {
        if there == new && p != pos {
            return;
        }
        if there != new && matches!(shared.world.set_block(p, new, |_| {}), Ok(true)) {
            changed.push((p, new));
        }
        p = add(p, UP);
        match at(p).filter(|s| *s == water || column(*s)) {
            Some(s) => there = s,
            None => return,
        }
    }
}

/// Runs one block's fluid update, recording what changed (`FlowingFluid.tick`).
pub fn tick(shared: &Shared, pos: Pos, changed: &mut Vec<(Pos, u16)>) {
    let world = &shared.world;
    let blocks = world.blocks();
    let Some(mut state) = world.block_at_resident(pos.0, pos.1, pos.2) else { return };
    let Some((kind, mut level)) = inside(blocks, state) else { return };
    let fast = crate::environment::flag(shared, "gameplay/fast_lava");
    // (Fluid going where there was air or fluid is told to everyone at the end of the tick.)
    let mut set = |p: Pos, new: u16| {
        if matches!(world.set_block(p, new, |_| {}), Ok(true)) {
            changed.push((p, new));
            touch(shared, p);
        }
    };
    if level != 0 {
        let now = Land::new(shared, kind, pos).level_at(pos, state);
        match now {
            None => {
                set(pos, 0);
                return;
            }
            Some(new) if new != level => {
                // Lava that rises mostly takes four times as long. (Asked for first, as only one look at a place waits at a time.)
                if kind == Fluid::Lava && level != 8 && new != 8 && strength(new) > strength(level) && crate::enchant::chance(4) != 0 {
                    shared.schedule(kind.delay(fast) * 4, pos);
                }
                set(pos, blocks.fluid_state(kind, new));
                (state, level) = match world.block_at_resident(pos.0, pos.1, pos.2) {
                    // (It may have turned to rock.)
                    Some(s) if inside(blocks, s) == Some((kind, new)) => (s, new),
                    _ => return,
                };
            }
            _ => {}
        }
    } else if kind == Fluid::Water {
        bubbles(shared, pos, changed);
    }
    let mut land = Land::new(shared, kind, pos);
    let mut set = |p: Pos, there: u16, new: u8, down: bool| {
        if crate::java::flowed(shared.dim, pos, p) {
            return;
        }
        if kind == Fluid::Lava && down && holds_water(blocks, there) {
            if blocks.liquid_of(there).is_some()
                && let Some(stone) = blocks.state_of("stone")
            {
                let _ = shared.edit_block(p, stone);
            }
            fizz(shared, p);
            return;
        }
        let table = flows(blocks).is.get(usize::from(there)).copied().unwrap_or(0);
        if table & HOLDS != 0 {
            fill(shared, p, there);
        } else if table & (AIR | LIQUID) != 0 {
            if matches!(world.set_block(p, blocks.fluid_state(kind, new), |_| {}), Ok(true)) {
                changed.push((p, blocks.fluid_state(kind, new)));
                touch(shared, p);
            }
        } else {
            // What was in the way is washed off, and drops.
            if kind == Fluid::Lava {
                fizz(shared, p);
            }
            crate::building::washed_away(shared, p, there, blocks.fluid_state(kind, new));
        }
    };
    // Down where there is room, else to the sides.
    let under = add(pos, DOWN);
    let below = land.at(under);
    if let Some(below) = below.filter(|b| land.may_pass(state, *b, DOWN)) {
        let new = land.level_at(under, below);
        if land.gives_way(under, below, DOWN)
            && let Some(new) = new.filter(|l| land.has_room(below, *l))
        {
            let sources = SIDES.iter().filter(|d| land.at(add(pos, **d)).is_some_and(|s| land.ours(s) == Some(0))).count();
            set(under, below, new, true);
            if sources < 3 {
                return;
            }
            land = Land::new(shared, kind, pos);
        } else if level != 0 && land.hole(pos, state) {
            return;
        }
    } else if below.is_none() || (level != 0 && land.hole(pos, state)) {
        return;
    }
    if level != 8 && strength(level) - kind.drop(fast) <= 0 {
        return;
    }
    for (p, there, new) in land.spreads(pos, state) {
        set(p, there, new, false);
    }
}

/// A point on a line of sight: the block it is in and the block it was in
/// just before.
pub struct Ray {
    pub hit: Pos,
    pub before: Option<Pos>,
}

/// Follows a line from `from` in the direction a player with this yaw and
/// pitch (degrees) is looking, up to `reach` blocks, until `stop` says a block
/// ends it.
pub fn cast(from: (f64, f64, f64), yaw: f32, pitch: f32, reach: f64, mut stop: impl FnMut(Pos) -> bool) -> Option<Ray> {
    let (yaw, pitch) = (f64::from(yaw).to_radians(), f64::from(pitch).to_radians());
    let dir = (-yaw.sin() * pitch.cos(), -pitch.sin(), yaw.cos() * pitch.cos());
    let mut before = None;
    let mut last = None;
    let mut t = 0.0;
    while t <= reach {
        let cell = ((from.0 + dir.0 * t).floor() as i32, (from.1 + dir.1 * t).floor() as i32, (from.2 + dir.2 * t).floor() as i32);
        if last != Some(cell) {
            if stop(cell) {
                return Some(Ray { hit: cell, before });
            }
            before = Some(cell);
            last = Some(cell);
        }
        t += 0.05;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::config::Config;
    use crate::state::{PlayTiming, Shared};

    fn flat_server() -> Shared {
        let config = Config { world_dir: std::path::PathBuf::new(), world_type: "flat".into(), ..Config::default() };
        Shared::new(config, PlayTiming::default()).unwrap()
    }

    fn run(shared: &Shared, ticks: usize) {
        for _ in 0..ticks {
            let now = shared.advance_world();
            shared.run_scheduled(now);
        }
    }

    fn level(shared: &Shared, x: i32, y: i32, z: i32) -> Option<(Fluid, u8)> {
        shared.world.block_at(x, y, z).and_then(|s| shared.world.blocks().fluid_of(s))
    }

    fn place(shared: &Shared, name: &str, pos: Pos) {
        let state = shared.world.blocks().parse_state(name).unwrap();
        shared.edit_block(pos, state).unwrap();
    }

    #[test]
    fn water_spreads_seven_blocks_and_thins_out() {
        let s = flat_server();
        place(&s, "water", (10, -60, 10));
        run(&s, 120);
        for d in 0..=7 {
            let expected = u8::try_from(d).unwrap();
            assert_eq!(level(&s, 10 + d, -60, 10), Some((Fluid::Water, expected)), "distance {d}");
        }
        assert_eq!(level(&s, 18, -60, 10), None, "no further");
        assert_eq!(level(&s, 11, -60, 11), Some((Fluid::Water, 2)), "diagonals are two steps away");
        assert_eq!(level(&s, 10, -61, 10), None, "the ground below is solid");
    }

    #[test]
    fn taking_the_source_away_dries_the_flow_up() {
        let s = flat_server();
        place(&s, "water", (0, -60, 0));
        run(&s, 100);
        assert!(level(&s, 4, -60, 0).is_some());
        s.edit_block((0, -60, 0), 0).unwrap();
        run(&s, 300);
        for x in -8..=8 {
            for z in -8..=8 {
                assert_eq!(level(&s, x, -60, z), None, "{x} {z} still wet");
            }
        }
    }

    #[test]
    fn water_falls_and_spreads_where_it_lands() {
        let s = flat_server();
        place(&s, "water", (0, -52, 0));
        run(&s, 150);
        for y in -59..=-53 {
            assert_eq!(level(&s, 0, y, 0), Some((Fluid::Water, 8)), "falling at {y}");
        }
        assert_eq!(level(&s, 0, -60, 0), Some((Fluid::Water, 8)));
        // A source spreads one step to each side in the air (`FlowingFluid.spread`), and that falls too.
        assert_eq!(level(&s, 1, -52, 0), Some((Fluid::Water, 1)));
        assert_eq!(level(&s, 1, -55, 0), Some((Fluid::Water, 8)));
        assert_eq!(level(&s, 2, -60, 0), Some((Fluid::Water, 1)), "spreads out at the bottom");
        assert_eq!(level(&s, 2, -55, 0), None, "but what falls does not spread up in the air");
    }

    #[test]
    fn two_sources_beside_a_gap_make_a_third() {
        let s = flat_server();
        place(&s, "water", (0, -60, 0));
        place(&s, "water", (2, -60, 0));
        run(&s, 60);
        assert_eq!(level(&s, 1, -60, 0), Some((Fluid::Water, 0)), "the gap became a source");
    }

    #[test]
    fn lava_is_slow_and_short_and_turns_to_rock_beside_water() {
        let s = flat_server();
        place(&s, "lava", (0, -60, 0));
        run(&s, 200);
        let levels: Vec<_> = (0..=4).map(|d| level(&s, d, -60, 0).map(|(_, l)| l)).collect();
        assert_eq!(levels, [Some(0), Some(2), Some(4), Some(6), None]);
        place(&s, "water", (-1, -60, 0));
        run(&s, 40);
        let blocks = s.world.blocks();
        assert_eq!(s.world.block_at(0, -60, 0), blocks.parse_state("obsidian").ok(), "a lava source touched by water");
    }

    #[test]
    fn a_hole_dug_beside_water_fills_up() {
        let s = flat_server();
        // A pool of water with a wall, then the wall is removed.
        for x in 0..3 {
            for z in 0..3 {
                place(&s, "water", (x, -60, z));
            }
        }
        for z in -10..=12 {
            place(&s, "stone", (3, -60, z));
        }
        run(&s, 40);
        assert_eq!(level(&s, 4, -60, 1), None, "the wall holds");
        s.edit_block((3, -60, 1), 0).unwrap();
        run(&s, 40);
        assert!(level(&s, 3, -60, 1).is_some() && level(&s, 4, -60, 1).is_some(), "water flows through the gap");
    }

    /// Times a large flood. Run with
    /// `cargo test --release -- --ignored --nocapture flood_speed`.
    #[test]
    #[ignore = "measurement"]
    fn flood_speed() {
        let s = flat_server();
        let water = s.world.blocks().parse_state("water").unwrap();
        let cells: Vec<_> = (0..30).flat_map(|x| (0..30).flat_map(move |z| (0..30).map(move |y| ((x, -50 + y, z), water)))).collect();
        s.edit_many(&cells);
        let started = std::time::Instant::now();
        let mut worst = std::time::Duration::ZERO;
        for tick in 0..600 {
            let t = std::time::Instant::now();
            let now = s.advance_world();
            s.run_scheduled(now);
            worst = worst.max(t.elapsed());
            if tick > 20 && t.elapsed().as_micros() < 50 {
                println!("settled after {tick} ticks");
                break;
            }
        }
        println!("27000 water blocks: {:?} total, worst tick {worst:?}", started.elapsed());
    }

    #[test]
    fn water_runs_to_the_nearest_way_down() {
        let s = flat_server();
        // A hole three steps east: it goes that way alone.
        s.edit_block((3, -61, 0), 0).unwrap();
        place(&s, "water", (0, -60, 0));
        run(&s, 60);
        assert!(level(&s, 3, -61, 0).is_some());
        assert_eq!(level(&s, 1, -60, 0), Some((Fluid::Water, 1)));
        for away in [(-1, -60, 0), (0, -60, 1), (0, -60, -1)] {
            assert_eq!(level(&s, away.0, away.1, away.2), None, "{away:?}");
        }
    }

    #[test]
    fn water_fills_what_can_hold_it_and_stays_when_that_is_broken() {
        let s = flat_server();
        let blocks = s.world.blocks();
        let at = |p: Pos| s.world.block_at(p.0, p.1, p.2).unwrap();
        // A flow is not enough to fill a fence, and does not get past it.
        for z in -1..=1 {
            for y in [-60, -59] {
                place(&s, "stone", (1, y, z));
            }
        }
        place(&s, "oak_fence", (1, -60, 0));
        fill(&s, (1, -60, 0), at((1, -60, 0)));
        assert_eq!(blocks.property(at((1, -60, 0)), "waterlogged"), Some("true"));
        assert_eq!(level(&s, 1, -60, 0), Some((Fluid::Water, 0)));
        run(&s, 60);
        assert_eq!(level(&s, 2, -60, 0), Some((Fluid::Water, 1)), "it flows out of the fence");
        s.take_block((1, -60, 0)).unwrap();
        assert_eq!(at((1, -60, 0)), blocks.fluid_state(Fluid::Water, 0));
        // A campfire goes out in it.
        place(&s, "campfire[lit=true]", (20, -60, 0));
        fill(&s, (20, -60, 0), at((20, -60, 0)));
        assert_eq!(blocks.property(at((20, -60, 0)), "lit"), Some("false"));
        // Lava does not go in, nor water in a double slab.
        assert!(!fills(blocks, blocks.parse_state("oak_slab[type=double]").unwrap()));
        assert!(!fills(blocks, blocks.parse_state("kelp").unwrap()));
    }

    #[test]
    fn water_washes_torches_away_but_not_signs_or_doors() {
        let s = flat_server();
        let name = |p: Pos| s.world.blocks().name_of(s.world.block_at(p.0, p.1, p.2).unwrap());
        place(&s, "torch", (1, -60, 0));
        place(&s, "oak_door[half=lower]", (-1, -60, 0));
        place(&s, "oak_door[half=upper]", (-1, -59, 0));
        place(&s, "water", (0, -60, 0));
        run(&s, 60);
        assert_eq!(name((1, -60, 0)), "water");
        assert_eq!(name((-1, -60, 0)), "oak_door");
    }

    #[test]
    fn shapes_let_water_through_or_not() {
        let s = flat_server();
        let of = |n: &str| s.world.blocks().parse_state(n).unwrap();
        let (air, east) = (0, (1, 0, 0));
        assert!(passes(air, air, east));
        assert!(!passes(air, of("stone"), east));
        assert!(passes(air, of("oak_slab[type=bottom]"), east));
        assert!(!passes(air, of("oak_slab[type=bottom]"), UP), "its floor is whole");
        assert!(passes(air, of("oak_slab[type=bottom]"), DOWN));
        assert!(!passes(of("oak_slab[type=bottom]"), of("oak_slab[type=top]"), east), "the two halves together shut it");
        assert!(passes(of("oak_slab[type=bottom]"), of("oak_slab[type=bottom]"), east));
    }

    #[test]
    fn a_sponge_soaks_up_the_water_round_it() {
        let s = flat_server();
        for x in 0..3 {
            for z in 0..3 {
                place(&s, "water", (x, -60, z));
            }
        }
        place(&s, "sponge", (1, -59, 1));
        assert_eq!(s.world.blocks().name_of(s.world.block_at(1, -59, 1).unwrap()), "wet_sponge");
        run(&s, 60);
        for x in 0..3 {
            for z in 0..3 {
                assert_eq!(level(&s, x, -60, z), None, "{x} {z}");
            }
        }
    }

    #[test]
    fn soul_sand_makes_bubbles_all_the_way_up() {
        let s = flat_server();
        let name = |y: i32| s.world.blocks().name_of(s.world.block_at(0, y, 0).unwrap());
        for y in -60..-55 {
            for (x, z) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                place(&s, "glass", (x, y, z));
            }
            place(&s, "water", (0, y, 0));
        }
        place(&s, "soul_sand", (0, -61, 0));
        run(&s, 40);
        assert!((-60..-55).all(|y| name(y) == "bubble_column"), "{:?}", (-60..-55).map(name).collect::<Vec<_>>());
        place(&s, "stone", (0, -61, 0));
        run(&s, 40);
        assert!((-60..-55).all(|y| name(y) == "water"));
    }

    #[test]
    fn strength_counts_down_and_falling_is_full() {
        assert_eq!([strength(0), strength(1), strength(7), strength(8)], [8, 7, 1, 8]);
    }

    #[test]
    fn a_ray_looks_the_way_a_player_faces() {
        // Yaw 0 faces south (+z), pitch positive looks down.
        let south = cast((0.5, 10.5, 0.5), 0.0, 0.0, 5.0, |c| c.2 >= 3).unwrap();
        assert_eq!((south.hit, south.before), ((0, 10, 3), Some((0, 10, 2))));
        let east = cast((0.5, 10.5, 0.5), -90.0, 0.0, 5.0, |c| c.0 >= 3).unwrap();
        assert_eq!(east.hit.0, 3);
        let down = cast((0.5, 10.5, 0.5), 0.0, 90.0, 5.0, |c| c.1 <= 7).unwrap();
        assert_eq!(down.hit, (0, 7, 0));
        assert!(cast((0.5, 10.5, 0.5), 0.0, 0.0, 2.0, |c| c.2 >= 3).is_none(), "out of reach");
    }
}
