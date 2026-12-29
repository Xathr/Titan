//! Firework rockets: those that pull a gliding player along, and those let off on the ground,
//! by a dispenser or from a crossbow (`FireworkRocketEntity`).
//!
//! A gliding player's own game works out the pull, as the game's does. A rocket with stars
//! hurts whoever is near when it goes off.

use std::sync::Mutex;

use titan_protocol::packets::play::{DataEntry, EntityEvent, RemoveEntities, SetEntityMotion, sound_source};
use uuid::Uuid;

use crate::menu::Stack;
use crate::nbt::Tag;
use crate::players::{Blow, frame};
use crate::state::Shared;
use crate::things::{self, Core, Fields, Keeper, Names, Thing};

type Vec3 = (f64, f64, f64);

struct Rocket {
    core: Core,
    /// How long it has flown, and how long it does.
    life: i32,
    lasts: i32,
    /// Itself, as an item.
    stack: Vec<u8>,
    /// Shot from a crossbow, or by a dispenser: it flies straight.
    straight: bool,
    /// The player it pulls.
    rider: Option<i32>,
    by: Option<(Uuid, i32)>,
    stars: i32,
}

crate::things::has_core!(Rocket);

#[derive(Default)]
pub struct Rockets(Mutex<Vec<Rocket>>);

impl Rockets {
    fn list(&self) -> std::sync::MutexGuard<'_, Vec<Rocket>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn launch(&self, shared: &Shared, mut r: Rocket, stack: &Stack) {
        let (flight, stars) = crate::components::fireworks(stack);
        r.lasts = 10 * (1 + flight.clamp(-1, 127)) + (crate::enchant::chance(6) + crate::enchant::chance(7)) as i32;
        r.stars = stars;
        r.stack = Stack { count: 1, ..stack.clone() }.to_raw();
        things::born(shared, &mut r);
        crate::sounds::play(shared, "entity.firework_rocket.launch", sound_source::AMBIENT, r.pos, 3.0, 1.0);
        self.list().push(r);
    }

    /// A firework rocket fired by a gliding player: it pulls them along for a while.
    pub fn boost(&self, shared: &Shared, rider: i32, at: Vec3, rocket: &[u8]) {
        let by = shared.players.uuid_of_entity(rider).map(|u| (u, rider));
        self.launch(shared, Rocket { rider: Some(rider), by, ..Rocket::at(Core::new(shared, at, (0.0, 0.0, 0.0))) }, &Stack::from_raw(rocket));
    }

    /// One set off on the ground: it climbs.
    pub fn light(&self, shared: &Shared, at: Vec3, by: Option<(Uuid, i32)>, stack: &Stack) {
        let stray = || (shared.drops.roll() - shared.drops.roll()) * 0.002_297;
        self.launch(shared, Rocket { by, ..Rocket::at(Core::new(shared, at, (stray(), 0.05, stray()))) }, stack);
    }

    /// One shot straight ahead.
    pub fn shoot(&self, shared: &Shared, from: Vec3, vel: Vec3, by: Option<(Uuid, i32)>, stack: &Stack) {
        self.launch(shared, Rocket { straight: true, by, ..Rocket::at(Core::new(shared, from, vel)) }, stack);
    }

    pub fn tick(&self, shared: &Shared) {
        let _flying = shared.flight.lock().unwrap_or_else(|e| e.into_inner());
        let mut rockets = std::mem::take(&mut *self.list());
        if rockets.is_empty() {
            return;
        }
        let bodies = if rockets.iter().any(|r| r.rider.is_none()) { shared.mobs.boxes() } else { Vec::new() };
        let players = shared.players.targets();
        let mut gone = Vec::new();
        rockets.retain_mut(|r| {
            if r.rider.is_none() && !r.awake(shared) {
                return true;
            }
            r.life += 1;
            let mut over = r.life > r.lasts;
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
                crate::happen::later(crate::happen::Of::Firework, || about![shared.dim, r.id, r.pos.0, r.pos.1, r.pos.2, crate::java::looks::item(&r.stack)]);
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

impl Thing for Rocket {
    fn core(&self) -> &Core {
        &self.core
    }

    fn core_mut(&mut self) -> &mut Core {
        &mut self.core
    }

    fn kind(&self) -> &'static str {
        "firework_rocket"
    }

    fn size(&self) -> (f64, f64) {
        (0.25, 0.25)
    }

    fn owner(&self) -> (i32, Option<Uuid>) {
        (self.by.map_or(0, |b| b.1), self.by.map(|b| b.0))
    }

    fn detail(&self) -> i32 {
        self.by.map_or(0, |b| b.1)
    }

    fn write(&self, _: &Shared, _: &Names, f: &mut Fields) {
        f.push(("Life".to_owned(), Tag::Int(self.life)));
        f.push(("LifeTime".to_owned(), Tag::Int(self.lasts)));
        things::item_field(f, "FireworksItem", &self.stack);
        f.push(("ShotAtAngle".to_owned(), Tag::Byte(i8::from(self.straight))));
        f.extend(self.by.map(|b| ("Owner".to_owned(), crate::script::uuid_tag(b.0))));
        f.push(("HasBeenShot".to_owned(), Tag::Byte(1)));
    }

    fn read(&mut self, _: &Shared, who: &Names, t: &Tag) {
        (self.life, self.lasts) = (things::int(t, "Life").unwrap_or(0), things::int(t, "LifeTime").unwrap_or(0));
        self.stack = things::item(t, "FireworksItem").unwrap_or_else(|| crate::drops::stack_of(crate::drops::item_named("firework_rocket").unwrap_or(0), 1));
        self.stars = crate::components::fireworks(&Stack::from_raw(&self.stack)).1;
        self.straight = things::yes(t, "ShotAtAngle");
        let (id, uuid) = who.owner(t, "Owner");
        self.by = uuid.map(|u| (u, id));
    }

    fn looks(&self, out: &mut Vec<DataEntry>) -> u8 {
        out.push(DataEntry::Raw(8, things::serial::STACK, self.stack.clone()));
        if self.rider.is_some() {
            out.push(DataEntry::OptionalUnsigned(9, self.rider));
        }
        out.push(DataEntry::Bool(10, self.straight));
        0
    }
}

impl Keeper for Rockets {
    fn each(&self, f: &mut dyn FnMut(&mut dyn Thing) -> bool) {
        let _ = self.list().iter_mut().all(|t| f(t));
    }

    fn take(&self, _: &Shared, id: i32) -> bool {
        let mut list = self.list();
        list.iter().position(|t| t.id == id).map(|i| list.remove(i)).is_some()
    }

    fn make(&self, _: &Shared, kind: &'static str, core: Core, set: &mut dyn FnMut(&mut dyn Thing) -> bool) -> bool {
        if kind != "firework_rocket" {
            return false;
        }
        let mut t = Rocket::at(core);
        if set(&mut t) {
            self.list().push(t);
        }
        true
    }
}

impl Rocket {
    fn at(core: Core) -> Self {
        Self { core, life: 0, lasts: 0, stack: vec![0], straight: false, rider: None, by: None, stars: 0 }
    }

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
        for (id, p, _, height) in shared.fight.boxes() {
            if let Some(amount) = hurts(p, height) {
                shared.fight.shot(shared, id, self.by, amount, false);
            }
        }
    }
}
