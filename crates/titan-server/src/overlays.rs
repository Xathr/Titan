//! The game's debug overlays: what a developer's game asks to be shown of the server's side of
//! things (`LevelDebugSynchronizers`). Operators only, and nothing is worked out unless asked.

use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};

use titan_protocol::WriteExt;
use titan_protocol::packets::play::{OverlayAt, overlay_packet, pack_position};

use crate::state::Shared;

type Pos = (i32, i32, i32);

/// The overlays Titan has something for, by their numbers in the game's list.
pub mod kind {
    pub const BEES: i32 = 1;
    pub const BRAINS: i32 = 2;
    pub const BREEZES: i32 = 3;
    pub const GOALS: i32 = 4;
    pub const PATHS: i32 = 5;
    /// The blocks a creature is in.
    pub const TOUCHED: i32 = 6;
    pub const HIVES: i32 = 7;
    pub const PLACES: i32 = 8;
    pub const WIRES: i32 = 9;
    pub const VILLAGES: i32 = 10;
    pub const RAIDS: i32 = 11;
    pub const STRUCTURES: i32 = 12;
    pub const LISTENERS: i32 = 13;
    pub const NEIGHBOURS: i32 = 14;
    pub const EVENTS: i32 = 15;
}

/// Who asked for what: a bit for each overlay, by entity id. And all their bits together.
static WATCHERS: Mutex<Vec<(i32, u32)>> = Mutex::new(Vec::new());
static WANTED: AtomicU32 = AtomicU32::new(0);

/// A player asks for these overlays, and no others.
pub fn watch(entity: i32, mask: u32) {
    let mut watchers = WATCHERS.lock().unwrap_or_else(|e| e.into_inner());
    watchers.retain(|(id, _)| *id != entity);
    if mask != 0 {
        watchers.push((entity, mask));
    }
    WANTED.store(watchers.iter().fold(0, |all, (_, m)| all | m), Ordering::Relaxed);
}

pub fn wanted(kind: i32) -> bool {
    WANTED.load(Ordering::Relaxed) >> kind & 1 == 1
}

/// Something happened that an overlay shows: those near who asked are told.
fn event(shared: &Shared, kind: i32, at: Pos, value: &[u8]) {
    tell(shared, kind, at, overlay_packet(OverlayAt::Event, kind, Some(value)));
}

fn tell(shared: &Shared, kind: i32, at: Pos, packet: Vec<u8>) {
    let ids: Vec<i32> = WATCHERS.lock().unwrap_or_else(|e| e.into_inner()).iter().filter(|(_, m)| m >> kind & 1 == 1).map(|(id, _)| *id).collect();
    let packet: crate::players::Frame = packet.into();
    for (id, pos) in ids.into_iter().filter_map(|id| Some((id, shared.players.spot_of(id)?))) {
        if (pos.0 - f64::from(at.0)).abs() < 128.0 && (pos.2 - f64::from(at.2)).abs() < 128.0 {
            shared.players.send_to(id, packet.clone());
        }
    }
}

/// The blocks round a changed one are told of it.
pub fn neighbours(shared: &Shared, (x, y, z): Pos) {
    if !wanted(kind::NEIGHBOURS) {
        return;
    }
    for (dx, dy, dz) in [(-1, 0, 0), (1, 0, 0), (0, -1, 0), (0, 1, 0), (0, 0, -1), (0, 0, 1)] {
        let mut value = Vec::with_capacity(8);
        value.write_i64(pack_position(x + dx, y + dy, z + dz));
        event(shared, kind::NEIGHBOURS, (x, y, z), &value);
    }
}

/// A wire of the redstone experiment changed, the power having come that way.
pub fn wire(shared: &Shared, at: Pos, way: crate::redstone::Heading) {
    if wanted(kind::WIRES) {
        tell(shared, kind::WIRES, at, overlay_packet(OverlayAt::Block(at), kind::WIRES, Some(&[way.number() as u8])));
    }
}

/// Something sculk could hear, by the frequency it has.
pub fn heard(shared: &Shared, at: (f64, f64, f64), frequency: u8) {
    if !wanted(kind::EVENTS) {
        return;
    }
    // The events of those frequencies, by their numbers in the game's list.
    let id = match frequency {
        1 => 42,
        11 => 2,
        12 => 5,
        13 => 8,
        _ => return,
    };
    let mut value = Vec::with_capacity(28);
    value.write_varint(id + 1); // (a holder: 0 would be one written out)
    value.write_f64(at.0);
    value.write_f64(at.1);
    value.write_f64(at.2);
    event(shared, kind::EVENTS, (at.0.floor() as i32, at.1.floor() as i32, at.2.floor() as i32), &value);
}

/// The update a chunk was looked through in, and the points of interest found there.
type Looked = (u32, Vec<(Pos, u8)>);

/// What a player has been shown so far.
#[derive(Default)]
pub struct Shown {
    pub mask: u32,
    values: HashMap<(i32, OverlayAt), Vec<u8>>,
    /// The structures starting in each chunk in view; nothing for most.
    structures: HashMap<(i32, i32), Vec<u8>>,
    /// The points of interest in each chunk in view (which, by [`POINTS`]), and the update they
    /// were looked for in.
    points: HashMap<(i32, i32), Looked>,
    updates: u32,
}

/// How many chunks are looked through for structures at a time.
const CHUNKS: usize = 24;

/// The game's points of interest: the blocks each is, and how many may claim one (`PoiTypes`).
const POINTS: [(&str, i32); 21] = [
    ("blast_furnace", 1),
    ("smoker", 1),
    ("cartography_table", 1),
    ("brewing_stand", 1),
    ("composter", 1),
    ("barrel", 1),
    ("fletching_table", 1),
    ("cauldron", 1),
    ("lectern", 1),
    ("stonecutter", 1),
    ("loom", 1),
    ("smithing_table", 1),
    ("grindstone", 1),
    ("_bed", 1),
    ("bell", 32),
    ("beehive", 0),
    ("bee_nest", 0),
    ("nether_portal", 0),
    ("lodestone", 0),
    ("lightning_rod", 0),
    ("test_instance_block", 0),
];

/// Which point of interest a block is.
fn point(name: &str) -> Option<u8> {
    if name.ends_with("_bed") {
        return Some(13);
    }
    // (A cauldron with something in it, and a rod that has weathered or been waxed.)
    let name = if name.ends_with("cauldron") { "cauldron" } else if name.ends_with("lightning_rod") { "lightning_rod" } else { name };
    POINTS.iter().position(|p| p.0 == name).map(|i| i as u8)
}

/// The creatures the game gives a brain.
const BRAINY: [&str; 21] = ["villager", "piglin", "piglin_brute", "hoglin", "zoglin", "warden", "breeze", "allay", "axolotl", "goat", "frog", "tadpole", "camel", "camel_husk", "sniffer", "armadillo", "happy_ghast", "copper_golem", "nautilus", "zombie_nautilus", "creaking"];

impl Shown {
    pub fn ask(&mut self, mask: u32) {
        *self = Self { mask, ..Self::default() };
    }

    fn wants(&self, kind: i32) -> bool {
        self.mask >> kind & 1 == 1
    }

    /// The packets that bring the overlays up to date with what is round a player now.
    pub fn update(&mut self, shared: &Shared, center: (i32, i32), radius: i32) -> Vec<Vec<u8>> {
        let near = |x: i32, z: i32| (x - center.0).abs() <= radius && (z - center.1).abs() <= radius;
        let mut out = Vec::new();
        if self.wants(kind::STRUCTURES) {
            self.structures.retain(|(x, z), _| near(*x, *z));
            let mut left = CHUNKS;
            'all: for x in center.0 - radius..=center.0 + radius {
                for z in center.1 - radius..=center.1 + radius {
                    if self.structures.contains_key(&(x, z)) || !shared.world.is_resident(x, z) {
                        continue;
                    }
                    let value = structures(&shared.world.structures_starting_in(x, z));
                    if !value.is_empty() {
                        out.push(overlay_packet(OverlayAt::Chunk((x, z)), kind::STRUCTURES, Some(&value)));
                    }
                    self.structures.insert((x, z), value);
                    left -= 1;
                    if left == 0 {
                        break 'all;
                    }
                }
            }
        }
        let mut now = HashMap::new();
        if [kind::PATHS, kind::BEES, kind::BRAINS, kind::BREEZES, kind::GOALS, kind::TOUCHED].iter().any(|k| self.wants(*k)) {
            for m in shared.mobs.for_overlays(near) {
                if self.wants(kind::GOALS) {
                    now.insert((kind::GOALS, OverlayAt::Entity(m.id)), goals(&m));
                }
                if self.wants(kind::BRAINS) && BRAINY.contains(&m.kind) {
                    now.insert((kind::BRAINS, OverlayAt::Entity(m.id)), brain(&m, m.prey.and_then(|p| shared.players.name_of_uuid(p)).as_deref()));
                }
                if self.wants(kind::BREEZES) && m.kind == "breeze" {
                    now.insert((kind::BREEZES, OverlayAt::Entity(m.id)), breeze(m.prey.and_then(|p| shared.players.entity_id_of(p))));
                }
                if self.wants(kind::TOUCHED) {
                    let (half, cell) = (m.size.0 / 2.0 - 1.0e-5, |v: f64| v.floor() as i32);
                    for x in cell(m.pos.0 - half)..=cell(m.pos.0 + half) {
                        for y in cell(m.pos.1 + 1.0e-5)..=cell(m.pos.1 + m.size.1 - 1.0e-5) {
                            for z in cell(m.pos.2 - half)..=cell(m.pos.2 + half) {
                                let Some(state) = shared.world.block_at_resident(x, y, z) else { continue };
                                let blocks = shared.world.blocks();
                                let what = match blocks.name_of(state) {
                                    "air" | "cave_air" | "void_air" => 2,
                                    "water" | "lava" | "seagrass" | "tall_seagrass" | "kelp" | "kelp_plant" | "bubble_column" => 1,
                                    _ => u8::from(blocks.property(state, "waterlogged") == Some("true")),
                                };
                                // (Told again each time: these fade by themselves.)
                                out.push(overlay_packet(OverlayAt::Block((x, y, z)), kind::TOUCHED, Some(&[what])));
                            }
                        }
                    }
                }
                if self.wants(kind::PATHS) && !m.path.is_empty() {
                    now.insert((kind::PATHS, OverlayAt::Entity(m.id)), path(&m.path));
                }
                if let Some(hive) = m.bee.filter(|_| self.wants(kind::BEES)) {
                    let mut v = Vec::new();
                    v.write_bool(hive.is_some());
                    if let Some((x, y, z)) = hive {
                        v.write_i64(pack_position(x, y, z));
                    }
                    v.write_bool(false); // no flower remembered
                    v.write_varint(0);
                    v.write_varint(0);
                    now.insert((kind::BEES, OverlayAt::Entity(m.id)), v);
                }
            }
        }
        if self.wants(kind::HIVES) {
            let blocks = shared.world.blocks();
            for (at, bees) in shared.world.entities().hive_counts(|p| near(p.0 >> 4, p.2 >> 4)) {
                let Some(state) = shared.world.block_at_resident(at.0, at.1, at.2) else { continue };
                let Some(block) = crate::statistics::block_id(state) else { continue };
                let mut v = Vec::new();
                v.write_varint(block);
                v.write_varint(bees as i32);
                v.write_varint(blocks.property(state, "honey_level").and_then(|n| n.parse().ok()).unwrap_or(0));
                v.write_bool(crate::mobs::hive::smoked(shared, at));
                now.insert((kind::HIVES, OverlayAt::Block(at)), v);
            }
        }
        if self.wants(kind::PLACES) || self.wants(kind::VILLAGES) {
            self.points(shared, center, radius, &mut now);
        }
        if self.wants(kind::RAIDS) {
            // The middles of those in a chunk, together.
            let mut by_chunk: HashMap<(i32, i32), Vec<Pos>> = HashMap::new();
            for at in shared.raids.centers().into_iter().filter(|p| near(p.0 >> 4, p.2 >> 4)) {
                by_chunk.entry((at.0 >> 4, at.2 >> 4)).or_default().push(at);
            }
            for (chunk, all) in by_chunk {
                let mut v = Vec::new();
                v.write_varint(all.len() as i32);
                all.iter().for_each(|at| v.write_i64(pack_position(at.0, at.1, at.2)));
                now.insert((kind::RAIDS, OverlayAt::Chunk(chunk)), v);
            }
        }
        if self.wants(kind::LISTENERS) {
            for (at, reach) in shared.redstone.listeners(shared, |p| near(p.0 >> 4, p.2 >> 4)) {
                let mut v = Vec::new();
                v.write_varint(reach);
                now.insert((kind::LISTENERS, OverlayAt::Block(at)), v);
            }
        }
        for ((kind, at), value) in &now {
            if self.values.get(&(*kind, *at)) != Some(value) {
                out.push(overlay_packet(*at, *kind, Some(value)));
            }
        }
        for (kind, at) in self.values.keys().filter(|k| !now.contains_key(k)) {
            out.push(overlay_packet(*at, *kind, None));
        }
        self.values = now;
        out
    }

    /// The points of interest near and who has them, and which cubes of the land are village.
    fn points(&mut self, shared: &Shared, center: (i32, i32), radius: i32, now: &mut HashMap<(i32, OverlayAt), Vec<u8>>) {
        let near = |x: i32, z: i32| (x - center.0).abs() <= radius && (z - center.1).abs() <= radius;
        self.updates += 1;
        self.points.retain(|(x, z), _| near(*x, *z));
        // The chunks not looked through yet, and then those it is longest since.
        let mut due: Vec<(u32, (i32, i32))> = (center.0 - radius..=center.0 + radius).flat_map(|x| (center.1 - radius..=center.1 + radius).map(move |z| (x, z))).filter(|(x, z)| shared.world.is_resident(*x, *z)).map(|c| (self.points.get(&c).map_or(0, |p| p.0), c)).collect();
        due.sort_unstable();
        for (_, (x, z)) in due.into_iter().take(CHUNKS) {
            let blocks = shared.world.blocks();
            let found = shared.world.find_in_chunk(x, z, |name| point(name).is_some());
            // (A bed is its head's.)
            let found = found.into_iter().filter_map(|at| {
                let state = shared.world.block_at_resident(at.0, at.1, at.2)?;
                Some((at, point(blocks.name_of(state)).filter(|k| *k != 13 || blocks.property(state, "part") == Some("head"))?))
            });
            self.points.insert((x, z), (self.updates, found.collect()));
        }
        let mut claims: HashMap<Pos, i32> = HashMap::new();
        for at in shared.mobs.for_overlays(|_, _| true).iter().flat_map(|m| m.places).flatten() {
            *claims.entry(at).or_default() += 1;
        }
        for (at, which) in self.points.values().flat_map(|p| &p.1) {
            let claimed = claims.get(at).copied().unwrap_or(0).min(POINTS[usize::from(*which)].1);
            if self.wants(kind::PLACES) {
                now.insert((kind::PLACES, OverlayAt::Block(*at)), place(*at, *which, claimed));
            }
            // A cube with a villager's place in it is village, and so are those round it.
            if claimed > 0 && self.wants(kind::VILLAGES) {
                for i in 0..27 {
                    let (x, y, z) = ((at.0 >> 4) + i % 3 - 1, (at.1 >> 4) + i / 3 % 3 - 1, (at.2 >> 4) + i / 9 - 1);
                    now.insert((kind::VILLAGES, OverlayAt::Block((x * 16 + 8, y * 16 + 8, z * 16 + 8))), Vec::new());
                }
            }
        }
    }
}

/// A point of interest (`DebugPoiInfo`), with how many more may claim it.
fn place(at: Pos, which: u8, claimed: i32) -> Vec<u8> {
    let mut v = Vec::new();
    v.write_i64(pack_position(at.0, at.1, at.2));
    v.write_varint(i32::from(which));
    v.write_varint(POINTS[usize::from(which)].1 - claimed);
    v
}

/// What a creature is about, the most pressing first (`DebugGoalInfo`).
fn goals(m: &crate::mobs::Overlaid) -> Vec<u8> {
    let mut v = Vec::new();
    v.write_varint(m.goals.len() as i32);
    for (i, goal) in m.goals.iter().enumerate() {
        v.write_varint(i as i32);
        v.write_bool(true);
        v.write_string(goal);
    }
    v
}

/// Whom a breeze is after (`DebugBreezeInfo`); where it means to leap to is not kept.
fn breeze(prey: Option<i32>) -> Vec<u8> {
    let mut v = Vec::new();
    v.write_bool(prey.is_some());
    if let Some(id) = prey {
        v.write_varint(id);
    }
    v.write_bool(false);
    v
}

/// What is in a creature's head (`DebugBrainDump`), as far as Titan's have such things.
fn brain(m: &crate::mobs::Overlaid, prey: Option<&str>) -> Vec<u8> {
    let mut v = Vec::new();
    v.write_string(&format!("{} {}", m.kind, m.id));
    let (job, xp) = m.job.map_or((String::new(), 0), |(job, xp)| (format!("minecraft:{job}"), xp));
    v.write_string(&job);
    v.write_i32(xp);
    v.write_f32(m.health.0);
    v.write_f32(m.health.1);
    v.write_string(&if m.food > 0 { format!("food: {}", m.food) } else { String::new() });
    v.write_bool(false);
    v.write_i32(if m.kind == "warden" { if m.prey.is_some() { 80 } else { 0 } } else { -1 });
    let doing = |goal: &str| m.goals.contains(&goal);
    let about = if doing("PanicGoal") { "panic" } else if doing("HideFromBell") { "hide" } else if doing("SleepInBed") { "rest" } else if m.prey.is_some() { "fight" } else { "idle" };
    let list = |v: &mut Vec<u8>, all: &[String]| {
        v.write_varint(all.len() as i32);
        all.iter().for_each(|s| v.write_string(s));
    };
    list(&mut v, &["core".to_owned(), about.to_owned()]);
    list(&mut v, &m.goals.iter().map(|g| (*g).to_owned()).collect::<Vec<_>>());
    let spot = |p: Pos| format!("{}, {}, {}", p.0, p.1, p.2);
    let mut known: Vec<String> = ["home", "job_site", "meeting_point"].iter().zip(m.places).filter_map(|(what, at)| Some(format!("{what}: {}", spot(at?)))).collect();
    known.extend(prey.map(|name| format!("attack_target: {name}")));
    known.extend(m.path.first().map(|to| format!("walk_target: {}", spot(*to))));
    known.sort_unstable();
    list(&mut v, &known);
    list(&mut v, &[]);
    let places: Vec<Pos> = m.places.into_iter().flatten().collect();
    v.write_varint(places.len() as i32);
    places.iter().for_each(|p| v.write_i64(pack_position(p.0, p.1, p.2)));
    v.write_varint(0);
    v
}

/// The way a creature is walking, last cell first (`DebugPathInfo`).
fn path(cells: &[Pos]) -> Vec<u8> {
    let node = |v: &mut Vec<u8>, (x, y, z): Pos| {
        v.write_i32(x);
        v.write_i32(y);
        v.write_i32(z);
        v.write_f32(0.0);
        v.write_f32(0.0);
        v.write_bool(false);
        v.write_varint(i32::from(crate::pathfind::kind::WALKABLE));
        v.write_f32(0.0);
    };
    let mut v = Vec::with_capacity(48 + cells.len() * 26);
    let goal = cells.first().copied().unwrap_or_default();
    v.write_bool(true);
    v.write_i32(0);
    v.write_i64(pack_position(goal.0, goal.1, goal.2));
    v.write_varint(cells.len() as i32);
    cells.iter().rev().for_each(|c| node(&mut v, *c));
    // What the search looked at is not kept; where it was to is.
    v.write_varint(0);
    v.write_varint(0);
    v.write_varint(1);
    node(&mut v, goal);
    v.write_f32(0.5);
    v.write_varint(0);
    v
}

/// The boxes of the structures starting in a chunk (`DebugStructureInfo`); empty for none.
fn structures(starts: &[Vec<[i32; 6]>]) -> Vec<u8> {
    let mut v = Vec::new();
    if starts.is_empty() {
        return v;
    }
    let put = |v: &mut Vec<u8>, b: &[i32; 6]| {
        v.write_i64(pack_position(b[0], b[1], b[2]));
        v.write_i64(pack_position(b[3], b[4], b[5]));
    };
    v.write_varint(starts.len() as i32);
    for pieces in starts {
        let mut all = pieces[0];
        for p in pieces {
            for i in 0..3 {
                all[i] = all[i].min(p[i]);
                all[i + 3] = all[i + 3].max(p[i + 3]);
            }
        }
        put(&mut v, &all);
        v.write_varint(pieces.len() as i32);
        for (i, p) in pieces.iter().enumerate() {
            put(&mut v, p);
            v.write_bool(i == 0);
        }
    }
    v
}

/// One of each overlay about creatures and villages, for a check against the game's own classes.
#[cfg(test)]
pub fn samples() -> Vec<(&'static str, Vec<u8>)> {
    let m = crate::mobs::Overlaid {
        id: 7,
        path: vec![(1, 64, 2)],
        bee: None,
        kind: "villager",
        pos: (0.5, 64.0, 0.5),
        size: (0.6, 1.95),
        health: (18.0, 20.0),
        goals: vec!["MoveTowardsTargetGoal"],
        prey: None,
        job: Some(("mason", 12)),
        places: [Some((3, 64, 4)), None, Some((9, 65, 4))],
        food: 6,
    };
    let at = OverlayAt::Entity(7);
    vec![
        ("OverlayBrain", overlay_packet(at, kind::BRAINS, Some(&brain(&m, Some("Zed"))))),
        ("OverlayGoals", overlay_packet(at, kind::GOALS, Some(&goals(&m)))),
        ("OverlayBreeze", overlay_packet(at, kind::BREEZES, Some(&breeze(Some(300))))),
        ("OverlayTouched", overlay_packet(OverlayAt::Block((1, -5, 2)), kind::TOUCHED, Some(&[2]))),
        ("OverlayPlace", overlay_packet(OverlayAt::Block((1, 64, 2)), kind::PLACES, Some(&place((1, 64, 2), 14, 3)))),
        ("OverlayVillage", overlay_packet(OverlayAt::Block((8, 72, 8)), kind::VILLAGES, Some(&[]))),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_structures_box_holds_all_its_pieces() {
        let v = structures(&[vec![[0, 60, 0, 5, 65, 5], [-3, 58, 2, 1, 70, 9]]]);
        assert_eq!(v.len(), 1 + 16 + 1 + 2 * 17);
        assert_eq!(v[1..9], pack_position(-3, 58, 0).to_be_bytes());
        assert_eq!(v[9..17], pack_position(5, 70, 9).to_be_bytes());
        assert!(structures(&[]).is_empty());
    }

    #[test]
    fn a_path_ends_where_it_was_to() {
        let v = path(&[(2, 64, 0), (1, 64, 0)]);
        // reached, next, target, two cells of 26 bytes, no open or closed ones, one target, and the rest.
        assert_eq!(v.len(), 1 + 4 + 8 + 1 + 2 * 26 + 2 + 1 + 26 + 4 + 1);
        assert_eq!(v[14..18], 1i32.to_be_bytes());
    }

    #[test]
    fn every_overlay_goes_out_with_its_length_before_it() {
        for (name, packet) in samples() {
            let mut r = titan_protocol::Reader::new(&packet);
            let size = r.read_varint().unwrap() as usize;
            assert_eq!(size, r.remaining(), "{name}");
            assert!((0x1B..=0x1E).contains(&r.read_varint().unwrap()), "{name}");
        }
    }

    #[test]
    fn each_point_of_interest_is_known_by_its_blocks() {
        assert_eq!(point("blast_furnace"), Some(0));
        assert_eq!(point("water_cauldron"), Some(7));
        assert_eq!(point("red_bed"), Some(13));
        assert_eq!(point("bell"), Some(14));
        assert_eq!(point("waxed_oxidized_lightning_rod"), Some(19));
        assert_eq!(point("test_instance_block"), Some(20));
        assert_eq!(point("furnace"), None);
    }
}
