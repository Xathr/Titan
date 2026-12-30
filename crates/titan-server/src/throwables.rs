//! Things players throw by hand (`ThrowableItemProjectile`): snowballs, ice balls, eggs,
//! ender pearls and bottles o' enchanting. Each flies from the thrower's eyes
//! the way they look, falls a little each tick, and does its work where it
//! lands: a snowball knocks back (and stings a blaze), an egg may hatch a
//! chick, a pearl carries its thrower there, a bottle gives experience.

use std::sync::Mutex;

use titan_protocol::packets::play::DataEntry;
use uuid::Uuid;

use crate::nbt::Tag;
use crate::players::frame;
use crate::state::Shared;
use crate::things::{self, Core, Fields, Keeper, Names, Thing};

/// What was thrown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Snowball,
    Ice,
    Egg,
    Pearl,
    Bottle,
}

impl Kind {
    /// The thrown kind for an item's name.
    pub fn of_item(name: &str) -> Option<Self> {
        Some(match name {
            "snowball" => Kind::Snowball,
            "ice_ball" => Kind::Ice,
            "egg" | "blue_egg" | "brown_egg" => Kind::Egg,
            "ender_pearl" => Kind::Pearl,
            "experience_bottle" => Kind::Bottle,
            _ => return None,
        })
    }

    /// The entity it is.
    fn name(self) -> &'static str {
        match self {
            Kind::Snowball => "snowball",
            Kind::Ice => "ice_ball",
            Kind::Egg => "egg",
            Kind::Pearl => "ender_pearl",
            Kind::Bottle => "experience_bottle",
        }
    }

    /// How far off the way its thrower looks it leaves them, and how fast: most at 1.5 blocks a
    /// tick, a bottle at 0.7 and a little upward.
    pub fn launch(self) -> (f32, f64) {
        if self == Kind::Bottle { (-20.0, 0.7) } else { (0.0, 1.5) }
    }

    fn sound(self) -> &'static str {
        match self {
            Kind::Snowball => "entity.snowball.throw",
            Kind::Ice => "entity.ice_ball.throw",
            Kind::Egg => "entity.egg.throw",
            Kind::Pearl => "entity.ender_pearl.throw",
            Kind::Bottle => "entity.experience_bottle.throw",
        }
    }
}


struct Thrown {
    core: Core,
    kind: Kind,
    /// (Nobody's, for one a command made.)
    thrower: (Uuid, i32),
    stack: Vec<u8>,
    age: u32,
    /// Where it was a tick ago.
    was: (f64, f64, f64),
    /// The creature it flew back off, which it does not hit again.
    turned: Option<i32>,
}

crate::things::has_core!(Thrown);

impl Thing for Thrown {
    fn core(&self) -> &Core {
        &self.core
    }

    fn core_mut(&mut self) -> &mut Core {
        &mut self.core
    }

    fn kind(&self) -> &'static str {
        self.kind.name()
    }

    fn size(&self) -> (f64, f64) {
        (0.25, 0.25)
    }

    fn owner(&self) -> (i32, Option<Uuid>) {
        (self.thrower.1, (!self.thrower.0.is_nil()).then_some(self.thrower.0))
    }

    fn detail(&self) -> i32 {
        self.thrower.1
    }

    fn write(&self, _: &Shared, _: &Names, f: &mut Fields) {
        things::item_field(f, "Item", &self.stack);
        f.extend(self.owner().1.map(|u| ("Owner".to_owned(), crate::script::uuid_tag(u))));
        f.push(("LeftOwner".to_owned(), Tag::Byte(i8::from(self.age > 4))));
        f.push(("HasBeenShot".to_owned(), Tag::Byte(1)));
    }

    fn read(&mut self, _: &Shared, who: &Names, t: &Tag) {
        self.stack = things::item(t, "Item").unwrap_or_else(|| crate::drops::stack_of(crate::drops::item_named(self.kind.name()).unwrap_or(0), 1));
        let (id, uuid) = who.owner(t, "Owner");
        self.thrower = (uuid.unwrap_or_default(), id);
        self.age = if things::yes(t, "LeftOwner") { 5 } else { 0 };
    }

    fn looks(&self, out: &mut Vec<DataEntry>) -> u8 {
        out.push(DataEntry::Raw(8, things::serial::STACK, self.stack.clone()));
        0
    }
}

/// What a throw came down on.
enum Landed {
    Block((i32, i32, i32)),
    Player(Uuid),
    Creature(i32),
}

#[derive(Default)]
pub struct Throwables {
    list: Mutex<Vec<Thrown>>,
}

impl Throwables {
    /// A player throws one of `stack` from `eyes` at that speed (see [`crate::weapons::thrown_from`]).
    pub fn throw(&self, shared: &Shared, kind: Kind, thrower: (Uuid, i32), (eyes, vel): ((f64, f64, f64), (f64, f64, f64)), stack: Vec<u8>) {
        let core = Core::new(shared, (eyes.0, eyes.1 - 0.1, eyes.2), vel);
        self.send(shared, core, kind, thrower, stack);
        crate::sounds::play(shared, kind.sound(), titan_protocol::packets::play::sound_source::NEUTRAL, eyes, 0.5, 0.4 / (shared.drops.roll() as f32 * 0.4 + 0.8));
    }

    /// A creature (by its entity id, 0 for a dispenser) lets one fly.
    pub fn hurl(&self, shared: &Shared, kind: Kind, by: i32, from: (f64, f64, f64), vel: (f64, f64, f64), stack: Vec<u8>) {
        self.send(shared, Core::new(shared, from, vel), kind, (Uuid::nil(), by), stack);
    }

    fn send(&self, shared: &Shared, core: Core, kind: Kind, thrower: (Uuid, i32), stack: Vec<u8>) {
        let mut thrown = Thrown { was: core.pos, core, kind, thrower, stack, age: 0, turned: None };
        things::born(shared, &mut thrown);
        self.list.lock().unwrap_or_else(|e| e.into_inner()).push(thrown);
    }

    /// One tick: throws fly and fall, and land on what is in their way.
    pub fn tick(&self, shared: &Shared) {
        if self.list.lock().unwrap_or_else(|e| e.into_inner()).is_empty() {
            return;
        }
        // (Asked before the throws are held: the dragon looks at them while it is held itself.)
        let bodies = crate::arrows::everything(shared);
        let mut list = self.list.lock().unwrap_or_else(|e| e.into_inner());
        let blocks = shared.world.blocks();
        let mut landed = Vec::new();
        // Pearls go with whoever threw them.
        if shared.rules.on(crate::gamerules::rule::PEARLS_VANISH) {
            let mut gone = Vec::new();
            list.retain(|t| {
                let stays = t.kind != Kind::Pearl || t.lost(shared) || shared.players.entity_id_of(t.thrower.0).is_none() || shared.players.is_alive(t.thrower.0);
                if !stays {
                    gone.push(t.id);
                }
                stays
            });
            if !gone.is_empty() {
                shared.players.broadcast(frame(&titan_protocol::packets::play::RemoveEntities { entity_ids: gone }));
            }
        }
        list.retain(|t| !t.lost(shared));
        for (i, t) in list.iter_mut().enumerate() {
            if !t.awake(shared) {
                continue;
            }
            t.age += 1;
            let cell = t.cell();
            let wet = shared.world.block_at_resident(cell.0, cell.1, cell.2).and_then(|st| blocks.fluid_of(st)).is_some_and(|f| f.0 == crate::fluid::Fluid::Water);
            let drag = if wet { 0.8 } else { 0.99 };
            // A bottle falls faster than the rest.
            let gravity = if t.floats() { 0.0 } else if t.kind == Kind::Bottle { 0.07 } else { 0.03 };
            t.vel = (t.vel.0 * drag, (t.vel.1 - gravity) * drag, t.vel.2 * drag);
            t.was = t.pos;
            // (Its thrower, and what they ride, are missed for the first ticks.)
            let ridden = if t.age > 4 { None } else { shared.mount_of(t.thrower.0).map(|m| m.0) };
            let spared = [t.thrower.1, ridden.unwrap_or(t.thrower.1)];
            let spared = if t.age > 4 || t.thrower.1 == 0 { &[][..] } else { &spared[..] };
            let turned = t.turned.map(|id| [id]);
            let spared = turned.as_ref().map_or(spared, |id| &id[..]);
            match crate::arrows::first_met(shared, t.pos, t.vel, t.age, &bodies, spared) {
                Some((what, at)) => {
                    t.pos = at;
                    landed.push((i, match what {
                        crate::arrows::Met::Block(cell) => Landed::Block(cell),
                        crate::arrows::Met::Body(_, Some(uuid)) => Landed::Player(uuid),
                        crate::arrows::Met::Body(id, None) => Landed::Creature(id),
                    }));
                }
                None => t.pos = (t.pos.0 + t.vel.0, t.pos.1 + t.vel.1, t.pos.2 + t.vel.2),
            }
        }
        let mut done: Vec<(Thrown, Landed)> = Vec::new();
        for (i, what) in landed.into_iter().rev() {
            done.push((list.swap_remove(i), what));
        }
        drop(list);
        for (mut t, what) in done {
            // A breeze turns it back, at half its speed.
            if let Landed::Creature(id) = what && shared.mobs.turns_back(shared, id) {
                (t.vel, t.turned) = ((-t.vel.0 * 0.5, -t.vel.1 * 0.5, -t.vel.2 * 0.5), Some(id));
                shared.players.broadcast_near(frame(&titan_protocol::packets::play::SetEntityMotion { entity_id: t.id, velocity: t.vel }), t.pos.0.floor() as i32, t.pos.2.floor() as i32);
                self.list.lock().unwrap_or_else(|e| e.into_inner()).push(t);
                continue;
            }
            let (victim, block) = match what {
                Landed::Block(cell) => (None, Some(cell)),
                Landed::Player(uuid) => (shared.players.entity_id_of(uuid), None),
                Landed::Creature(id) => (Some(id), None),
            };
            if crate::java::heard::landed(shared, (t.id, t.kind.name(), t.pos), t.thrower.1, victim, block) {
                shared.players.broadcast(frame(&titan_protocol::packets::play::RemoveEntities { entity_ids: vec![t.id] }));
                continue;
            }
            land(shared, &t, &what);
        }
    }
}

impl Keeper for Throwables {
    fn each(&self, f: &mut dyn FnMut(&mut dyn Thing) -> bool) {
        let _ = self.list.lock().unwrap_or_else(|e| e.into_inner()).iter_mut().all(|t| f(t));
    }

    fn take(&self, _: &Shared, id: i32) -> bool {
        let mut list = self.list.lock().unwrap_or_else(|e| e.into_inner());
        list.iter().position(|t| t.id == id).map(|i| list.remove(i)).is_some()
    }

    fn make(&self, _: &Shared, kind: &'static str, core: Core, set: &mut dyn FnMut(&mut dyn Thing) -> bool) -> bool {
        let Some(kind) = [Kind::Snowball, Kind::Ice, Kind::Egg, Kind::Pearl, Kind::Bottle].into_iter().find(|k| k.name() == kind) else { return false };
        let mut t = Thrown { was: core.pos, core, kind, thrower: (Uuid::nil(), 0), stack: vec![0], age: 0, turned: None };
        if set(&mut t) {
            self.list.lock().unwrap_or_else(|e| e.into_inner()).push(t);
        }
        true
    }
}

/// A throw lands: what it does there, then it is gone.
fn land(shared: &Shared, t: &Thrown, what: &Landed) {
    use titan_protocol::packets::play::{EntityEvent, RemoveEntities};
    let (x, z) = (t.pos.0.floor() as i32, t.pos.2.floor() as i32);
    // The bits it breaks into (the client knows them by kind).
    if matches!(t.kind, Kind::Snowball | Kind::Ice | Kind::Egg) {
        shared.players.broadcast_near(frame(&EntityEvent { entity_id: t.id, event: 3 }), x, z);
    }
    shared.players.broadcast(frame(&RemoveEntities { entity_ids: vec![t.id] }));
    let push = (t.vel.0, t.vel.2);
    let far = push.0.hypot(push.1).max(0.01);
    let push = (push.0 / far, push.1 / far);
    match t.kind {
        Kind::Snowball | Kind::Ice | Kind::Egg => {
            // A snowball or egg does no harm (but to a blaze, which a snowball stings for 3); it knocks
            // back. An ice ball hurts the more the faster it goes.
            let ice = if t.kind == Kind::Ice { ((t.vel.0.powi(2) + t.vel.1.powi(2) + t.vel.2.powi(2)).sqrt() * 1.3).ceil() as f32 } else { 0.0 };
            match what {
                Landed::Player(uuid) => shared.players.strike(*uuid, crate::players::Blow { amount: ice, cause: "thrown", by: t.thrower.1, direct: Some(t.kind.name()), push: Some(push), ..Default::default() }),
                Landed::Creature(id) if shared.fight.shot(shared, *id, Some(t.thrower).filter(|b| !b.0.is_nil()), ice, false).is_some() => {}
                Landed::Creature(id) => {
                    let damage = if t.kind == Kind::Snowball && shared.mobs.type_of(*id) == Some(14) { 3.0 } else { ice };
                    let what = ("thrown", t.kind.name());
                    if t.thrower.0.is_nil() {
                        shared.mobs.shot_by(shared, *id, t.pos, (t.thrower.1 != 0).then_some(t.thrower.1), damage, what);
                    } else {
                        shared.mobs.shot(shared, *id, t.pos, (Some(t.thrower), 0), damage, what);
                    }
                }
                Landed::Block(_) => {}
            }
        }
        _ => {}
    }
    if let Landed::Block(cell) = what {
        crate::building::hit_by_projectile(shared, *cell, t.pos, t.owner().1);
    }
    match t.kind {
        // One egg in eight hatches a chick, and one of those in thirty-two four of them.
        Kind::Egg => {
            let roll = rand_u32(t.id);
            let chicks = if roll % 8 != 0 { 0 } else if (roll / 8) % 32 == 0 { 4 } else { 1 };
            let chicks = crate::happen::tell(crate::happen::Of::Egg, || about![if t.thrower.0.is_nil() { String::new() } else { t.thrower.0.to_string() }, t.id, t.pos.0, t.pos.1, t.pos.2, chicks]).number(chicks).unwrap_or(0);
            if chicks > 0 {
                // (Blue eggs come from the cold's hens, brown ones from the warm's.)
                let item = crate::menu::Stack::from_raw(&t.stack);
                let own = crate::components::own(&item.data, "chicken/variant").flatten().and_then(|v| v.as_str().map(|s| s.trim_start_matches("minecraft:").to_owned()));
                let variant = own.unwrap_or_else(|| match crate::drops::item_name(item.item) { Some("blue_egg") => "cold", Some("brown_egg") => "warm", _ => "temperate" }.to_owned());
                let look = crate::config_data::registry_entry_id("chicken_variant", &variant);
                for _ in 0..chicks.min(127) {
                    shared.mobs.summon_baby(shared, "chicken", t.pos, look);
                }
            }
        }
        Kind::Pearl => pearl_lands(shared, t),
        Kind::Bottle => {
            // It breaks with a sparkle, and gives 3 to 11 experience to the nearest player within eight blocks.
            shared.players.broadcast_near(frame(&titan_protocol::packets::play::LevelEvent { event: 2002, pos: (x, t.pos.1.floor() as i32, z), data: 0x38_5D_C6 }), x, z);
            shared.players.broadcast_near(frame(&titan_protocol::packets::play::LevelEvent { event: 1053, pos: (x, t.pos.1.floor() as i32, z), data: 0 }), x, z);
            let roll = rand_u32(t.id);
            let xp = 3 + roll % 5 + (roll / 5) % 5;
            let xp = crate::happen::tell(crate::happen::Of::Bottle, || about![shared.dim, t.id, t.pos.0, t.pos.1, t.pos.2, xp]).number(xp).unwrap_or(0);
            if xp > 0 {
                shared.orbs.drop_xp(shared, t.pos, xp);
            }
        }
        Kind::Ice => {
            if let Some(sound) = crate::sounds::id("entity.ice_ball.break") {
                shared.players.broadcast_near(frame(&titan_protocol::packets::play::Sound { sound, source: titan_protocol::packets::play::sound_source::NEUTRAL, pos: t.pos, volume: 0.5, pitch: 0.4 }), x, z);
            }
        }
        Kind::Snowball => {}
    }
}

/// A pearl lands: its thrower, if still about, is there (looking the way they
/// looked), and takes five points of harm; one time in twenty an endermite
/// comes out where they were.
fn pearl_lands(shared: &Shared, t: &Thrown) {
    let Some((name, was)) = shared.players.name_of(t.thrower.1).and_then(|n| shared.players.position_of(&n)) else { return };
    // (Where it was before it hit, so as not to be in a wall.)
    let to = t.was;
    for at in [was, to] {
        crate::particles::show(shared, "portal", (at.0, at.1 + 0.5, at.2), (0.5, 1.0, 0.5), 0.3, 32);
    }
    shared.players.teleport(&name, to);
    crate::vibrations::emit(shared, "teleport", was, crate::vibrations::Who::Player(t.thrower.0));
    if let Some(sound) = crate::sounds::id("entity.player.teleport") {
        shared.players.broadcast_near(frame(&titan_protocol::packets::play::Sound { sound, source: titan_protocol::packets::play::sound_source::PLAYERS, pos: to, volume: 1.0, pitch: 1.0 }), to.0.floor() as i32, to.2.floor() as i32);
    }
    shared.players.harm_player(t.thrower.0, 5.0, "ender_pearl");
    if rand_u32(t.id ^ 0x5bd1) % 20 == 0 && shared.rules.difficulty() > 0 && shared.rules.on(crate::gamerules::rule::SPAWN_MOBS) {
        shared.mobs.summon(shared, "endermite", was);
    }
}

/// A number that looks random, from a seed (good enough for an egg's luck).
fn rand_u32(seed: i32) -> u32 {
    let mut x = (seed as u32).wrapping_mul(0x9E37_79B9) ^ std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.subsec_nanos());
    x ^= x >> 16;
    x = x.wrapping_mul(0x7feb_352d);
    x ^= x >> 15;
    x
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pearl_carries_its_thrower_and_a_snowball_falls_as_in_the_game() {
        let config = crate::config::Config { world_dir: std::path::PathBuf::new(), world_type: "flat".to_owned(), online_mode: false, spawn_monsters: false, spawn_animals: false, ..Default::default() };
        let shared = Shared::new(config, Default::default()).unwrap();
        let slot = shared.players.reserve(Uuid::from_u128(1), "Thrower", 99).unwrap();
        let _ = slot.announce();
        slot.apply_move(&titan_protocol::packets::play::PlayerMove { position: Some((0.5, -60.0, 0.5)), rotation: None, on_ground: true });
        let pearl = crate::drops::stack_of(crate::drops::item_named("ender_pearl").unwrap(), 1);
        // Thrown level, due south (+z): it comes down after fifteen blocks or so, and its thrower where it was just before.
        let level = ((0.5, -58.38, 0.5), (0.0, 0.0, 1.5));
        shared.throws.throw(&shared, Kind::Pearl, (slot.uuid(), slot.entity_id()), level, pearl);
        for _ in 0..200 {
            shared.throws.tick(&shared);
        }
        let (x, y, z) = slot.position();
        assert!(x.abs() < 1.0 && (12.0..16.0).contains(&z) && (-61.0..-59.0).contains(&y), "landed at {x} {y} {z}");
        assert_eq!(slot.take_harm(), Some((5.0, "ender_pearl")));
        // A bottle goes up a little, as fast altogether as ever; running adds to a throw.
        let mut me = crate::script::select::player_of(&shared, slot.uuid()).unwrap();
        let (lift, power) = Kind::Bottle.launch();
        let (_, v) = crate::weapons::thrown_from(&shared, &me, (0.0, 0.0), lift, power);
        assert!(v.1 > 0.18 && ((v.0.powi(2) + v.1.powi(2) + v.2.powi(2)).sqrt() - 0.7).abs() < 0.03, "{v:?}");
        me.goes.speed = (0.0, 0.0, 0.28);
        assert!(crate::weapons::thrown_from(&shared, &me, (0.0, 0.0), 0.0, 1.5).1.2 > 1.7);
        // A dead player's pearl is gone, unless the rule says otherwise.
        let throw = || shared.throws.throw(&shared, Kind::Pearl, (slot.uuid(), slot.entity_id()), level, crate::drops::stack_of(1, 1));
        let left = || shared.throws.list.lock().unwrap().len();
        slot.set_health(0.0);
        shared.rules.set("ender_pearls_vanish_on_death", "false").unwrap();
        throw();
        shared.throws.tick(&shared);
        assert_eq!(left(), 1);
        shared.rules.set("ender_pearls_vanish_on_death", "true").unwrap();
        shared.throws.tick(&shared);
        assert_eq!(left(), 0);
        // A snowball breaks a decorated pot, if it may.
        let blocks = shared.world.blocks();
        for (rule, breaks) in [("false", false), ("true", true)] {
            shared.rules.set("projectiles_can_break_blocks", rule).unwrap();
            shared.edit_block((0, -59, 4), blocks.state_of("decorated_pot").unwrap()).unwrap();
            shared.throws.throw(&shared, Kind::Snowball, (slot.uuid(), slot.entity_id()), level, crate::drops::stack_of(1, 1));
            for _ in 0..10 {
                shared.throws.tick(&shared);
            }
            assert_eq!(shared.world.block_at(0, -59, 4) == Some(0), breaks);
        }
        std::mem::forget(slot);
    }
}
