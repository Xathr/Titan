//! The jigsaw: how the game assembles villages and the like from pools of
//! templates. Starting from one piece, each connector of a piece asks its
//! pool for another piece that fits (the right connector, room for it,
//! standing on the ground where pieces are not rigid), and so on outwards.
//! This part only decides which pieces go where; their blocks come later.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use serde_json::Value;

use crate::density::Data;
use crate::random::LegacyRandom;
use crate::structure::{Bounds, Land};
use crate::templates::{self, Jigsaw};

type Pos = (i32, i32, i32);

/// One thing a pool can give.
#[derive(Debug)]
pub enum Element {
    /// A template, placed with a list of processors.
    Template { location: String, processors: Value, rigid: bool, legacy: bool, dry: Option<bool> },
    /// A feature placed at the spot.
    Feature { feature: String, rigid: bool },
    /// Several elements placed together; the first gives the connectors.
    List { elements: Vec<Arc<Element>>, rigid: bool },
    Empty,
}

impl Element {
    pub fn rigid(&self) -> bool {
        match self {
            Self::Template { rigid, .. } | Self::Feature { rigid, .. } | Self::List { rigid, .. } => *rigid,
            Self::Empty => true,
        }
    }

    fn size(&self) -> Pos {
        match self {
            Self::Template { location, .. } => templates::raw(location).map_or((0, 0, 0), |t| t.size),
            Self::List { elements, .. } => elements.iter().map(|e| e.size()).fold((0, 0, 0), |a, b| (a.0.max(b.0), a.1.max(b.1), a.2.max(b.2))),
            _ => (0, 0, 0),
        }
    }

    /// The box the element fills when put at `position`, turned.
    fn bounds(&self, position: Pos, rotation: u8) -> Bounds {
        match self {
            Self::Template { .. } => {
                let size = self.size();
                let far = turn((size.0 - 1, size.1 - 1, size.2 - 1), rotation);
                [position.0 + far.0.min(0), position.1, position.2 + far.2.min(0), position.0 + far.0.max(0), position.1 + far.1, position.2 + far.2.max(0)]
            }
            Self::List { elements, .. } => elements
                .iter()
                .filter(|e| !matches!(***e, Self::Empty))
                .map(|e| e.bounds(position, rotation))
                .reduce(|a, b| [a[0].min(b[0]), a[1].min(b[1]), a[2].min(b[2]), a[3].max(b[3]), a[4].max(b[4]), a[5].max(b[5])])
                .unwrap_or([position.0, position.1, position.2, position.0, position.1, position.2]),
            _ => [position.0, position.1, position.2, position.0, position.1, position.2],
        }
    }

    /// The element's connectors, in the world, as they lie in it.
    pub fn connectors(&self, position: Pos, rotation: u8) -> Vec<Jigsaw> {
        match self {
            Self::Template { location, .. } => {
                let Some(raw) = templates::raw(location) else { return Vec::new() };
                raw.jigsaws
                    .iter()
                    .map(|j| {
                        let turned = turn(j.pos, rotation);
                        Jigsaw { pos: (turned.0 + position.0, turned.1 + position.1, turned.2 + position.2), front: turn_direction(j.front, rotation), top: turn_direction(j.top, rotation), ..j.clone() }
                    })
                    .collect()
            }
            Self::List { elements, .. } => elements.iter().flat_map(|e| e.connectors(position, rotation)).collect(),
            _ => Vec::new(),
        }
    }

    /// The same in the order the game tries them.
    fn jigsaws(&self, position: Pos, rotation: u8, random: &mut LegacyRandom) -> Vec<Jigsaw> {
        match self {
            Self::Template { .. } => {
                let mut list = self.connectors(position, rotation);
                shuffle(&mut list, random);
                list.sort_by_key(|j| std::cmp::Reverse(j.selection_priority));
                list
            }
            // A feature hangs from one connector pointing down.
            Self::Feature { .. } => vec![Jigsaw { pos: position, front: 0, top: 3, rollable: true, name: String::new(), pool: "empty".to_owned(), target: "empty".to_owned(), placement_priority: 0, selection_priority: 0, final_state: "air".to_owned() }],
            Self::List { elements, .. } => elements.first().map_or_else(Vec::new, |e| e.jigsaws(position, rotation, random)),
            Self::Empty => Vec::new(),
        }
    }
}

/// A spot of a template turned about its corner (0 none, 1 a quarter clockwise, 2 half, 3 a quarter the other way).
pub fn turn(pos: Pos, rotation: u8) -> Pos {
    match rotation {
        1 => (-pos.2, pos.1, pos.0),
        2 => (-pos.0, pos.1, -pos.2),
        3 => (pos.2, pos.1, -pos.0),
        _ => pos,
    }
}

/// A direction (0 down, 1 up, 2 north, 3 south, 4 west, 5 east) turned.
fn turn_direction(direction: u8, rotation: u8) -> u8 {
    const ROUND: [u8; 4] = [2, 5, 3, 4];
    match ROUND.iter().position(|d| *d == direction) {
        Some(i) => ROUND[(i + usize::from(rotation)) % 4],
        None => direction,
    }
}

fn step(direction: u8) -> Pos {
    [(0, -1, 0), (0, 1, 0), (0, 0, -1), (0, 0, 1), (-1, 0, 0), (1, 0, 0)][usize::from(direction)]
}

/// The game's `Util.shuffle`.
fn shuffle<T>(list: &mut [T], random: &mut LegacyRandom) {
    for i in (2..=list.len()).rev() {
        let swap_to = random.next_int_bounded(i as i32) as usize;
        list.swap(i - 1, swap_to);
    }
}

#[derive(Debug)]
pub struct Pool {
    elements: Vec<Arc<Element>>,
    /// The elements again, each as many times as its weight.
    weighted: Vec<usize>,
    fallback: String,
    is_empty_pool: bool,
}

impl Pool {
    fn shuffled(&self, random: &mut LegacyRandom) -> Vec<Arc<Element>> {
        let mut list = self.weighted.clone();
        shuffle(&mut list, random);
        list.into_iter().map(|i| self.elements[i].clone()).collect()
    }

    /// The tallest thing the pool can give.
    fn max_height(&self) -> i32 {
        self.elements.iter().filter(|e| !matches!(***e, Element::Empty)).map(|e| e.size().1.max(1)).max().unwrap_or(0)
    }
}

fn bare(name: &str) -> &str {
    name.strip_prefix("minecraft:").unwrap_or(name)
}

/// One element of a pool; those of a list lie the way the list does.
fn element_of(element: &Value, list_rigid: Option<bool>) -> Element {
    let rigid = list_rigid.unwrap_or(element["projection"].as_str() != Some("terrain_matching"));
    let kind = bare(element["element_type"].as_str().unwrap_or(""));
    match kind {
        "legacy_single_pool_element" | "single_pool_element" => Element::Template { location: bare(element["location"].as_str().unwrap_or("")).to_owned(), processors: element["processors"].clone(), rigid, legacy: kind.starts_with("legacy"), dry: element.get("override_liquid_settings").map(|v| v == "ignore_waterlogging") },
        "feature_pool_element" => Element::Feature { feature: bare(element["feature"].as_str().unwrap_or("")).to_owned(), rigid },
        "list_pool_element" => Element::List { elements: element["elements"].as_array().into_iter().flatten().map(|e| Arc::new(element_of(e, Some(rigid)))).collect(), rigid },
        _ => Element::Empty,
    }
}

/// Every pool of the data, by name.
pub fn pools(data: &Data) -> HashMap<String, Pool> {
    data.template_pools()
        .iter()
        .map(|(name, pool)| {
            let mut elements = Vec::new();
            let mut weighted = Vec::new();
            for entry in pool["elements"].as_array().into_iter().flatten() {
                let made = element_of(&entry["element"], None);
                for _ in 0..entry["weight"].as_i64().unwrap_or(1) {
                    weighted.push(elements.len());
                }
                elements.push(Arc::new(made));
            }
            (bare(name).to_owned(), Pool { elements, weighted, fallback: bare(pool["fallback"].as_str().unwrap_or("empty")).to_owned(), is_empty_pool: bare(name) == "empty" })
        })
        .collect()
}

/// Where two pieces meet; the land is shaped up to these.
#[derive(Debug, Clone)]
pub struct Junction {
    pub x: i32,
    pub ground_y: i32,
    pub z: i32,
    pub delta_y: i32,
    pub rigid: bool,
}

/// A piece of an assembled structure.
#[derive(Debug, Clone)]
pub struct Placed {
    pub element: Arc<Element>,
    pub position: Pos,
    pub rotation: u8,
    pub bounds: Bounds,
    pub ground_level_delta: i32,
    /// Whether its blocks stay dry where they are put into water.
    pub dry: bool,
    pub junctions: Vec<Junction>,
}

/// The room pieces may still take: a box, less the boxes already taken.
struct Free {
    bounds: [f64; 6],
    taken: Vec<Bounds>,
}

impl Free {
    fn of(bounds: Bounds) -> Self {
        Self { bounds: [f64::from(bounds[0]), f64::from(bounds[1]), f64::from(bounds[2]), f64::from(bounds[3] + 1), f64::from(bounds[4] + 1), f64::from(bounds[5] + 1)], taken: Vec::new() }
    }

    /// Whether a box (shrunk a little, as the game does) lies wholly in the free room.
    fn fits(&self, b: &Bounds) -> bool {
        let low = [f64::from(b[0]) + 0.25, f64::from(b[1]) + 0.25, f64::from(b[2]) + 0.25];
        let high = [f64::from(b[3]) + 0.75, f64::from(b[4]) + 0.75, f64::from(b[5]) + 0.75];
        if (0..3).any(|a| low[a] < self.bounds[a] || high[a] > self.bounds[a + 3]) {
            return false;
        }
        !self.taken.iter().any(|t| (0..3).all(|a| low[a] < f64::from(t[a + 3] + 1) && high[a] > f64::from(t[a])))
    }
}

struct Waiting {
    piece: usize,
    free: Rc<RefCell<Free>>,
    depth: i32,
    priority: i32,
}

pub struct Settings<'a> {
    pub pools: &'a HashMap<String, Pool>,
    pub start_pool: &'a str,
    pub max_depth: i32,
    pub max_distance: i32,
    pub expansion_hack: bool,
    /// Whether the first piece is set on the ground.
    pub project_to_surface: bool,
    /// Pools that stand for others in this start (`PoolAliasLookup`).
    pub aliases: &'a HashMap<String, String>,
    /// The connector of the first piece the start is set by.
    pub start_jigsaw: Option<&'a str>,
    /// Room kept free at the bottom and the top of the world.
    pub padding: (i32, i32),
    /// `liquid_settings` of `ignore_waterlogging`.
    pub dry: bool,
}

impl Settings<'_> {
    /// A pool by name, after its alias.
    fn pool(&self, name: &str) -> Option<&Pool> {
        let name = bare(name);
        self.pools.get(self.aliases.get(name).map_or(name, String::as_str))
    }
}

/// `JigsawPlacement.addPieces`: the pieces of a structure starting at the chunk
/// corner `position`, and the spot its biome is judged at.
pub fn assemble(settings: &Settings<'_>, position: Pos, random: &mut LegacyRandom, land: &dyn Land, biome_ok: &dyn Fn(i32, i32, i32) -> bool) -> Option<(Vec<Placed>, Pos)> {
    let rotation = random.next_int_bounded(4) as u8;
    let pool = settings.pool(settings.start_pool)?;
    if pool.weighted.is_empty() {
        return None;
    }
    let element = pool.elements[pool.weighted[random.next_int_bounded(pool.weighted.len() as i32) as usize]].clone();
    if matches!(*element, Element::Empty) {
        return None;
    }
    // A start set by a named connector: the piece is moved so that connector is at the start.
    let anchor = match settings.start_jigsaw {
        Some(name) => {
            let found = element.jigsaws(position, rotation, random).into_iter().find(|j| bare(&j.name) == bare(name))?;
            (found.pos.0 - position.0, found.pos.1 - position.1, found.pos.2 - position.2)
        }
        None => (0, 0, 0),
    };
    let position = (position.0 - anchor.0, position.1 - anchor.1, position.2 - anchor.2);
    let mut bounds = element.bounds(position, rotation);
    let (center_x, center_z) = ((bounds[3] + bounds[0]) / 2, (bounds[5] + bounds[2]) / 2);
    let bottom_y = if settings.project_to_surface {
        // Somewhere up and down the column the biome must be right.
        if !(land.level().0..land.level().1).step_by(4).any(|y| biome_ok(center_x, y, center_z)) {
            return None;
        }
        position.1 + land.top_y(center_x, center_z) + 1
    } else {
        position.1
    };
    let lift = bottom_y - (bounds[1] + 1);
    bounds[1] += lift;
    bounds[4] += lift;
    // `isStartTooCloseToWorldHeightLimits`.
    if settings.padding != (0, 0) && (bounds[1] < land.level().0 + settings.padding.0 || bounds[4] > land.level().1 - settings.padding.1) {
        return None;
    }
    let center = Placed { element, position: (position.0, position.1 + lift, position.2), rotation, bounds, ground_level_delta: 1, dry: settings.dry, junctions: Vec::new() };
    let center_y = bottom_y + anchor.1;
    let mut pieces = vec![center];
    if settings.max_depth > 0 {
        let d = settings.max_distance;
        let mut free = Free::of([center_x - d, (center_y - d).max(land.level().0 + settings.padding.0), center_z - d, center_x + d, (center_y + d).min(land.level().1 - settings.padding.1), center_z + d]);
        free.taken.push(bounds);
        let free = Rc::new(RefCell::new(free));
        let mut waiting: Vec<Waiting> = Vec::new();
        place_children(settings, &mut pieces, 0, &free, 0, random, land, &mut waiting);
        // The highest priority first; among equals, the first to wait.
        while let Some(next) = (0..waiting.len()).max_by_key(|&i| (waiting[i].priority, std::cmp::Reverse(i))) {
            let state = waiting.remove(next);
            place_children(settings, &mut pieces, state.piece, &state.free, state.depth, random, land, &mut waiting);
        }
    }
    Some((pieces, (center_x, center_y, center_z)))
}

#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
fn place_children(settings: &Settings<'_>, pieces: &mut Vec<Placed>, source_index: usize, context_free: &Rc<RefCell<Free>>, depth: i32, random: &mut LegacyRandom, land: &dyn Land, waiting: &mut Vec<Waiting>) {
    let source = pieces[source_index].clone();
    let source_rigid = source.element.rigid();
    let source_bounds = source.bounds;
    let source_y = source_bounds[1];
    let mut source_free: Option<Rc<RefCell<Free>>> = None;
    'connectors: for jigsaw in source.element.jigsaws(source.position, source.rotation, random) {
        let front = step(jigsaw.front);
        let target_pos = (jigsaw.pos.0 + front.0, jigsaw.pos.1 + front.1, jigsaw.pos.2 + front.2);
        let local_y = jigsaw.pos.1 - source_y;
        let mut base_height: Option<i32> = None;
        let Some(pool) = settings.pool(&jigsaw.pool) else { continue };
        if pool.weighted.is_empty() && !pool.is_empty_pool {
            continue;
        }
        let Some(fallback) = settings.pools.get(pool.fallback.as_str()) else { continue };
        if fallback.weighted.is_empty() && !fallback.is_empty_pool {
            continue;
        }
        let inside = target_pos.0 >= source_bounds[0] && target_pos.0 <= source_bounds[3] && target_pos.1 >= source_bounds[1] && target_pos.1 <= source_bounds[4] && target_pos.2 >= source_bounds[2] && target_pos.2 <= source_bounds[5];
        let free = if inside { source_free.get_or_insert_with(|| Rc::new(RefCell::new(Free::of(source_bounds)))).clone() } else { context_free.clone() };
        let mut candidates = Vec::new();
        if depth != settings.max_depth {
            candidates.extend(pool.shuffled(random));
        }
        candidates.extend(fallback.shuffled(random));
        for candidate in candidates {
            if matches!(*candidate, Element::Empty) {
                break;
            }
            let mut rotations = [0u8, 1, 2, 3];
            shuffle(&mut rotations, random);
            for rotation in rotations {
                let target_jigsaws = candidate.jigsaws((0, 0, 0), rotation, random);
                let hack_box = candidate.bounds((0, 0, 0), rotation);
                // Leave headroom for what the new piece will itself hold inside it.
                let expand_to = if !settings.expansion_hack || hack_box[4] - hack_box[1] + 1 > 16 {
                    0
                } else {
                    target_jigsaws
                        .iter()
                        .map(|j| {
                            let f = step(j.front);
                            let p = (j.pos.0 + f.0, j.pos.1 + f.1, j.pos.2 + f.2);
                            if !(p.0 >= hack_box[0] && p.0 <= hack_box[3] && p.1 >= hack_box[1] && p.1 <= hack_box[4] && p.2 >= hack_box[2] && p.2 <= hack_box[5]) {
                                return 0;
                            }
                            let child = settings.pool(&j.pool);
                            let child_size = child.map_or(0, Pool::max_height);
                            let fallback_size = child.and_then(|c| settings.pools.get(c.fallback.as_str())).map_or(0, Pool::max_height);
                            child_size.max(fallback_size)
                        })
                        .max()
                        .unwrap_or(0)
                };
                for target in &target_jigsaws {
                    let attaches = jigsaw.front == (target.front ^ 1) && (jigsaw.rollable || jigsaw.top == target.top) && (target.name.is_empty() || jigsaw.target == target.name);
                    if !attaches {
                        continue;
                    }
                    let raw_position = (target_pos.0 - target.pos.0, target_pos.1 - target.pos.1, target_pos.2 - target.pos.2);
                    let raw_bounds = candidate.bounds(raw_position, rotation);
                    let target_rigid = candidate.rigid();
                    let delta_y = local_y - target.pos.1 + front.1;
                    let target_y = if source_rigid && target_rigid {
                        source_y + delta_y
                    } else {
                        *base_height.get_or_insert_with(|| land.top_y(jigsaw.pos.0, jigsaw.pos.2) + 1) - target.pos.1
                    };
                    let y_offset = target_y - raw_bounds[1];
                    let mut bounds = raw_bounds;
                    bounds[1] += y_offset;
                    bounds[4] += y_offset;
                    let position = (raw_position.0, raw_position.1 + y_offset, raw_position.2);
                    if expand_to > 0 {
                        let new_size = (expand_to + 1).max(bounds[4] - bounds[1]);
                        bounds[4] = bounds[4].max(bounds[1] + new_size);
                    }
                    if !free.borrow().fits(&bounds) {
                        continue;
                    }
                    let ground_level_delta = if target_rigid { source.ground_level_delta - delta_y } else { 1 };
                    free.borrow_mut().taken.push(bounds);
                    let junction_y = if source_rigid {
                        source_y + local_y
                    } else if target_rigid {
                        target_y + target.pos.1
                    } else {
                        *base_height.get_or_insert_with(|| land.top_y(jigsaw.pos.0, jigsaw.pos.2) + 1) + delta_y / 2
                    };
                    pieces[source_index].junctions.push(Junction { x: target_pos.0, ground_y: junction_y - local_y + source.ground_level_delta, z: target_pos.2, delta_y, rigid: target_rigid });
                    let junction = Junction { x: jigsaw.pos.0, ground_y: junction_y - target.pos.1 + ground_level_delta, z: jigsaw.pos.2, delta_y: -delta_y, rigid: source_rigid };
                    pieces.push(Placed { element: candidate.clone(), position, rotation, bounds, ground_level_delta, dry: settings.dry, junctions: vec![junction] });
                    if depth < settings.max_depth {
                        waiting.push(Waiting { piece: pieces.len() - 1, free: free.clone(), depth: depth + 1, priority: jigsaw.placement_priority });
                    }
                    continue 'connectors;
                }
            }
        }
    }
}
