//! Creatures as commands see and change them: found by selectors, moved,
//! hurt, tagged, and read and written as NBT.

use super::*;
use crate::nbt::Tag;

/// A living creature's body: its id, where it stands, how wide it is and how tall.
pub type Frame = (i32, (f64, f64, f64), f64, f64);

/// A creature, as a selector finds it.
#[derive(Clone)]
pub struct Seen {
    pub id: i32,
    pub uuid: Uuid,
    pub kind: &'static str,
    pub name: Option<String>,
    pub pos: (f64, f64, f64),
    pub yaw: f32,
    pub eye: f64,
    pub size: (f64, f64),
    pub tags: Vec<String>,
    pub owner: Option<Uuid>,
    /// Who rides it (entity ids), and the creature it rides.
    pub riders: Vec<i32>,
    pub mount: Option<i32>,
    /// The player it is after.
    pub prey: Option<Uuid>,
}

fn see(m: &Mob, on_it: Vec<i32>) -> Seen {
    let attr = m.kind.attr();
    let grown = if m.baby > 0 { 0.5 } else { 1.0 };
    let mut riders = riders_of(m);
    riders.extend(on_it);
    let name = m.name.as_deref().map(|n| if n.contains('§') { titan_protocol::text::styled_runs(n).into_iter().map(|r| r.text).collect() } else { n.to_owned() });
    Seen { id: m.id, uuid: m.uuid, kind: m.kind.name(), name, pos: m.pos, yaw: m.yaw, eye: attr.eye * grown, size: (attr.width * grown, attr.height * grown), tags: m.marks.tags.clone(), owner: m.owner, riders, mount: m.mount, prey: m.prey }
}

/// Drops what a creature that died leaves: what its table says, and a wither its star.
pub(super) fn leave(shared: &Shared, f: &crate::script::loot::Fallen, at: (f64, f64, f64)) {
    for stack in crate::script::loot::creature(shared, f) {
        shared.drops.spawn(&shared.players, shared.next_entity_id(), at, stack);
    }
    if let Some(star) = crate::drops::item_named("nether_star").filter(|_| f.seen.kind == "wither") {
        shared.drops.spawn_lasting(&shared.players, shared.next_entity_id(), at, crate::drops::stack_of(star, 1));
    }
}

/// Where somebody the wither killed stood grows a wither rose, or one lies there
/// (`LivingEntity.createWitherRose`). Nothing may be held of the creatures.
pub(crate) fn rose(shared: &Shared, killer: i32, at: (f64, f64, f64)) {
    if !shared.mobs.seen_one(killer).is_some_and(|m| m.kind == "wither") {
        return;
    }
    let (blocks, pos) = (shared.world.blocks(), (cell(at.0), cell(at.1), cell(at.2)));
    let Some(rose) = blocks.state_of("wither_rose") else { return };
    let air = shared.world.block_at(pos.0, pos.1, pos.2).is_some_and(|s| blocks.name_of(s).ends_with("air"));
    if shared.rules.on(crate::gamerules::rule::MOB_GRIEFING) && air && crate::support::may_stand(shared, pos, rose) && shared.edit_block(pos, rose).is_ok() {
        return;
    }
    if let Some(item) = crate::drops::item_named("wither_rose") {
        shared.drops.spawn(&shared.players, shared.next_entity_id(), at, crate::drops::stack_of(item, 1));
    }
}

/// A creature that has just died, for its loot.
pub(super) fn fallen(m: &Mob, cause: &'static str, by: Option<i32>) -> crate::script::loot::Fallen {
    crate::script::loot::Fallen { seen: see(m, Vec::new()), nbt: whole(m), cause, by }
}

/// All there is to know of a creature.
fn whole(m: &Mob) -> Tag {
    let Tag::Compound(mut fields) = Kept::of(m).to_game() else { return Tag::Compound(Vec::new()) };
    let put = crate::script::snbt::put;
    put(&mut fields, "Motion", Tag::List(vec![Tag::Double(m.vel.0), Tag::Double(m.vel.1), Tag::Double(m.vel.2)]));
    put(&mut fields, "Rotation", Tag::List(vec![Tag::Float(m.yaw), Tag::Float(0.0)]));
    put(&mut fields, "OnGround", Tag::Byte(i8::from(m.on_ground)));
    put(&mut fields, "Fire", Tag::Short(m.burning as i16));
    put(&mut fields, "HurtTime", Tag::Short(m.hurt.min(10) as i16));
    put(&mut fields, "PersistenceRequired", Tag::Byte(i8::from(m.marks.has(STAYS))));
    if let Some(name) = &m.name_text {
        if let Some((tag, _)) = crate::nbt::read_network(name) {
            put(&mut fields, "CustomName", tag);
        }
    }
    if m.kind == Kind::Creeper {
        let lit = m.marks.has(LIT) || m.fuse > 0 || m.view.swell_dir > 0;
        let left = if lit { m.fuse_len.saturating_sub(m.fuse).min(i16::MAX as u32) as i16 } else { -1 };
        put(&mut fields, "Fuse", Tag::Short(left));
        put(&mut fields, "ExplosionRadius", Tag::Byte(m.power.clamp(0.0, 127.0) as i8));
    }
    if m.kind.raider() && m.gear.iter().any(|g| g.0 == 5 && g.1 == CAPTAIN_BANNER) {
        put(&mut fields, "PatrolLeader", Tag::Byte(1));
    }
    Tag::Compound(fields)
}

impl Mobs {
    /// Every living creature.
    pub fn seen(&self) -> Vec<Seen> {
        let state = self.state();
        // Who rides whom is gone through once for all of them.
        let mut mounted: std::collections::HashMap<i32, Vec<i32>> = std::collections::HashMap::new();
        for m in state.list.iter().filter(|m| m.dead == 0) {
            if let Some(mount) = m.mount {
                mounted.entry(mount).or_default().push(m.id);
            }
        }
        state.list.iter().filter(|m| m.dead == 0).map(|m| see(m, mounted.remove(&m.id).unwrap_or_default())).collect()
    }

    /// One creature, if it is there and alive.
    /// The monsters alive, with where they are.
    pub fn monsters(&self) -> Vec<(i32, (f64, f64, f64))> {
        self.state().list.iter().filter(|m| m.dead == 0 && m.kind.hostile()).map(|m| (m.id, m.pos)).collect()
    }

    pub fn seen_one(&self, id: i32) -> Option<Seen> {
        let state = self.state();
        let m = state.list.iter().find(|m| m.id == id && m.dead == 0)?;
        Some(see(m, state.list.iter().filter(|o| o.mount == Some(id) && o.dead == 0).map(|o| o.id).collect()))
    }

    /// Everyone and everything riding a creature. (`None` where there is no such creature.)
    pub fn riders(&self, id: i32) -> Option<Vec<i32>> {
        self.seen_one(id).map(|m| m.riders)
    }

    /// The displays, stands and such that ride a creature now, for all to see. False if it is not there.
    pub fn carry_props(&self, shared: &Shared, id: i32, props: Vec<i32>) -> bool {
        if self.with(id, |m| m.props = props).is_none() {
            return false;
        }
        let passengers = self.riders(id).unwrap_or_default();
        shared.players.broadcast(frame(&titan_protocol::packets::play::SetPassengers { vehicle: id, passengers }));
        true
    }

    pub(super) fn with<R>(&self, id: i32, f: impl FnOnce(&mut Mob) -> R) -> Option<R> {
        self.state().list.iter_mut().find(|m| m.id == id && m.dead == 0).map(f)
    }

    /// Puts a creature somewhere, facing that way if told.
    pub fn put_at(&self, shared: &Shared, id: i32, pos: (f64, f64, f64), yaw: Option<f32>) -> bool {
        self.with(id, |m| {
            m.pos = pos;
            m.sent = pos;
            m.yaw = yaw.unwrap_or(m.yaw);
            m.sent_yaw = m.yaw;
            m.vel = (0.0, 0.0, 0.0);
            m.fall = 0.0;
            m.path.clear();
            m.target = None;
            if m.home.is_some() {
                m.home = Some((cell(pos.0) >> 4, cell(pos.2) >> 4));
            }
            shared.players.broadcast(frame(&EntityPositionSync { entity_id: id, x: pos.0, y: pos.1, z: pos.2, yaw: m.yaw, pitch: 0.0, head_yaw: m.yaw, on_ground: m.on_ground }));
            shared.players.broadcast(frame(&RotateHead { entity_id: id, yaw: m.yaw }));
        }).is_some()
    }

    /// Hurts a creature from where it stands. True if it was there to be hurt.
    pub fn harm(&self, shared: &Shared, id: i32, damage: f32, cause: &'static str, by: Option<(Uuid, i32)>, from: Option<(f64, f64, f64)>) -> bool {
        let Some(at) = self.position_of(id) else { return false };
        self.hurt(shared, from.unwrap_or(at), (by, cause), id, damage, f64::MAX);
        true
    }

    /// Those that press what they stand on (a bat does not), and how wide and high they are.
    pub fn pressing(&self) -> Vec<Frame> {
        self.state().list.iter().filter(|m| m.dead == 0 && m.kind != Kind::Bat).map(|m| (m.id, m.pos, super::leads::size_of(m))).map(|(id, pos, (wide, tall))| (id, pos, wide, tall)).collect()
    }

    /// Every living creature's body.
    pub fn boxes(&self) -> Vec<Frame> {
        let grown = |m: &Mob| if m.baby > 0 { 0.5 } else { 1.0 };
        self.state().list.iter().filter(|m| m.dead == 0).map(|m| (m.id, m.pos, m.kind.attr().width * grown(m), m.kind.attr().height * grown(m))).collect()
    }

    /// The creatures near a line from `from` along `d`.
    pub fn near_line(&self, from: (f64, f64, f64), d: (f64, f64, f64)) -> Vec<i32> {
        let to = (from.0 + d.0, from.1 + d.1, from.2 + d.2);
        self.touching((from.0.min(to.0) - 1.0, from.1.min(to.1) - 1.0, from.2.min(to.2) - 1.0), (from.0.max(to.0) + 1.0, from.1.max(to.1) + 1.0, from.2.max(to.2) + 1.0)).into_iter().map(|m| m.0).collect()
    }

    /// How fast a creature goes, in blocks a tick.
    pub fn speed_of(&self, id: i32) -> (f64, f64, f64) {
        self.with(id, |m| m.vel).unwrap_or_default()
    }

    #[cfg(test)]
    pub fn speed_factor(&self, id: i32) -> f64 {
        self.with(id, |m| m.speed()).unwrap_or(0.0)
    }

    #[cfg(test)]
    pub fn burning(&self, id: i32) -> u32 {
        self.with(id, |m| u32::from(m.burning)).unwrap_or(0)
    }

    #[cfg(test)]
    pub fn seen_health(&self, id: i32) -> Option<f32> {
        self.with(id, |m| m.health)
    }

    pub fn on_ground(&self, id: i32) -> bool {
        self.with(id, |m| m.on_ground).unwrap_or(false)
    }

    /// Sets a creature alight for so many ticks.
    pub fn ignite(&self, shared: &Shared, id: i32, ticks: u16) {
        self.with(id, |m| set_alight(shared, m, ticks));
    }

    /// Throws a creature, in blocks a tick.
    pub fn fling(&self, id: i32, by: (f64, f64, f64)) {
        self.with(id, |m| {
            let keeps = 1.0 - m.marks.own(own::EXPLOSION_KNOCKBACK_RESISTANCE).unwrap_or(0.0);
            m.vel = (m.vel.0 + by.0 * keeps, m.vel.1 + by.1 * keeps, m.vel.2 + by.2 * keeps);
            if m.vel.1 > 0.0 {
                m.on_ground = false;
            }
        });
    }

    /// The effects a creature is under.
    #[cfg(test)]
    pub fn effects_on(&self, id: i32) -> Vec<crate::effects::Effect> {
        self.with(id, |m| m.view.under.clone()).unwrap_or_default()
    }

    /// Water on a burning creature puts it out.
    pub fn douse(&self, shared: &Shared, id: i32) {
        self.with(id, |m| {
            if m.burning > 0 {
                m.burning = 0;
                shared.players.broadcast_near(frame(&SetEntityData { entity_id: m.id, entries: vec![DataEntry::Byte(0, flags(m))] }), cell(m.pos.0), cell(m.pos.2));
            }
        });
    }

    /// Heals a creature by so many points.
    pub fn heal(&self, id: i32, points: f32) {
        self.with(id, |m| m.health = (m.health + points).min(m.most_health()));
    }

    /// Takes a potion effect off a creature, or all of them.
    pub fn clear_effects(&self, id: i32, which: Option<u8>) {
        self.with(id, |m| {
            m.view.under.retain(|e| which.is_some_and(|w| e.id != w));
            if which.is_none_or(|w| w == crate::effects::id::WEAKNESS) {
                m.weak = 0;
            }
        });
    }

    /// Puts a creature under a potion effect.
    pub fn give_effect(&self, shared: &Shared, id: i32, effect: crate::effects::Effect) {
        use crate::effects::id as e;
        if crate::happen::tell(crate::happen::Of::Effect, || about![id, crate::effects::effect_name(effect.id).unwrap_or("-"), effect.amplifier, effect.ticks]).no() {
            return;
        }
        let undead = self.seen_one(id).is_some_and(|m| crate::script::packs::in_tag("entity_type", "undead", m.kind));
        let amount = |base: i32| (base << effect.amplifier.min(20)) as f32;
        let (heals, harms) = (effect.id == e::INSTANT_HEALTH, effect.id == e::INSTANT_DAMAGE);
        if heals && !undead || harms && undead {
            self.with(id, |m| m.health = (m.health + amount(4)).min(m.most_health()));
        } else if heals || harms {
            self.harm(shared, id, amount(6), "magic", None, None);
        } else if effect.ticks != 0 {
            self.with(id, |m| {
                if !crate::effects::takes(m.kind.name(), effect.id) {
                    return;
                }
                if effect.id == e::WEAKNESS {
                    m.weak = m.weak.max(if effect.ticks < 0 { u32::MAX } else { effect.ticks as u32 });
                }
                // A stronger one takes the place of a weaker, and of two alike the longer stays.
                if m.view.under.iter().any(|u| u.id == effect.id && (u.amplifier, u.ticks as u32) >= (effect.amplifier, effect.ticks as u32)) {
                    return;
                }
                m.view.under.retain(|u| u.id != effect.id);
                m.view.under.push(effect);
                if matches!(effect.id, e::INVISIBILITY | e::GLOWING) {
                    shared.players.broadcast_near(frame(&SetEntityData { entity_id: m.id, entries: vec![DataEntry::Byte(0, flags(m))] }), cell(m.pos.0), cell(m.pos.2));
                }
            });
        }
    }

    /// Kills a creature whatever protects it (`/kill`).
    pub fn slay(&self, shared: &Shared, id: i32) -> bool {
        let Some(at) = self.with(id, |m| {
            m.charge = 0;
            m.hurt = 0;
            m.view.pose = None;
            m.pos
        }) else {
            return false;
        };
        self.hurt(shared, at, (None, "generic_kill"), id, 1.0e30, f64::MAX);
        // What nothing hurts (a creaking) goes all the same.
        if self.alive(id) {
            self.despawn(shared, id);
        }
        true
    }

    /// Adds or takes away a tag. False if there was nothing to do.
    pub fn tag(&self, id: i32, tag: &str, add: bool) -> bool {
        self.with(id, |m| retag(&mut m.marks.tags, tag, add)).unwrap_or(false)
    }

    /// A creature's NBT, as the game would save it now.
    pub fn nbt_of(&self, id: i32) -> Option<Tag> {
        self.with(id, |m| whole(m))
    }

    /// Makes a creature what this NBT says, as far as Titan has it.
    pub fn set_nbt(&self, shared: &Shared, id: i32, tag: &Tag) -> bool {
        self.with(id, |m| dress(shared, m, tag)).is_some()
    }

    /// `/summon`: a creature at a spot, with NBT of its own. Its id.
    pub fn summon_with(&self, shared: &Shared, name: &str, at: (f64, f64, f64), nbt: Option<&Tag>) -> Option<i32> {
        Kind::of_structure(name)?;
        let id = shared.next_entity_id();
        if !self.summon_as(shared, name, at, id) {
            return None;
        }
        if let Some(nbt) = nbt {
            // What it has been given goes over what it came with.
            let mut whole = self.nbt_of(id)?;
            crate::script::snbt::merge(&mut whole, nbt);
            if let (Tag::Compound(fields), None) = (&mut whole, nbt.get("Pos")) {
                fields.retain(|(k, _)| k != "Pos");
            }
            self.set_nbt(shared, id, &whole);
        }
        Some(id)
    }

    /// Sets a player riding a creature, or one creature another.
    pub fn seat(&self, shared: &Shared, rider: Option<(Uuid, i32)>, mount_of: Option<i32>, vehicle: i32) -> bool {
        let mut state = self.state();
        if !state.list.iter().any(|m| m.id == vehicle && m.dead == 0) {
            return false;
        }
        let passengers = if let Some(rider) = rider {
            let Some(m) = state.list.iter_mut().find(|m| m.id == vehicle) else { return false };
            if m.rider.is_some() {
                return false;
            }
            m.rider = Some(rider);
            m.target = None;
            riders_of(m)
        } else {
            let Some(m) = state.list.iter_mut().find(|m| Some(m.id) == mount_of && m.mount.is_none()) else { return false };
            m.mount = Some(vehicle);
            vec![m.id]
        };
        shared.players.broadcast(frame(&titan_protocol::packets::play::SetPassengers { vehicle, passengers }));
        true
    }

    /// Every creature's entity id for now and its id for good.
    pub fn names_now(&self) -> Vec<(i32, Uuid)> {
        self.state().list.iter().filter(|m| m.dead == 0).map(|m| (m.id, m.uuid)).collect()
    }

    /// A creature got into a vehicle, or out. False if it is not there, or rides something already.
    pub fn set_mount(&self, id: i32, on: Option<i32>) -> bool {
        self.with(id, |m| {
            if on.is_some() && m.mount.is_some() {
                return false;
            }
            (m.mount, m.vel, m.fall) = (on, (0.0, 0.0, 0.0), 0.0);
            true
        })
        .unwrap_or(false)
    }

    /// Every living creature that can go through a portal by itself: not one that rides
    /// something, nor a wither.
    pub fn travellers(&self) -> Vec<Frame> {
        let grown = |m: &Mob| if m.baby > 0 { 0.5 } else { 1.0 };
        self.state().list.iter().filter(|m| m.dead == 0 && m.mount.is_none() && !m.kind.boss()).map(|m| (m.id, m.pos, m.kind.attr().width * grown(m), m.kind.attr().height * grown(m))).collect()
    }

    /// The creatures that ride one with this entity id.
    pub fn riding(&self, on: i32) -> Vec<i32> {
        self.state().list.iter().filter(|m| m.dead == 0 && m.mount == Some(on)).map(|m| m.id).collect()
    }

    /// The players that ride a creature.
    pub fn players_on(&self, id: i32) -> Vec<Uuid> {
        self.with(id, |m| m.rider.iter().chain(&m.passengers).map(|r| r.0).collect()).unwrap_or_default()
    }

    /// Moves a creature into another world as it is, under the same entity id. `None` if it is
    /// not here.
    pub fn hand_over(&self, here: &Shared, there: &Shared, id: i32, to: (f64, f64, f64), turned: bool) -> Option<i32> {
        let mut m = {
            let mut state = self.state();
            let i = state.list.iter().position(|m| m.id == id && m.dead == 0)?;
            state.list.remove(i)
        };
        here.players.broadcast(frame(&RemoveEntities { entity_ids: vec![id] }));
        if m.view.lead.take().is_some()
            && let Some(item) = crate::drops::item_named("lead")
        {
            here.drops.spawn(&here.players, here.next_entity_id(), m.pos, crate::drops::stack_of(item, 1));
        }
        (m.pos, m.sent, m.fall) = (to, to, 0.0);
        if turned {
            (m.vel, m.yaw) = ((-m.vel.2, m.vel.1, m.vel.0), m.yaw + 90.0);
        }
        m.sent_yaw = m.yaw;
        // What it knew of the world it left means nothing here.
        (m.target, m.door, m.hive, m.bed, m.work, m.meet, m.chest) = (None, None, None, None, None, None, None);
        (m.mount, m.rider, m.hunting, m.prey, m.asleep) = (None, None, false, None, false);
        m.path.clear();
        m.passengers.clear();
        m.props.clear();
        m.home = m.home.map(|_| (cell(to.0) >> 4, cell(to.2) >> 4));
        let mut out = Vec::new();
        let _ = shown(&m, &mut out);
        there.players.broadcast(out.into());
        there.mobs.state().list.push(m);
        Some(id)
    }

    /// Which of these creatures still ride the vehicles they are said to.
    pub fn mounted(&self, pairs: &[(i32, i32)]) -> Vec<i32> {
        let state = self.state();
        pairs.iter().filter(|(id, on)| state.list.iter().any(|m| m.id == *id && m.mount == Some(*on) && m.dead == 0)).map(|p| p.0).collect()
    }

    /// The creatures boats and minecarts push against, or take in.
    pub fn near_vehicles(&self) -> Vec<crate::vehicles::Near> {
        let state = self.state();
        let grown = |m: &Mob| if m.baby > 0 { 0.5 } else { 1.0 };
        let out = state.list.iter().filter(|m| m.dead == 0 && !matches!(m.kind, Kind::Bat | Kind::Vex)).map(|m| {
            let rides = !matches!(m.kind, Kind::Wither | Kind::Warden);
            crate::vehicles::Near {
                id: m.id,
                player: None,
                pos: m.pos,
                width: m.kind.attr().width * grown(m),
                height: m.kind.attr().height * grown(m),
                riding: m.mount.is_some(),
                ridden: m.rider.is_some() || !m.passengers.is_empty(),
                // (`cannot_be_pushed_onto_boats`)
                boats: rides && !matches!(m.kind, Kind::ElderGuardian | Kind::Cod | Kind::Pufferfish | Kind::Salmon | Kind::TropicalFish | Kind::Dolphin | Kind::Squid | Kind::GlowSquid | Kind::Tadpole | Kind::Creaking | Kind::Nautilus | Kind::ZombieNautilus | Kind::SulfurCube),
                carts: rides && m.kind != Kind::IronGolem,
            }
        });
        out.collect()
    }

    /// The packets that show who is on whose lead, once all else has been shown.
    pub fn lead_packets(&self, players: &crate::players::Players, boats: &[(i32, Uuid)], out: &mut Vec<u8>) {
        let _ = leads::links(&self.state(), players, boats, out);
    }

    /// Takes a creature off the one it rides.
    pub fn unseat(&self, shared: &Shared, id: i32) -> bool {
        let Some(Some(vehicle)) = self.with(id, |m| m.mount.take()) else { return false };
        shared.players.broadcast(frame(&titan_protocol::packets::play::SetPassengers { vehicle, passengers: Vec::new() }));
        true
    }

    /// The base a creature has of an attribute now: its own, or else what it was born with.
    /// (None if it has no such attribute.)
    pub fn usual(&self, id: i32, name: &str) -> Option<f64> {
        self.with(id, |m| {
            let own = match name {
                "movement_speed" => m.marks.speed,
                "max_health" => m.marks.most_health,
                "scale" => m.marks.scale,
                "spawn_reinforcements" => m.marks.reinforcements,
                "tempt_range" => m.marks.tempt,
                "jump_strength" => m.marks.jump,
                "follow_range" => m.marks.follow,
                "knockback_resistance" => m.marks.resist,
                "attack_damage" => m.marks.attack,
                "armor" => m.marks.armor,
                name => crate::attributes::id_of(name).and_then(|id| m.marks.own(id as u8)),
            };
            born(m, name).map(|born| own.unwrap_or(born))
        }).flatten()
    }

    /// What it was born with of one.
    pub fn born(&self, id: i32, name: &str) -> Option<f64> {
        self.with(id, |m| born(m, name)).flatten()
    }

    /// The creatures that show on locator bars, and from how far (`waypoint_transmit_range`).
    #[allow(clippy::type_complexity)]
    pub fn beacons(&self) -> Vec<(Uuid, i32, (f64, f64, f64), f64)> {
        self.state().list.iter().filter(|m| !m.marks.more.is_empty() && m.dead == 0).filter_map(|m| Some((m.uuid, m.id, m.pos, m.marks.own(own::WAYPOINT_TRANSMIT).filter(|r| *r > 0.0)?))).collect()
    }

    /// Gives a creature an attribute of its own.
    pub fn set_attribute(&self, id: i32, name: &str, value: f64) {
        self.with(id, |m| {
            match name {
                "movement_speed" => m.marks.speed = Some(value),
                "max_health" => m.marks.most_health = Some(value),
                "scale" => m.marks.scale = Some(value),
                "spawn_reinforcements" => m.marks.reinforcements = Some(value),
                "tempt_range" => m.marks.tempt = Some(value),
                "jump_strength" => m.marks.jump = Some(value),
                "follow_range" => m.marks.follow = Some(value),
                "knockback_resistance" => m.marks.resist = Some(value),
                "attack_damage" => m.marks.attack = Some(value),
                "armor" => m.marks.armor = Some(value),
                name => {
                    let Some(id) = crate::attributes::id_of(name).map(|id| id as u8).filter(|id| born_with(m.kind, *id).is_some()) else { return };
                    m.marks.more.retain(|a| a.0 != id);
                    m.marks.more.push((id, value));
                }
            }
            m.marks = std::mem::take(&mut m.marks).beside(m.kind);
            m.health = m.health.min(m.most_health());
        });
    }

    /// Gives a creature something to hold or wear (by the slot's number), or takes it.
    pub fn equip(&self, shared: &Shared, id: i32, slot: u8, stack: &[u8]) -> bool {
        self.with(id, |m| {
            // (How likely what is there is to fall stays as it was.)
            let chance = m.gear.iter().position(|g| g.0 == slot).map_or(0.085, |i| m.gear.remove(i).chance());
            m.gear.extend(Piece::of(slot, crate::menu::Stack::from_raw(stack), chance));
            show_gear(shared, m, &[slot]);
        }).is_some()
    }
}

fn born(m: &Mob, name: &str) -> Option<f64> {
    let had = born_with(m.kind, crate::attributes::id_of(name)? as u8)?;
    // (Cubes go by their size.)
    Some(match (name, m.kind) {
        ("max_health", _) if m.size > 0 => f64::from(cube_health(m.kind, m.size)),
        ("attack_damage", Kind::Slime) => f64::from(m.size),
        ("attack_damage", Kind::MagmaCube) => f64::from(m.size) + 2.0,
        ("armor", Kind::MagmaCube) => f64::from(m.size) * 3.0,
        _ => had,
    })
}

/// The attributes that have places of their own in what is marked on a creature.
pub(super) const KEPT_APART: [&str; 10] = ["movement_speed", "scale", "max_health", "spawn_reinforcements", "tempt_range", "follow_range", "knockback_resistance", "attack_damage", "armor", "jump_strength"];

/// Adds or takes away a tag in a list. False if there was nothing to do.
pub fn retag(tags: &mut Vec<String>, tag: &str, add: bool) -> bool {
    let at = tags.iter().position(|t| t == tag);
    match (at, add) {
        // The game stops at 1024.
        (None, true) if tags.len() < 1024 => tags.push(tag.to_owned()),
        (Some(i), false) => {
            tags.remove(i);
        }
        _ => return false,
    }
    true
}

pub(super) fn show_gear(shared: &Shared, m: &Mob, emptied: &[u8]) {
    let mut packet = gear_packet(m);
    packet.entries.extend(emptied.iter().filter(|s| !m.gear.iter().any(|g| g.0 == **s)).map(|s| (*s, vec![0])));
    if !packet.entries.is_empty() {
        shared.players.broadcast(frame(&packet));
    }
}

/// Gives a creature what this NBT has over what it came with, where it is.
pub(super) fn dress_over(shared: &Shared, m: &mut Mob, tag: &Tag) {
    let mut all = whole(m);
    crate::script::snbt::merge(&mut all, tag);
    if let Tag::Compound(fields) = &mut all {
        fields.retain(|(k, _)| k != "Pos");
    }
    dress(shared, m, &all);
}

/// Changes a creature to what its NBT says and shows it.
fn dress(shared: &Shared, m: &mut Mob, tag: &Tag) {
    let number = |key: &str| tag.get(key).and_then(crate::script::snbt::number);
    let triple = |key: &str| -> Option<(f64, f64, f64)> {
        let n: Vec<f64> = tag.get(key)?.as_list()?.iter().filter_map(crate::script::snbt::number).collect();
        (n.len() == 3 && n.iter().all(|v| v.is_finite())).then(|| (n[0], n[1], n[2]))
    };
    // Read the way a saved creature is, whatever kind it says and wherever it is.
    let mut whole = tag.clone();
    if let Tag::Compound(fields) = &mut whole {
        let put = crate::script::snbt::put;
        put(fields, "id", Tag::String(m.kind.name().to_owned()));
        put(fields, "PersistenceRequired", Tag::Byte(1));
        put(fields, "Pos", Tag::List(vec![Tag::Double(m.pos.0), Tag::Double(m.pos.1), Tag::Double(m.pos.2)]));
        if let Some(health) = number("Health") {
            put(fields, "Health", Tag::Float(health as f32));
        }
    }
    let before: Vec<u8> = m.gear.iter().map(|g| g.0).collect();
    let was_baby = m.baby > 0;
    let had = self::whole(m);
    if let Some(k) = Kept::from_game(&whole, &mut Rng(m.id as u64 | 1)) {
        m.marks = Marks::from_game(tag, m.kind).beside(m.kind);
        m.health = k.health.clamp(0.0, m.most_health().max(m.health));
        m.look = k.look;
        // (Its trades are left as they are unless they were what changed.)
        if ["Offers", "VillagerData", "Xp"].iter().any(|key| tag.get(key) != had.get(key)) {
            m.trader = k.trader;
        }
        if matches!(m.kind, Kind::CopperGolem | Kind::Mooshroom) {
            m.carry = k.carry;
        }
        m.pack = k.pack;
        k.mind.put(m);
        (m.gear, m.saddled, m.sheared, m.owner, m.baby, m.name, m.collar) = (k.gear, k.saddled, k.sheared, k.owner, k.baby, k.name, k.collar);
        ways::named(m);
        if k.lead != m.view.lead.as_ref().map(|l| l.to) {
            if k.lead.is_none() {
                shared.players.broadcast(frame(&titan_protocol::packets::play::SetEntityLink { entity: m.id, holder: None }));
            }
            m.view.lead = k.lead.map(leads::Lead::kept);
        }
        m.tamed = m.owner.is_some() || tag.get("Tame").and_then(Tag::as_int).is_some_and(|t| t != 0);
        // A summoned or merged UUID takes effect with the id the players know.
        if !k.uuid.is_nil() && k.uuid != m.uuid {
            shared.players.broadcast(frame(&RemoveEntities { entity_ids: vec![m.id] }));
            m.uuid = k.uuid;
            shared.players.broadcast(frame(&SpawnMob { entity_id: m.id, uuid: m.uuid, kind: m.kind.entity_type(), x: m.pos.0, y: m.pos.1, z: m.pos.2, yaw: m.yaw }));
        }
    }
    // Keep the looks of a custom name, whether written with § codes or as a text component.
    m.name_text = match tag.get("CustomName") {
        Some(Tag::String(s)) if s.contains('§') => {
            let mut out = Vec::new();
            titan_protocol::text::write_styled_nbt(&mut out, s);
            Some(out)
        }
        Some(t @ Tag::Compound(_)) => Some(crate::nbt::write_network(t)),
        _ => None,
    };
    if m.name.is_none() {
        m.name = tag.get("CustomName").map(crate::script::rich::plain).filter(|n| !n.is_empty());
    }
    if m.kind == Kind::Creeper {
        if let Some(radius) = number("ExplosionRadius") {
            m.power = radius.clamp(0.0, 127.0) as f32;
        }
        if let Some(fuse) = number("Fuse") {
            if fuse <= 0.0 {
                m.fuse = 0;
                m.fuse_len = CREEPER_FUSE;
                m.marks.set &= !LIT;
            } else {
                let left = fuse.clamp(1.0, 30_000.0) as u32;
                m.fuse_len = m.fuse_len.max(left);
                m.fuse = m.fuse_len - left;
                m.marks.set |= LIT;
            }
        }
    }
    if let Some(own) = breeding::attributes(m) {
        shared.players.broadcast(own.into());
    }
    m.burning = number("Fire").map_or(m.burning, |f| f.clamp(0.0, 32_000.0) as u16);
    if let Some(vel) = triple("Motion") {
        m.vel = vel;
    }
    if let Some(yaw) = tag.get("Rotation").and_then(Tag::as_list).and_then(|r| r.first()).and_then(crate::script::snbt::number) {
        m.yaw = yaw as f32;
    }
    if let Some(at) = triple("Pos") {
        m.pos = at;
        m.sent = at;
    }
    if let Some(size) = number("Size").filter(|_| m.size > 0) {
        let health = m.health;
        set_size(shared, m, (size as i64).clamp(0, 126) as u8 + 1);
        m.health = if number("Health").is_some() { health.min(m.health) } else { m.health };
    }
    // Shown whole: what was switched off is said too.
    let mut entries = variety_data(m);
    if was_baby != (m.baby > 0) {
        entries.push(baby_data(m));
    }
    if m.name.is_none() {
        entries.push(DataEntry::Name(None));
    }
    for (switch, place) in [(NAME_SHOWN, 3), (SILENT, 4)] {
        if !m.marks.has(switch) {
            entries.push(DataEntry::Bool(place, false));
        }
    }
    entries.push(DataEntry::Byte(0, flags(m)));
    if m.kind == Kind::Mannequin {
        entries.extend(mannequin_data(m));
    }
    if m.kind == Kind::Enderman {
        entries.push(DataEntry::OptionalBlock(ENDERMAN_CARRIED, m.carried));
    }
    entries.extend(quirks::data(m));
    entries.extend(ways::data(m));
    entries.extend(sniffing::data(m));
    entries.extend(camel::data(m));
    shared.players.broadcast(frame(&SetEntityData { entity_id: m.id, entries }));
    show_gear(shared, m, &before);
    show_villager(shared, m);
    if m.tamed {
        shared.players.broadcast(frame(&tame_data(m)));
    }
    if m.saddled {
        shared.players.broadcast(frame(&saddle_packet(m)));
    }
    shared.players.broadcast(frame(&EntityPositionSync { entity_id: m.id, x: m.pos.0, y: m.pos.1, z: m.pos.2, yaw: m.yaw, pitch: 0.0, head_yaw: m.yaw, on_ground: m.on_ground }));
}
