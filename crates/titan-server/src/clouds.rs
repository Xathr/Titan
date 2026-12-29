//! Clouds of effects that lie on the ground (`AreaEffectCloud`): what a lingering potion
//! leaves, what a creeper under effects does, and the dragon's breath. Whoever stands in one
//! comes under what it holds every second or so, and most shrink each time and as they lie.

use std::sync::Mutex;

use titan_protocol::WriteExt;
use titan_protocol::packets::play::{DataEntry, RemoveEntities, SetEntityData};
use uuid::Uuid;

use crate::effects::{Effect, Who};
use crate::nbt::Tag;
use crate::players::frame;
use crate::state::Shared;
use crate::things::{self, Core, Fields, Keeper, Names, Thing};

type Vec3 = (f64, f64, f64);

/// Where its radius, whether it still waits, and its particle are in its entity data.
const RADIUS: u8 = 8;
const WAITING: u8 = 9;
const PARTICLE: u8 = 10;

struct Cloud {
    core: Core,
    /// What it holds, as a stack of a potion has it, and what it holds besides.
    potion: Option<u32>,
    more: Vec<Effect>,
    /// How much of their time the effects last.
    scale: f32,
    /// The particle it is drawn with, where that is not its potion's colour.
    particle: Option<String>,
    radius: f32,
    /// What it grows by each tick and each time it touches somebody.
    grows: f32,
    on_use: f32,
    /// How long it lies (-1: for ever), after how long a wait, and what each touch adds.
    lasts: i32,
    waits: i32,
    lasts_on_use: i32,
    /// Ticks until it touches the same one again, and who it does not yet.
    again: i32,
    touched: Vec<(Who, i32)>,
    owner: (i32, Option<Uuid>),
    age: i32,
}

things::has_core!(Cloud);

impl Cloud {
    fn new(core: Core) -> Self {
        Self { core, potion: None, more: Vec::new(), scale: 1.0, particle: None, radius: 3.0, grows: 0.0, on_use: 0.0, lasts: -1, waits: 20, lasts_on_use: 0, again: 20, touched: Vec::new(), owner: (0, None), age: 0 }
    }

    /// What it gives.
    fn effects(&self) -> Vec<Effect> {
        let mut all = self.potion.map(crate::effects::effects_of).unwrap_or_default();
        all.extend(&self.more);
        for e in &mut all {
            if e.ticks > 0 {
                e.ticks = ((e.ticks as f32 * self.scale) as i32).max(1);
            }
        }
        all
    }

    fn radius_entry(&self) -> DataEntry {
        DataEntry::Float(RADIUS, self.radius)
    }

    fn drawn(&self) -> DataEntry {
        let mut out = Vec::new();
        match self.particle.as_deref().and_then(crate::particles::id) {
            Some(id) => {
                out.write_varint(id);
                // (Only the dragon's breath has anything to say, which is how strong it is.)
                if self.particle.as_deref() == Some("dragon_breath") {
                    out.write_f32(1.0);
                }
            }
            None => {
                out.write_varint(crate::particles::id("entity_effect").unwrap_or(0));
                let colour = if self.more.is_empty() { crate::effects::potion_colour(self.potion.unwrap_or(0)) } else { crate::effects::colour_of(&self.effects()) };
                out.write_i32(colour | 0xFF00_0000_u32 as i32);
            }
        }
        DataEntry::Raw(PARTICLE, things::serial::PARTICLE, out)
    }

    /// One tick. Whether it still lies there; whoever it touches goes in `out`.
    fn tick(&mut self, bodies: &[(Who, Vec3, f64, f64)], shared: &Shared, out: &mut Vec<Touch>) -> bool {
        self.age += 1;
        if self.lasts != -1 && self.age - self.waits >= self.lasts {
            return false;
        }
        if self.age <= self.waits {
            if self.age == self.waits {
                self.tell_of(shared, vec![DataEntry::Bool(WAITING, false)]);
            } else {
                return true;
            }
        }
        let before = self.radius;
        if self.grows != 0.0 {
            self.radius = (self.radius + self.grows).min(32.0);
            if self.radius < 0.5 {
                return false;
            }
        }
        if self.age % 5 == 0 {
            let age = self.age;
            self.touched.retain(|t| t.1 > age);
            let effects = self.effects();
            let near = |p: &Vec3, h: f64, w: f64, r: f64| p.1 < self.core.pos.1 + 0.5 && p.1 + h > self.core.pos.1 && (p.0 - self.core.pos.0).abs() < r + w / 2.0 && (p.2 - self.core.pos.2).abs() < r + w / 2.0;
            let mut touched = Vec::new();
            for (who, at, width, height) in bodies.iter().filter(|b| !effects.is_empty() && near(&b.1, b.3, b.2, f64::from(before))) {
                let far = (at.0 - self.core.pos.0).powi(2) + (at.2 - self.core.pos.2).powi(2);
                if self.touched.iter().any(|t| t.0 == *who) || far > f64::from(self.radius).powi(2) || !crate::effects::any_for(shared, *who, &effects) {
                    continue;
                }
                let _ = (width, height);
                touched.push((*who, age + self.again));
                out.push(Touch { id: self.id, who: *who, effects: effects.clone(), by: self.owner, at: self.core.pos });
                self.radius += self.on_use;
                if self.radius < 0.5 {
                    return false;
                }
                if self.lasts_on_use != 0 && self.lasts != -1 {
                    self.lasts += self.lasts_on_use;
                    if self.lasts <= 0 {
                        return false;
                    }
                }
            }
            self.touched.append(&mut touched);
            if self.grows != 0.0 || before != self.radius {
                self.tell_of(shared, vec![self.radius_entry()]);
            }
        }
        true
    }

    fn tell_of(&self, shared: &Shared, entries: Vec<DataEntry>) {
        let c = self.cell();
        shared.players.broadcast_near(frame(&SetEntityData { entity_id: self.id, entries }), c.0, c.2);
    }
}

/// Somebody a cloud touched.
struct Touch {
    /// The cloud's.
    id: i32,
    who: Who,
    effects: Vec<Effect>,
    by: (i32, Option<Uuid>),
    at: Vec3,
}

impl Thing for Cloud {
    fn core(&self) -> &Core {
        &self.core
    }

    fn core_mut(&mut self) -> &mut Core {
        &mut self.core
    }

    fn kind(&self) -> &'static str {
        "area_effect_cloud"
    }

    fn size(&self) -> (f64, f64) {
        (f64::from(self.radius) * 2.0, 0.5)
    }

    fn owner(&self) -> (i32, Option<Uuid>) {
        self.owner
    }

    fn write(&self, _: &Shared, who: &Names, f: &mut Fields) {
        for (k, v) in [("Age", self.age), ("Duration", self.lasts), ("WaitTime", self.waits), ("ReapplicationDelay", self.again), ("DurationOnUse", self.lasts_on_use)] {
            f.push((k.to_owned(), Tag::Int(v)));
        }
        for (k, v) in [("RadiusOnUse", self.on_use), ("RadiusPerTick", self.grows), ("Radius", self.radius)] {
            f.push((k.to_owned(), Tag::Float(v)));
        }
        if let Some(p) = &self.particle {
            f.push(("custom_particle".to_owned(), crate::nbt::compound([("type", Tag::String(format!("minecraft:{p}")))])));
        }
        f.extend(self.owner.1.or_else(|| who.uuid(self.owner.0)).map(|u| ("Owner".to_owned(), crate::script::uuid_tag(u))));
        let mut contents = Vec::new();
        if let Some(name) = self.potion.and_then(crate::effects::potion_name) {
            contents.push(("potion".to_owned(), Tag::String(format!("minecraft:{name}"))));
        }
        if !self.more.is_empty() {
            contents.push(("custom_effects".to_owned(), Tag::List(self.more.iter().copied().filter_map(Effect::to_nbt).collect())));
        }
        if !contents.is_empty() {
            f.push(("potion_contents".to_owned(), Tag::Compound(contents)));
        }
        if self.scale != 1.0 {
            f.push(("potion_duration_scale".to_owned(), Tag::Float(self.scale)));
        }
    }

    fn read(&mut self, _: &Shared, who: &Names, t: &Tag) {
        let whole = |k: &str, or: i32| things::int(t, k).unwrap_or(or);
        let part = |k: &str, or: f32| things::double(t, k).map_or(or, |n| n as f32);
        (self.age, self.lasts, self.waits) = (whole("Age", 0).clamp(0, i32::MAX / 2), whole("Duration", -1).max(-1), whole("WaitTime", 20).clamp(0, i32::MAX / 4));
        (self.again, self.lasts_on_use) = (whole("ReapplicationDelay", 20).clamp(0, i32::MAX / 4), whole("DurationOnUse", 0).clamp(-1_000_000, 1_000_000));
        (self.on_use, self.grows, self.radius) = (part("RadiusOnUse", 0.0), part("RadiusPerTick", 0.0), part("Radius", 3.0).clamp(0.0, 32.0));
        self.scale = part("potion_duration_scale", 1.0).max(0.0);
        self.particle = t.get("custom_particle").and_then(|p| p.get("type")).and_then(Tag::as_str).map(|n| n.trim_start_matches("minecraft:").to_owned()).filter(|n| n == "dragon_breath" || crate::particles::plain(n));
        self.owner = who.owner(t, "Owner");
        let contents = t.get("potion_contents");
        // (A potion by itself may be given by its name alone.)
        self.potion = contents.and_then(|c| c.get("potion").unwrap_or(c).as_str()).and_then(|n| crate::effects::potion_id(n.trim_start_matches("minecraft:")));
        self.more = contents.and_then(|c| c.get("custom_effects")).and_then(Tag::as_list).unwrap_or(&[]).iter().take(64).filter_map(Effect::from_nbt).collect();
        self.touched.clear();
    }

    fn looks(&self, out: &mut Vec<DataEntry>) -> u8 {
        out.extend([self.radius_entry(), DataEntry::Bool(WAITING, self.age < self.waits), self.drawn()]);
        0
    }
}

/// The clouds of a dimension.
#[derive(Default)]
pub struct Clouds(Mutex<Vec<Cloud>>);

impl Keeper for Clouds {
    fn each(&self, f: &mut dyn FnMut(&mut dyn Thing) -> bool) {
        let _ = self.list().iter_mut().all(|t| f(t));
    }

    fn take(&self, _: &Shared, id: i32) -> bool {
        let mut list = self.list();
        list.iter().position(|t| t.id == id).map(|i| list.remove(i)).is_some()
    }

    fn make(&self, _: &Shared, kind: &'static str, core: Core, set: &mut dyn FnMut(&mut dyn Thing) -> bool) -> bool {
        if kind != "area_effect_cloud" {
            return false;
        }
        let mut t = Cloud::new(core);
        if set(&mut t) {
            self.list().push(t);
        }
        true
    }
}

impl Clouds {
    fn list(&self) -> std::sync::MutexGuard<'_, Vec<Cloud>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn add(&self, shared: &Shared, mut cloud: Cloud) -> i32 {
        things::born(shared, &mut cloud);
        let id = cloud.id;
        self.list().push(cloud);
        id
    }

    fn at(shared: &Shared, at: Vec3) -> Cloud {
        Cloud::new(Core::new(shared, at, (0.0, 0.0, 0.0)))
    }

    /// What a lingering potion leaves (`ThrownLingeringPotion`).
    pub fn linger(&self, shared: &Shared, at: Vec3, potion: u32, owner: (i32, Option<Uuid>)) {
        self.add(shared, Cloud { potion: Some(potion), scale: 0.25, on_use: -0.5, lasts: 600, waits: 10, grows: -3.0 / 600.0, owner, ..Self::at(shared, at) });
    }

    /// What a creeper that went off leaves of the effects it was under.
    pub fn leave(&self, shared: &Shared, at: Vec3, effects: Vec<Effect>) {
        self.add(shared, Cloud { more: effects, scale: 0.25, radius: 2.5, on_use: -0.5, lasts: 300, waits: 10, grows: -2.5 / 300.0, ..Self::at(shared, at) });
    }

    /// The dragon breathes on the ground (`DragonSittingFlamingPhase`). The cloud's entity id.
    pub fn breathe(&self, shared: &Shared, at: Vec3, dragon: i32) -> i32 {
        self.add(shared, Cloud { radius: 5.0, lasts: 200, ..Self::breath(shared, at, dragon, 0) })
    }

    /// A ball of its breath landed (`DragonFireball`): the cloud goes to whoever is near, and grows.
    pub fn burst(&self, shared: &Shared, at: Vec3, dragon: i32) {
        let near = crate::effects::everybody(shared).into_iter().map(|b| b.1).find(|p| (p.0 - at.0).powi(2) + (p.1 - at.1).powi(2) + (p.2 - at.2).powi(2) < 16.0);
        let c = (at.0.floor() as i32, at.1.floor() as i32, at.2.floor() as i32);
        shared.players.broadcast_near(frame(&titan_protocol::packets::play::LevelEvent { event: 2006, pos: c, data: 1 }), c.0, c.2);
        self.add(shared, Cloud { lasts: 600, grows: 4.0 / 600.0, ..Self::breath(shared, near.unwrap_or(at), dragon, 1) });
    }

    fn breath(shared: &Shared, at: Vec3, dragon: i32, amplifier: u8) -> Cloud {
        Cloud { more: vec![Effect { id: crate::effects::id::INSTANT_DAMAGE, amplifier, ticks: 1, how: 0 }], scale: 0.25, particle: Some("dragon_breath".to_owned()), owner: (dragon, None), ..Self::at(shared, at) }
    }

    /// Takes one away for all to see.
    pub fn remove(&self, shared: &Shared, id: i32) {
        if self.take(shared, id) {
            shared.players.broadcast(frame(&RemoveEntities { entity_ids: vec![id] }));
        }
    }

    /// A glass bottle held out by a player at `at` fills with the dragon's breath, if they are in it or near.
    pub fn bottle(&self, shared: &Shared, at: Vec3) -> bool {
        let mut list = self.list();
        let near = |c: &Cloud| {
            let r = f64::from(c.radius) + 2.3;
            (c.pos.0 - at.0).abs() < r && (c.pos.2 - at.2).abs() < r && c.pos.1 < at.1 + 3.8 && c.pos.1 + 0.5 > at.1 - 2.0
        };
        let Some(c) = list.iter_mut().find(|c| near(c) && shared.fight.is(c.owner.0)) else { return false };
        c.radius = (c.radius - 0.5).max(0.0);
        c.tell_of(shared, vec![c.radius_entry()]);
        true
    }

    pub fn tick(&self, shared: &Shared) {
        if self.list().is_empty() {
            return;
        }
        let bodies = crate::effects::everybody(shared);
        let (mut touches, mut gone) = (Vec::new(), Vec::new());
        self.list().retain_mut(|c| {
            let stays = !c.awake(shared) || c.tick(&bodies, shared, &mut touches);
            if !stays {
                gone.push(c.id);
            }
            stays
        });
        if !gone.is_empty() {
            shared.players.broadcast(frame(&RemoveEntities { entity_ids: gone }));
        }
        if crate::happen::wanted(crate::happen::Of::Cloud) {
            let mut clouds: Vec<i32> = touches.iter().map(|t| t.id).collect();
            clouds.dedup();
            for cloud in clouds {
                let id = |who: Who| match who {
                    Who::Player(uuid) => shared.players.entity_id_of(uuid).unwrap_or(-1),
                    Who::Creature(id) => id,
                };
                let within: Vec<String> = touches.iter().filter(|t| t.id == cloud).map(|t| id(t.who).to_string()).collect();
                match crate::happen::tell(crate::happen::Of::Cloud, || about![shared.dim, cloud, within.join(" ")]) {
                    crate::happen::Answer::Yes => {}
                    crate::happen::Answer::No => touches.retain(|t| t.id != cloud),
                    // (Only these, by their numbers.)
                    crate::happen::Answer::Instead(to) => touches.retain(|t| t.id != cloud || to.split(' ').any(|k| k == id(t.who).to_string())),
                }
            }
        }
        for t in touches {
            for e in t.effects {
                crate::effects::lay(shared, t.who, e, 0.5, &crate::effects::Source { by: t.by, what: "area_effect_cloud", at: t.at });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lingering_cloud_touches_shrinks_and_ends() {
        let shared = crate::script::tests::flat(None);
        shared.mobs.summon(&shared, "cow", (0.5, -60.0, 0.5));
        let cow = shared.mobs.bodies()[0].0;
        let poison = crate::effects::potion_id("poison").unwrap();
        shared.clouds.linger(&shared, (0.5, -60.0, 1.5), poison, (0, None));
        for _ in 0..9 {
            shared.clouds.tick(&shared);
        }
        assert_eq!(shared.clouds.list()[0].radius, 3.0, "it waits first");
        for _ in 0..2 {
            shared.clouds.tick(&shared);
        }
        let radius = shared.clouds.list()[0].radius;
        assert!((2.48..2.5).contains(&radius), "{radius}");
        let under = shared.mobs.effects_on(cow);
        assert_eq!(under, vec![Effect { id: crate::effects::id::POISON, amplifier: 0, ticks: 225, how: 0 }]);
        // Once a second: four more touches and it is too small.
        for _ in 0..100 {
            shared.clouds.tick(&shared);
        }
        assert!(shared.clouds.list().is_empty());
    }

    #[test]
    fn it_is_saved_and_read_back() {
        let shared = crate::script::tests::flat(None);
        shared.clouds.leave(&shared, (0.5, -60.0, 1.5), vec![Effect { id: 1, amplifier: 2, ticks: 400, how: 0 }]);
        let id = shared.clouds.list()[0].id;
        let tag = things::nbt_of(&shared, id).unwrap();
        let again = things::summon(&shared, "area_effect_cloud", (4.5, -60.0, 1.5), &tag).unwrap();
        let list = shared.clouds.list();
        let (a, b) = (&list[0], list.iter().find(|c| c.id == again).unwrap());
        assert_eq!((a.effects(), a.radius, a.lasts, a.waits, a.on_use), (b.effects(), b.radius, b.lasts, b.waits, b.on_use));
    }
}
