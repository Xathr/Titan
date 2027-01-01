//! Minecarts and boats (after the game's `VehicleEntity`, `AbstractMinecart` and
//! `AbstractBoat`).
//!
//! How carts run is in `vehicles/cart.rs`, how boats float in `vehicles/boat.rs`; here is
//! what they share: getting in and out, being hit and breaking into items, what chest ones
//! carry, and pushing what is in their way. A boat a player steers is moved by that player's
//! game, as in the game itself; any other is moved here. What is over land that is not in
//! memory waits. They are kept with the other loose things, in `things.dat`.

mod boat;
mod cart;
mod tracks;

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};

use titan_protocol::packets::play::{DataEntry, EntityPositionSync, PlayerInput, SetEntityData, SetEntityLink, SetPassengers};
use uuid::Uuid;

use crate::mobs::leads::{End, Lead};
use crate::nbt::Tag;
use crate::physics::{Aabb, World};
use crate::players::frame;
use crate::script::{uuid_of, uuid_tag};
use crate::state::Shared;
use crate::things::{self, Core, Fields, Keeper, Names, Thing, V3, has_core};

type Pos = (i32, i32, i32);

/// A hopper minecart: where it is, and where its items are kept.
pub type HopperCart = (V3, Pos);

/// Where a vehicle's contents are kept: as a box in the world's block entities,
/// at a place no block can be (one for each, by its number).
const STORE_Y: i32 = -30_000_000;

fn store_pos(store: i32) -> Pos {
    (store, STORE_Y, 0)
}

/// Where a vehicle's hurt, which way it was hit, and its damage are in its entity data.
const HURT: u8 = 8;
const HURT_DIR: u8 = 9;
const DAMAGE: u8 = 10;
/// How long what was let out is not taken in again.
const LET_BE: i64 = 60;

pub fn is_vehicle(kind: &str) -> bool {
    is_cart(kind) || is_boat(kind)
}

fn is_cart(kind: &str) -> bool {
    kind.ends_with("minecart")
}

fn is_boat(kind: &str) -> bool {
    kind.ends_with("_boat") || kind.ends_with("_raft")
}

pub fn is_rail(name: &str) -> bool {
    matches!(name, "rail" | "powered_rail" | "detector_rail" | "activator_rail")
}

/// How many slots one of this kind holds, if it holds any.
fn slots_of(kind: &str) -> Option<usize> {
    match kind {
        "hopper_minecart" => Some(5),
        k if k.contains("chest_") => Some(27),
        _ => None,
    }
}

/// What does harm to a vehicle.
#[derive(Clone, Copy, PartialEq)]
pub enum Hurt {
    /// A player, in creative or not.
    Player { creative: bool, by: (Uuid, i32) },
    /// Something shot; whether it burns, and how fast it came.
    Shot { burning: bool, speed: f64, by: Option<(Uuid, i32)> },
    Fire,
    Blast,
    Other,
}

pub struct Vehicle {
    core: Core,
    kind: &'static str,
    /// Who is in it, the one who steers first: their entity id, and a player's own id.
    riders: Vec<(i32, Option<Uuid>)>,
    /// Displays, stands and the like that ride it by command.
    props: Vec<i32>,
    /// Creatures that rode it when the world was saved.
    awaited: Vec<Uuid>,
    /// The keys its first rider holds down.
    keys: u8,
    damage: f32,
    hurt: i32,
    dir: i32,
    /// The number of its store of items.
    store: Option<i32>,
    /// For how long nothing has moved it.
    still: u8,
    /// It is in water, or in lava.
    wet: bool,
    boiling: bool,
    boat: boat::Afloat,
    cart: cart::Running,
    pub lead: Option<Lead>,
    /// The entity id of whoever holds that, once found.
    pub held_by: Option<i32>,
}

has_core!(Vehicle);

impl Vehicle {
    fn new(core: Core, kind: &'static str) -> Self {
        Self { core, kind, riders: Vec::new(), props: Vec::new(), awaited: Vec::new(), keys: 0, damage: 0.0, hurt: 0, dir: 1, store: None, still: 0, wet: false, boiling: false, boat: boat::Afloat::default(), cart: cart::Running::default(), lead: None, held_by: None }
    }

    pub fn is_boat(&self) -> bool {
        is_boat(self.kind)
    }

    fn room(&self) -> usize {
        match self.kind {
            "minecart" => 1,
            k if is_cart(k) => 0,
            k if slots_of(k).is_some() => 1,
            _ => 2,
        }
    }

    /// The player who steers it.
    fn driver(&self) -> Option<Uuid> {
        self.riders.first().and_then(|r| r.1)
    }

    pub fn steered(&self) -> bool {
        self.is_boat() && self.driver().is_some()
    }

    /// Something moved it: it is no longer at rest.
    pub fn stir(&mut self) {
        self.still = 0;
    }

    fn aboard(&self) -> Vec<i32> {
        self.riders.iter().map(|r| r.0).chain(self.props.iter().copied()).collect()
    }

    #[cfg(test)]
    pub(crate) fn seats_for_tests(&self) -> Vec<i32> {
        self.riders.iter().map(|r| r.0).collect()
    }

    fn tell_riders(&self, shared: &Shared) {
        shared.players.broadcast(frame(&SetPassengers { vehicle: self.id, passengers: self.aboard() }));
    }

    fn tell_data(&self, shared: &Shared, entries: Vec<DataEntry>) {
        shared.players.broadcast(frame(&SetEntityData { entity_id: self.id, entries }));
    }

    fn tell_hurt(&self, shared: &Shared) {
        self.tell_data(shared, vec![DataEntry::Int(HURT, self.hurt), DataEntry::Int(HURT_DIR, self.dir), DataEntry::Float(DAMAGE, self.damage)]);
    }

    /// Where the rider in this place sits.
    fn seat(&self, place: usize) -> V3 {
        let (up, ahead) = if self.is_boat() {
            let up = if self.kind.ends_with("raft") { 0.5 } else { 0.1875 };
            (up, match (self.riders.len(), place) {
                (0 | 1, _) => if self.store.is_some() { 0.15 } else { 0.0 },
                (_, 0) => 0.2,
                _ => -0.6,
            })
        } else {
            (0.1875, 0.0)
        };
        let (sin, cos) = f64::from(self.rot.0).to_radians().sin_cos();
        (self.pos.0 - sin * ahead, self.pos.1 + up, self.pos.2 + cos * ahead)
    }

    fn push(&mut self, x: f64, z: f64) {
        self.vel.0 += x;
        self.vel.2 += z;
        self.stir();
    }
}

/// Whether what a player rides may go where their game says: not ten blocks at once, nor into a
/// block (`ServerGamePacketListenerImpl.handleMoveVehicle`). If not they are told where it is.
pub fn may_ride_to(shared: &Shared, from: V3, look: f32, to: V3, size: (f64, f64)) -> Option<titan_protocol::packets::play::MoveVehicle> {
    let world = crate::physics::World { shared, on_lava: false };
    let body = |at: V3| crate::physics::Aabb::of(at, size.0, size.1);
    let far = (to.0 - from.0).powi(2) + (to.1 - from.1).powi(2) + (to.2 - from.2).powi(2) > 100.0;
    // (Lily pads come off as a boat goes through them.)
    let into = || world.meets_something_new(&body(from), &body(to)) == Some(true) && !world.holds_any(&body(to), &["lily_pad"]);
    (far || into()).then_some(titan_protocol::packets::play::MoveVehicle { pos: from, yaw: look, pitch: 0.0 })
}

/// A body a vehicle may bump into or take in.
pub struct Near {
    pub id: i32,
    /// Set for players, whom their own games move.
    pub player: Option<Uuid>,
    pub pos: V3,
    pub width: f64,
    pub height: f64,
    /// It rides something, or something rides it.
    pub riding: bool,
    pub ridden: bool,
    /// Whether it gets into a boat, or a minecart, it is pushed against.
    pub boats: bool,
    pub carts: bool,
}

/// How two bodies `d` apart push each other (`Entity.push`).
fn shove(d: (f64, f64)) -> Option<(f64, f64)> {
    let far = d.0.abs().max(d.1.abs());
    (far >= 0.01).then(|| {
        let root = far.sqrt();
        let k = (1.0 / root).min(1.0) * 0.05 / root;
        (d.0 * k, d.1 * k)
    })
}

/// An explosion to come: whose, where, how strong, and who set it off.
type Boom = (i32, V3, f32, Option<(Uuid, i32)>);

/// What comes of a round of ticks, to be done once the list is let go.
#[derive(Default)]
struct After {
    /// Creatures that got into a vehicle.
    boarded: Vec<(i32, i32)>,
    pushed: Vec<(i32, (f64, f64))>,
    hurt: Vec<(i32, f32, Hurt)>,
    booms: Vec<Boom>,
    /// These throw out whoever is in them.
    ejects: Vec<i32>,
    lost: Vec<i32>,
    commands: Vec<(i32, V3, f32, String)>,
}

#[derive(Default)]
pub struct Vehicles {
    list: Mutex<Vec<Vehicle>>,
    /// Creatures let out lately, and until when they are not taken in again.
    let_be: Mutex<Vec<(i32, i64)>>,
    expected: Mutex<Vec<Expected>>,
    /// Where each was when plugins were last told, if any listen.
    told: Mutex<HashMap<i32, (f64, f64, f64)>>,
}

/// A player on their way through a portal, what they are to ride again, and until when it
/// waits for them; for how many ticks they have been here.
struct Expected {
    who: Uuid,
    on: i32,
    until: i64,
    here: u8,
}

impl Vehicles {
    /// What a middle click on one picks.
    pub fn picked(&self, id: i32) -> Option<i32> {
        let kind = self.list().iter().find(|v| v.id == id)?.kind;
        crate::drops::item_named(kind).or_else(|| crate::drops::item_named(item_of(kind)))
    }

    pub fn list(&self) -> MutexGuard<'_, Vec<Vehicle>> {
        self.list.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Reads the list an older Titan kept.
    pub fn read_old(&self, shared: &Shared, text: &str) {
        for line in text.lines() {
            let parts: Vec<&str> = line.split_whitespace().collect();
            let num = |i: usize| parts.get(i).and_then(|v| v.parse::<f64>().ok());
            if let (Some(kind), Some(x), Some(y), Some(z), Some(yaw)) = (parts.first().and_then(|k| things::named(k)).filter(|k| is_vehicle(k)), num(1), num(2), num(3), num(4)) {
                let mut v = Vehicle::new(Core::new(shared, (x, y, z), (0.0, 0.0, 0.0)), kind);
                v.rot.0 = yaw as f32;
                v.store = parts.get(5).and_then(|s| s.parse::<i32>().ok()).filter(|_| slots_of(kind).is_some());
                self.put(shared, v);
            }
        }
    }

    /// Puts one in the world, with a store if it is to have one.
    fn put(&self, shared: &Shared, mut v: Vehicle) {
        furnish(shared, &mut v);
        things::born(shared, &mut v);
        crate::happen::later(crate::happen::Of::VehicleMade, || about![v.id]);
        self.list().push(v);
    }

    /// A minecart used on a rail. Whether it was put there.
    pub fn place(&self, shared: &Shared, item: &str, stack: Option<&[u8]>, rail: Pos) -> bool {
        let Some(kind) = things::named(item).filter(|k| is_cart(k)) else { return false };
        let blocks = shared.world.blocks();
        let Some(state) = shared.world.block_at(rail.0, rail.1, rail.2).filter(|s| is_rail(blocks.name_of(*s))) else { return false };
        let slope = blocks.property(state, "shape").is_some_and(|s| s.starts_with("ascending"));
        let at = (f64::from(rail.0) + 0.5, f64::from(rail.1) + 0.0625 + if slope { 0.5 } else { 0.0 }, f64::from(rail.2) + 0.5);
        let v = Vehicle::new(Core::new(shared, at, (0.0, 0.0, 0.0)), kind);
        // With the minecart experiment on, two do not go in one place.
        let area = v.area(cart::SIZE);
        if shared.rules.new_carts() && self.list().iter().any(|o| !o.is_boat() && crate::physics::overlaps(&o.area(cart::SIZE), &area)) {
            return false;
        }
        self.put(shared, called(v, stack));
        true
    }

    /// A boat put down at a spot. False where there is no room for it.
    pub fn launch(&self, shared: &Shared, item: &str, stack: Option<&[u8]>, at: V3, yaw: f32) -> bool {
        let Some(kind) = things::named(item).filter(|k| is_boat(k)) else { return false };
        let mut v = Vehicle::new(Core::new(shared, at, (0.0, 0.0, 0.0)), kind);
        v.rot.0 = yaw;
        let area = v.area(boat::SIZE);
        if (World { shared, on_lava: false }).collides(&area) || self.list().iter().any(|o| crate::physics::overlaps(&o.area(o.size()), &area)) {
            return false;
        }
        self.put(shared, called(v, stack));
        true
    }

    /// A dispenser at `from`, facing `face`, puts one down in front of it. None where it cannot
    /// (it is thrown out as an item then).
    pub fn dispense(&self, shared: &Shared, item: &str, stack: &[u8], from: Pos, face: Pos) -> Option<()> {
        let blocks = shared.world.blocks();
        let front = (from.0 + face.0, from.1 + face.1, from.2 + face.2);
        let below = (front.0, front.1 - 1, front.2);
        let at = |p: Pos| shared.world.block_at(p.0, p.1, p.2).unwrap_or(0);
        if is_cart(item) {
            let kind = things::named(item)?;
            let rail = |p: Pos| is_rail(blocks.name_of(at(p)));
            let slope = |p: Pos| blocks.property(at(p), "shape").is_some_and(|s| s.starts_with("ascending"));
            let up = if rail(front) {
                if slope(front) { 0.6 } else { 0.1 }
            } else if blocks.is_air(at(front)) && rail(below) {
                if face.1 != -1 && slope(below) { -0.4 } else { -0.9 }
            } else {
                return None;
            };
            let spot = (f64::from(from.0) + 0.5 + f64::from(face.0) * 1.125, f64::from(front.1) + up, f64::from(from.2) + 0.5 + f64::from(face.2) * 1.125);
            self.put(shared, called(Vehicle::new(Core::new(shared, spot, (0.0, 0.0, 0.0)), kind), Some(stack)));
            return Some(());
        }
        let water = |p: Pos| blocks.fluid_of(at(p)).is_some_and(|f| f.0 == crate::fluid::Fluid::Water);
        let up = if water(front) {
            1.0
        } else if blocks.is_air(at(front)) && water(below) {
            0.0
        } else {
            return None;
        };
        let reach = 0.5625 + boat::SIZE.0 / 2.0;
        let spot = (f64::from(from.0) + 0.5 + f64::from(face.0) * reach, f64::from(from.1) + f64::from(face.1) * 1.125 + up, f64::from(from.2) + 0.5 + f64::from(face.2) * reach);
        let yaw = match face {
            (1, _, _) => -90.0,
            (-1, _, _) => 90.0,
            (_, _, -1) => 180.0,
            _ => 0.0,
        };
        let mut v = Vehicle::new(Core::new(shared, spot, (0.0, 0.0, 0.0)), things::named(item).filter(|k| is_boat(k))?);
        v.rot.0 = yaw;
        self.put(shared, called(v, Some(stack)));
        Some(())
    }

    /// A chest minecart with `loot` in it, where a mineshaft has one.
    pub fn add_loot_cart(&self, shared: &Shared, at: Pos, loot: &str) {
        let pos = (f64::from(at.0) + 0.5, f64::from(at.1) + 0.0625, f64::from(at.2) + 0.5);
        let mut v = Vehicle::new(Core::new(shared, pos, (0.0, 0.0, 0.0)), "chest_minecart");
        furnish(shared, &mut v);
        if let Some(n) = v.store {
            let seed = shared.world.seed() ^ (at.0 as u64).wrapping_mul(31) ^ (at.2 as u64).wrapping_mul(17);
            shared.world.entities().set_chest(store_pos(n), crate::script::loot::chest(shared, loot, seed, at, 27));
        }
        self.put(shared, v);
    }

    /// The store of the vehicle with this entity id that holds things (where its
    /// items are kept, and the kind of window to show).
    pub fn storage(&self, entity_id: i32) -> Option<(Pos, &'static str)> {
        self.list().iter().find(|v| v.id == entity_id).and_then(|v| Some((store_pos(v.store?), if v.kind == "hopper_minecart" { "hopper" } else { "barrel" })))
    }

    /// The same as a player opens it with a click, and what the window is called: a boat they
    /// could get into only if they sneak.
    pub fn opens(&self, entity_id: i32, sneaking: bool) -> Option<(Pos, &'static str, String)> {
        let list = self.list();
        let v = list.iter().find(|v| v.id == entity_id)?;
        let store = store_pos(v.store?);
        // A boat's container is opened by sneaking; a plain click tries to get in instead.
        if v.is_boat() && !sneaking {
            return None;
        }
        let title = v.more.iter().find(|(k, _)| k == "CustomName").map_or_else(|| name_of(v.kind), |(_, n)| crate::script::rich::plain(n));
        Some((store, if v.kind == "hopper_minecart" { "hopper" } else { "barrel" }, title))
    }

    /// Whether the vehicle whose things are kept at `at` is still there, and so near somebody's eyes.
    pub fn store_within(&self, at: Pos, eyes: (f64, f64, f64), reach: f64) -> bool {
        self.list().iter().find(|v| at.1 == STORE_Y && v.store == Some(at.0)).is_some_and(|v| {
            let area = v.area(v.size());
            let off = |a: f64, i: usize| (area.min[i] - a).max(a - area.max[i]).max(0.0);
            off(eyes.0, 0).powi(2) + off(eyes.1, 1).powi(2) + off(eyes.2, 2).powi(2) <= reach * reach
        })
    }

    /// Whether that is where a vehicle's things are kept, and no block.
    pub fn is_store(at: Pos) -> bool {
        at.1 == STORE_Y
    }

    /// The vehicle whose things are kept there, if any's are.
    pub fn storing(&self, at: Pos) -> Option<i32> {
        (at.1 == STORE_Y).then(|| self.list().iter().find(|v| v.store == Some(at.0)).map(|v| v.id)).flatten()
    }

    /// The store of a vehicle that holds things in the block at `cell`.
    pub fn store_at(&self, cell: Pos) -> Option<Pos> {
        let list = self.list();
        if list.iter().all(|v| v.store.is_none()) {
            return None;
        }
        let block = Aabb { min: [f64::from(cell.0), f64::from(cell.1), f64::from(cell.2)], max: [f64::from(cell.0) + 1.0, f64::from(cell.1) + 1.0, f64::from(cell.2) + 1.0] };
        list.iter().find(|v| v.store.is_some() && crate::physics::overlaps(&v.area(v.size()), &block)).and_then(|v| v.store.map(store_pos))
    }

    /// Where each hopper minecart that is not switched off is, with its store (it takes in
    /// what is above it and items lying by it).
    pub fn hopper_carts(&self) -> Vec<HopperCart> {
        self.list().iter().filter(|v| v.kind == "hopper_minecart" && !v.cart.off).filter_map(|v| Some((v.pos, store_pos(v.store?)))).collect()
    }

    /// Sets the command of a minecart with a command block. False if it is none.
    pub fn command(&self, shared: &Shared, id: i32, command: &str, track: bool) -> bool {
        let mut list = self.list();
        let Some(v) = list.iter_mut().find(|v| v.id == id && v.kind == "command_block_minecart") else { return false };
        v.command(shared, command, track);
        true
    }

    /// Whether a minecart is on a detector rail there; and what a comparator reads from it.
    pub fn on_detector(&self, shared: &Shared, cell: Pos) -> Option<u8> {
        let (x, y, z) = (f64::from(cell.0), f64::from(cell.1), f64::from(cell.2));
        let spot = Aabb { min: [x + 0.2, y, z + 0.2], max: [x + 0.8, y + 0.8, z + 0.8] };
        let list = self.list();
        let there: Vec<&Vehicle> = list.iter().filter(|v| !v.is_boat() && (v.cart.crossed.contains(&cell) || crate::physics::overlaps(&v.area(v.size()), &spot))).collect();
        if there.is_empty() {
            return None;
        }
        if let Some(v) = there.iter().find(|v| v.kind == "command_block_minecart") {
            return Some(v.cart.success.clamp(0, 15) as u8);
        }
        let store = there.iter().find_map(|v| v.store);
        drop(list);
        Some(store.and_then(|n| shared.world.entities().chest(store_pos(n))).map_or(0, |s| crate::redstone::fullness(&s)))
    }

    /// The block each minecart is in.
    pub fn carts(&self) -> Vec<Pos> {
        // (With the detector rails the fast ones of the experiment went over.)
        self.list().iter().filter(|v| !v.is_boat()).flat_map(|v| v.cart.crossed.iter().copied().chain([v.cell()])).collect()
    }

    /// The bodies of all of them, for what is shot to hit.
    pub fn boxes(&self) -> Vec<(i32, V3, f64, f64)> {
        self.list().iter().map(|v| (v.id, v.pos, v.size().0, v.size().1)).collect()
    }

    // ---- getting in and out ----

    /// A player right-clicked `entity_id`: if it is a vehicle with room they get in; one with a
    /// furnace takes the coal they hold. Whether it was a vehicle, and whether something was used up.
    pub fn mount(&self, shared: &Shared, rider: (Uuid, i32), at: V3, held: Option<&str>, entity_id: i32) -> Option<bool> {
        let (mounted, boat, kind, passengers) = {
            let mut list = self.list();
            let i = list.iter().position(|v| v.id == entity_id)?;
            if list[i].kind == "furnace_minecart" {
                return Some(list[i].stoke(at, held));
            }
            let riding = list.iter().any(|v| v.riders.iter().any(|r| r.1 == Some(rider.0)));
            let v = &mut list[i];
            if v.room() == 0 {
                return if v.store.is_some() { None } else { Some(false) };
            }
            let mut mounted = false;
            let mut passengers = Vec::new();
            if !riding && v.riders.len() < v.room() && !v.sunk() {
                passengers = v.riders.iter().map(|r| r.0).collect();
                v.take_player(rider);
                v.tell_riders(shared);
                mounted = true;
            }
            (mounted, v.is_boat(), v.kind, passengers)
        };
        if mounted {
            // (What was already in it, asked of the creatures after the vehicles are let go.)
            let goat = boat && passengers.into_iter().any(|id| shared.mobs.type_of(id).and_then(crate::mobs::entity_name_of) == Some("goat"));
            shared.mobs.did(crate::mobs::Deed { who: rider.0, trigger: "started_riding", creature: Some(kind), variety: None, item: None, baby: false, passenger: goat.then_some("goat") });
        }
        Some(false)
    }

    /// Seats somebody by command: a player, or a creature by its entity id alone.
    pub fn seat(&self, shared: &Shared, rider: (i32, Option<Uuid>), vehicle: i32) -> bool {
        {
            let mut list = self.list();
            if list.iter().any(|v| v.riders.iter().any(|r| r.0 == rider.0)) {
                return false;
            }
            let Some(v) = list.iter_mut().find(|v| v.id == vehicle) else { return false };
            if v.riders.len() >= v.room().max(1) {
                return false;
            }
            match rider.1 {
                Some(who) => v.take_player((who, rider.0)),
                None => v.riders.push(rider),
            }
            v.stir();
            v.tell_riders(shared);
        }
        if rider.1.is_none() && !shared.mobs.set_mount(rider.0, Some(vehicle)) {
            self.leave(shared, rider.0);
            return false;
        }
        true
    }

    /// Takes a creature out by command. Whether it was in one.
    pub fn unseat(&self, shared: &Shared, id: i32) -> bool {
        let Some(spot) = self.leave(shared, id) else { return false };
        shared.mobs.set_mount(id, None);
        shared.mobs.put_at(shared, id, spot, None);
        self.let_be.lock().unwrap_or_else(|e| e.into_inner()).push((id, shared.world_ticks() + LET_BE));
        true
    }

    /// Somebody is out of what they rode: where they stand then.
    fn leave(&self, shared: &Shared, id: i32) -> Option<V3> {
        let (pos, yaw, size, boat) = {
            let mut list = self.list();
            let v = list.iter_mut().find(|v| v.riders.iter().any(|r| r.0 == id))?;
            let driving = v.riders.first().map(|r| r.0) == Some(id);
            v.riders.retain(|r| r.0 != id);
            if driving {
                v.keys = 0;
            }
            v.stir();
            v.tell_riders(shared);
            (v.pos, v.rot.0, v.size(), v.is_boat())
        };
        let look = shared.players.uuid_of_entity(id).map_or(yaw, |who| shared.players.yaw_of(who));
        Some(if boat { boat::step_off(shared, pos, size, look) } else { cart::step_off(shared, pos, size, yaw) })
    }

    /// The player gets out (sneaking, leaving or dying). Returns where they
    /// should stand, if they were riding.
    pub fn dismount(&self, shared: &Shared, rider: Uuid) -> Option<V3> {
        let id = self.list().iter().flat_map(|v| &v.riders).find(|r| r.1 == Some(rider)).map(|r| r.0)?;
        self.leave(shared, id)
    }

    /// What a leaving player rides, if no other player does, taken out of the world as it is,
    /// with all in it: as the game saves it.
    pub fn led_away(&self, shared: &Shared, rider: Uuid) -> Option<(i32, Tag)> {
        let who = Names::now(shared);
        let mut list = self.list();
        let at = list.iter().position(|v| v.riders.iter().any(|r| r.1 == Some(rider)) && v.riders.iter().filter(|r| r.1.is_some()).count() == 1)?;
        let v = list.remove(at);
        drop(list);
        let tag = things::whole(shared, &who, &v);
        if let Some(n) = v.store {
            shared.world.entities().remove(store_pos(n));
        }
        shared.players.broadcast(frame(&titan_protocol::packets::play::RemoveEntities { entity_ids: vec![v.id] }));
        Some((v.id, tag))
    }

    /// Everybody in it gets out.
    fn eject(&self, shared: &Shared, vehicle: i32) {
        let riders = self.list().iter().find(|v| v.id == vehicle).map(|v| v.riders.clone()).unwrap_or_default();
        for (id, player) in riders {
            if player.is_none() {
                self.unseat(shared, id);
            } else if let Some(spot) = self.leave(shared, id)
                && let Some(who) = player
            {
                shared.players.place(who, spot, None);
            }
        }
    }

    /// The displays, stands and such that ride one now, for all to see. False if it is not there.
    pub fn carry_props(&self, shared: &Shared, id: i32, props: Vec<i32>) -> bool {
        let mut list = self.list();
        let Some(v) = list.iter_mut().find(|v| v.id == id) else { return false };
        v.props = props;
        v.tell_riders(shared);
        true
    }

    /// Where each creature in a vehicle sits.
    pub fn seats(&self) -> HashMap<i32, V3> {
        let list = self.list();
        list.iter().flat_map(|v| v.riders.iter().enumerate().filter(|(_, r)| r.1.is_none()).map(|(i, r)| (r.0, v.seat(i)))).collect()
    }

    /// Every boat's entity id for now, and its id for good.
    pub fn boats(&self) -> Vec<(i32, Uuid)> {
        self.list().iter().filter(|v| v.is_boat()).map(|v| (v.id, v.uuid)).collect()
    }

    /// Whether a boat (something a player can stand on) is within `reach` of a spot.
    pub fn boat_near(&self, at: V3, reach: f64) -> bool {
        self.list().iter().any(|v| v.is_boat() && (v.pos.0 - at.0).powi(2) + (v.pos.1 - at.1).powi(2) + (v.pos.2 - at.2).powi(2) <= reach * reach)
    }

    pub fn mount_id(&self, rider: Uuid) -> Option<i32> {
        self.list().iter().find(|v| v.riders.iter().any(|r| r.1 == Some(rider))).map(|v| v.id)
    }

    /// The players who ride a vehicle, each with where that is.
    pub fn all_riders(&self, out: &mut Vec<(Uuid, (f64, f64, f64))>) {
        for v in self.list().iter() {
            out.extend(v.riders.iter().filter_map(|r| r.1).map(|who| (who, v.pos)));
        }
    }

    /// Where the vehicle a player rides is, if they ride one.
    #[cfg(test)]
    pub fn ridden_by(&self, rider: Uuid) -> Option<V3> {
        self.list().iter().find(|v| v.riders.iter().any(|r| r.1 == Some(rider))).map(|v| v.pos)
    }

    // ---- steering ----

    /// The rider of a boat moved it (their game steers boats).
    pub fn steer(&self, shared: &Shared, rider: Uuid, pos: V3, yaw: f32) -> bool {
        let mut list = self.list();
        let Some(v) = list.iter_mut().find(|v| v.steered() && v.driver() == Some(rider)) else { return false };
        if !pos.0.is_finite() || !pos.1.is_finite() || !pos.2.is_finite() || !yaw.is_finite() {
            return false;
        }
        if let Some(back) = may_ride_to(shared, v.pos, yaw, pos, (1.375, 0.5625)) {
            shared.players.send_to(v.riders[0].0, frame(&back));
            return false;
        }
        v.pos = pos;
        v.rot.0 = yaw;
        v.stir();
        v.passed_on();
        shared.players.broadcast_except(frame(&EntityPositionSync { entity_id: v.id, x: pos.0, y: pos.1, z: pos.2, yaw, pitch: 0.0, head_yaw: yaw, on_ground: false }), v.riders[0].0);
        true
    }

    /// The paddles of a boat, as its rider works them, for everyone to see.
    pub fn paddle(&self, shared: &Shared, rider: Uuid, left: bool, right: bool) {
        if let Some(v) = self.list().iter_mut().find(|v| v.steered() && v.driver() == Some(rider)) {
            v.boat.paddles = (left, right);
            shared.players.broadcast_except(frame(&SetEntityData { entity_id: v.id, entries: vec![DataEntry::Bool(boat::PADDLES.0, left), DataEntry::Bool(boat::PADDLES.1, right)] }), v.riders[0].0);
        }
    }

    /// The keys the rider of a minecart holds down.
    pub fn press(&self, rider: Uuid, keys: u8) {
        if let Some(v) = self.list().iter_mut().find(|v| !v.is_boat() && v.driver() == Some(rider)) {
            v.keys = keys & (PlayerInput::FORWARD | PlayerInput::BACKWARD | PlayerInput::LEFT | PlayerInput::RIGHT);
            v.stir();
        }
    }

    // ---- harm ----

    /// What kind of vehicle one is, and where.
    pub fn what(&self, id: i32) -> Option<(&'static str, V3)> {
        self.list().iter().find(|v| v.core.id == id).map(|v| (v.kind, v.core.pos))
    }

    /// A player hit `entity_id`. Returns whether it was a vehicle.
    pub fn attack(&self, shared: &Shared, from: V3, creative: bool, by: (Uuid, i32), amount: f32, entity_id: i32) -> bool {
        let Some(at) = self.list().iter().find(|v| v.id == entity_id).map(|v| v.pos) else { return false };
        if (at.0 - from.0).powi(2) + (at.1 - from.1).powi(2) + (at.2 - from.2).powi(2) <= 36.0 {
            self.hurt(shared, entity_id, amount, Hurt::Player { creative, by });
        }
        true
    }

    /// Does harm to one: it wobbles, and breaks into its item once it has had enough
    /// (`VehicleEntity.hurtServer`). In creative it goes at once.
    pub fn hurt(&self, shared: &Shared, id: i32, amount: f32, how: Hurt) {
        let creative = matches!(how, Hurt::Player { creative: true, .. });
        let mut boom = None;
        let by = match how {
            Hurt::Player { by, .. } => Some(by),
            Hurt::Shot { by, .. } => by,
            _ => None,
        };
        let broken = {
            let mut list = self.list();
            let Some(v) = list.iter_mut().find(|v| v.id == id) else { return };
            if v.flag("Invulnerable") && !creative {
                return;
            }
            v.stir();
            v.dir = -v.dir;
            v.hurt = 10;
            v.damage += amount * 10.0;
            v.tell_hurt(shared);
            let lights = matches!(how, Hurt::Fire | Hurt::Blast | Hurt::Shot { burning: true, .. });
            if v.kind == "tnt_minecart" {
                if let Hurt::Shot { burning: true, speed, .. } = how {
                    boom = v.goes_off(shared, speed * speed).map(|power| (v.pos, power, by));
                }
            }
            let ends = !creative && v.damage > 40.0 || (v.kind == "tnt_minecart" && lights);
            if boom.is_none() && ends && v.kind == "tnt_minecart" && (lights || v.vel.0 * v.vel.0 + v.vel.2 * v.vel.2 >= 0.01) {
                // Its TNT is lit instead.
                v.light(shared, by, Some((shared.drops.roll() * 20.0) as i32 + (shared.drops.roll() * 20.0) as i32));
                false
            } else {
                ends || creative
            }
        };
        if let Some((at, power, by)) = boom {
            things::remove(shared, id);
            crate::explosion::explode_by(shared, at, power, crate::explosion::By::Cart, by);
        } else if broken && !crate::happen::tell(crate::happen::Of::VehicleBroken, || about![id, by.map(|b| b.0.to_string()).unwrap_or_default()]).no() {
            self.wreck(shared, id, !creative);
        }
    }

    /// `/damage` on one: it wobbles, and breaks into its item once it has had enough.
    /// False if there is no such vehicle.
    pub fn damage(&self, shared: &Shared, id: i32, amount: f32) -> bool {
        let found = self.list().iter().any(|v| v.id == id);
        if !found {
            return false;
        }
        self.hurt(shared, id, amount, Hurt::Other);
        true
    }

    /// One is gone, and what it carried falls out; so does it itself, if told.
    fn wreck(&self, shared: &Shared, id: i32, drops: bool) {
        let Some((at, item, name)) = self.list().iter().find(|v| v.id == id).map(|v| (v.pos, item_of(v.kind), v.more.iter().find(|(k, _)| k == "CustomName").map(|(_, n)| crate::script::rich::plain(n)))) else { return };
        if drops
            && shared.rules.on(crate::gamerules::rule::ENTITY_DROPS)
            && let Some(item) = crate::drops::item_named(item)
        {
            let stack = crate::enchant::with_name(&crate::menu::Stack::new(item, 1), name.as_deref()).to_raw();
            shared.drops.spawn(&shared.players, shared.next_entity_id(), at, stack);
        }
        things::remove(shared, id);
    }

    // ---- ticks ----

    /// One tick of them all.
    pub fn tick(&self, shared: &Arc<Shared>) {
        let now = shared.world_ticks();
        let aboard: Vec<(i32, i32)> = {
            let list = self.list();
            if list.is_empty() {
                return;
            }
            list.iter().flat_map(|v| v.riders.iter().filter(|r| r.1.is_none()).map(|r| (r.0, v.id))).collect()
        };
        self.let_be.lock().unwrap_or_else(|e| e.into_inner()).retain(|l| l.1 > now);
        if !aboard.is_empty() {
            // Creatures that died or got off are no longer in it.
            let still = shared.mobs.mounted(&aboard);
            for v in self.list().iter_mut() {
                let before = v.riders.len();
                v.riders.retain(|r| r.1.is_some() || still.contains(&r.0));
                if v.riders.len() != before {
                    v.stir();
                    v.tell_riders(shared);
                }
            }
        }
        if now % 10 == 0 {
            self.find_awaited(shared);
        }
        let mut near = shared.mobs.near_vehicles();
        near.extend(shared.players.solid_bodies().into_iter().map(|(who, pos, low)| Near { id: 0, player: Some(who), pos, width: 0.6, height: if low { 1.5 } else { 1.8 }, riding: false, ridden: false, boats: false, carts: false }));
        near.sort_unstable_by(|a, b| a.pos.0.total_cmp(&b.pos.0));
        let let_be: Vec<i32> = self.let_be.lock().unwrap_or_else(|e| e.into_inner()).iter().map(|l| l.0).collect();
        let mut after = After::default();
        {
            let mut list = self.list();
            for i in 0..list.len() {
                self.turn(shared, &mut list, i, &near, &let_be, now, &mut after);
            }
        }
        self.settle(shared, after);
        if crate::happen::wanted(crate::happen::Of::VehicleMoved) {
            let now: HashMap<i32, (f64, f64, f64)> = self.list().iter().map(|v| (v.id, v.pos)).collect();
            let was = std::mem::replace(&mut *self.told.lock().unwrap_or_else(|e| e.into_inner()), now.clone());
            for (id, to) in now {
                if let Some(from) = was.get(&id).filter(|w| **w != to) {
                    crate::happen::tell(crate::happen::Of::VehicleMoved, || about![id, from.0, from.1, from.2, to.0, to.1, to.2]);
                }
            }
        }
    }

    /// The turn of one.
    #[allow(clippy::too_many_arguments)]
    fn turn(&self, shared: &Shared, list: &mut [Vehicle], i: usize, near: &[Near], let_be: &[i32], now: i64, after: &mut After) {
        if !list[i].awake(shared) {
            return;
        }
        let v = &mut list[i];
        if v.lost(shared) {
            after.lost.push(v.id);
            return;
        }
        if v.hurt > 0 || v.damage > 0.0 {
            v.hurt = (v.hurt - 1).max(0);
            v.damage = (v.damage - 1.0).max(0.0);
            // (Players' games count these down by themselves.)
            if v.hurt == 0 && v.damage == 0.0 {
                v.tell_hurt(shared);
            }
        }
        v.cart.crossed.clear();
        let new = !v.is_boat() && shared.rules.new_carts();
        let size = v.size();
        let area = v.area(size);
        // Whoever is about it: sorted from west to east, so only those are looked at.
        let reach = 4.0 + if new { v.vel.0.hypot(v.vel.2) } else { 0.0 };
        let from = near.partition_point(|n| n.pos.0 < v.pos.0 - reach);
        let round: Vec<&Near> = near[from..].iter().take_while(|n| n.pos.0 < v.pos.0 + reach).filter(|n| (n.pos.2 - v.pos.2).abs() < reach && (n.pos.1 - v.pos.1).abs() < reach + 2.0 && !v.riders.iter().any(|r| if n.player.is_some() { r.1 == n.player } else { r.0 == n.id })).collect();
        // At rest it is only looked at now and then.
        let resting = v.still >= 40 && (now + i64::from(v.id)) % 10 != 0;
        if !resting {
            let before = (list[i].pos, list[i].vel);
            if new {
                // (With the experiment on, a cart sees to what it meets rail by rail.)
                let end = list.len() - 1;
                list.swap(i, end);
                if let Some((v, others)) = list.split_last_mut() {
                    v.run_on(shared, &mut tracks::About { round: &round, others, let_be, now, after });
                }
                list.swap(i, end);
            } else {
                let reach = area.swept([before.1.0, before.1.1 - 0.1, before.1.2]).swept([0.0, 0.1, 0.0]);
                let mut solid: Vec<Aabb> = round.iter().map(|n| Aabb::of(n.pos, n.width, n.height)).filter(|b| crate::physics::overlaps(b, &reach)).collect();
                solid.extend(list.iter().enumerate().filter(|(j, _)| *j != i).map(|(_, o)| o.area(o.size())).filter(|b| crate::physics::overlaps(b, &reach)));
                let v = &mut list[i];
                if v.is_boat() {
                    v.float(shared, &solid, after);
                } else {
                    v.run(shared, &solid, now, after);
                }
            }
            let v = &mut list[i];
            let went = ((v.pos.0 - before.0.0).powi(2) + (v.pos.1 - before.0.1).powi(2) + (v.pos.2 - before.0.2).powi(2)).sqrt();
            v.still = if went < 1.0e-4 && v.vel.0.abs() + v.vel.2.abs() < 1.0e-4 && (v.vel.1 - before.1.1).abs() < 1.0e-3 { (v.still + 1).min(if v.cart.keen { 0 } else { 40 }) } else { 0 };
            if !v.steered() {
                if let Some(rider) = v.driver() {
                    shared.statistics.add(rider, crate::statistics::kind::CUSTOM, crate::statistics::custom::MINECART_ONE_CM, (went * 100.0).round() as i32);
                }
                if new {
                    v.tell_way(shared, now);
                } else {
                    v.tell(shared);
                }
            }
            // Cactus and fire do for it.
            let world = World { shared, on_lava: false };
            let area = v.area(size);
            if world.holds_any(&area, &["cactus"]) {
                after.hurt.push((v.id, 1.0, Hurt::Other));
            }
            if v.boiling {
                after.hurt.push((v.id, 4.0, Hurt::Fire));
            } else if world.holds_any(&area, &["fire", "soul_fire"]) {
                after.hurt.push((v.id, 1.0, Hurt::Fire));
            }
        }
        if list[i].is_boat() {
            meet_boat(list, i, &round, let_be, after);
        } else {
            meet_cart(list, i, &round, let_be, after, new);
        }
    }

    /// The bodies of the boats, which are in everyone's way.
    pub fn hulls(&self, out: &mut Vec<Aabb>) {
        out.extend(self.list().iter().filter(|v| v.is_boat()).map(|v| v.area(v.size())));
    }

    /// The minecarts with a spawner that is to make something now, with where they are and
    /// what they know, among those `near` says a player is near enough to. The others wait on.
    pub fn spawners_due(&self, near: impl Fn((i32, i32, i32), f64) -> bool) -> Vec<(i32, (i32, i32, i32), Fields)> {
        let mut due = Vec::new();
        for v in self.list().iter_mut().filter(|v| v.kind == "spawner_minecart") {
            let own = &v.cart.own;
            let number = |k: &str, usual: f64| own.iter().find(|f| f.0 == k).and_then(|f| crate::script::snbt::number(&f.1)).unwrap_or(usual);
            let (reach, delay, at) = (number("RequiredPlayerRange", 16.0), number("Delay", 20.0), v.core.cell());
            if !near(at, reach) {
                continue;
            }
            if delay > 0.0 {
                crate::script::snbt::put(&mut v.cart.own, "Delay", Tag::Short(delay as i16 - 1));
            } else {
                due.push((v.core.id, at, v.cart.own.clone()));
            }
        }
        due
    }

    /// What a minecart's spawner does next.
    pub fn set_spawner(&self, id: i32, own: Fields) {
        if let Some(v) = self.list().iter_mut().find(|v| v.id == id) {
            v.cart.own = own;
        }
    }

    /// The players in one.
    pub fn players_in(&self, id: i32) -> Vec<Uuid> {
        self.list().iter().find(|v| v.id == id).map(|v| v.riders.iter().filter_map(|r| r.1).collect()).unwrap_or_default()
    }

    /// Forgets who and what is in one (they have been taken along), so that nothing falls out
    /// when it is taken away.
    pub fn clear_out(&self, shared: &Shared, id: i32) {
        let store = self.list().iter_mut().find(|v| v.id == id).and_then(|v| {
            v.riders.clear();
            v.props.clear();
            v.store.take()
        });
        if let Some(n) = store {
            shared.world.entities().remove(store_pos(n));
        }
    }

    /// A player who came through a portal in one, or on a creature, gets back on once they are
    /// here (or not, if that takes too long).
    pub fn expect(&self, who: Uuid, on: i32, until: i64) {
        self.expected.lock().unwrap_or_else(|e| e.into_inner()).push(Expected { who, on, until, here: 0 });
    }

    pub fn seat_expected(&self, shared: &Shared, now: i64) {
        let mut arrived = Vec::new();
        self.expected.lock().unwrap_or_else(|e| e.into_inner()).retain_mut(|e| {
            // (Their game is given a moment to have the world, and what they ride in it.)
            e.here += u8::from(shared.players.is_here(e.who));
            if e.here < 10 {
                return e.until > now;
            }
            arrived.push((e.who, e.on));
            false
        });
        for (who, on) in arrived {
            let Some(id) = shared.players.entity_id_of(who) else { continue };
            if !self.seat(shared, (id, Some(who)), on) {
                shared.mobs.seat(shared, Some((who, id)), None, on);
            }
        }
    }

    /// Creatures that rode one when the world was saved get back in, once they are about.
    pub(crate) fn find_awaited(&self, shared: &Shared) {
        let wanted: Vec<(i32, Vec<Uuid>)> = self.list().iter().filter(|v| !v.awaited.is_empty()).map(|v| (v.id, v.awaited.clone())).collect();
        // (Those put away while no player was near know themselves what they sat in.)
        for (id, uuid) in shared.mobs.awaiting() {
            let vehicle = self.list().iter().find(|v| v.uuid == uuid).map(|v| v.id);
            if let Some(vehicle) = vehicle {
                self.seat(shared, (id, None), vehicle);
            }
        }
        if wanted.is_empty() {
            return;
        }
        let who = shared.mobs.names_now();
        for (vehicle, uuids) in wanted {
            for uuid in uuids {
                if let Some((id, _)) = who.iter().find(|w| w.1 == uuid) {
                    if let Some(v) = self.list().iter_mut().find(|v| v.id == vehicle) {
                        v.awaited.retain(|u| *u != uuid);
                    }
                    self.seat(shared, (*id, None), vehicle);
                }
            }
        }
    }

    fn settle(&self, shared: &Arc<Shared>, after: After) {
        for (id, vehicle) in after.boarded {
            if !shared.mobs.set_mount(id, Some(vehicle)) {
                self.leave(shared, id);
            }
        }
        for (id, (x, z)) in after.pushed {
            shared.mobs.fling(id, (x, 0.0, z));
        }
        for id in after.ejects {
            self.eject(shared, id);
        }
        for (id, amount, how) in after.hurt {
            self.hurt(shared, id, amount, how);
        }
        for (id, at, power, by) in after.booms {
            things::remove(shared, id);
            crate::explosion::explode_by(shared, at, power, crate::explosion::By::Cart, by);
        }
        for id in after.lost {
            things::remove(shared, id);
        }
        for (id, at, yaw, command) in after.commands {
            let (success, said) = crate::script::blocks::perform_cart(shared, at, yaw, &command);
            if let Some(v) = self.list().iter_mut().find(|v| v.id == id) {
                v.commanded(shared, success, said.map(crate::nbt::Tag::String));
            }
        }
    }
}

impl Vehicle {
    /// A player gets in: they steer, unless another does already.
    fn take_player(&mut self, (who, id): (Uuid, i32)) {
        let at = usize::from(self.driver().is_some()).min(self.riders.len());
        self.riders.insert(at, (id, Some(who)));
        self.keys = 0;
        self.stir();
    }
}

/// Moves two carts or boats apart, or takes in a creature (the end of `AbstractBoat.tick`).
fn meet_boat(list: &mut [Vehicle], i: usize, round: &[&Near], let_be: &[i32], after: &mut After) {
    let (area, reach) = {
        let a = list[i].area(boat::SIZE);
        (a, Aabb { min: [a.min[0] - 0.2, a.min[1] + 0.01, a.min[2] - 0.2], max: [a.max[0] + 0.2, a.max[1] - 0.01, a.max[2] + 0.2] })
    };
    for n in round {
        let body = Aabb::of(n.pos, n.width, n.height);
        if !crate::physics::overlaps(&body, &reach) {
            continue;
        }
        let v = &mut list[i];
        if n.boats && !v.steered() && v.riders.len() < v.room() && !n.riding && !v.sunk() && n.width < boat::SIZE.0 && !let_be.contains(&n.id) && !after.boarded.iter().any(|b| b.0 == n.id) {
            v.riders.push((n.id, None));
            v.stir();
            after.boarded.push((n.id, v.id));
            continue;
        }
        if n.pos.1 > v.pos.1 {
            continue;
        }
        // Once from the boat, and once more from the body that is in it.
        let times = 1.0 + f64::from(u8::from(crate::physics::overlaps(&body, &area)));
        if let Some((x, z)) = shove((n.pos.0 - v.pos.0, n.pos.2 - v.pos.2)) {
            if v.riders.is_empty() {
                v.push(-x * times, -z * times);
            }
            if n.player.is_none() && !n.ridden && !n.riding {
                after.pushed.push((n.id, (x * times, z * times)));
            }
        }
    }
    for j in 0..list.len() {
        if j == i || !crate::physics::overlaps(&list[j].area(list[j].size()), &reach) {
            continue;
        }
        let Some((v, o)) = both(list, i, j) else { continue };
        if if o.is_boat() { o.pos.1 >= v.pos.1 + boat::SIZE.1 } else { o.pos.1 > v.pos.1 } {
            continue;
        }
        if let Some((x, z)) = shove((o.pos.0 - v.pos.0, o.pos.2 - v.pos.2)) {
            if v.riders.is_empty() {
                v.push(-x, -z);
            }
            if o.riders.is_empty() {
                o.push(x, z);
            }
        }
    }
}

/// The same for a cart (`OldMinecartBehavior.pushAndPickupEntities`). With the minecart
/// experiment on (`new`) it is only whoever walks into it that counts here.
fn meet_cart(list: &mut [Vehicle], i: usize, round: &[&Near], let_be: &[i32], after: &mut After, new: bool) {
    let (area, reach) = {
        let a = list[i].area(cart::SIZE);
        (a, Aabb { min: [a.min[0] - 0.2, a.min[1], a.min[2] - 0.2], max: [a.max[0] + 0.2, a.max[1], a.max[2] + 0.2] })
    };
    for n in round {
        let body = Aabb::of(n.pos, n.width, n.height);
        if !crate::physics::overlaps(&body, &reach) {
            continue;
        }
        let v = &mut list[i];
        let takes = !new && v.kind == "minecart" && v.vel.0 * v.vel.0 + v.vel.2 * v.vel.2 >= 0.01;
        if takes && n.carts && v.riders.is_empty() && !n.riding && !let_be.contains(&n.id) && !after.boarded.iter().any(|b| b.0 == n.id) {
            v.riders.push((n.id, None));
            after.boarded.push((n.id, v.id));
            continue;
        }
        let d = (n.pos.0 - v.pos.0, n.pos.2 - v.pos.2);
        let mut thrown = (0.0, 0.0);
        if takes && let Some((x, z)) = shove(d) {
            if v.riders.is_empty() {
                v.push(-x, -z);
            }
            thrown = (x, z);
        }
        // Whoever walks into it sets it off.
        let far = d.0.hypot(d.1);
        if crate::physics::overlaps(&body, &area) && far * far >= 1.0e-4 {
            let k = (1.0 / far).min(1.0) * 0.05 / far;
            v.push(-d.0 * k, -d.1 * k);
            thrown = (thrown.0 + d.0 * k / 4.0, thrown.1 + d.1 * k / 4.0);
        }
        if n.player.is_none() && !n.ridden && !n.riding && thrown != (0.0, 0.0) {
            after.pushed.push((n.id, thrown));
        }
    }
    for j in 0..list.len() {
        if j != i
            && !new
            && !list[j].is_boat()
            && crate::physics::overlaps(&list[j].area(cart::SIZE), &reach)
            && let Some((v, o)) = both(list, i, j)
        {
            cart::bump(o, v, false);
        }
    }
}

/// The item a vehicle breaks into.
fn item_of(kind: &'static str) -> &'static str {
    match kind {
        "spawner_minecart" | "command_block_minecart" => "minecart",
        other => other,
    }
}

/// What the game calls one that holds things.
fn name_of(kind: &str) -> String {
    match kind {
        "chest_minecart" => "Minecart with Chest".to_owned(),
        "hopper_minecart" => "Minecart with Hopper".to_owned(),
        "bamboo_chest_raft" => "Bamboo Raft with Chest".to_owned(),
        k => {
            let wood = k.trim_end_matches("_chest_boat");
            format!("{} Boat with Chest", crate::script::select::title(wood))
        }
    }
}

/// Gives one the name its item had.
fn called(mut v: Vehicle, stack: Option<&[u8]>) -> Vehicle {
    if let Some(name) = stack.and_then(|s| crate::enchant::name(&crate::menu::Stack::from_raw(s))) {
        v.more.push(("CustomName".to_owned(), Tag::String(name)));
    }
    v
}

/// Gives one that holds things a store, if it has none. (Its number is any that is free.)
fn furnish(shared: &Shared, v: &mut Vehicle) {
    let Some(slots) = slots_of(v.kind) else { return };
    let kept = shared.world.entities();
    let n = *v.store.get_or_insert_with(|| {
        std::iter::repeat_with(|| Uuid::new_v4().as_u128() as i32).find(|n| kept.chest(store_pos(*n)).is_none()).unwrap_or(0)
    });
    kept.create_box(store_pos(n), slots);
}

impl Thing for Vehicle {
    fn core(&self) -> &Core {
        &self.core
    }

    fn core_mut(&mut self) -> &mut Core {
        &mut self.core
    }

    fn kind(&self) -> &'static str {
        self.kind
    }

    fn size(&self) -> (f64, f64) {
        if self.is_boat() { boat::SIZE } else { cart::SIZE }
    }

    fn write(&self, shared: &Shared, who: &Names, f: &mut Fields) {
        if self.is_boat() {
            f.extend(self.lead.as_ref().map(|l| ("leash".to_owned(), l.to.to_game())));
        } else {
            self.write_cart(f);
        }
        if let Some(n) = self.store {
            let stacks = shared.world.entities().chest(store_pos(n)).unwrap_or_default();
            let items: Vec<Tag> = stacks.iter().enumerate().filter_map(|(i, s)| crate::playerdata::item_tag(i as i8, s)).collect();
            f.push(("Items".to_owned(), Tag::List(items)));
            f.push(("titan_store".to_owned(), Tag::Int(n)));
        }
        let riders: Vec<Tag> = self.riders.iter().filter(|r| r.1.is_none()).filter_map(|r| who.uuid(r.0)).chain(self.awaited.iter().copied()).map(uuid_tag).collect();
        if !riders.is_empty() {
            f.push(("titan_riders".to_owned(), Tag::List(riders)));
        }
    }

    fn read(&mut self, shared: &Shared, _: &Names, t: &Tag) {
        if self.is_boat() {
            let to = t.get("leash").and_then(End::from_game);
            if self.lead.as_ref().map(|l| l.to) != to {
                (self.lead, self.held_by) = (to.map(Lead::kept), None);
            }
        } else {
            self.read_cart(t);
        }
        if let Some(Tag::List(l)) = t.get("titan_riders") {
            self.awaited = l.iter().filter_map(uuid_of).take(2).collect();
        }
        self.stir();
        let Some(slots) = slots_of(self.kind) else { return };
        let kept = shared.world.entities();
        // When the world is loaded its own store, if that is still there, has the last word.
        if let Some(n) = things::int(t, "titan_store").filter(|n| kept.chest(store_pos(*n)).is_some_and(|s| s.len() == slots)) {
            self.store = Some(n);
            return;
        }
        furnish(shared, self);
        let Some(n) = self.store else { return };
        let mut stacks = vec![crate::blockentity::EMPTY.to_vec(); slots];
        for item in t.get("Items").and_then(Tag::as_list).unwrap_or(&[]) {
            if let (Some(slot), Some(stack)) = (things::int(item, "Slot").and_then(|s| usize::try_from(s).ok()).filter(|s| *s < slots), crate::playerdata::item_from_tag(item)) {
                stacks[slot] = stack;
            }
        }
        if let Some(table) = t.get("LootTable").and_then(Tag::as_str) {
            let seed = t.get("LootTableSeed").and_then(crate::script::snbt::number).filter(|s| *s != 0.0).map_or_else(|| Uuid::new_v4().as_u128() as u64, |s| s as i64 as u64);
            stacks = crate::script::loot::chest(shared, table.trim_start_matches("minecraft:"), seed, self.cell(), slots);
        }
        kept.set_chest(store_pos(n), stacks);
    }

    fn looks(&self, out: &mut Vec<DataEntry>) -> u8 {
        if self.hurt > 0 || self.damage > 0.0 || self.dir != 1 {
            out.extend([DataEntry::Int(HURT, self.hurt), DataEntry::Int(HURT_DIR, self.dir), DataEntry::Float(DAMAGE, self.damage)]);
        }
        if self.is_boat() { self.looks_afloat(out) } else { self.looks_running(out) }
        0
    }

    fn riders(&self) -> Vec<i32> {
        self.aboard()
    }

    fn show_more(&self, out: &mut Vec<u8>) {
        if let Some(holder) = self.held_by {
            let _ = titan_protocol::encode_typed(out, &SetEntityLink { entity: self.id, holder: Some(holder) });
        }
    }
}

impl Keeper for Vehicles {
    fn each(&self, f: &mut dyn FnMut(&mut dyn Thing) -> bool) {
        let _ = self.list().iter_mut().all(|v| f(v));
    }

    fn take(&self, shared: &Shared, id: i32) -> bool {
        // Whoever is in it stands where it was.
        self.eject(shared, id);
        let gone = {
            let mut list = self.list();
            list.iter().position(|v| v.id == id).map(|i| list.remove(i))
        };
        let Some(v) = gone else { return false };
        if v.lead.is_some()
            && shared.rules.on(crate::gamerules::rule::ENTITY_DROPS)
            && let Some(item) = crate::drops::item_named("lead")
        {
            shared.drops.spawn(&shared.players, shared.next_entity_id(), v.pos, crate::drops::stack_of(item, 1));
        }
        // What it carried falls out.
        if let Some(n) = v.store {
            for stack in shared.world.entities().chest(store_pos(n)).into_iter().flatten().filter(|s| crate::container::item_of(s).is_some()) {
                shared.drops.spawn(&shared.players, shared.next_entity_id(), v.pos, stack);
            }
            shared.world.entities().remove(store_pos(n));
        }
        true
    }

    fn make(&self, shared: &Shared, kind: &'static str, core: Core, set: &mut dyn FnMut(&mut dyn Thing) -> bool) -> bool {
        if !is_vehicle(kind) {
            return false;
        }
        let mut v = Vehicle::new(core, kind);
        if set(&mut v) {
            self.list().push(v);
        } else if let Some(n) = v.store {
            shared.world.entities().remove(store_pos(n));
        }
        true
    }
}

/// Two of them at once.
fn both(list: &mut [Vehicle], i: usize, j: usize) -> Option<(&mut Vehicle, &mut Vehicle)> {
    if i == j || i.max(j) >= list.len() {
        return None;
    }
    let (before, after) = list.split_at_mut(i.max(j));
    let (low, high) = (&mut before[i.min(j)], &mut after[0]);
    Some(if i < j { (low, high) } else { (high, low) })
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod parity {
    use super::*;

    #[test]
    fn broken_special_carts_drop_plain_minecart() {
        assert_eq!(item_of("command_block_minecart"), "minecart");
        assert_eq!(item_of("spawner_minecart"), "minecart");
        assert_eq!(item_of("chest_minecart"), "chest_minecart");
    }

    #[test]
    fn rails_and_stores() {
        assert!(is_rail("activator_rail"));
        assert!(!is_rail("powered_rail_block"));
        assert_eq!(slots_of("hopper_minecart"), Some(5));
        assert_eq!(slots_of("bamboo_chest_raft"), Some(27));
        assert_eq!(slots_of("command_block_minecart"), None);
    }
}
