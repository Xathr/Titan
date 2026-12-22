//! Firework rockets: those that pull a gliding player along, and those let off on the ground,
//! by a dispenser or from a crossbow (`FireworkRocketEntity`).
//!
//! A gliding player's own game works out the pull, as the game's does. A rocket with stars
//! hurts whoever is near when it goes off.

use std::sync::Mutex;

use titan_protocol::packets::play::{DataEntry, EntityEvent, ItemEntityData, RemoveEntities, SetEntityData, SetEntityMotion, SpawnObject, sound_source};
use uuid::Uuid;

use crate::menu::Stack;
use crate::players::{Blow, frame};
use crate::state::Shared;

type Vec3 = (f64, f64, f64);

const FIREWORK: i32 = 54;

struct Rocket {
    id: i32,
    life: u32,
    pos: Vec3,
    vel: Vec3,
    /// Shot from a crossbow, or by a dispenser: it flies straight.
    straight: bool,
    /// The player it pulls.
    rider: Option<i32>,
    by: Option<(Uuid, i32)>,
    stars: i32,
}

#[derive(Default)]
pub struct Rockets(Mutex<Vec<Rocket>>);

impl Rockets {
    fn list(&self) -> std::sync::MutexGuard<'_, Vec<Rocket>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn launch(&self, shared: &Shared, mut r: Rocket, stack: &Stack) {
        let (flight, stars) = crate::components::fireworks(stack);
        r.life = (10 * (1 + flight.clamp(-1, 127))) as u32 + crate::enchant::chance(6) + crate::enchant::chance(7);
        r.stars = stars;
        let one = Stack { count: 1, ..stack.clone() };
        let mut entries = vec![DataEntry::Bool(10, r.straight)];
        if r.rider.is_some() {
            entries.push(DataEntry::OptionalUnsigned(9, r.rider));
        }
        shared.players.broadcast(frame(&SpawnObject { entity_id: r.id, uuid: Uuid::new_v4(), kind: FIREWORK, x: r.pos.0, y: r.pos.1, z: r.pos.2, data: r.by.map_or(0, |b| b.1), velocity: r.vel, yaw: 0.0, pitch: 0.0 }));
        shared.players.broadcast(frame(&ItemEntityData { entity_id: r.id, stack: one.to_raw() }));
        shared.players.broadcast(frame(&SetEntityData { entity_id: r.id, entries }));
        crate::sounds::play(shared, "entity.firework_rocket.launch", sound_source::AMBIENT, r.pos, 3.0, 1.0);
        self.list().push(r);
    }

    /// A firework rocket fired by a gliding player: it pulls them along for a while.
    pub fn boost(&self, shared: &Shared, rider: i32, at: Vec3, rocket: &[u8]) {
        let by = shared.players.uuid_of_entity(rider).map(|u| (u, rider));
        self.launch(shared, Rocket { id: shared.next_entity_id(), life: 0, pos: at, vel: (0.0, 0.0, 0.0), straight: false, rider: Some(rider), by, stars: 0 }, &Stack::from_raw(rocket));
    }

    /// One set off on the ground: it climbs.
    pub fn light(&self, shared: &Shared, at: Vec3, by: Option<(Uuid, i32)>, stack: &Stack) {
        let stray = || (shared.drops.roll() - shared.drops.roll()) * 0.002_297;
        self.launch(shared, Rocket { id: shared.next_entity_id(), life: 0, pos: at, vel: (stray(), 0.05, stray()), straight: false, rider: None, by, stars: 0 }, stack);
    }

    /// One shot straight ahead.
    pub fn shoot(&self, shared: &Shared, from: Vec3, vel: Vec3, by: Option<(Uuid, i32)>, stack: &Stack) {
        self.launch(shared, Rocket { id: shared.next_entity_id(), life: 0, pos: from, vel, straight: true, rider: None, by, stars: 0 }, stack);
    }

    pub fn tick(&self, shared: &Shared) {
        let mut rockets = std::mem::take(&mut *self.list());
        if rockets.is_empty() {
            return;
        }
        let bodies = if rockets.iter().any(|r| r.rider.is_none()) { shared.mobs.boxes() } else { Vec::new() };
        let players = shared.players.targets();
        let mut gone = Vec::new();
        rockets.retain_mut(|r| {
            r.life = r.life.saturating_sub(1);
            let mut over = r.life == 0;
            match r.rider {
                Some(rider) => {
                    if let Some((_, at)) = shared.players.target_by_entity(rider) {
                        r.pos = at;
                    }
                }
                None => {
                    if !r.straight {
                        r.vel = (r.vel.0 * 1.15, r.vel.1 + 0.04, r.vel.2 * 1.15);
                    }
                    let wall = crate::arrows::blocked(shared, r.pos, r.vel);
                    let part = wall.map_or(1.0, |w| w.0);
                    let way = (r.vel.0 * part, r.vel.1 * part, r.vel.2 * part);
                    let hit = |p: Vec3, half: f64, height: f64| crate::arrows::meets(r.pos, way, (p.0 - half, p.1 - 0.3, p.2 - half), (p.0 + half, p.1 + height + 0.3, p.2 + half)).is_some();
                    let met = bodies.iter().any(|b| hit(b.1, b.2 / 2.0 + 0.3, b.3)) || players.iter().any(|(who, p)| r.by.is_none_or(|b| b.0 != *who) && hit(*p, 0.6, 1.8));
                    r.pos = (r.pos.0 + way.0, r.pos.1 + way.1, r.pos.2 + way.2);
                    // One without stars only stops at a wall; one with them goes off against it.
                    over |= met || wall.is_some() && r.stars > 0;
                    if wall.is_some() && !over {
                        r.vel = (0.0, 0.0, 0.0);
                        shared.players.broadcast_near(frame(&SetEntityMotion { entity_id: r.id, velocity: r.vel }), r.pos.0.floor() as i32, r.pos.2.floor() as i32);
                    }
                }
            }
            if over {
                shared.players.broadcast(frame(&EntityEvent { entity_id: r.id, event: 17 }));
                gone.push(r.id);
                r.bursts(shared);
            }
            !over
        });
        self.list().append(&mut rockets);
        if !gone.is_empty() {
            shared.players.broadcast(frame(&RemoveEntities { entity_ids: gone }));
        }
    }
}

impl Rocket {
    /// Its stars hurt those within five blocks with a clear way to it, less the further off, and
    /// whoever it was pulling.
    fn bursts(&self, shared: &Shared) {
        if self.stars == 0 {
            return;
        }
        let most = 5.0 + self.stars as f32 * 2.0;
        let hurts = |p: Vec3, height: f64| {
            let far = ((p.0 - self.pos.0).powi(2) + (p.1 - self.pos.1).powi(2) + (p.2 - self.pos.2).powi(2)).sqrt();
            let seen = [0.0, 0.5].iter().any(|up| crate::arrows::blocked(shared, self.pos, (p.0 - self.pos.0, p.1 + height * up - self.pos.1, p.2 - self.pos.2)).is_none_or(|b| b.0 > 0.999));
            (far <= 5.0 && seen).then(|| most * ((5.0 - far) / 5.0).sqrt() as f32)
        };
        let by = self.by.map_or(0, |b| b.1);
        for (who, p) in shared.players.targets() {
            let amount = if self.rider.is_some() && shared.players.entity_id_of(who) == self.rider { Some(most) } else { hurts(p, 1.8) };
            if let Some(amount) = amount {
                let push = crate::powers::direction(self.pos, p);
                shared.players.strike(who, Blow { amount, cause: "fireworks", by, direct: Some("firework_rocket"), push: Some(push), ..Blow::default() });
            }
        }
        for (id, p, _, height) in shared.mobs.boxes() {
            if let Some(amount) = hurts(p, height) {
                shared.mobs.harm(shared, id, amount, "fireworks", self.by, Some(self.pos));
            }
        }
    }
}
