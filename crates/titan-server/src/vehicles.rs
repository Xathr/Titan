//! Minecarts and boats.
//!
//! A minecart is put on a rail and runs along the track as the game's carts
//! do: down slopes, round bends, sped up by powered rails and stopped by
//! unpowered ones, slowing a little as it goes; a rider sets it off by walking
//! forward. A boat goes on water (or on land); its rider steers it and the
//! rider's game moves it, as in the game, and the server passes that on.
//! Right-click to get in, sneak to get out, hit one to break it (it drops
//! itself). They are kept in `vehicles.txt` in the world folder.

use std::sync::Mutex;

use titan_protocol::packets::play::{DataEntry, EntityPositionSync, RemoveEntities, SetEntityData, SetPassengers, SpawnObject};
use uuid::Uuid;

use crate::players::frame;
use crate::state::Shared;

/// The vehicles the game has, by item: the entity type it makes, and whether it runs on rails.
const KINDS: [(&str, i32, bool); 14] = [
    ("minecart", 88, true),
    ("chest_minecart", 25, true),
    ("hopper_minecart", 67, true),
    ("oak_boat", 92, false),
    ("spruce_boat", 130, false),
    ("birch_boat", 12, false),
    ("jungle_boat", 77, false),
    ("acacia_boat", 0, false),
    ("cherry_boat", 23, false),
    ("dark_oak_boat", 34, false),
    ("pale_oak_boat", 97, false),
    ("mangrove_boat", 84, false),
    ("poplar_boat", 108, false),
    ("bamboo_raft", 9, false),
];

/// A hopper minecart: where it is, and where its items are kept.
pub type HopperCart = ((f64, f64, f64), (i32, i32, i32));

/// Where a cart's contents are kept: as a box in the world's block entities,
/// at a place no block can be (one for each cart, by its number).
const STORE_Y: i32 = -30_000_000;

fn store_pos(store: i32) -> (i32, i32, i32) {
    (store, STORE_Y, 0)
}

/// How many slots a cart of this kind holds, if it holds any.
fn slots_of(item: &str) -> Option<usize> {
    match item {
        "chest_minecart" => Some(27),
        "hopper_minecart" => Some(5),
        _ => None,
    }
}

/// Where a vehicle's hurt, which way it was hit, and its damage are in its entity data.
const HURT: u8 = 8;
const HURT_DIR: u8 = 9;
const DAMAGE: u8 = 10;
/// Fastest a cart goes on rails, in blocks a tick.
const MAX_SPEED: f64 = 0.4;

fn kind_of(item: &str) -> Option<usize> {
    KINDS.iter().position(|k| !k.0.is_empty() && k.0 == item)
}

struct Vehicle {
    id: i32,
    uuid: Uuid,
    kind: usize,
    pos: (f64, f64, f64),
    vel: (f64, f64, f64),
    yaw: f32,
    /// Who rides it: their id and entity id.
    rider: Option<(Uuid, i32)>,
    /// The rider is pressing forward, looking this way (minecarts).
    push: Option<f32>,
    damage: f32,
    hurt: u32,
    /// Where the players were last told it is.
    sent: (f64, f64, f64),
    /// The number of a chest or hopper minecart's store of items.
    store: Option<i32>,
}

impl Vehicle {
    fn on_rails(&self) -> bool {
        KINDS[self.kind].2
    }

    fn spawn(&self) -> SpawnObject {
        SpawnObject { entity_id: self.id, uuid: self.uuid, kind: KINDS[self.kind].1, x: self.pos.0, y: self.pos.1, z: self.pos.2, data: 0, velocity: (0.0, 0.0, 0.0), yaw: self.yaw, pitch: 0.0 }
    }
}

#[derive(Default)]
pub struct Vehicles {
    list: Mutex<Vec<Vehicle>>,
    file: Mutex<Option<std::path::PathBuf>>,
    loaded: std::sync::atomic::AtomicBool,
    /// The next number for a cart's store.
    next_store: std::sync::atomic::AtomicI32,
}

impl Vehicles {
    fn list(&self) -> std::sync::MutexGuard<'_, Vec<Vehicle>> {
        self.list.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Where the vehicles are kept (the dimension's folder of the world).
    pub fn set_folder(&self, dir: &std::path::Path) {
        *self.file.lock().unwrap_or_else(|e| e.into_inner()) = Some(dir.join("vehicles.txt"));
    }

    /// Reads the vehicles kept, the first time round (they get fresh entity ids).
    fn load(&self, shared: &Shared) {
        if self.loaded.swap(true, std::sync::atomic::Ordering::Relaxed) {
            return;
        }
        let Some(file) = self.file.lock().unwrap_or_else(|e| e.into_inner()).clone() else { return };
        if let Ok(text) = std::fs::read_to_string(&file) {
            let mut list = self.list();
            for line in text.lines() {
                let parts: Vec<&str> = line.split_whitespace().collect();
                let num = |i: usize| parts.get(i).and_then(|v| v.parse::<f64>().ok());
                if let (Some(kind), Some(x), Some(y), Some(z), Some(yaw)) = (parts.first().and_then(|k| kind_of(k)), num(1), num(2), num(3), num(4)) {
                    let pos = (x, y, z);
                    let store = parts.get(5).and_then(|s| s.parse::<i32>().ok());
                    if let Some(n) = store {
                        self.next_store.fetch_max(n + 1, std::sync::atomic::Ordering::Relaxed);
                    }
                    let v = Vehicle { id: shared.next_entity_id(), uuid: Uuid::new_v4(), kind, pos, vel: (0.0, 0.0, 0.0), yaw: yaw as f32, rider: None, push: None, damage: 0.0, hurt: 0, sent: pos, store };
                    shared.players.broadcast(frame(&v.spawn()));
                    list.push(v);
                }
            }
        }
    }

    pub fn save(&self) {
        if !self.loaded.load(std::sync::atomic::Ordering::Relaxed) {
            return;
        }
        let Some(file) = self.file.lock().unwrap_or_else(|e| e.into_inner()).clone() else { return };
        let text: String = self.list().iter().map(|v| format!("{} {:.3} {:.3} {:.3} {:.1}{}\n", KINDS[v.kind].0, v.pos.0, v.pos.1, v.pos.2, v.yaw, v.store.map_or_else(String::new, |s| format!(" {s}")))).collect();
        if let Err(err) = std::fs::write(&file, text) {
            tracing::warn!(%err, "could not save the vehicles");
        }
    }

    /// What a player arriving is shown: every vehicle and who rides it.
    pub fn join_packets(&self, out: &mut Vec<u8>) -> Result<(), titan_protocol::ProtocolError> {
        for v in self.list().iter() {
            titan_protocol::encode_typed(out, &v.spawn())?;
            if let Some((_, rider)) = v.rider {
                titan_protocol::encode_typed(out, &SetPassengers { vehicle: v.id, passengers: vec![rider] })?;
            }
        }
        Ok(())
    }

    /// A minecart, boat or raft item used on a block. A minecart goes on a
    /// rail that was clicked; a boat on the block above the face clicked.
    /// Returns whether one was put down.
    pub fn place(&self, shared: &Shared, item: &str, clicked: (i32, i32, i32), beside: (i32, i32, i32), yaw: f32) -> bool {
        let Some(kind) = kind_of(item) else { return false };
        let blocks = shared.world.blocks();
        let at = if KINDS[kind].2 {
            let on_rail = shared.world.block_at(clicked.0, clicked.1, clicked.2).is_some_and(|s| is_rail(blocks.name_of(s)));
            if !on_rail {
                return false;
            }
            (f64::from(clicked.0) + 0.5, f64::from(clicked.1) + 0.0625, f64::from(clicked.2) + 0.5)
        } else {
            (f64::from(beside.0) + 0.5, f64::from(beside.1), f64::from(beside.2) + 0.5)
        };
        self.add(shared, kind, at, yaw);
        true
    }

    /// A boat item used at water: it goes on the water's surface.
    pub fn place_on_water(&self, shared: &Shared, item: &str, water: (i32, i32, i32), yaw: f32) -> bool {
        let Some(kind) = kind_of(item).filter(|k| !KINDS[*k].2) else { return false };
        self.add(shared, kind, (f64::from(water.0) + 0.5, f64::from(water.1) + 0.9, f64::from(water.2) + 0.5), yaw);
        true
    }

    fn add(&self, shared: &Shared, kind: usize, pos: (f64, f64, f64), yaw: f32) {
        self.load(shared);
        // A chest or hopper minecart has a store of its own.
        let store = slots_of(KINDS[kind].0).map(|slots| {
            let n = self.next_store.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            shared.world.entities().create_box(store_pos(n), slots);
            n
        });
        let v = Vehicle { id: shared.next_entity_id(), uuid: Uuid::new_v4(), kind, pos, vel: (0.0, 0.0, 0.0), yaw, rider: None, push: None, damage: 0.0, hurt: 0, sent: pos, store };
        shared.players.broadcast(frame(&v.spawn()));
        self.list().push(v);
    }

    /// A chest minecart with `loot` in it, where a mineshaft has one.
    pub fn add_loot_cart(&self, shared: &Shared, at: (i32, i32, i32), loot: &str) {
        let Some(kind) = kind_of("chest_minecart") else { return };
        let pos = (f64::from(at.0) + 0.5, f64::from(at.1) + 0.0625, f64::from(at.2) + 0.5);
        self.add(shared, kind, pos, 0.0);
        let store = self.list().last().and_then(|v| v.store);
        if let Some(n) = store {
            let seed = shared.world.seed() ^ (at.0 as u64).wrapping_mul(31) ^ (at.2 as u64).wrapping_mul(17);
            shared.world.entities().set_chest(store_pos(n), crate::script::loot::chest(shared, loot, seed, at, 27));
        }
    }

    /// The store of the chest or hopper minecart with this entity id (where its
    /// items are kept, and the kind of window to show).
    pub fn storage(&self, entity_id: i32) -> Option<((i32, i32, i32), &'static str)> {
        self.list().iter().find(|v| v.id == entity_id).and_then(|v| Some((store_pos(v.store?), if KINDS[v.kind].0 == "hopper_minecart" { "hopper" } else { "barrel" })))
    }

    /// The store of a chest or hopper minecart standing in the block at `cell`.
    pub fn store_at(&self, cell: (i32, i32, i32)) -> Option<(i32, i32, i32)> {
        self.list().iter().find(|v| v.store.is_some() && (v.pos.0.floor() as i32, v.pos.1.floor() as i32, v.pos.2.floor() as i32) == cell).and_then(|v| v.store.map(store_pos))
    }

    /// Where each hopper minecart is, with its store (it takes in what is above it and items lying by it).
    pub fn hopper_carts(&self) -> Vec<HopperCart> {
        self.list().iter().filter(|v| KINDS[v.kind].0 == "hopper_minecart").filter_map(|v| Some((v.pos, store_pos(v.store?)))).collect()
    }

    /// A player right-clicked `entity_id`: if it is a free vehicle they get in.
    /// Returns whether it was a vehicle.
    pub fn mount(&self, shared: &Shared, rider: (Uuid, i32), entity_id: i32) -> bool {
        let mut list = self.list();
        // A chest or hopper minecart is opened, not ridden.
        if list.iter().any(|v| v.id == entity_id && v.store.is_some()) {
            return false;
        }
        if list.iter().any(|v| v.rider.is_some_and(|r| r.0 == rider.0)) {
            return list.iter().any(|v| v.id == entity_id);
        }
        let Some(v) = list.iter_mut().find(|v| v.id == entity_id) else { return false };
        if v.rider.is_none() {
            v.rider = Some(rider);
            shared.players.broadcast(frame(&SetPassengers { vehicle: v.id, passengers: vec![rider.1] }));
        }
        true
    }

    /// The player gets out (sneaking, leaving or dying). Returns where they
    /// should stand, if they were riding.
    pub fn dismount(&self, shared: &Shared, rider: Uuid) -> Option<(f64, f64, f64)> {
        let mut list = self.list();
        let v = list.iter_mut().find(|v| v.rider.is_some_and(|r| r.0 == rider))?;
        v.rider = None;
        v.push = None;
        shared.players.broadcast(frame(&SetPassengers { vehicle: v.id, passengers: Vec::new() }));
        Some((v.pos.0, v.pos.1 + if v.on_rails() { 0.6 } else { 0.7 }, v.pos.2))
    }

    /// Where the vehicle a player rides is, if they ride one.
    /// Whether a boat (something a player can stand on) is within `reach` of a spot.
    pub fn boat_near(&self, at: (f64, f64, f64), reach: f64) -> bool {
        self.list().iter().any(|v| !v.on_rails() && (v.pos.0 - at.0).powi(2) + (v.pos.1 - at.1).powi(2) + (v.pos.2 - at.2).powi(2) <= reach * reach)
    }

    pub fn mount_id(&self, rider: Uuid) -> Option<i32> {
        self.list().iter().find(|v| v.rider.is_some_and(|r| r.0 == rider)).map(|v| v.id)
    }

    pub fn ridden_by(&self, rider: Uuid) -> Option<(f64, f64, f64)> {
        self.list().iter().find(|v| v.rider.is_some_and(|r| r.0 == rider)).map(|v| v.pos)
    }

    /// The rider of a boat moved it (their game steers boats).
    pub fn steer(&self, shared: &Shared, rider: Uuid, pos: (f64, f64, f64), yaw: f32) -> bool {
        let mut list = self.list();
        let Some(v) = list.iter_mut().find(|v| v.rider.is_some_and(|r| r.0 == rider) && !v.on_rails()) else { return false };
        let jump = (pos.0 - v.pos.0).powi(2) + (pos.1 - v.pos.1).powi(2) + (pos.2 - v.pos.2).powi(2);
        // A boat does not jump about; a wild claim is ignored.
        if jump > 100.0 || !pos.0.is_finite() || !pos.1.is_finite() || !pos.2.is_finite() {
            return false;
        }
        v.pos = pos;
        v.yaw = yaw;
        let rider_id = v.rider.map_or(0, |r| r.1);
        shared.players.broadcast_except(frame(&EntityPositionSync { entity_id: v.id, x: pos.0, y: pos.1, z: pos.2, yaw, pitch: 0.0, head_yaw: yaw, on_ground: false }), rider_id);
        v.sent = pos;
        true
    }

    /// The paddles of a boat, as its rider works them, for everyone to see.
    pub fn paddle(&self, shared: &Shared, rider: Uuid, left: bool, right: bool) {
        if let Some(v) = self.list().iter().find(|v| v.rider.is_some_and(|r| r.0 == rider) && !v.on_rails()) {
            shared.players.broadcast_except(frame(&SetEntityData { entity_id: v.id, entries: vec![DataEntry::Bool(11, left), DataEntry::Bool(12, right)] }), v.rider.map_or(0, |r| r.1));
        }
    }

    /// The rider of a minecart presses forward (or lets go), looking `yaw`.
    pub fn press(&self, rider: Uuid, forward: bool, yaw: f32) {
        if let Some(v) = self.list().iter_mut().find(|v| v.rider.is_some_and(|r| r.0 == rider) && v.on_rails()) {
            v.push = forward.then_some(yaw);
        }
    }

    /// A player hit `entity_id`. Returns whether it was a vehicle. In
    /// creative it goes at once; otherwise it breaks after a few hits and
    /// drops itself.
    pub fn attack(&self, shared: &Shared, from: (f64, f64, f64), creative: bool, entity_id: i32) -> bool {
        let mut list = self.list();
        let Some(i) = list.iter().position(|v| v.id == entity_id) else { return false };
        let v = &mut list[i];
        if (v.pos.0 - from.0).powi(2) + (v.pos.1 - from.1).powi(2) + (v.pos.2 - from.2).powi(2) > 36.0 {
            return true;
        }
        v.damage += 10.0;
        v.hurt = 10;
        shared.players.broadcast(frame(&SetEntityData { entity_id: v.id, entries: vec![DataEntry::Int(HURT, 10), DataEntry::Int(HURT_DIR, -1), DataEntry::Float(DAMAGE, v.damage)] }));
        if creative || v.damage > 40.0 {
            let v = list.remove(i);
            drop(list);
            if v.rider.is_some() {
                shared.players.broadcast(frame(&SetPassengers { vehicle: v.id, passengers: Vec::new() }));
            }
            shared.players.broadcast(frame(&RemoveEntities { entity_ids: vec![v.id] }));
            if !creative {
                // A chest or hopper minecart breaks into the cart and the chest or hopper.
                let parts: &[&str] = match KINDS[v.kind].0 {
                    "chest_minecart" => &["minecart", "chest"],
                    "hopper_minecart" => &["minecart", "hopper"],
                    other => &[other][..],
                };
                for part in parts {
                    if let Some(item) = crate::drops::item_named(part) {
                        shared.drops.spawn(&shared.players, shared.next_entity_id(), v.pos, crate::drops::stack_of(item, 1));
                    }
                }
            }
            // What it carried falls out.
            if let Some(n) = v.store {
                for stack in shared.world.entities().chest(store_pos(n)).into_iter().flatten().filter(|s| crate::container::item_of(s).is_some()) {
                    shared.drops.spawn(&shared.players, shared.next_entity_id(), v.pos, stack);
                }
                shared.world.entities().remove(store_pos(n));
            }
        }
        true
    }

    /// One tick: carts run along their rails; hurt wobbles wear off.
    pub fn tick(&self, shared: &Shared) {
        self.load(shared);
        let mut list = self.list();
        for v in list.iter_mut() {
            if v.hurt > 0 {
                v.hurt -= 1;
                if v.hurt == 0 {
                    v.damage = 0.0;
                    shared.players.broadcast(frame(&SetEntityData { entity_id: v.id, entries: vec![DataEntry::Int(HURT, 0), DataEntry::Float(DAMAGE, 0.0)] }));
                }
            }
            if !v.on_rails() || !shared.world.is_resident(v.pos.0.floor() as i32 >> 4, v.pos.2.floor() as i32 >> 4) {
                continue;
            }
            let before = v.pos;
            run_cart(shared, v);
            if let Some((rider, _)) = v.rider {
                let went = (v.pos.0 - before.0).powi(2) + (v.pos.1 - before.1).powi(2) + (v.pos.2 - before.2).powi(2);
                shared.statistics.add(rider, crate::statistics::kind::CUSTOM, crate::statistics::custom::MINECART_ONE_CM, (went.sqrt() * 100.0).round() as i32);
            }
            let moved = (v.pos.0 - v.sent.0).powi(2) + (v.pos.1 - v.sent.1).powi(2) + (v.pos.2 - v.sent.2).powi(2);
            if moved > 1e-6 {
                if v.vel.0.abs() + v.vel.2.abs() > 1e-4 {
                    v.yaw = (-v.vel.0).atan2(v.vel.2).to_degrees() as f32 - 90.0;
                }
                shared.players.broadcast(frame(&EntityPositionSync { entity_id: v.id, x: v.pos.0, y: v.pos.1, z: v.pos.2, yaw: v.yaw, pitch: 0.0, head_yaw: v.yaw, on_ground: true }));
                v.sent = v.pos;
            }
        }
    }
}

pub fn is_rail(name: &str) -> bool {
    matches!(name, "rail" | "powered_rail" | "detector_rail" | "activator_rail")
}

/// The two ends of a rail of this shape, as steps out of its block, and the
/// side it climbs towards if it slopes.
/// A rail's two ends (steps out of its block) and the side it climbs to.
type Ends = ((i32, i32), (i32, i32), Option<(i32, i32)>);

fn ends(shape: &str) -> Option<Ends> {
    const N: (i32, i32) = (0, -1);
    const S: (i32, i32) = (0, 1);
    const E: (i32, i32) = (1, 0);
    const W: (i32, i32) = (-1, 0);
    Some(match shape {
        "north_south" => (N, S, None),
        "east_west" => (W, E, None),
        "ascending_east" => (W, E, Some(E)),
        "ascending_west" => (E, W, Some(W)),
        "ascending_north" => (S, N, Some(N)),
        "ascending_south" => (N, S, Some(S)),
        "south_east" => (S, E, None),
        "south_west" => (S, W, None),
        "north_west" => (N, W, None),
        "north_east" => (N, E, None),
        _ => return None,
    })
}

/// One tick of a cart, after the game's `moveAlongTrack`: on a rail it is
/// kept on the line between the rail's two ends and its speed is turned along
/// it; off the rails it falls and slides to a stop.
fn run_cart(shared: &Shared, v: &mut Vehicle) {
    let blocks = shared.world.blocks();
    let rail_at = |x: i32, y: i32, z: i32| shared.world.block_at_resident(x, y, z).filter(|s| is_rail(blocks.name_of(*s)));
    let (bx, mut by, bz) = (v.pos.0.floor() as i32, v.pos.1.floor() as i32, v.pos.2.floor() as i32);
    let mut rail = rail_at(bx, by, bz);
    if rail.is_none() {
        rail = rail_at(bx, by - 1, bz);
        by -= 1;
    }
    let Some(state) = rail else {
        // Off the rails: it falls, and slides to a stop on the ground.
        v.vel.1 -= 0.04;
        let below = shared.world.block_at_resident(bx, (v.pos.1 + v.vel.1).floor() as i32, bz);
        if below.is_some_and(|s| !blocks.is_air(s) && blocks.liquid_of(s).is_none() && !is_rail(blocks.name_of(s))) {
            v.pos.1 = (v.pos.1 + v.vel.1).floor() + 1.0;
            v.vel.1 = 0.0;
            v.vel.0 *= 0.5;
            v.vel.2 *= 0.5;
        } else {
            v.pos.1 += v.vel.1;
        }
        v.pos.0 += v.vel.0;
        v.pos.2 += v.vel.2;
        if v.pos.1 < -128.0 {
            v.vel = (0.0, 0.0, 0.0);
        }
        return;
    };
    v.vel.1 = 0.0;
    let name = blocks.name_of(state);
    let Some((a, b, slope)) = blocks.property(state, "shape").and_then(ends) else { return };
    // Down a slope it speeds up.
    if let Some(up) = slope {
        v.vel.0 -= f64::from(up.0) * 0.0078125;
        v.vel.2 -= f64::from(up.1) * 0.0078125;
    }
    // The line the rail runs along, and the speed turned along it.
    let (dx, dz) = (f64::from(b.0 - a.0), f64::from(b.1 - a.1));
    let len = dx.hypot(dz);
    let (ux, uz) = (dx / len, dz / len);
    let along = v.vel.0 * ux + v.vel.2 * uz;
    let speed = v.vel.0.hypot(v.vel.2).min(MAX_SPEED);
    let sign = if along < 0.0 { -1.0 } else { 1.0 };
    v.vel.0 = ux * speed * sign;
    v.vel.2 = uz * speed * sign;
    // A rider walking forward sets a stopped cart going.
    if let Some(yaw) = v.push {
        let (lx, lz) = (-f64::from(yaw.to_radians().sin()), f64::from(yaw.to_radians().cos()));
        if v.vel.0.hypot(v.vel.2) < 0.01 {
            let dir = if lx * ux + lz * uz < 0.0 { -1.0 } else { 1.0 };
            v.vel.0 += ux * 0.1 * dir;
            v.vel.2 += uz * 0.1 * dir;
        }
    }
    // Powered rails speed it up; unpowered ones brake it.
    if name == "powered_rail" {
        let powered = blocks.property(state, "powered") == Some("true");
        let speed = v.vel.0.hypot(v.vel.2);
        if !powered {
            if speed < 0.03 {
                v.vel.0 = 0.0;
                v.vel.2 = 0.0;
            } else {
                v.vel.0 *= 0.5;
                v.vel.2 *= 0.5;
            }
        } else if speed > 0.01 {
            v.vel.0 += v.vel.0 / speed * 0.06;
            v.vel.2 += v.vel.2 / speed * 0.06;
        } else {
            // Standing still against a wall, it is pushed away from it.
            let solid = |s: (i32, i32)| shared.world.block_at_resident(bx + s.0, by, bz + s.1).is_some_and(|s| blocks.dampening(s) >= 15);
            if solid(a) {
                v.vel.0 = -f64::from(a.0) * 0.02;
                v.vel.2 = -f64::from(a.1) * 0.02;
            } else if solid(b) {
                v.vel.0 = -f64::from(b.0) * 0.02;
                v.vel.2 = -f64::from(b.1) * 0.02;
            }
        }
    }
    // Slows a little (more with nobody in it), never past the cart's top speed.
    let friction = if v.rider.is_some() { 0.997 } else { 0.96 };
    v.vel.0 = (v.vel.0 * friction).clamp(-MAX_SPEED, MAX_SPEED);
    v.vel.2 = (v.vel.2 * friction).clamp(-MAX_SPEED, MAX_SPEED);
    // Kept on the line between the two ends, then moved along it.
    let centre = (f64::from(bx) + 0.5, f64::from(bz) + 0.5);
    let p0 = (centre.0 + f64::from(a.0) * 0.5, centre.1 + f64::from(a.1) * 0.5);
    let t = ((v.pos.0 - p0.0) * ux + (v.pos.2 - p0.1) * uz).clamp(-0.5, len + 0.5);
    let mut x = p0.0 + ux * t + v.vel.0;
    let mut z = p0.1 + uz * t + v.vel.2;
    // At the end of the track, against something solid: it stops.
    let (nx, nz) = (x.floor() as i32, z.floor() as i32);
    if (nx, nz) != (bx, bz) {
        let next_rail = [by, by + 1, by - 1].into_iter().find(|&y| rail_at(nx, y, nz).is_some());
        let blocked = next_rail.is_none() && shared.world.block_at_resident(nx, by, nz).is_some_and(|s| blocks.dampening(s) >= 15);
        if blocked {
            x = x.clamp(f64::from(bx) + 0.01, f64::from(bx) + 0.99);
            z = z.clamp(f64::from(bz) + 0.01, f64::from(bz) + 0.99);
            v.vel.0 = 0.0;
            v.vel.2 = 0.0;
        }
    }
    v.pos.0 = x;
    v.pos.2 = z;
    // The height on a slope follows how far up it the cart is.
    let (cx, cz) = (v.pos.0.floor() as i32, v.pos.2.floor() as i32);
    let here = [by, by + 1, by - 1].into_iter().find(|&y| rail_at(cx, y, cz).is_some());
    v.pos.1 = match here.and_then(|y| rail_at(cx, y, cz).map(|s| (y, s))) {
        Some((y, s)) => {
            let rise = blocks.property(s, "shape").and_then(ends).and_then(|e| e.2);
            let fraction = match rise {
                Some((rx, rz)) => {
                    let fx = v.pos.0 - f64::from(cx);
                    let fz = v.pos.2 - f64::from(cz);
                    match (rx, rz) {
                        (1, _) => fx,
                        (-1, _) => 1.0 - fx,
                        (_, 1) => fz,
                        _ => 1.0 - fz,
                    }
                }
                None => 0.0,
            };
            f64::from(y) + 0.0625 + fraction
        }
        // Off the end of the track: it carries on, and falls next tick.
        None => v.pos.1,
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flat() -> Shared {
        let config = crate::config::Config { world_dir: std::path::PathBuf::new(), world_type: "flat".to_owned(), online_mode: false, ..Default::default() };
        Shared::new(config, Default::default()).unwrap()
    }

    fn put(shared: &Shared, pos: (i32, i32, i32), spec: &str) {
        shared.edit_block(pos, shared.world.blocks().parse_state(spec).unwrap()).unwrap();
    }

    #[test]
    fn a_chest_minecart_keeps_things_and_a_hopper_under_it_empties_it() {
        let shared = flat();
        put(&shared, (0, -61, 0), "hopper[enabled=true,facing=down]");
        shared.world.entities().create_box((0, -61, 0), 5);
        put(&shared, (0, -60, 0), "rail[shape=north_south,waterlogged=false]");
        assert!(shared.vehicles.place(&shared, "chest_minecart", (0, -60, 0), (0, -59, 0), 0.0));
        let id = shared.vehicles.list()[0].id;
        let (store, kind) = shared.vehicles.storage(id).expect("it holds things");
        assert_eq!(kind, "barrel");
        let mut items = shared.world.entities().chest(store).unwrap();
        assert_eq!(items.len(), 27);
        items[0] = crate::drops::stack_of(crate::drops::item_named("diamond").unwrap(), 3);
        shared.world.entities().set_chest(store, items);
        assert!(!shared.vehicles.mount(&shared, (Uuid::nil(), 9), id), "opened, not ridden");
        for _ in 0..3 {
            crate::hopper::tick(&shared);
        }
        let hopper = shared.world.entities().chest((0, -61, 0)).unwrap();
        assert!(hopper.iter().any(|s| crate::container::item_of(s) == crate::drops::item_named("diamond")), "the hopper took from it");
        // Broken, it drops the cart, the chest and what is left in it.
        assert!(shared.vehicles.attack(&shared, (0.5, -60.0, 0.5), false, id));
        for _ in 0..4 {
            shared.vehicles.attack(&shared, (0.5, -60.0, 0.5), false, id);
        }
        assert!(shared.vehicles.list().is_empty());
        assert!(shared.world.entities().chest(store).is_none());
    }

    #[test]
    fn a_cart_runs_along_a_track_round_a_bend_and_up_a_powered_rail() {
        let shared = flat();
        const Y: i32 = -60;
        for x in 0..10 {
            put(&shared, (x, Y, 0), "rail[shape=east_west,waterlogged=false]");
        }
        put(&shared, (10, Y, 0), "rail[shape=south_west,waterlogged=false]");
        for z in 1..6 {
            put(&shared, (10, Y, z), "rail[shape=north_south,waterlogged=false]");
        }
        put(&shared, (10, Y, 6), "stone");
        put(&shared, (0, Y, 1), "redstone_block");
        put(&shared, (0, Y, 0), "powered_rail[powered=true,shape=east_west,waterlogged=false]");
        assert!(shared.vehicles.place(&shared, "minecart", (0, Y, 0), (0, Y + 1, 0), 0.0));
        // A rider, and a push east.
        shared.vehicles.list()[0].rider = Some((Uuid::from_u128(1), 99));
        shared.vehicles.list()[0].vel = (0.2, 0.0, 0.0);
        for _ in 0..200 {
            shared.vehicles.tick(&shared);
        }
        let list = shared.vehicles.list();
        let at = list[0].pos;
        assert!((at.0 - 10.5).abs() < 0.2, "round the bend: {at:?}");
        assert!(at.2 > 4.5 && at.2 < 6.0, "down the side and stopped at the stone: {at:?}");
        assert!((at.1 - (f64::from(Y) + 0.0625)).abs() < 1e-6, "{at:?}");
    }

    #[test]
    fn a_cart_goes_on_a_rail_only_and_a_boat_anywhere_and_both_break_into_items() {
        let shared = flat();
        assert!(!shared.vehicles.place(&shared, "minecart", (0, -61, 0), (0, -60, 0), 0.0));
        put(&shared, (0, -60, 0), "rail[shape=north_south,waterlogged=false]");
        assert!(shared.vehicles.place(&shared, "minecart", (0, -60, 0), (0, -59, 0), 0.0));
        assert!(shared.vehicles.place(&shared, "oak_boat", (3, -61, 0), (3, -60, 0), 0.0));
        let ids: Vec<i32> = shared.vehicles.list().iter().map(|v| v.id).collect();
        let rider = (Uuid::from_u128(5), 77);
        assert!(shared.vehicles.mount(&shared, rider, ids[1]));
        assert!(shared.vehicles.ridden_by(rider.0).is_some());
        assert!(shared.vehicles.dismount(&shared, rider.0).is_some());
        for _ in 0..4 {
            assert!(shared.vehicles.attack(&shared, (3.5, -60.0, 1.5), false, ids[1]));
        }
        assert_eq!(shared.vehicles.list().len(), 2, "four hits are not enough");
        assert!(shared.vehicles.attack(&shared, (3.5, -60.0, 1.5), false, ids[1]));
        assert_eq!(shared.vehicles.list().len(), 1, "the fifth breaks it");
        assert!(!shared.drops.positions().is_empty(), "it dropped itself");
    }
}
