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
    pub const PATHS: i32 = 5;
    pub const HIVES: i32 = 7;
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
    let ids: Vec<i32> = WATCHERS.lock().unwrap_or_else(|e| e.into_inner()).iter().filter(|(_, m)| m >> kind & 1 == 1).map(|(id, _)| *id).collect();
    let packet: crate::players::Frame = overlay_packet(OverlayAt::Event, kind, Some(value)).into();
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

/// What a player has been shown so far.
#[derive(Default)]
pub struct Shown {
    pub mask: u32,
    values: HashMap<(i32, OverlayAt), Vec<u8>>,
    /// The structures starting in each chunk in view; nothing for most.
    structures: HashMap<(i32, i32), Vec<u8>>,
}

/// How many chunks are looked through for structures at a time.
const CHUNKS: usize = 24;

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
        if self.wants(kind::PATHS) || self.wants(kind::BEES) {
            for m in shared.mobs.for_overlays(near) {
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
        if self.wants(kind::RAIDS) && let Some(at) = shared.raids.center().filter(|p| near(p.0 >> 4, p.2 >> 4)) {
            let mut v = Vec::new();
            v.write_varint(1);
            v.write_i64(pack_position(at.0, at.1, at.2));
            now.insert((kind::RAIDS, OverlayAt::Chunk((at.0 >> 4, at.2 >> 4))), v);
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
}
