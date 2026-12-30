//! Weapons that are held in use: bows, crossbows, tridents and spears.
//!
//! What a player has raised is kept here from when they start until they let go. A crossbow
//! loads itself once wound, a spear strikes whatever it is carried into, and a riptide
//! trident takes its thrower along.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Instant;

use titan_protocol::packets::play::{DataEntry, SetEntityData, sound_source};
use uuid::Uuid;

use crate::arrows::{Launch, Pickup, Vec3};
use crate::menu::Stack;
use crate::players::{PlayerSlot, frame};
use crate::powers::{highest_of_list, of_item};
use crate::nbt::Tag;
use crate::script::snbt::number;
use crate::script::{Being, Who, select};
use crate::state::Shared;
use crate::uses::{says, sound_of};

const ARROWS: [&str; 3] = ["arrow", "spectral_arrow", "tipped_arrow"];
/// The living entity's flags: using an item, with the other hand, spinning with a trident.
const FLAGS: u8 = 8;

struct Using {
    entity_id: i32,
    /// The slot it is in, and what is in it.
    key: u8,
    item: i32,
    since: Instant,
    /// How far a crossbow is wound: which of its sounds have been heard.
    heard: u8,
    /// Whom a spear struck, and when.
    struck: HashMap<i32, Instant>,
}

struct Spin {
    weapon: Stack,
    ticks: u32,
    was: Vec3,
}

#[derive(Default)]
pub struct Weapons {
    using: Mutex<HashMap<Uuid, Using>>,
    spins: Mutex<HashMap<Uuid, Spin>>,
}

/// When something carried does one thing to those it meets (`KineticWeapon.Condition`): for so
/// many ticks, at such a speed, and closing on them so fast.
pub struct When {
    pub ticks: i32,
    speed: f64,
    closing: f64,
}

impl When {
    pub fn holds(&self, ticks: i32, speed: f64, closing: f64) -> bool {
        ticks <= self.ticks && speed >= self.speed && closing >= self.closing
    }
}

/// What strikes whatever it is carried into, as spears do (`kinetic_weapon`): the ticks before
/// it bites, how long one it struck is let be, when it unseats, throws back and hurts, and how
/// speed turns to harm.
pub struct Spear {
    pub delay: i32,
    pub rests: i32,
    pub unseats: Option<When>,
    pub throws: Option<When>,
    pub hurts: Option<When>,
    pub harm: f64,
}

/// A trident is thrown once it has been drawn for ten ticks (`TridentItem.THROW_THRESHOLD_TIME`).
fn trident_drawn(ticks: f64) -> bool {
    ticks.round() >= 10.0
}

fn count(t: &Tag, key: &str, or: f64) -> f64 {
    t.get(key).and_then(number).unwrap_or(or)
}

pub fn spear(stack: &Stack) -> Option<Spear> {
    let says = says(stack, "kinetic_weapon")?;
    let when = |key: &str| says.get(key).map(|t| When { ticks: count(t, "max_duration_ticks", 0.0) as i32, speed: count(t, "min_speed", 0.0), closing: count(t, "min_relative_speed", 0.0) });
    Some(Spear {
        delay: count(&says, "delay_ticks", 0.0) as i32,
        rests: count(&says, "contact_cooldown_ticks", 10.0) as i32,
        unseats: when("dismount_conditions"),
        throws: when("knockback_conditions"),
        hurts: when("damage_conditions"),
        harm: count(&says, "damage_multiplier", 1.0),
    })
}

/// The sound a weapon's data names under a key.
fn sound_in(says: &Tag, key: &str) -> Option<String> {
    sound_of(says.get(key))
}

/// How near and how far something in hand strikes, and how much wider than they are it finds
/// them (`AttackRange`). `reach` is how far a player reaches without one.
pub struct Reach {
    pub least: f64,
    pub most: f64,
    pub margin: f64,
}

pub fn reach_of(stack: &Stack, creative: bool, reach: f64) -> Reach {
    let Some(says) = says(stack, "attack_range") else { return Reach { least: 0.0, most: reach, margin: 0.0 } };
    let (least, most) = if creative { (count(&says, "min_creative_reach", 0.0), count(&says, "max_creative_reach", 5.0)) } else { (count(&says, "min_reach", 0.0), count(&says, "max_reach", 3.0)) };
    Reach { least, most, margin: count(&says, "hitbox_margin", 0.3) }
}

/// How near, how far and how much wider something strikes in a creature's hand, if it says.
pub fn mob_reach(stack: &Stack) -> Option<(f64, f64, f64)> {
    let says = says(stack, "attack_range")?;
    let much = count(&says, "mob_factor", 1.0);
    Some((count(&says, "min_reach", 0.0) * much, count(&says, "max_reach", 3.0) * much, count(&says, "hitbox_margin", 0.3)))
}

/// Whether a weapon has recovered as far as it must before it can strike again
/// (`Player.cannotAttackWithItem`, which lets it be a quarter of a second early).
pub fn ready(stack: &Stack, seconds: f32, attack_speed: f32) -> bool {
    let needs = says(stack, "minimum_attack_charge").as_ref().and_then(number).unwrap_or(0.0) as f32;
    needs <= 0.0 || (seconds * 20.0 + 5.0) * attack_speed / 20.0 >= needs
}

fn look(yaw: f32, pitch: f32) -> Vec3 {
    let (yaw, pitch) = (f64::from(yaw).to_radians(), f64::from(pitch).to_radians());
    (-yaw.sin() * pitch.cos(), -pitch.sin(), yaw.cos() * pitch.cos())
}

/// `v` turned by so many degrees about the way that is up for whoever looks along `yaw` and `pitch`.
fn swung(yaw: f32, pitch: f32, degrees: f64) -> Vec3 {
    let (v, up, turn) = (look(yaw, pitch), look(yaw, pitch - 90.0), degrees.to_radians());
    let side = (up.1 * v.2 - up.2 * v.1, up.2 * v.0 - up.0 * v.2, up.0 * v.1 - up.1 * v.0);
    let (s, c) = turn.sin_cos();
    (v.0 * c + side.0 * s, v.1 * c + side.1 * s, v.2 * c + side.2 * s)
}

fn name_in(stack: &Stack) -> &'static str {
    if stack.is_empty() { "" } else { crate::drops::item_name(stack.item).unwrap_or("") }
}

fn held(shared: &Shared, who: Uuid, key: u8) -> Stack {
    shared.players.slot_of(who, key).map_or(Stack::EMPTY, |raw| Stack::from_raw(&raw))
}

fn eyes(b: &Being) -> Vec3 {
    (b.pos.0, b.pos.1 + b.eye, b.pos.2)
}

fn nearly_broken(stack: &Stack) -> bool {
    crate::iteminfo::uses(stack).is_some_and(|most| crate::enchant::damage(stack) + 1 >= most)
}

/// What the player would shoot: from either hand first (rockets too, for a crossbow), then
/// from the rest of what they carry. In creative there is always an arrow.
fn ammunition(shared: &Shared, who: Uuid, crossbow: bool, selected: u8, creative: bool) -> Option<(Option<u8>, Stack)> {
    let hand = 36 + selected;
    for key in [45, hand] {
        let stack = held(shared, who, key);
        if ARROWS.contains(&name_in(&stack)) || crossbow && name_in(&stack) == "firework_rocket" {
            return Some((Some(key), stack));
        }
    }
    let found = (36..=44).chain(9..=35).map(|key| (key, held(shared, who, key))).find(|(_, s)| ARROWS.contains(&name_in(s))).map(|(key, s)| (Some(key), s));
    found.or_else(|| creative.then(|| Some((None, Stack::new(crate::drops::item_named("arrow")?, 1)))).flatten())
}

/// Draws what a weapon shoots, taking it from the player (`ProjectileWeaponItem.draw`). Each comes
/// with whether it is really there: those that are not can be picked up only in creative.
fn draw(shared: &Shared, who: Uuid, weapon: &Stack, crossbow: bool, selected: u8, creative: bool) -> Vec<(Stack, bool)> {
    let Some((key, ammo)) = ammunition(shared, who, crossbow, selected, creative) else { return Vec::new() };
    let count = of_item(shared, weapon, "projectile_count", 1.0, None).clamp(0.0, 64.0) as i32;
    let one = Stack { count: 1, ..ammo.clone() };
    let uses = if creative { 0 } else { of_item(shared, weapon, "ammo_use", 1.0, Some(&ammo)).max(0.0) as i32 };
    if uses > ammo.count {
        return (1..count).map(|_| (one.clone(), false)).collect();
    }
    if let Some(key) = key.filter(|_| uses > 0) {
        shared.players.set_slot(who, key, Stack { count: ammo.count - uses, ..ammo.clone() }.to_raw());
    }
    (0..count).map(|i| (one.clone(), i == 0 && uses > 0)).collect()
}

/// The way each of several shots goes, in degrees to the side: the first straight, the next to
/// either side of it (`ProjectileWeaponItem.shoot`).
pub fn spread(count: usize, most: f64) -> Vec<f64> {
    let step = if count <= 1 { 0.0 } else { 2.0 * most / (count - 1) as f64 };
    let off = count.saturating_sub(1).checked_rem(2).unwrap_or(0) as f64 * step / 2.0;
    (0..count).map(|i| off + if i % 2 == 0 { 1.0 } else { -1.0 } * i.div_ceil(2) as f64 * step).collect()
}

impl Weapons {
    fn users(&self) -> std::sync::MutexGuard<'_, HashMap<Uuid, Using>> {
        self.using.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn spinning(&self) -> std::sync::MutexGuard<'_, HashMap<Uuid, Spin>> {
        self.spins.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn show(&self, shared: &Shared, entity_id: i32, flags: u8, me_too: bool) {
        let packet = frame(&SetEntityData { entity_id, entries: vec![DataEntry::Byte(FLAGS, flags)] });
        if me_too { shared.players.broadcast(packet) } else { shared.players.broadcast_except(packet, entity_id) }
    }

    /// A player uses what is in a hand. Whether it was one of these.
    pub fn start(&self, shared: &Shared, slot: &PlayerSlot<'_>, off_hand: bool) -> bool {
        let who = slot.uuid();
        let key = if off_hand { 45 } else { 36 + slot.selected_hotbar() };
        let stack = held(shared, who, key);
        let creative = slot.game_mode() == 1;
        let may = match name_in(&stack) {
            "bow" => creative || ammunition(shared, who, false, slot.selected_hotbar(), false).is_some(),
            "crossbow" => {
                let (loaded, empty) = crate::components::charged(&stack);
                if !loaded.is_empty() {
                    self.fire_crossbow(shared, who, key, &empty, &loaded);
                    return true;
                }
                creative || ammunition(shared, who, true, slot.selected_hotbar(), false).is_some()
            }
            "trident" => !nearly_broken(&stack) && (of_item(shared, &stack, "trident_spin_attack_strength", 0.0, None) <= 0.0 || soaked(shared, slot.position())),
            // (What is eaten, worn or held up as a shield does that instead.)
            _ => {
                let Some(kinetic) = says(&stack, "kinetic_weapon") else { return false };
                if says(&stack, "consumable").is_some() || says(&stack, "blocks_attacks").is_some() || says(&stack, "equippable").is_some_and(|how| crate::uses::yes(&how, "swappable", true)) {
                    return false;
                }
                if let Some(sound) = sound_in(&kinetic, "sound") {
                    crate::sounds::play(shared, &sound, sound_source::PLAYERS, slot.position(), 1.0, 1.0);
                }
                true
            }
        };
        if may {
            self.users().insert(who, Using { entity_id: slot.entity_id(), key, item: stack.item, since: Instant::now(), heard: 0, struck: HashMap::new() });
            crate::uses::used_vibration(shared, slot, &stack, "item_interact_start");
            self.show(shared, slot.entity_id(), if off_hand { 3 } else { 1 }, false);
        }
        true
    }

    /// They stopped, without its doing anything.
    pub fn stop(&self, shared: &Shared, who: Uuid) {
        let was = self.users().remove(&who);
        if let Some(u) = was {
            self.show(shared, u.entity_id, 0, false);
        }
    }

    /// They let go: a bow or trident flies.
    pub fn release(&self, shared: &Shared, slot: &PlayerSlot<'_>) {
        let who = slot.uuid();
        // A crossbow just wound loads on the way.
        self.wind(shared, who);
        let Some(u) = self.users().remove(&who) else { return };
        self.show(shared, u.entity_id, 0, false);
        let stack = held(shared, who, u.key);
        let Some(me) = select::player_of(shared, who) else { return };
        if stack.item != u.item || stack.is_empty() || (u.key != 45 && u.key != 36 + slot.selected_hotbar()) {
            return;
        }
        let ticks = u.since.elapsed().as_secs_f64() * 20.0;
        let done = match name_in(&stack) {
            "bow" => self.shoot_bow(shared, &me, u.key, &stack, ticks),
            "trident" => trident_drawn(ticks) && self.throw_trident(shared, &me, u.key, &stack),
            _ => false,
        };
        if done {
            shared.statistics.item(who, crate::statistics::kind::USED, Some(stack.item), 1);
        }
    }

    /// The longer the draw the faster it flies, and a full one hits critically (`BowItem.releaseUsing`).
    fn shoot_bow(&self, shared: &Shared, me: &Being, key: u8, bow: &Stack, ticks: f64) -> bool {
        let t = ticks / 20.0;
        let pull = ((t * t + t * 2.0) / 3.0).min(1.0);
        if pull < 0.1 {
            return false;
        }
        if crate::happen::tell(crate::happen::Of::Bow, || about![me.uuid, pull, crate::java::looks::item(&bow.to_raw())]).no() {
            return false;
        }
        let selected = if key == 45 { shared.players.selected_of(me.uuid) } else { key - 36 };
        let drawn = draw(shared, me.uuid, bow, false, selected, me.mode == 1);
        let angles = spread(drawn.len(), of_item(shared, bow, "projectile_spread", 0.0, None));
        let shots = drawn.len();
        for ((arrow, real), angle) in drawn.into_iter().zip(angles) {
            let vel = crate::arrows::scattered(shared, look(me.rot.0 + angle as f32, me.rot.1), pull * 3.0, 1.0);
            crate::arrows::send(shared, Launch { weapon: bow.clone(), critical: pull >= 1.0, ..launched(me, arrow, real, carried_along(me, vel)) });
        }
        if shots > 0 {
            crate::wear::change(shared, me.uuid, key, shots as i32);
        }
        crate::sounds::play(shared, "entity.arrow.shoot", sound_source::PLAYERS, me.pos, 1.0, 1.0 / (shared.drops.roll() as f32 * 0.4 + 1.2) + pull as f32 * 0.5);
        true
    }

    fn throw_trident(&self, shared: &Shared, me: &Being, key: u8, trident: &Stack) -> bool {
        let strength = of_item(shared, trident, "trident_spin_attack_strength", 0.0, None);
        if nearly_broken(trident) || strength > 0.0 && (!soaked(shared, me.pos) || shared.mount_of(me.uuid).is_some()) {
            return false;
        }
        if strength > 0.0 && crate::happen::tell(crate::happen::Of::Riptide, || about![me.uuid, crate::java::looks::item(&trident.to_raw())]).no() {
            return false;
        }
        let sound = highest_of_list(trident, "trident_sound").and_then(|s| s.as_str().or_else(|| s["sound_id"].as_str())).unwrap_or("item.trident.throw").trim_start_matches("minecraft:").to_owned();
        if me.mode != 1 {
            crate::wear::change(shared, me.uuid, key, 1);
        }
        let trident = held(shared, me.uuid, key);
        crate::sounds::play(shared, &sound, sound_source::PLAYERS, me.pos, 1.0, 1.0);
        if strength > 0.0 {
            // It takes them along (their own game does the pushing), for a second.
            self.spinning().insert(me.uuid, Spin { weapon: trident, ticks: 20, was: me.pos });
            self.show(shared, me.id, 4, true);
            return true;
        }
        if me.mode != 1 {
            shared.players.set_slot(me.uuid, key, Stack { count: trident.count - 1, ..trident.clone() }.to_raw());
        }
        let vel = crate::arrows::scattered(shared, look(me.rot.0, me.rot.1), 2.5, 1.0);
        crate::arrows::send(shared, Launch { base: 8.0, ..launched(me, Stack { count: 1, ..trident }, me.mode != 1, carried_along(me, vel)) });
        true
    }

    /// Winds a crossbow on, and loads it once it is wound right back.
    fn wind(&self, shared: &Shared, who: Uuid) {
        let (key, item, ticks, heard) = match self.users().get(&who) {
            Some(u) => (u.key, u.item, u.since.elapsed().as_secs_f64() * 20.0, u.heard),
            None => return,
        };
        if crate::drops::item_name(item) != Some("crossbow") || heard >= 3 {
            return;
        }
        let bow = held(shared, who, key);
        if bow.item != item || bow.is_empty() {
            return;
        }
        let takes = (of_item(shared, &bow, "crossbow_charge_time", 1.25, None) * 20.0).floor().max(1.0);
        let part = ticks / takes;
        let now = u8::from(part >= 0.2) + u8::from(part >= 0.5) + u8::from(part >= 1.0);
        if now == heard {
            return;
        }
        let Some(at) = shared.players.target_of(who) else { return };
        let sounds = highest_of_list(&bow, "crossbow_charging_sounds");
        let sound = |which: &str, or: &'static str| sounds.map_or(Some(or.to_owned()), |s| s[which].as_str().or_else(|| s[which]["sound_id"].as_str()).map(|n| n.trim_start_matches("minecraft:").to_owned()));
        for step in heard..now {
            let (name, volume, pitch) = match step {
                0 => (sound("start", "item.crossbow.loading_start"), 0.5, 1.0),
                1 => (sound("mid", "item.crossbow.loading_middle"), 0.5, 1.0),
                _ => {
                    let drawn = draw(shared, who, &bow, true, if key == 45 { shared.players.selected_of(who) } else { key - 36 }, shared.players.in_creative(who));
                    if drawn.is_empty() {
                        break;
                    }
                    shared.players.set_slot(who, key, crate::components::charge(&bow, &drawn).to_raw());
                    (sound("end", "item.crossbow.loading_end"), 1.0, 1.0 / (shared.drops.roll() as f32 * 0.5 + 1.0) + 0.2)
                }
            };
            if let Some(name) = name {
                crate::sounds::play(shared, &name, sound_source::PLAYERS, at, volume, pitch);
            }
        }
        if let Some(u) = self.users().get_mut(&who) {
            u.heard = now;
        }
    }

    fn fire_crossbow(&self, shared: &Shared, who: Uuid, key: u8, bow: &Stack, loaded: &[(Stack, bool)]) {
        let Some(me) = select::player_of(shared, who) else { return };
        crate::advancements::award(shared, who, "shot_crossbow", &crate::advancements::Event { item: Some("crossbow"), ..Default::default() });
        shared.players.set_slot(who, key, bow.to_raw());
        let rockets = loaded.iter().any(|l| name_in(&l.0) == "firework_rocket");
        let power = if rockets { 1.6 } else { 3.15 };
        let angles = spread(loaded.len(), of_item(shared, bow, "projectile_spread", 0.0, None));
        let mut worn = 0;
        for (i, ((stack, real), angle)) in loaded.iter().zip(angles).enumerate() {
            let vel = crate::arrows::scattered(shared, swung(me.rot.0, me.rot.1, angle), power, 1.0);
            if name_in(stack) == "firework_rocket" {
                let from = eyes(&me);
                shared.rockets.shoot(shared, (from.0, from.1 - 0.15, from.2), vel, Some((who, me.id)), stack);
                worn += 3;
            } else {
                crate::arrows::send(shared, Launch { weapon: bow.clone(), critical: true, bolt: true, ..launched(&me, stack.clone(), *real, vel) });
                worn += 1;
            }
            let pitch = match i {
                0 => 1.0,
                _ => 1.0 / (shared.drops.roll() as f32 * 0.5 + 1.8) + if i % 2 == 1 { 0.63 } else { 0.43 },
            };
            crate::sounds::play(shared, "item.crossbow.shoot", sound_source::PLAYERS, me.pos, 1.0, pitch);
        }
        crate::wear::change(shared, who, key, worn);
        shared.statistics.item(who, crate::statistics::kind::USED, Some(bow.item), 1);
    }

    /// Whoever has left takes what they were doing with them.
    pub fn forget(&self, who: Uuid) {
        self.users().remove(&who);
        self.spinning().remove(&who);
    }

    /// Once a tick in each dimension.
    pub fn tick(&self, shared: &Shared) {
        let using: Vec<(Uuid, u8, i32)> = self.users().iter().map(|(who, u)| (*who, u.key, u.item)).collect();
        for (who, key, item) in using {
            let Some(me) = select::player_of(shared, who) else {
                self.forget(who);
                continue;
            };
            if me.dim != shared.dim {
                continue;
            }
            // Put away, or gone from their hand: they are done with it.
            let stack = held(shared, who, key);
            if stack.item != item || stack.is_empty() || (key != 45 && key != 36 + shared.players.selected_of(who)) || !shared.players.is_alive(who) {
                self.stop(shared, who);
                continue;
            }
            let name = name_in(&stack);
            if name == "crossbow" {
                self.wind(shared, who);
            } else if let Some(s) = spear(&stack) {
                self.carry(shared, &me, &stack, &s);
            }
        }
        self.spin(shared);
    }

    /// A riptide trident's thrower strikes the first they touch, and stops there.
    fn spin(&self, shared: &Shared) {
        let spinning: Vec<(Uuid, Vec3)> = self.spinning().iter().map(|(who, s)| (*who, s.was)).collect();
        for (who, was) in spinning {
            let Some(me) = select::player_of(shared, who) else {
                self.forget(who);
                continue;
            };
            if me.dim != shared.dim {
                continue;
            }
            let lo = (was.0.min(me.pos.0) - 0.3, was.1.min(me.pos.1), was.2.min(me.pos.2) - 0.3);
            let hi = (was.0.max(me.pos.0) + 0.3, was.1.max(me.pos.1) + 0.6, was.2.max(me.pos.2) + 0.3);
            let player = shared.players.targets().into_iter().find(|(id, p)| *id != who && p.0 + 0.3 > lo.0 && p.0 - 0.3 < hi.0 && p.2 + 0.3 > lo.2 && p.2 - 0.3 < hi.2 && p.1 + 1.8 > lo.1 && p.1 < hi.1).and_then(|(id, _)| shared.players.entity_id_of(id));
            let met = shared.mobs.touching(lo, hi).first().map(|m| m.0).or(player);
            let weapon = {
                let mut spins = self.spinning();
                let Some(s) = spins.get_mut(&who) else { continue };
                (s.ticks, s.was) = (s.ticks - 1, me.pos);
                if s.ticks > 0 && met.is_none() {
                    continue;
                }
                let weapon = s.weapon.clone();
                spins.remove(&who);
                weapon
            };
            self.show(shared, me.id, 0, true);
            if let Some(met) = met {
                crate::melee::swing(shared, &me, met, &crate::melee::Swing { damage: 8.0, reach: f64::MAX, ..crate::melee::Swing::with(&weapon) });
                let v = me.goes.speed;
                shared.players.fling(who, (v.0 * -0.2, v.1 * -0.2, v.2 * -0.2));
            }
        }
    }

    /// A spear carried before its holder strikes whatever they run it into, by how fast they
    /// come together (`KineticWeapon.damageEntities`).
    fn carry(&self, shared: &Shared, me: &Being, stack: &Stack, s: &Spear) {
        let Some(ticks) = self.users().get(&me.uuid).map(|u| (u.since.elapsed().as_secs_f64() * 20.0) as i32 - s.delay).filter(|t| *t >= 0) else { return };
        let way = look(me.rot.0, me.rot.1);
        let along = |v: Vec3| (way.0 * v.0 + way.1 * v.1 + way.2 * v.2) * 20.0;
        let speed = along(me.goes.speed);
        let mut struck = false;
        let mut hits: Vec<i32> = Vec::new();
        for victim in reached(shared, me, stack) {
            {
                let mut users = self.users();
                let Some(u) = users.get_mut(&me.uuid) else { return };
                // (The same one is not struck again for a while.)
                if u.struck.get(&victim.id).is_some_and(|t| t.elapsed().as_secs_f64() * 20.0 < f64::from(s.rests)) {
                    continue;
                }
                u.struck.insert(victim.id, Instant::now());
            }
            let theirs = if victim.who == Who::Player { victim.goes.speed } else { shared.mobs.speed_of(victim.id) };
            let closing = (speed - along(theirs)).max(0.0);
            let now = |when: &Option<When>| when.as_ref().is_some_and(|w| w.holds(ticks, speed, closing));
            let (unseats, throws, hurts) = (now(&s.unseats), now(&s.throws), now(&s.hurts));
            if unseats || throws || hurts {
                let damage = 1.0 + (closing * s.harm).floor() as f32;
                if stab(shared, me, &victim, stack, damage, hurts, throws, unseats) {
                    struck = true;
                    if !hits.contains(&victim.id) {
                        hits.push(victim.id);
                    }
                }
            }
        }
        if hits.len() >= 5 {
            crate::advancements::award(shared, me.uuid, "spear_mobs", &crate::advancements::Event { amount: Some(hits.len() as f64), ..Default::default() });
        }
        if struck {
            shared.players.broadcast_near(frame(&titan_protocol::packets::play::EntityEvent { entity_id: me.id, event: 2 }), me.pos.0.floor() as i32, me.pos.2.floor() as i32);
        }
    }

    /// A quick thrust with a spear, or whatever else pierces, through everyone in its way
    /// (`PiercingWeapon.attack`).
    /// Whether it was one, and hit somebody.
    pub fn thrust(&self, shared: &Shared, slot: &PlayerSlot<'_>, damage: f32) -> bool {
        let stack = slot.held_stack();
        let Some(pierces) = says(&stack, "piercing_weapon") else { return false };
        let Some(me) = select::player_of(shared, slot.uuid()) else { return false };
        let (throws, unseats) = (crate::uses::yes(&pierces, "deals_knockback", true), crate::uses::yes(&pierces, "dismounts", false));
        let mut struck = false;
        let mut hits: Vec<i32> = Vec::new();
        for victim in reached(shared, &me, &stack) {
            if stab(shared, &me, &victim, &stack, damage, true, throws, unseats) {
                struck = true;
                if !hits.contains(&victim.id) {
                    hits.push(victim.id);
                }
            }
        }
        if hits.len() >= 5 {
            crate::advancements::award(shared, slot.uuid(), "spear_mobs", &crate::advancements::Event { amount: Some(hits.len() as f64), ..Default::default() });
        }
        crate::powers::thrust(shared, me.id, &stack);
        if let Some(sound) = sound_in(&pierces, "hit_sound").filter(|_| struck) {
            crate::sounds::play(shared, &sound, sound_source::PLAYERS, me.pos, 1.0, 1.0);
        }
        // (The one who thrusts hears it from their own game.)
        if let Some(sound) = sound_in(&pierces, "sound").and_then(|n| crate::sounds::id(&n)) {
            shared.players.broadcast_except(frame(&titan_protocol::packets::play::Sound { sound, source: sound_source::PLAYERS, pos: me.pos, volume: 1.0, pitch: 1.0 }), me.id);
        }
        struck
    }
}

/// Everyone a spear held out reaches: as far as it does (two to four and a half blocks, for the
/// game's own) along the way its holder looks, up to the first block in the way.
fn reached(shared: &Shared, me: &Being, weapon: &Stack) -> Vec<Being> {
    let (from, way) = (eyes(me), look(me.rot.0, me.rot.1));
    let Reach { least, most, margin } = reach_of(weapon, me.mode == 1, shared.players.attribute(me.uuid, "entity_interaction_range"));
    let line = (way.0 * most, way.1 * most, way.2 * most);
    let wall = crate::arrows::blocked(shared, from, line).map_or(1.0, |b| b.0);
    let mut all: Vec<Being> = shared.mobs.near_line(from, line).into_iter().filter_map(|id| crate::powers::being(shared, id)).collect();
    all.extend(select::everyone(shared).into_iter().filter(|p| p.id != me.id && p.dim == me.dim && p.mode != 3 && p.mode != 1 && shared.players.is_alive(p.uuid)));
    let riding = shared.mount_of(me.uuid).map(|m| m.0);
    let mut met: Vec<(f64, Being)> = all
        .into_iter()
        .filter(|b| Some(b.id) != riding)
        .filter_map(|b| {
            let half = b.size.0 / 2.0 + margin;
            let t = crate::arrows::meets(from, line, (b.pos.0 - half, b.pos.1 - margin, b.pos.2 - half), (b.pos.0 + half, b.pos.1 + b.size.1 + margin, b.pos.2 + half))?;
            (t <= wall && t * most >= least - margin).then_some((t, b))
        })
        .collect();
    met.sort_by(|a, b| a.0.total_cmp(&b.0));
    met.into_iter().map(|m| m.1).collect()
}

/// `LivingEntity.stabAttack`: whether it did anything.
#[allow(clippy::too_many_arguments)]
fn stab(shared: &Shared, me: &Being, victim: &Being, weapon: &Stack, damage: f32, hurts: bool, throws: bool, unseats: bool) -> bool {
    use crate::melee::Swing;
    let done = crate::melee::swing(shared, me, victim.id, &Swing { damage, reach: f64::MAX, harms: hurts, pushes: throws, ..Swing::with(weapon) });
    let mut did = done.hurt || throws;
    if unseats {
        did |= match victim.who {
            Who::Player => shared.mobs.dismount(shared, victim.uuid).is_some() || shared.vehicles.dismount(shared, victim.uuid).is_some() || shared.props.dismount(shared, victim.uuid).is_some(),
            _ => shared.mobs.unseat(shared, victim.id),
        };
    }
    if me.mode != 1 {
        let key = 36 + shared.players.selected_of(me.uuid);
        crate::wear::change(shared, me.uuid, key, 1);
    }
    did
}

/// A shot by a player, from just under their eyes.
fn launched(me: &Being, stack: Stack, real: bool, vel: Vec3) -> Launch {
    let from = eyes(me);
    Launch { by: Some((me.uuid, me.id)), owner: me.id, pickup: if real { Pickup::Anyone } else { Pickup::Creative }, ..Launch::of(stack, (from.0, from.1 - 0.1, from.2), vel) }
}

/// With the player's own speed added, as things thrown and shot have it.
fn carried_along(me: &Being, v: Vec3) -> Vec3 {
    let s = me.goes.speed;
    (v.0 + s.0, v.1 + if me.goes.on_ground { 0.0 } else { s.1 }, v.2 + s.2)
}

/// How something a player throws leaves them (`Projectile.shootFromRotation`): from their eyes, the
/// way they look and `lift` degrees off that upward, with their own speed added.
pub fn thrown_from(shared: &Shared, me: &Being, (yaw, pitch): (f32, f32), lift: f32, power: f64) -> (Vec3, Vec3) {
    let level = look(yaw, pitch);
    let dir = (level.0, look(yaw, pitch + lift).1, level.2);
    (eyes(me), carried_along(me, crate::arrows::scattered(shared, dir, power, 1.0)))
}

/// A player throws a wind charge the way they look.
pub fn throw_wind(shared: &Shared, me: &Being) {
    let vel = carried_along(me, crate::arrows::scattered(shared, look(me.rot.0, me.rot.1), 1.5, 1.0));
    shared.shots.throw(shared, (me.uuid, me.id), eyes(me), vel);
    crate::sounds::play(shared, "entity.wind_charge.throw", sound_source::NEUTRAL, me.pos, 0.5, 0.4 / (shared.drops.roll() as f32 * 0.4 + 0.8));
}

/// Whether somebody stands in water or rain.
fn soaked(shared: &Shared, at: Vec3) -> bool {
    let blocks = shared.world.blocks();
    [0.0, 0.9].iter().any(|up| shared.world.block_at_resident(at.0.floor() as i32, (at.1 + up).floor() as i32, at.2.floor() as i32).is_some_and(|s| blocks.fluid_of(s).is_some_and(|f| f.0 == crate::fluid::Fluid::Water) || blocks.property(s, "waterlogged") == Some("true"))) || crate::weather::rain_on(shared, (at.0.floor() as i32, (at.1 + 1.8).floor() as i32, at.2.floor() as i32))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_trident_needs_ten_ticks_of_draw_before_it_throws() {
        assert!(!trident_drawn(0.0));
        assert!(!trident_drawn(9.0));
        assert!(trident_drawn(10.0));
        assert!(trident_drawn(20.0));
    }

    #[test]
    fn three_bolts_go_straight_and_to_either_side() {
        assert_eq!(spread(1, 0.0), [0.0]);
        assert_eq!(spread(3, 10.0), [0.0, -10.0, 10.0]);
        let v = swung(0.0, 0.0, 10.0);
        assert!((v.2 - 10f64.to_radians().cos()).abs() < 1e-9 && v.1.abs() < 1e-9 && (v.0.abs() - 10f64.to_radians().sin()).abs() < 1e-9);
    }

    #[test]
    fn a_crossbow_loads_and_keeps_what_it_loaded() {
        let item = |n: &str| Stack::new(crate::drops::item_named(n).unwrap(), 1);
        let bow = crate::components::charge(&item("crossbow"), &[(item("arrow"), true), (item("arrow"), false)]);
        // For the game's own code to read back (by hand): `TITAN_BOW_OUT=<file>`.
        if let Ok(path) = std::env::var("TITAN_BOW_OUT") {
            std::fs::write(path, bow.to_raw().iter().map(|b| format!("{b:02x}")).collect::<String>()).unwrap();
        }
        let (loaded, empty) = crate::components::charged(&bow);
        assert_eq!(loaded.iter().map(|l| (l.0.item, l.1)).collect::<Vec<_>>(), [(item("arrow").item, true), (item("arrow").item, false)]);
        assert_eq!(empty, item("crossbow"));
        assert!(crate::components::charged(&empty).0.is_empty());
    }

    #[test]
    fn a_spear_run_into_somebody_hurts_by_the_speed() {
        let shared = crate::script::tests::flat(None);
        let who = crate::script::tests::player(&shared, "Amy", (0.5, -60.0, 0.5));
        shared.mobs.summon(&shared, "cow", (0.5, -60.0, 4.0));
        let cow = shared.mobs.bodies()[0].0;
        let me = |speed: f64| {
            let mut me = select::player_of(&shared, who).unwrap();
            me.rot = (0.0, 10.0);
            me.goes.speed = (0.0, 0.0, speed);
            me
        };
        let stack = Stack::new(crate::drops::item_named("diamond_spear").unwrap(), 1);
        assert_eq!(reached(&shared, &me(0.0), &stack).len(), 1);
        let held_out = |ticks: u64| {
            let since = Instant::now().checked_sub(std::time::Duration::from_millis(ticks * 50)).unwrap();
            shared.weapons.users().insert(who, Using { entity_id: 0, key: 36, item: stack.item, since, heard: 0, struck: HashMap::new() });
        };
        let full = shared.mobs.seen_health(cow).unwrap();
        // Not yet ready, then too slow, then at a horse's gallop: 8 blocks a second.
        for (ticks, speed, takes) in [(5, 0.4, 0.0), (20, 0.1, 0.0), (20, 0.4, 9.0)] {
            held_out(ticks);
            shared.weapons.carry(&shared, &me(speed), &stack, &spear(&stack).unwrap());
            assert_eq!(shared.mobs.seen_health(cow), Some(full - takes));
        }
    }
}
