//! Paths for creatures that walk, found as the game's pathfinder finds them.
//!
//! A port of the game's `PathFinder` and `WalkNodeEvaluator`. The world is
//! read as a grid of path types (open, walkable, a fence, water, fire, a door,
//! danger next to it...), each block state's own type taken from the game
//! (`data/path_types.bin`). Each kind of creature puts its own cost on each
//! type, or keeps out of it altogether (a cost below 0): animals keep out of
//! fire and avoid going next to it, striders walk on lava, turtles keep out of
//! doors. A* search then looks from where the creature stands, stepping to the
//! four cells round and the four corners, up a block (or its step), down off
//! ledges no higher than it is willing to fall, through water if it floats,
//! and stops after looking at sixteen cells for every block of its follow
//! range, taking the nearest it got if it could not reach the target.

use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashMap};

use crate::physics::{self, Aabb};
use crate::world::{ChunkHash, Sight};

/// The game's path types, by their number.
#[allow(dead_code)]
pub mod kind {
    pub const BLOCKED: u8 = 0;
    pub const OPEN: u8 = 1;
    pub const WALKABLE: u8 = 2;
    pub const WALKABLE_DOOR: u8 = 3;
    pub const DROP_DOWN: u8 = 4;
    pub const POWDER_SNOW: u8 = 5;
    pub const ON_TOP_OF_POWDER_SNOW: u8 = 6;
    pub const FENCE: u8 = 7;
    pub const LAVA: u8 = 8;
    pub const WATER: u8 = 9;
    pub const WATER_BORDER: u8 = 10;
    pub const RAIL: u8 = 11;
    pub const UNPASSABLE_RAIL: u8 = 12;
    pub const FIRE_IN_NEIGHBOR: u8 = 13;
    pub const FIRE: u8 = 14;
    pub const DAMAGING_IN_NEIGHBOR: u8 = 15;
    pub const DAMAGING: u8 = 16;
    pub const DOOR_OPEN: u8 = 17;
    pub const DOOR_WOOD_CLOSED: u8 = 18;
    pub const DOOR_IRON_CLOSED: u8 = 19;
    pub const BREACH: u8 = 20;
    pub const LEAVES: u8 = 21;
    pub const STICKY: u8 = 22;
    pub const AVOID_IN_AIR: u8 = 23;
    pub const DAMAGE_CAUTIOUS: u8 = 24;
    pub const ON_TOP_OF_DROP_DOWN: u8 = 25;
    pub const BIG_MOBS_CLOSE_TO_DANGER: u8 = 26;
}
use kind::*;

/// What each type costs a creature that has not been told otherwise (the game's `PathType` malus).
pub const DEFAULT_MALUS: [f32; 27] = [-1.0, 0.0, 0.0, 0.0, 0.0, -1.0, 0.0, -1.0, -1.0, 8.0, 8.0, 0.0, -1.0, 8.0, 16.0, 8.0, -1.0, 0.0, -1.0, -1.0, 4.0, -1.0, 8.0, 0.0, 0.0, 0.0, 4.0];

/// The path type of each block state on its own, from the game.
fn type_of_state(state: u16) -> u8 {
    static TYPES: &[u8] = include_bytes!("../data/path_types.bin");
    TYPES.get(usize::from(state)).copied().unwrap_or(BLOCKED)
}

fn state_type(sight: &Sight<'_>, x: i32, y: i32, z: i32) -> u8 {
    match sight.block(x, y, z) {
        Some(s) => type_of_state(s),
        None => BLOCKED,
    }
}

/// The type of a cell for a body standing in it (the game's `getPathTypeStatic`):
/// open air over something walkable is walkable, or less, next to danger.
pub fn type_at(sight: &Sight<'_>, x: i32, y: i32, z: i32) -> u8 {
    let t = state_type(sight, x, y, z);
    if t != OPEN {
        return t;
    }
    match state_type(sight, x, y - 1, z) {
        OPEN | WATER | LAVA | WALKABLE => OPEN,
        FIRE => FIRE,
        DAMAGING => DAMAGING,
        STICKY => STICKY,
        POWDER_SNOW => ON_TOP_OF_POWDER_SNOW,
        DAMAGE_CAUTIOUS => DAMAGE_CAUTIOUS,
        DROP_DOWN => ON_TOP_OF_DROP_DOWN,
        _ => {
            // Walkable, unless danger is next to it (the game's `checkNeighbourBlocks`).
            for dx in -1..=1 {
                for dy in -1..=1 {
                    for dz in -1..=1 {
                        if dx == 0 && dz == 0 {
                            continue;
                        }
                        match state_type(sight, x + dx, y + dy, z + dz) {
                            DAMAGING => return DAMAGING_IN_NEIGHBOR,
                            FIRE | LAVA => return FIRE_IN_NEIGHBOR,
                            WATER => return WATER_BORDER,
                            DAMAGE_CAUTIOUS => return DAMAGE_CAUTIOUS,
                            _ => {}
                        }
                    }
                }
            }
            WALKABLE
        }
    }
}

/// A creature, as the pathfinder sees it.
#[derive(Clone, Debug)]
pub struct Walker {
    pub width: f64,
    pub height: f64,
    pub step: f64,
    pub malus: [f32; 27],
    /// It opens wooden doors (a villager, a piglin, a zombie on hard).
    pub opens_doors: bool,
    /// It keeps its head above water, and so may path across it.
    pub floats: bool,
    /// How far it is willing to drop.
    pub max_fall: i32,
    /// How far it looks (its follow range): the longest path, and a sixteenth of how many cells it may look at.
    pub range: f64,
    /// Where it is, and whether it stands on the ground.
    pub pos: (f64, f64, f64),
    pub on_ground: bool,
    /// Whether it stands on lava (a strider).
    pub on_lava: bool,
}

#[derive(Clone, Debug)]
struct Node {
    x: i32,
    y: i32,
    z: i32,
    g: f32,
    h: f32,
    f: f32,
    walked: f32,
    came_from: Option<usize>,
    closed: bool,
    in_open: bool,
    kind: u8,
    malus: f32,
}

impl Node {
    fn distance(&self, x: i32, y: i32, z: i32) -> f32 {
        let (dx, dy, dz) = ((x - self.x) as f32, (y - self.y) as f32, (z - self.z) as f32);
        (dx * dx + dy * dy + dz * dz).sqrt()
    }
}

/// An entry of the open set: a node and the cost it was put in with (older entries are skipped).
#[derive(PartialEq)]
struct Open(f32, usize);

impl Eq for Open {}
impl PartialOrd for Open {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for Open {
    fn cmp(&self, other: &Self) -> Ordering {
        other.0.total_cmp(&self.0).then(other.1.cmp(&self.1))
    }
}

struct Search<'a> {
    world: physics::World<'a>,
    sight: Sight<'a>,
    walker: &'a Walker,
    nodes: Vec<Node>,
    at: HashMap<(i32, i32, i32), usize, ChunkHash>,
    /// The path type of each cell as this creature finds it.
    types: HashMap<(i32, i32, i32), u8, ChunkHash>,
    /// The path type of each cell on its own.
    cells_types: std::cell::RefCell<HashMap<(i32, i32, i32), u8, ChunkHash>>,
    /// The creature's size in cells.
    cells: (i32, i32),
    mob_block: (i32, i32, i32),
}

impl<'a> Search<'a> {
    fn state_type(&self, x: i32, y: i32, z: i32) -> u8 {
        state_type(&self.sight, x, y, z)
    }

    fn static_type(&self, x: i32, y: i32, z: i32) -> u8 {
        *self.cells_types.borrow_mut().entry((x, y, z)).or_insert_with(|| type_at(&self.sight, x, y, z))
    }

    fn malus(&self, t: u8) -> f32 {
        self.walker.malus[usize::from(t)]
    }

    /// The type of a cell for this creature, over every cell its body takes up
    /// (the game's `getPathTypeOfMob`), remembered for the search.
    fn cached_type(&mut self, x: i32, y: i32, z: i32) -> u8 {
        if let Some(&t) = self.types.get(&(x, y, z)) {
            return t;
        }
        let t = self.mob_type(x, y, z);
        self.types.insert((x, y, z), t);
        t
    }

    fn mob_type(&self, x: i32, y: i32, z: i32) -> u8 {
        let mut seen: Vec<u8> = Vec::with_capacity(4);
        let (w, h) = self.cells;
        for dx in 0..w {
            for dy in 0..h {
                for dz in 0..w {
                    let mut t = self.static_type(x + dx, y + dy, z + dz);
                    if t == DOOR_WOOD_CLOSED && self.walker.opens_doors {
                        t = WALKABLE_DOOR;
                    }
                    let (mx, my, mz) = self.mob_block;
                    if t == RAIL && self.static_type(mx, my, mz) != RAIL && self.static_type(mx, my - 1, mz) != RAIL {
                        t = UNPASSABLE_RAIL;
                    }
                    if !seen.contains(&t) {
                        seen.push(t);
                    }
                }
            }
        }
        if seen.len() == 1 {
            return seen[0];
        }
        // The game keeps these as a set in its order of types, and goes through them in that order.
        seen.sort_unstable();
        if seen.contains(&FENCE) {
            return FENCE;
        }
        if seen.contains(&UNPASSABLE_RAIL) {
            return UNPASSABLE_RAIL;
        }
        let mut highest = BLOCKED;
        let mut highest_malus = self.malus(BLOCKED);
        for &t in &seen {
            let m = self.malus(t);
            if m < 0.0 {
                return t;
            }
            if m >= highest_malus {
                highest_malus = m;
                highest = t;
            }
        }
        let here = self.static_type(x, y, z);
        if w > 1 {
            if self.malus(here) < highest_malus && self.malus(BIG_MOBS_CLOSE_TO_DANGER) < highest_malus {
                return BIG_MOBS_CLOSE_TO_DANGER;
            }
            return highest;
        }
        if here == OPEN && highest != OPEN && highest_malus == 0.0 {
            return OPEN;
        }
        highest
    }

    fn node(&mut self, x: i32, y: i32, z: i32) -> usize {
        if let Some(&i) = self.at.get(&(x, y, z)) {
            return i;
        }
        self.nodes.push(Node { x, y, z, g: 0.0, h: 0.0, f: 0.0, walked: 0.0, came_from: None, closed: false, in_open: false, kind: BLOCKED, malus: 0.0 });
        let i = self.nodes.len() - 1;
        self.at.insert((x, y, z), i);
        i
    }

    fn node_with_cost(&mut self, x: i32, y: i32, z: i32, t: u8, cost: f32) -> usize {
        let i = self.node(x, y, z);
        self.nodes[i].kind = t;
        self.nodes[i].malus = self.nodes[i].malus.max(cost);
        i
    }

    fn blocked_node(&mut self, x: i32, y: i32, z: i32) -> usize {
        let i = self.node(x, y, z);
        self.nodes[i].kind = BLOCKED;
        self.nodes[i].malus = -1.0;
        i
    }

    /// The height of the floor of a cell: the top of what is under it, or half way
    /// up the water for a creature that floats.
    fn floor_level(&self, x: i32, y: i32, z: i32) -> f64 {
        if self.walker.floats && self.water_at(x, y, z) {
            return f64::from(y) + 0.5;
        }
        let below = self.sight.block(x, y - 1, z);
        let top = below.map_or(64, |s| physics::boxes_of(s).iter().map(|b| b[4]).max().unwrap_or(0));
        f64::from(y - 1) + if below.is_some_and(|s| physics::boxes_of(s).is_empty()) { 0.0 } else { f64::from(top) / 64.0 }
    }

    fn water_at(&self, x: i32, y: i32, z: i32) -> bool {
        self.sight.block(x, y, z).is_some_and(|s| self.world.shared.world.blocks().fluid_of(s).is_some_and(|f| f.0 == crate::fluid::Fluid::Water))
    }

    fn collides(&self, area: &Aabb) -> bool {
        self.world.collides(area)
    }

    fn jump_height(&self) -> f64 {
        self.walker.step.max(1.125)
    }

    /// Whether the body can go straight from where it stands to a node's cell without bumping into anything.
    fn reach_without_collision(&self, to: usize) -> bool {
        let n = &self.nodes[to];
        let w = &self.walker;
        let mut area = Aabb::of(w.pos, w.width, w.height);
        let size = (w.width + w.height + w.width) / 3.0;
        let delta = (f64::from(n.x) - w.pos.0 + w.width / 2.0, f64::from(n.y) - w.pos.1 + w.height / 2.0, f64::from(n.z) - w.pos.2 + w.width / 2.0);
        let length = (delta.0 * delta.0 + delta.1 * delta.1 + delta.2 * delta.2).sqrt();
        let steps = (length / size).ceil().max(1.0) as i32;
        let d = (delta.0 / f64::from(steps), delta.1 / f64::from(steps), delta.2 / f64::from(steps));
        for _ in 0..steps {
            area = Aabb { min: [area.min[0] + d.0, area.min[1] + d.1, area.min[2] + d.2], max: [area.max[0] + d.0, area.max[1] + d.1, area.max[2] + d.2] };
            if self.collides(&area) {
                return false;
            }
        }
        true
    }

    /// The node a creature at `node_height` would go to stepping into the cell
    /// (x, y, z): the cell itself, a block up (a jump), down to the ground below
    /// (a drop), or through water (the game's `findAcceptedNode`).
    #[allow(clippy::too_many_arguments)]
    fn accepted(&mut self, x: i32, y: i32, z: i32, jump: i32, node_height: f64, dir: (i32, i32), current: u8) -> Option<usize> {
        let max_y = self.floor_level(x, y, z);
        if max_y - node_height > self.jump_height() {
            return None;
        }
        let t = self.cached_type(x, y, z);
        let cost = self.malus(t);
        let mut best = (cost >= 0.0).then(|| self.node_with_cost(x, y, z, t, cost));
        let partial = |t: u8| t == FENCE || t == DOOR_WOOD_CLOSED || t == DOOR_IRON_CLOSED;
        if partial(current) && best.is_some_and(|b| self.nodes[b].malus >= 0.0 && !self.reach_without_collision(b)) {
            best = None;
        }
        if t == WALKABLE {
            return best;
        }
        if best.is_none_or(|b| self.nodes[b].malus < 0.0) && jump > 0 && t != FENCE && t != UNPASSABLE_RAIL && t != DROP_DOWN && t != POWDER_SNOW {
            return self.jump_onto(x, y, z, jump, node_height, dir, current);
        }
        if t == WATER && !self.walker.floats {
            // Down through the water to its bottom.
            let mut y = y - 1;
            while y > crate::world::low_y() {
                let t = self.cached_type(x, y, z);
                if t != WATER {
                    return best;
                }
                best = Some(self.node_with_cost(x, y, z, t, self.malus(t)));
                y -= 1;
            }
            return best;
        }
        if t == OPEN {
            // Down to the ground, no further than it is willing to fall.
            let mut down = y - 1;
            while down >= crate::world::low_y() {
                if y - down > self.walker.max_fall {
                    return Some(self.blocked_node(x, down, z));
                }
                let t = self.cached_type(x, down, z);
                let cost = self.malus(t);
                if t != OPEN {
                    return Some(if cost >= 0.0 { self.node_with_cost(x, down, z, t, cost) } else { self.blocked_node(x, down, z) });
                }
                down -= 1;
            }
            return Some(self.blocked_node(x, y, z));
        }
        if partial(t) && best.is_none() {
            let i = self.node(x, y, z);
            let n = &mut self.nodes[i];
            n.closed = true;
            n.kind = t;
            n.malus = DEFAULT_MALUS[usize::from(t)];
            return Some(i);
        }
        best
    }

    #[allow(clippy::too_many_arguments)]
    fn jump_onto(&mut self, x: i32, y: i32, z: i32, jump: i32, node_height: f64, dir: (i32, i32), current: u8) -> Option<usize> {
        let above = self.accepted(x, y + 1, z, jump - 1, node_height, dir, current)?;
        let w = self.walker.width;
        if w >= 1.0 {
            return Some(above);
        }
        let t = self.nodes[above].kind;
        if t != OPEN && t != WALKABLE {
            return Some(above);
        }
        // Room for its body going up from the cell it comes from.
        let (cx, cz) = (f64::from(x - dir.0) + 0.5, f64::from(z - dir.1) + 0.5);
        let half = w / 2.0;
        let (ax, ay, az) = (self.nodes[above].x, self.nodes[above].y, self.nodes[above].z);
        let low = self.floor_level(cx.floor() as i32, y + 1, cz.floor() as i32) + 0.001;
        let high = self.walker.height + self.floor_level(ax, ay, az) - 0.002;
        let room = Aabb { min: [cx - half, low, cz - half], max: [cx + half, high, cz + half] };
        (!self.collides(&room)).then_some(above)
    }

    fn neighbour_ok(&self, n: Option<usize>, current: usize) -> bool {
        n.is_some_and(|n| !self.nodes[n].closed && (self.nodes[n].malus >= 0.0 || self.nodes[current].malus < 0.0))
    }

    fn diagonal_ok(&self, pos: usize, ew: Option<usize>, ns: Option<usize>) -> bool {
        let (Some(ew), Some(ns)) = (ew, ns) else { return false };
        let (p, a, b) = (&self.nodes[pos], &self.nodes[ew], &self.nodes[ns]);
        if b.y > p.y || a.y > p.y {
            return false;
        }
        if a.kind == WALKABLE_DOOR || b.kind == WALKABLE_DOOR {
            return false;
        }
        if self.walker.width > 1.0 && (a.malus > 0.0 || b.malus > 0.0) {
            return false;
        }
        let between_posts = b.kind == FENCE && a.kind == FENCE && self.walker.width < 0.5;
        (b.y < p.y || b.malus >= 0.0 || between_posts) && (a.y < p.y || a.malus >= 0.0 || between_posts)
    }

    /// The nodes a creature can go to from `pos` (the game's `getNeighbors`).
    fn neighbours_of(&mut self, pos: usize) -> Vec<usize> {
        let (x, y, z) = (self.nodes[pos].x, self.nodes[pos].y, self.nodes[pos].z);
        let above = self.cached_type(x, y + 1, z);
        let current = self.cached_type(x, y, z);
        let jump = if self.malus(above) >= 0.0 && current != STICKY { self.walker.step.max(1.0).floor() as i32 } else { 0 };
        let height = self.floor_level(x, y, z);
        // North, east, south, west, as the game goes round them.
        const DIRS: [(i32, i32); 4] = [(0, -1), (1, 0), (0, 1), (-1, 0)];
        let mut out = Vec::with_capacity(8);
        let mut side: [Option<usize>; 4] = [None; 4];
        for (i, d) in DIRS.iter().enumerate() {
            let n = self.accepted(x + d.0, y, z + d.1, jump, height, *d, current);
            side[i] = n;
            if self.neighbour_ok(n, pos) {
                out.push(n.expect("checked"));
            }
        }
        for i in 0..4 {
            let (d, e) = (DIRS[i], DIRS[(i + 1) % 4]);
            if !self.diagonal_ok(pos, side[i], side[(i + 1) % 4]) {
                continue;
            }
            let n = self.accepted(x + d.0 + e.0, y, z + d.1 + e.1, jump, height, d, current);
            if n.is_some_and(|n| !self.nodes[n].closed && self.nodes[n].kind != WALKABLE_DOOR && self.nodes[n].malus >= 0.0) {
                out.push(n.expect("checked"));
            }
        }
        out
    }

    /// Where the search starts: the cell the creature stands in (the game's `getStart`).
    fn start(&mut self) -> Option<usize> {
        let w = self.walker.clone();
        let (bx, bz) = (w.pos.0.floor() as i32, w.pos.2.floor() as i32);
        let mut y = w.pos.1.floor() as i32;
        if w.on_lava && self.sight.block(bx, y, bz).is_some_and(|s| self.state_type_of(s) == LAVA) {
            // A strider's path goes along the top of the lava.
            while self.sight.block(bx, y, bz).is_some_and(|s| self.state_type_of(s) == LAVA) {
                y += 1;
            }
            y -= 1;
        } else if w.floats && self.water_at(bx, y, bz) {
            while self.water_at(bx, y, bz) {
                y += 1;
            }
            y -= 1;
        } else if w.on_ground {
            y = (w.pos.1 + 0.5).floor() as i32;
        } else {
            // In the air: the first cell above something to stand on.
            let mut at = (w.pos.1 + 1.0).floor() as i32;
            while at > crate::world::low_y() {
                y = at;
                at -= 1;
                let below = self.state_type(bx, at, bz);
                if below != OPEN {
                    break;
                }
            }
        }
        let start_ok = |s: &mut Self, x: i32, z: i32| {
            let t = s.cached_type(x, y, z);
            t != OPEN && s.malus(t) >= 0.0
        };
        let (bx, bz) = if start_ok(self, bx, bz) {
            (bx, bz)
        } else {
            let half = w.width / 2.0;
            let corners = [(w.pos.0 - half, w.pos.2 - half), (w.pos.0 - half, w.pos.2 + half), (w.pos.0 + half, w.pos.2 - half), (w.pos.0 + half, w.pos.2 + half)];
            corners.iter().map(|c| (c.0.floor() as i32, c.1.floor() as i32)).find(|c| start_ok(self, c.0, c.1)).unwrap_or((bx, bz))
        };
        let i = self.node(bx, y, bz);
        let t = self.cached_type(bx, y, bz);
        self.nodes[i].kind = t;
        self.nodes[i].malus = self.malus(t);
        Some(i)
    }

    fn state_type_of(&self, state: u16) -> u8 {
        type_of_state(state)
    }
}

/// The cells of a path, last first, and whether it reaches its target.
pub type Found = (Vec<(i32, i32, i32)>, bool);

/// A path from where the creature stands towards `target` (a block): the cells
/// to walk through, last first (so the next is at the end), and whether it gets
/// there or only as near as it could. `None` when it cannot start.
pub fn find(shared: &crate::state::Shared, walker: &Walker, target: (i32, i32, i32), reach: i32) -> Option<Found> {
    let started = std::time::Instant::now();
    let found = find_now(shared, walker, target, reach);
    crate::stats::searched(started);
    found
}

fn find_now(shared: &crate::state::Shared, walker: &Walker, target: (i32, i32, i32), reach: i32) -> Option<Found> {
    let cells = ((walker.width + 1.0).floor() as i32, (walker.height + 1.0).floor() as i32);
    let mob_block = (walker.pos.0.floor() as i32, walker.pos.1.floor() as i32, walker.pos.2.floor() as i32);
    let mut s = Search { world: physics::World { shared, on_lava: walker.on_lava }, sight: shared.world.sight(), walker, nodes: Vec::new(), at: HashMap::default(), types: HashMap::default(), cells_types: Default::default(), cells, mob_block };
    let from = s.start()?;
    let max_visited = (walker.range * 16.0).floor() as usize;
    let max_length = walker.range as f32;
    let (tx, ty, tz) = target;
    let h_of = |n: &Node| n.distance(tx, ty, tz);
    // The node nearest the target so far, for when it cannot be reached.
    let mut best = (h_of(&s.nodes[from]), from);
    s.nodes[from].h = best.0;
    s.nodes[from].f = best.0;
    s.nodes[from].in_open = true;
    let mut open = BinaryHeap::new();
    open.push(Open(s.nodes[from].f, from));
    let mut count = 0;
    let mut reached = None;
    while let Some(Open(f, current)) = open.pop() {
        if s.nodes[current].closed || f != s.nodes[current].f {
            continue;
        }
        count += 1;
        if count >= max_visited {
            break;
        }
        s.nodes[current].closed = true;
        s.nodes[current].in_open = false;
        let c = &s.nodes[current];
        if (c.x - tx).abs() + (c.y - ty).abs() + (c.z - tz).abs() <= reach {
            reached = Some(current);
            break;
        }
        if c.distance(s.nodes[from].x, s.nodes[from].y, s.nodes[from].z) >= max_length {
            continue;
        }
        for n in s.neighbours_of(current) {
            let (cx, cy, cz, cg, cw) = (s.nodes[current].x, s.nodes[current].y, s.nodes[current].z, s.nodes[current].g, s.nodes[current].walked);
            let node = &mut s.nodes[n];
            let step = node.distance(cx, cy, cz);
            node.walked = cw + step;
            let g = cg + step + node.malus;
            if node.walked >= max_length || (node.in_open && g >= node.g) {
                continue;
            }
            node.came_from = Some(current);
            node.g = g;
            let h = h_of(node);
            if h < best.0 {
                best = (h, n);
            }
            node.h = h * 1.5;
            node.f = node.g + node.h;
            node.in_open = true;
            open.push(Open(node.f, n));
        }
    }
    let end = reached.unwrap_or(best.1);
    let mut path = Vec::new();
    let mut at = Some(end);
    while let Some(i) = at {
        let n = &s.nodes[i];
        path.push((n.x, n.y, n.z));
        at = n.came_from;
    }
    Some((path, reached.is_some()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_games_path_types_are_read() {
        assert_eq!(type_of_state(0), OPEN, "air");
        assert_eq!(type_of_state(1), BLOCKED, "stone");
        assert_eq!(DEFAULT_MALUS[usize::from(WATER)], 8.0);
    }
}
