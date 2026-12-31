//! How bodies move through the world, as the game moves them.
//!
//! This follows the game's own code: `Entity.move` and `Entity.collide` (a box
//! slid against the collision boxes of the blocks round it, up first, then the
//! longer of the two ways across, and stepped up onto what is low enough),
//! and `LivingEntity.travel` (pushed by what it wants to do, slowed by the
//! ground under it and by the air, pulled down by gravity, and in water and
//! lava held back and buoyed). The collision boxes of every block state are
//! the game's own, in `data/collision_boxes.bin`.

use crate::state::Shared;

/// A box, in blocks: its low corner and its high one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Aabb {
    pub min: [f64; 3],
    pub max: [f64; 3],
}

impl Aabb {
    /// The box of a body `width` wide and `height` high standing at `pos`.
    pub fn of(pos: (f64, f64, f64), width: f64, height: f64) -> Self {
        let r = width / 2.0;
        Aabb { min: [pos.0 - r, pos.1, pos.2 - r], max: [pos.0 + r, pos.1 + height, pos.2 + r] }
    }

    pub fn moved(&self, d: [f64; 3]) -> Self {
        Aabb { min: [self.min[0] + d[0], self.min[1] + d[1], self.min[2] + d[2]], max: [self.max[0] + d[0], self.max[1] + d[1], self.max[2] + d[2]] }
    }

    /// Grown towards `d` (the room a move sweeps through).
    pub fn swept(&self, d: [f64; 3]) -> Self {
        let mut out = *self;
        for (a, &v) in d.iter().enumerate() {
            if v < 0.0 {
                out.min[a] += v;
            } else {
                out.max[a] += v;
            }
        }
        out
    }
}

/// The collision boxes of every block state, in 64ths of a block within the
/// block, from the game: a table of the distinct shapes and each state's one.
struct Shapes {
    shapes: Vec<Vec<[u8; 6]>>,
    index: Vec<u16>,
}

fn shapes() -> &'static Shapes {
    static SHAPES: std::sync::OnceLock<Shapes> = std::sync::OnceLock::new();
    SHAPES.get_or_init(|| {
        let bytes: &[u8] = include_bytes!("../data/collision_boxes.bin");
        let count = usize::from(u16::from_be_bytes([bytes[0], bytes[1]]));
        let mut at = 2;
        let mut shapes = Vec::with_capacity(count);
        for _ in 0..count {
            let n = usize::from(bytes[at]);
            at += 1;
            shapes.push((0..n).map(|i| bytes[at + i * 6..at + i * 6 + 6].try_into().expect("six bytes")).collect());
            at += n * 6;
        }
        let index = bytes[at..].chunks_exact(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect();
        Shapes { shapes, index }
    })
}

/// The collision boxes of a block state, in 64ths of a block.
pub fn boxes_of(state: u16) -> &'static [[u8; 6]] {
    let s = shapes();
    s.index.get(usize::from(state)).and_then(|&i| s.shapes.get(usize::from(i))).map_or(&[[0, 0, 0, 64, 64, 64]], Vec::as_slice)
}

/// Whether a block's collision boxes cover a whole side of it, the one towards `side`.
pub fn face_full(state: u16, side: (i32, i32, i32)) -> bool {
    let (axis, high) = match side {
        (x, 0, 0) => (0, x > 0),
        (0, y, 0) => (1, y > 0),
        (_, _, z) => (2, z > 0),
    };
    let (a, b) = [(1, 2), (0, 2), (0, 1)][axis];
    let touching: Vec<&[u8; 6]> = boxes_of(state).iter().filter(|s| if high { s[axis + 3] >= 64 } else { s[axis] == 0 }).collect();
    // Most blocks are one box; the rest are looked at in pieces of an eighth of a block.
    let covers = |s: &[u8; 6], u: u8, v: u8| s[a] <= u && s[a + 3] >= u + 8 && s[b] <= v && s[b + 3] >= v + 8;
    !touching.is_empty() && (0..8).all(|u| (0..8).all(|v| touching.iter().any(|s| covers(s, u * 8, v * 8))))
}

/// The box round all of a state's collision boxes, if it has any.
pub fn bounds_of(state: u16) -> Option<Aabb> {
    let boxes = boxes_of(state);
    let edge = |i: usize, far: bool| boxes.iter().map(|b| f64::from(b[i]) / 64.0).reduce(if far { f64::max } else { f64::min });
    Some(Aabb { min: [edge(0, false)?, edge(1, false)?, edge(2, false)?], max: [edge(3, true)?, edge(4, true)?, edge(5, true)?] })
}

/// Whether a state is an open door or fence gate, which bodies walk through: worked out
/// once for every state, a bit each.
fn open_way(state: u16) -> bool {
    static OPEN: std::sync::OnceLock<Vec<u64>> = std::sync::OnceLock::new();
    let bits = OPEN.get_or_init(|| {
        let states = crate::anvil::States::get();
        let mut bits = vec![0u64; usize::from(u16::MAX) / 64 + 1];
        for state in 0..=u16::MAX {
            let name = states.name(state);
            if (name.ends_with("_door") || name.ends_with("fence_gate")) && states.property(state, "open") == Some("true") {
                bits[usize::from(state) / 64] |= 1 << (state % 64);
            }
        }
        bits
    });
    bits[usize::from(state) / 64] & (1 << (state % 64)) != 0
}

/// How high the collision boxes of a state reach, in sixteenths (0 for none).
pub fn top_of(state: u16) -> u8 {
    boxes_of(state).iter().map(|b| b[4]).max().map_or(0, |top| (u16::from(top) * 16 / 64).max(1) as u8)
}

/// The blocks that are slippery, slow or sticky (the game's friction, speed and jump factors).
pub fn friction_of(name: &str) -> f64 {
    match name {
        "ice" | "packed_ice" | "frosted_ice" | "brittle_ice" => 0.98,
        "blue_ice" => 0.989,
        "slime_block" => 0.8,
        _ => 0.6,
    }
}

fn speed_factor_of(name: &str) -> f64 {
    if matches!(name, "soul_sand" | "honey_block") { 0.4 } else { 1.0 }
}

fn jump_factor_of(name: &str) -> f64 {
    if name == "honey_block" { 0.5 } else { 1.0 }
}

/// What a body is made of, for moving it.
#[derive(Clone, Copy, Debug)]
pub struct Build {
    pub width: f64,
    pub height: f64,
    /// How high it steps up without jumping (0.6 for most).
    pub step: f64,
    pub jump: f64,
    pub gravity: f64,
    /// Whether it walks on lava (a strider) and through which doors it fits (none).
    pub on_lava: bool,
    /// Whether its eyes are so low that it swims up from the first of the water (a small one).
    pub low: bool,
    pub feel: Feel,
}

/// The lesser attributes that change how a body moves.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Feel {
    /// How much of its speed it keeps as it bounces off things, and what the friction of the
    /// ground and of the air are multiplied by.
    pub bounce: f64,
    pub friction: f64,
    pub drag: f64,
    /// How little water, and slow blocks, hold it up: from 0 (as much as ever) to 1 (not at all).
    pub wades: f64,
    pub strides: f64,
}

impl Default for Feel {
    fn default() -> Self {
        Self { bounce: 0.0, friction: 1.0, drag: 1.0, wades: 0.0, strides: 0.0 }
    }
}

/// A moving body: where it is and how it is moving, and what it bumped into last.
#[derive(Clone, Copy, Debug, Default)]
pub struct Body {
    pub pos: (f64, f64, f64),
    pub vel: (f64, f64, f64),
    pub on_ground: bool,
    pub horizontal_collision: bool,
    /// How far it has fallen since it last stood on something.
    pub fall: f64,
    /// Ticks before it may jump again.
    pub jump_delay: u8,
}

/// The world as moving bodies feel it.
pub struct World<'a> {
    pub shared: &'a Shared,
    /// A strider stands on lava.
    pub on_lava: bool,
}

impl World<'_> {
    fn state(&self, x: i32, y: i32, z: i32) -> Option<u16> {
        self.shared.world.block_at_resident(x, y, z)
    }

    /// The collision boxes of the blocks round `area`, in blocks. Where the chunk
    /// is not in memory there is a full block, so nothing falls out of the world.
    pub fn colliders(&self, area: &Aabb) -> Vec<Aabb> {
        let mut out = Vec::with_capacity(16);
        // No block's shape reaches out of its own cell but towards the next one up, east or
        // south (a fence or wall upwards, a piston's arm), so only the cells the box covers,
        // and the ones before them, can be in the way.
        let lo = |v: f64| (v - 1e-7).floor() as i32 - 1;
        let hi = |v: f64| (v + 1e-7).floor() as i32;
        let (from, to) = ((lo(area.min[0]), lo(area.min[1]), lo(area.min[2])), (hi(area.max[0]), hi(area.max[1]), hi(area.max[2])));
        let size = |a: i32, b: i32| usize::try_from(b - a + 1).unwrap_or(0);
        let mut states = Vec::with_capacity(size(from.0, to.0) * size(from.1, to.1) * size(from.2, to.2));
        self.shared.world.region_resident(from, to, &mut states);
        let blocks = self.shared.world.blocks();
        let mut states = states.into_iter();
        for x in from.0..=to.0 {
            for z in from.2..=to.2 {
                for y in from.1..=to.1 {
                    let boxes: &[[u8; 6]] = match states.next().flatten() {
                        None => &[[0, 0, 0, 64, 64, 64]],
                        // A strider stands on lava, at its top (eight ninths of a block for a source).
                        Some(s) if self.on_lava && blocks.liquid_of(s).is_some_and(|f| f.0 == crate::fluid::Fluid::Lava) => &[[0, 0, 0, 64, 57, 64]],
                        // An open door or gate is a way through.
                        Some(s) if open_way(s) => continue,
                        Some(s) => boxes_of(s),
                    };
                    for b in boxes {
                        let block = Aabb {
                            min: [f64::from(x) + f64::from(b[0]) / 64.0, f64::from(y) + f64::from(b[1]) / 64.0, f64::from(z) + f64::from(b[2]) / 64.0],
                            max: [f64::from(x) + f64::from(b[3]) / 64.0, f64::from(y) + f64::from(b[4]) / 64.0, f64::from(z) + f64::from(b[5]) / 64.0],
                        };
                        if overlaps(&block, area) {
                            out.push(block);
                        }
                    }
                }
            }
        }
        out
    }

    /// Whether a body moved from `old` to `new` would be inside a block it was not inside
    /// before (`ServerGamePacketListenerImpl.isEntityCollidingWithAnythingNew`): each block
    /// counts by its whole shape, and both boxes are taken a hair smaller. `None` where the
    /// blocks are not in memory.
    pub fn meets_something_new(&self, old: &Aabb, new: &Aabb) -> Option<bool> {
        let shrink = |b: &Aabb| Aabb { min: b.min.map(|v| v + 1e-5), max: b.max.map(|v| v - 1e-5) };
        let (old, new) = (shrink(old), shrink(new));
        // A shape reaches at most into the next cell up, east or south (see `colliders`).
        let (from, to) = (new.min.map(|v| v.floor() as i32 - 1), new.max.map(|v| v.floor() as i32));
        let mut states = Vec::new();
        self.shared.world.region_resident((from[0], from[1], from[2]), (to[0], to[1], to[2]), &mut states);
        let blocks = self.shared.world.blocks();
        let mut states = states.into_iter();
        for x in from[0]..=to[0] {
            for z in from[2]..=to[2] {
                for y in from[1]..=to[1] {
                    let state = match states.next().flatten() {
                        Some(state) => state,
                        // Above or below the world nothing is in the way.
                        None if !crate::world::World::in_bounds(x, y, z) => continue,
                        None => return None,
                    };
                    // Their shapes depend on who is standing where.
                    if matches!(blocks.name_of(state), "scaffolding" | "powder_snow") {
                        continue;
                    }
                    let (mut in_new, mut in_old) = (false, false);
                    for b in boxes_of(state) {
                        let block = Aabb {
                            min: [f64::from(x) + f64::from(b[0]) / 64.0, f64::from(y) + f64::from(b[1]) / 64.0, f64::from(z) + f64::from(b[2]) / 64.0],
                            max: [f64::from(x) + f64::from(b[3]) / 64.0, f64::from(y) + f64::from(b[4]) / 64.0, f64::from(z) + f64::from(b[5]) / 64.0],
                        };
                        in_new |= overlaps(&block, &new);
                        in_old |= overlaps(&block, &old);
                    }
                    if in_new && !in_old {
                        return Some(true);
                    }
                }
            }
        }
        Some(false)
    }

    /// Whether every block a box touches is air (`ServerGamePacketListenerImpl.noBlocksAround`
    /// looks round a player grown by a sixteenth and reaching 0.55 lower). `None` where the
    /// blocks are not in memory.
    pub fn only_air_in(&self, area: &Aabb) -> Option<bool> {
        let blocks = self.shared.world.blocks();
        for x in area.min[0].floor() as i32..=area.max[0].floor() as i32 {
            for z in area.min[2].floor() as i32..=area.max[2].floor() as i32 {
                for y in area.min[1].floor() as i32..=area.max[1].floor() as i32 {
                    if !crate::world::World::in_bounds(x, y, z) {
                        continue;
                    }
                    if !blocks.is_air(self.shared.world.block_at_resident(x, y, z)?) {
                        return Some(false);
                    }
                }
            }
        }
        Some(true)
    }

    /// How slippery what lies right under a boat is, taken together (`AbstractBoat.getGroundFriction`).
    /// None where nothing does.
    pub fn underfoot(&self, area: &Aabb) -> Option<f64> {
        let thin = Aabb { min: [area.min[0], area.min[1] - 0.001, area.min[2]], max: [area.max[0], area.min[1], area.max[2]] };
        let blocks = self.shared.world.blocks();
        let (from, to) = (thin.min.map(|v| v.floor() as i32), thin.max.map(|v| v.ceil() as i32 - 1));
        let (mut sum, mut count) = (0.0, 0u32);
        for x in from[0]..=to[0] {
            for z in from[2]..=to[2] {
                // (A fence reaches up out of its own block.)
                for y in from[1] - 1..=to[1] {
                    let Some(state) = self.state(x, y, z) else { continue };
                    let name = blocks.name_of(state);
                    let touches = name != "lily_pad" && boxes_of(state).iter().any(|b| {
                        let at = |i: usize, cell: i32| f64::from(cell) + f64::from(b[i]) / 64.0;
                        overlaps(&Aabb { min: [at(0, x), at(1, y), at(2, z)], max: [at(3, x), at(4, y), at(5, z)] }, &thin)
                    });
                    if touches {
                        sum += friction_of(name);
                        count += 1;
                    }
                }
            }
        }
        (count > 0).then(|| sum / f64::from(count))
    }

    /// How far a player trying to go `movement` really goes, as the server's own replay of
    /// a client's move (`Player.move`): slid against blocks, and from the ground stepped up
    /// 0.6 onto what is low enough.
    pub fn player_move(&self, area: &Aabb, movement: [f64; 3], on_ground: bool) -> [f64; 3] {
        collide(self, area, movement, on_ground, 0.6)
    }

    /// Whether any block in the box is one of `names` (blocks whose collision depends on who
    /// is where, which a replay cannot judge).
    pub fn holds_any(&self, area: &Aabb, names: &[&str]) -> bool {
        let (from, to) = (area.min.map(|v| v.floor() as i32), area.max.map(|v| v.floor() as i32));
        let mut states = Vec::new();
        self.shared.world.region_resident((from[0], from[1], from[2]), (to[0], to[1], to[2]), &mut states);
        let blocks = self.shared.world.blocks();
        states.into_iter().flatten().any(|s| names.contains(&blocks.name_of(s)))
    }

    /// Whether anything solid overlaps the box.
    pub fn collides(&self, area: &Aabb) -> bool {
        self.colliders(area).iter().any(|b| overlaps(b, area))
    }

    fn name(&self, x: i32, y: i32, z: i32) -> &'static str {
        self.state(x, y, z).map_or("air", |s| self.shared.world.blocks().name_of(s))
    }

    /// How deep the water and the lava are at a body's feet (how far their tops are above
    /// them), from one look at the blocks.
    pub fn fluid_depths(&self, area: &Aabb) -> (f64, f64) {
        let blocks = self.shared.world.blocks();
        let (from, to) = (
            (area.min[0].floor() as i32, area.min[1].floor() as i32, area.min[2].floor() as i32),
            ((area.max[0] - 1e-7).floor() as i32, (area.max[1] - 1e-7).floor() as i32 + 1, (area.max[2] - 1e-7).floor() as i32),
        );
        let mut states = Vec::new();
        self.shared.world.region_resident(from, to, &mut states);
        let tall = usize::try_from(to.1 - from.1 + 1).unwrap_or(0);
        let mut deepest = [0.0f64; 2];
        for column in states.chunks(tall.max(1)) {
            for (dy, state) in column.iter().enumerate().take(tall - 1) {
                let Some((fluid, level)) = state.and_then(|s| blocks.fluid_of(s)) else { continue };
                // A source is eight ninths of a block high, flowing water less, falling water full.
                let above = column[dy + 1].and_then(|s| blocks.fluid_of(s)).is_some_and(|f| f.0 == fluid);
                let height = if above { 1.0 } else if level == 0 || level >= 8 { 8.0 / 9.0 } else { f64::from(8 - level) / 9.0 };
                let top = f64::from(from.1 + dy as i32) + height;
                let which = usize::from(fluid == crate::fluid::Fluid::Lava);
                if top > area.min[1] {
                    deepest[which] = deepest[which].max(top - area.min[1]);
                }
            }
        }
        (deepest[0], deepest[1])
    }

    /// How the water and lava round a body carry it along (`EntityFluidInteraction`), and how
    /// deep each is at its feet. `vel` is how it moves now: hardly at all, and it is given a
    /// little more, so that nothing stays stuck on an edge.
    pub fn current(&self, area: &Aabb, vel: (f64, f64, f64)) -> ((f64, f64), (f64, f64, f64)) {
        use crate::fluid::Fluid;
        let blocks = self.shared.world.blocks();
        let (from, to) = (area.min.map(|v| v.floor() as i32), area.max.map(|v| v.ceil() as i32 - 1));
        let still = ((0.0, 0.0), (0.0, 0.0, 0.0));
        // (Mostly there is none, which is quickly seen.)
        let mut states = Vec::new();
        self.shared.world.region_resident((from[0], from[1], from[2]), (to[0], to[1], to[2]), &mut states);
        if !states.iter().flatten().any(|s| blocks.fluid_of(*s).is_some()) {
            return still;
        }
        // One block more all round, and above and below: what a flow runs into decides where it goes.
        self.shared.world.region_resident((from[0] - 1, from[1] - 1, from[2] - 1), (to[0] + 1, to[1] + 1, to[2] + 1), &mut states);
        let (tall, deep) = ((to[1] - from[1] + 3) as usize, (to[2] - from[2] + 3) as usize);
        // Next to land that is not there it stays.
        if states.iter().enumerate().any(|(i, s)| s.is_none() && crate::world::World::in_bounds(from[0], from[1] - 1 + (i % tall) as i32, from[2])) {
            return still;
        }
        let state = |x: i32, y: i32, z: i32| states[(((x - from[0] + 1) as usize) * deep + (z - from[2] + 1) as usize) * tall + (y - from[1] + 1) as usize].unwrap_or(0);
        let own = |level: u8| if level >= 8 { 8.0 / 9.0 } else { f64::from(8 - level) / 9.0 };
        let mut depth = [0.0f64; 2];
        let mut carried = [([0.0f64; 3], 0u32); 2];
        for x in from[0]..=to[0] {
            for y in from[1]..=to[1] {
                for z in from[2]..=to[2] {
                    let Some((fluid, level)) = blocks.fluid_of(state(x, y, z)) else { continue };
                    let full = blocks.fluid_of(state(x, y + 1, z)).is_some_and(|f| f.0 == fluid);
                    let top = f64::from(y) + if full { 1.0 } else { own(level) };
                    if top < area.min[1] {
                        continue;
                    }
                    let i = usize::from(fluid == Fluid::Lava);
                    depth[i] = depth[i].max(top - area.min[1]);
                    // Which way it flows here: towards the lower fluid round it, or over an edge.
                    let mut flow = [0.0f64; 3];
                    for (dx, dz) in [(0, -1), (1, 0), (0, 1), (-1, 0)] {
                        let beside = state(x + dx, y, z + dz);
                        let drop = match blocks.fluid_of(beside) {
                            Some((f, l)) if f == fluid => own(level) - own(l),
                            Some(_) => 0.0,
                            None if stops_flow(beside, blocks.name_of(beside)) => 0.0,
                            None => blocks.fluid_of(state(x + dx, y - 1, z + dz)).filter(|f| f.0 == fluid).map_or(0.0, |f| own(level) - (own(f.1) - 8.0 / 9.0)),
                        };
                        flow[0] += f64::from(dx) * drop;
                        flow[2] += f64::from(dz) * drop;
                    }
                    let unit = |v: [f64; 3]| {
                        let l = v.iter().map(|n| n * n).sum::<f64>().sqrt();
                        if l < 1.0e-5 { [0.0; 3] } else { v.map(|n| n / l) }
                    };
                    // Falling against a wall it pulls down.
                    let wall = |y: i32| [(0, -1), (1, 0), (0, 1), (-1, 0)].iter().any(|(dx, dz)| {
                        let s = state(x + dx, y, z + dz);
                        blocks.fluid_of(s).is_none_or(|f| f.0 != fluid) && !matches!(blocks.name_of(s), "ice" | "frosted_ice") && face_full(s, (-dx, 0, -dz))
                    });
                    if level >= 8 && (wall(y) || wall(y + 1)) {
                        flow = unit(flow);
                        flow[1] -= 6.0;
                    }
                    let flow = unit(flow).map(|n| if depth[i] < 0.4 { n * depth[i] } else { n });
                    (0..3).for_each(|a| carried[i].0[a] += flow[a]);
                    carried[i].1 += 1;
                }
            }
        }
        let mut push = [0.0f64; 3];
        for (i, (sum, _)) in carried.iter().enumerate() {
            let l2 = sum.iter().map(|n| n * n).sum::<f64>();
            if l2 >= 1.0e-5 {
                let scale = if i == 0 { 0.014 } else if crate::environment::flag(self.shared, "gameplay/fast_lava") { 0.007 } else { 0.007 / 3.0 };
                (0..3).for_each(|a| push[a] += sum[a] / l2.sqrt() * scale);
            }
        }
        let strength = push.iter().map(|n| n * n).sum::<f64>().sqrt();
        if (vel.0 + push[0]).powi(2) + (vel.2 + push[2]).powi(2) < 9.0e-6 && strength > 1.0e-5 && strength < 0.0045 {
            push = push.map(|n| n / strength * 0.0045);
        }
        ((depth[0], depth[1]), (push[0], push[1], push[2]))
    }
}

/// Whether water does not run off over an edge past this block (`blocks_fluid_flow`).
fn stops_flow(state: u16, name: &str) -> bool {
    name.ends_with("_sign") || (name != "cobweb" && name != "bamboo_sapling" && bounds_of(state).is_some_and(|b| {
        let size = [0, 1, 2].map(|i| b.max[i] - b.min[i]);
        size.iter().sum::<f64>() / 3.0 >= 0.729_166_666_666_666_6 || size[1] >= 1.0
    }))
}

pub fn overlaps(a: &Aabb, b: &Aabb) -> bool {
    (0..3).all(|i| a.min[i] < b.max[i] && a.max[i] > b.min[i])
}

/// How far `area` can go along `axis` towards `d` before it meets one of `boxes`
/// (the game's `Shapes.collide`).
fn collide_axis(axis: usize, area: &Aabb, boxes: &[Aabb], mut d: f64) -> f64 {
    const EPS: f64 = 1e-7;
    let others = [(axis + 1) % 3, (axis + 2) % 3];
    for b in boxes {
        if others.iter().any(|&o| b.max[o] <= area.min[o] + EPS || b.min[o] >= area.max[o] - EPS) {
            continue;
        }
        if d > 0.0 && b.min[axis] >= area.max[axis] - EPS {
            d = d.min(b.min[axis] - area.max[axis]);
        } else if d < 0.0 && b.max[axis] <= area.min[axis] + EPS {
            d = d.max(b.max[axis] - area.min[axis]);
        }
    }
    if d.abs() < EPS { 0.0 } else { d }
}

/// A move slid against `boxes`: up or down first, then the longer way across, then the other.
pub fn collide_with(movement: [f64; 3], area: &Aabb, boxes: &[Aabb]) -> [f64; 3] {
    if boxes.is_empty() {
        return movement;
    }
    let order = if movement[0].abs() < movement[2].abs() { [1, 2, 0] } else { [1, 0, 2] };
    let mut done = [0.0; 3];
    for axis in order {
        if movement[axis] == 0.0 {
            continue;
        }
        done[axis] = collide_axis(axis, &area.moved(done), boxes, movement[axis]);
    }
    done
}

/// How far a body really goes when it tries to go `movement` (the game's
/// `Entity.collide`): slid against what is in the way, and on the ground (or
/// landing) stepped up onto anything no higher than its step.
fn collide(world: &World<'_>, area: &Aabb, movement: [f64; 3], on_ground: bool, step: f64) -> [f64; 3] {
    collide_among(world, area, movement, on_ground, step, &[])
}

/// How far a body goes in one tick at most, in blocks: every block in the box it sweeps
/// through is looked at, so one thrown across the world would be millions of them.
const MAX_STEP: f64 = 100.0;

/// The same with other bodies in the way too, as they are for boats and minecarts.
pub fn collide_among(world: &World<'_>, area: &Aabb, movement: [f64; 3], on_ground: bool, step: f64, others: &[Aabb]) -> [f64; 3] {
    let far = movement.iter().map(|v| v * v).sum::<f64>().sqrt();
    let movement = if far > MAX_STEP { movement.map(|v| v / far * MAX_STEP) } else { movement };
    let mut boxes = world.colliders(&area.swept(movement).swept([0.0, step, 0.0]));
    boxes.extend_from_slice(others);
    let done = if movement == [0.0; 3] { movement } else { collide_with(movement, area, &boxes) };
    let blocked_across = movement[0] != done[0] || movement[2] != done[2];
    let landed = movement[1] != done[1] && movement[1] < 0.0;
    if step > 0.0 && (landed || on_ground) && blocked_across {
        let grounded = if landed { area.moved([0.0, done[1], 0.0]) } else { *area };
        let mut reach = grounded.swept([movement[0], step, movement[2]]);
        if !landed {
            reach = reach.swept([0.0, -1e-5, 0.0]);
        }
        let mut colliders = world.colliders(&reach);
        colliders.extend_from_slice(others);
        // The heights it could step up to: the tops and bottoms of what is round it, low enough.
        let mut heights: Vec<f64> = colliders.iter().flat_map(|b| [b.min[1], b.max[1]]).map(|y| y - grounded.min[1]).filter(|&h| h >= 0.0 && h <= step && h != done[1]).collect();
        heights.sort_by(f64::total_cmp);
        heights.dedup();
        for h in heights {
            let up = collide_with([movement[0], h, movement[2]], &grounded, &colliders);
            if up[0] * up[0] + up[2] * up[2] > done[0] * done[0] + done[2] * done[2] {
                let below = area.min[1] - grounded.min[1];
                return [up[0], up[1] - below, up[2]];
            }
        }
    }
    done
}

/// What a body wants to do this tick: walk ahead at a speed (the game's `zza`,
/// turned by its yaw), and whether it jumps.
#[derive(Clone, Copy, Debug, Default)]
pub struct Intent {
    /// The game's `setSpeed`: its movement speed attribute times how hurried it is.
    pub speed: f64,
    pub yaw: f32,
    pub jump: bool,
    /// Climbing a wall it is up against (a spider).
    pub climbs: bool,
    /// Carried along by water and lava that flow (what lives in water is not).
    pub drifts: bool,
    /// Circling: sideways and forwards (the game's `xxa` and `zza`) instead of straight ahead at its speed.
    pub strafe: Option<(f64, f64)>,
    /// A sulfur cube with a block in it.
    pub ball: Option<Ball>,
}

/// How a sulfur cube with a block in it goes: how much of its speed it keeps bouncing off
/// things, what friction and air drag are multiplied by, and whether it floats.
#[derive(Clone, Copy, Debug)]
pub struct Ball {
    pub bounce: f64,
    pub friction: f64,
    pub drag: f64,
    pub floats: bool,
}

impl Ball {
    /// The game's `computeModifiedFriction`.
    fn slowed(friction: f64, by: f64) -> f64 {
        (1.0 - (1.0 - friction) * by).clamp(0.0, 1.0)
    }

    /// Off what it ran into (the game's `restituteMovementAfterCollisions`). `usual` is how much
    /// speed the air leaves it.
    fn bounced(&self, world: &World<'_>, body: &mut Body, gravity: f64, usual: f64, (pos, vel): ((f64, f64, f64), (f64, f64, f64))) {
        let went = (body.pos.0 - pos.0, body.pos.1 - pos.1, body.pos.2 - pos.2);
        if (vel.0 - went.0).abs() > 1e-5 {
            body.vel.0 = -vel.0 * self.bounce;
        }
        if (vel.2 - went.2).abs() > 1e-5 {
            body.vel.2 = -vel.2 * self.bounce;
        }
        if vel.1 == 0.0 || (vel.1 - went.1).abs() <= 1e-9 {
            return;
        }
        let below = world.name(body.pos.0.floor() as i32, (body.pos.1 - 0.5).floor() as i32, body.pos.2.floor() as i32);
        let keeps = match below {
            _ if vel.1 > 0.0 => self.bounce,
            _ if -vel.1 <= gravity || crate::script::packs::in_tag("block", "suppresses_bounce", below) => 0.0,
            "slime_block" => 1.0,
            _ => self.bounce,
        };
        let part = went.1 / vel.1;
        let drag = 1.0 + part * (Self::slowed(usual, self.drag) - 1.0);
        body.vel.1 = if keeps > 0.0 { (part * gravity - vel.1) * drag * keeps } else { 0.0 };
    }
}

/// Moves a body by what it has in hand, as the game's `Entity.move` does: collides,
/// stands it on what it lands on, stops it against what it hits, and slows it in
/// soul sand and honey. Returns how far it fell onto the ground, if it landed.
pub fn move_body(world: &World<'_>, body: &mut Body, build: &Build) -> Option<f64> {
    move_among(world, body, build, &[])
}

/// The same with other bodies in the way too.
pub fn move_among(world: &World<'_>, body: &mut Body, build: &Build, others: &[Aabb]) -> Option<f64> {
    let area = Aabb::of(body.pos, build.width, build.height);
    let want = [body.vel.0, body.vel.1, body.vel.2];
    let done = collide_among(world, &area, want, body.on_ground, build.step, others);
    body.pos = (body.pos.0 + done[0], body.pos.1 + done[1], body.pos.2 + done[2]);
    let (x_hit, z_hit) = ((want[0] - done[0]).abs() > 1e-5, (want[2] - done[2]).abs() > 1e-5);
    body.horizontal_collision = x_hit || z_hit;
    let mut landed = None;
    if want[1] != 0.0 {
        let hit = want[1] != done[1];
        let was = body.on_ground;
        body.on_ground = hit && want[1] < 0.0;
        if body.on_ground {
            if !was {
                landed = Some(body.fall);
            }
            body.fall = 0.0;
        } else if done[1] < 0.0 {
            body.fall -= done[1];
        }
    }
    // Hitting something stops that way (nothing here bounces but on slime).
    if x_hit {
        body.vel.0 = 0.0;
    }
    if z_hit {
        body.vel.2 = 0.0;
    }
    if want[1] != done[1] {
        let below = (body.pos.0.floor() as i32, (body.pos.1 - 0.5).floor() as i32, body.pos.2.floor() as i32);
        body.vel.1 = if want[1] < 0.0 && world.name(below.0, below.1, below.2) == "slime_block" && -want[1] > build.gravity { -body.vel.1 } else { 0.0 };
    }
    let here = world.name(body.pos.0.floor() as i32, body.pos.1.floor() as i32, body.pos.2.floor() as i32);
    let factor = if here == "water" || speed_factor_of(here) != 1.0 { speed_factor_of(here) } else { speed_factor_of(world.name(body.pos.0.floor() as i32, (body.pos.1 - 0.5).floor() as i32, body.pos.2.floor() as i32)) };
    let factor = factor + (1.0 - factor) * build.feel.strides;
    body.vel.0 *= factor;
    body.vel.2 *= factor;
    landed
}

/// Whether something standing at `at`, `half` as wide to each side, is sunk in the top of a block:
/// where it stood when that was farmland, a sixteenth lower (and it may have dropped a little since).
pub fn in_top(at: (f64, f64, f64), half: f64, block: (i32, i32, i32)) -> bool {
    let (x, y, z) = (f64::from(block.0), f64::from(block.1), f64::from(block.2));
    at.0 + half > x && at.0 - half < x + 1.0 && at.2 + half > z && at.2 - half < z + 1.0 && at.1 > y + 0.7 && at.1 < y + 1.0
}

/// Adds `speed` towards where it faces (the game's `moveRelative`), with `forward` its `zza`.
fn push(body: &mut Body, speed: f64, input: (f64, f64), yaw: f32) {
    let length = input.0 * input.0 + input.1 * input.1;
    if length < 1e-7 {
        return;
    }
    let scale = if length > 1.0 { speed / length.sqrt() } else { speed };
    let (x, z) = (input.0 * scale, input.1 * scale);
    let (sin, cos) = (f64::from(yaw.to_radians().sin()), f64::from(yaw.to_radians().cos()));
    body.vel.0 += x * cos - z * sin;
    body.vel.2 += z * cos + x * sin;
}

/// One tick of a walking body (the game's `LivingEntity.aiStep` and `travel`):
/// tiny movement dropped, a jump if it wants one (or a kick up in water), then
/// moved through air, water or lava. Returns how far it fell if it landed.
pub fn tick(world: &World<'_>, body: &mut Body, build: &Build, intent: Intent) -> Option<f64> {
    tick_among(world, body, build, intent, &[])
}

/// The same with other bodies in the way.
pub fn tick_among(world: &World<'_>, body: &mut Body, build: &Build, intent: Intent, others: &[Aabb]) -> Option<f64> {
    for v in [&mut body.vel.0, &mut body.vel.2, &mut body.vel.1] {
        if v.abs() < 0.003 {
            *v = 0.0;
        }
    }
    let area = Aabb::of(body.pos, build.width, build.height);
    let (water, lava) = if intent.drifts {
        let (depths, push) = world.current(&area, body.vel);
        body.vel = (body.vel.0 + push.0, body.vel.1 + push.1, body.vel.2 + push.2);
        depths
    } else {
        world.fluid_depths(&area)
    };
    let lava = if build.on_lava { 0.0 } else { lava };
    let (in_water, in_lava) = (water > 0.0, lava > 0.0);
    // The depth past which it swims up instead of jumping (the game's `getFluidJumpThreshold`).
    let threshold = if build.low { 0.0 } else { 0.4 };
    if intent.jump {
        if (in_water && water > threshold) || (in_lava && lava > threshold) {
            body.vel.1 += 0.04;
        } else if body.on_ground && body.jump_delay == 0 {
            let here = world.name(body.pos.0.floor() as i32, body.pos.1.floor() as i32, body.pos.2.floor() as i32);
            let below = world.name(body.pos.0.floor() as i32, (body.pos.1 - 0.5).floor() as i32, body.pos.2.floor() as i32);
            let factor = if jump_factor_of(here) == 1.0 { jump_factor_of(below) } else { jump_factor_of(here) };
            body.vel.1 = body.vel.1.max(build.jump * factor);
            body.jump_delay = 10;
        }
    } else {
        body.jump_delay = 0;
    }
    body.jump_delay = body.jump_delay.saturating_sub(1);
    let old_y = body.pos.1;
    let falling = body.vel.1 <= 0.0;
    let landed;
    // One that bounces: a ball, or anything given the bounciness.
    let feel = build.feel;
    let (bouncer, usual) = match intent.ball {
        Some(ball) => (Some(ball), 0.91),
        None => ((feel.bounce > 0.0).then_some(Ball { bounce: feel.bounce, friction: feel.friction, drag: feel.drag, floats: false }), 0.98),
    };
    if in_water || in_lava {
        let (mut drag, mut speed) = (if in_water { 0.8 } else { 0.5 }, 0.02);
        if in_water && build.feel.wades > 0.0 {
            let wades = build.feel.wades * if body.on_ground { 1.0 } else { 0.5 };
            drag += (0.546 - drag) * wades;
            speed += (intent.speed - speed) * wades;
        }
        push(body, speed, intent.strafe.unwrap_or((0.0, intent.speed)), intent.yaw);
        let before = (body.pos, body.vel);
        landed = move_among(world, body, build, others);
        if let Some(ball) = bouncer {
            ball.bounced(world, body, build.gravity, usual, before);
        }
        if in_water {
            body.vel = (body.vel.0 * drag, body.vel.1 * 0.8, body.vel.2 * drag);
        } else {
            body.vel = (body.vel.0 * drag, body.vel.1 * if lava > threshold { 0.5 } else { 0.8 }, body.vel.2 * drag);
        }
        // Sinking a little, or not at all once barely moving (the game's `getFluidFallingAdjustedMovement`).
        let g = build.gravity;
        if g != 0.0 && (in_water || lava <= threshold) {
            body.vel.1 = if falling && (body.vel.1 - 0.005).abs() >= 0.003 && (body.vel.1 - g / 16.0).abs() < 0.003 { -0.003 } else { body.vel.1 - g / 16.0 };
        }
        if in_lava && g != 0.0 {
            body.vel.1 -= g / 4.0;
        }
        // One that floats bobs up.
        if intent.ball.is_some_and(|b| b.floats) {
            let deep = if in_water { water } else { lava } - build.height * 0.2 + 0.2 * (world.shared.world_ticks() as f64 * 0.4).sin();
            body.vel.1 += deep.clamp(0.0, 1.0) * 0.04;
        }
        // Climbing out over the edge.
        if intent.jump && body.horizontal_collision {
            let lifted = Aabb::of((body.pos.0 + body.vel.0, body.pos.1 + body.vel.1 + 0.6 - body.pos.1 + old_y, body.pos.2 + body.vel.2), build.width, build.height);
            if world.colliders(&lifted).iter().all(|b| !overlaps(b, &lifted)) {
                body.vel.1 = 0.3;
            }
        }
        body.fall = 0.0;
    } else {
        let below = world.name(body.pos.0.floor() as i32, (body.pos.1 - 0.5).floor() as i32, body.pos.2.floor() as i32);
        let block_friction = if !body.on_ground {
            1.0
        } else if feel.friction == 1.0 {
            friction_of(below)
        } else {
            Ball::slowed(friction_of(below), feel.friction)
        };
        let speed = if body.on_ground {
            if block_friction > 0.6 || feel.friction != 1.0 { intent.speed * (0.216 / block_friction.max(0.1).powi(3)) } else { intent.speed }
        } else {
            0.02
        };
        push(body, speed, intent.strafe.unwrap_or((0.0, intent.speed)), intent.yaw);
        if intent.climbs && body.horizontal_collision {
            body.vel.0 = body.vel.0.clamp(-0.15, 0.15);
            body.vel.2 = body.vel.2.clamp(-0.15, 0.15);
            body.vel.1 = body.vel.1.max(-0.15);
        }
        let before = (body.pos, body.vel);
        landed = move_among(world, body, build, others);
        if let Some(ball) = &bouncer {
            ball.bounced(world, body, build.gravity, usual, before);
        }
        if let Some(ball) = &intent.ball {
            let air = Ball::slowed(0.91, ball.drag);
            let across = if block_friction < 1.0 { Ball::slowed(block_friction, ball.friction) } else { 1.0 } * air;
            body.vel = (body.vel.0 * across, (body.vel.1 - build.gravity) * air, body.vel.2 * across);
            return landed;
        }
        if intent.climbs && body.horizontal_collision {
            body.vel.1 = 0.2;
            body.fall = 0.0;
        }
        let (across, down) = if feel.drag == 1.0 { (0.91, 0.98) } else { (Ball::slowed(0.91, feel.drag), Ball::slowed(0.98, feel.drag)) };
        let friction = block_friction * across;
        body.vel = (body.vel.0 * friction, (body.vel.1 - build.gravity) * down, body.vel.2 * friction);
    }
    landed
}

/// A blow's push (the game's `LivingEntity.knockback`): `power` away along
/// (dx, dz), less what it resists, and up off the ground.
pub fn knockback(body: &mut Body, power: f64, dx: f64, dz: f64, resist: f64) {
    let power = power * (1.0 - resist);
    if power <= 0.0 {
        return;
    }
    let length = (dx * dx + dz * dz).sqrt();
    let (ux, uz) = if length < 1e-5 { (0.0, 0.0) } else { (dx / length * power, dz / length * power) };
    body.vel.0 = body.vel.0 / 2.0 + ux;
    body.vel.2 = body.vel.2 / 2.0 + uz;
    if body.on_ground {
        body.vel.1 = (body.vel.1 / 2.0 + power).min(0.4);
    }
}

/// What a moving block carries with it: which body, from where, and to where.
pub type Carry<T> = Vec<(T, (f64, f64, f64), (f64, f64, f64))>;

/// Where something `width` wide and `height` tall standing at `at` is carried to by a block
/// that has come into `cell` moving `dir`: just clear of it, that way. `None` if it was not
/// in the way.
pub fn carried_out(at: (f64, f64, f64), width: f64, height: f64, cell: (i32, i32, i32), dir: (i32, i32, i32)) -> Option<(f64, f64, f64)> {
    let half = width / 2.0;
    let overlap = |lo: f64, hi: f64, cell: i32| lo < f64::from(cell) + 1.0 && hi > f64::from(cell);
    if !(overlap(at.0 - half, at.0 + half, cell.0) && overlap(at.1, at.1 + height, cell.1) && overlap(at.2 - half, at.2 + half, cell.2)) {
        return None;
    }
    const CLEAR: f64 = 0.01;
    // Its near edge is put at the block's far face.
    let along = |at: f64, before: f64, after: f64, cell: i32, dir: i32| match dir {
        1 => f64::from(cell) + 1.0 + before + CLEAR,
        -1 => f64::from(cell) - after - CLEAR,
        _ => at,
    };
    Some((along(at.0, half, half, cell.0, dir.0), along(at.1, 0.0, height, cell.1, dir.1), along(at.2, half, half, cell.2, dir.2)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_body_thrown_across_the_world_goes_a_hundred_blocks_at_most() {
        let config = crate::config::Config { world_dir: std::path::PathBuf::new(), world_type: "flat".into(), ..Default::default() };
        let shared = Shared::new(config, Default::default()).unwrap();
        let world = World { shared: &shared, on_lava: false };
        let went = collide(&world, &Aabb::of((0.5, 100.0, 0.5), 0.6, 1.8), [3.0e7, 3.0e7, 3.0e7], false, 0.6);
        assert!(went.iter().map(|v| v * v).sum::<f64>().sqrt() < MAX_STEP + 1.0e-6, "{went:?}");
    }

    #[test]
    fn no_shape_reaches_further_than_into_the_next_cell_up() {
        // What `World::colliders` counts on: it looks only at the cells a body covers and the
        // ones before them. Shapes start in their own cell, and end at most a cell further on.
        for shape in &shapes().shapes {
            for b in shape {
                assert!(b[3] <= 128 && b[4] <= 128 && b[5] <= 128, "{b:?}");
            }
        }
    }

    #[test]
    fn the_games_collision_boxes_are_read() {
        // Stone: a whole block. A bottom slab: half. A fence post: narrow and a block and a half.
        assert_eq!(boxes_of(1), &[[0, 0, 0, 64, 64, 64]]);
        assert_eq!(top_of(1), 16);
        assert!(boxes_of(0).is_empty(), "air");
    }

    #[test]
    fn a_box_slides_against_a_block_up_first_then_across() {
        let area = Aabb::of((0.5, 1.0, 0.5), 0.6, 1.8);
        let block = Aabb { min: [1.0, 1.0, 0.0], max: [2.0, 2.0, 1.0] };
        // Walking into the block: stopped at its face, the other way not.
        let done = collide_with([0.5, 0.0, 0.2], &area, &[block]);
        assert!((done[0] - 0.2).abs() < 1e-9 && (done[2] - 0.2).abs() < 1e-9, "{done:?}");
        // Falling onto a floor.
        let floor = Aabb { min: [0.0, 0.0, 0.0], max: [1.0, 1.0, 1.0] };
        let area = Aabb::of((0.5, 1.3, 0.5), 0.6, 1.8);
        assert!((collide_with([0.0, -0.5, 0.0], &area, &[floor])[1] + 0.3).abs() < 1e-9);
    }
}
