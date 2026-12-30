//! Blows players deal by hand, as `Player.attack` has them: what the weapon and its
//! enchantments make of each, the sword's sweep and the mace's smash.

use uuid::Uuid;

use titan_protocol::packets::play::{LevelEvent, sound_source};

use crate::menu::Stack;
use crate::mobs::Hurt;
use crate::players::{Blow, PlayerSlot, frame};
use crate::powers::{self, Strike};
use crate::script::{Being, Who, select};
use crate::state::Shared;

type V3 = (f64, f64, f64);

/// Falling further than this, a mace smashes.
const SMASH: f64 = 1.5;

/// A swing at somebody.
pub struct Swing<'a> {
    pub weapon: &'a Stack,
    /// What the weapon does at its best, before its enchantments.
    pub damage: f32,
    /// How far it had recovered.
    pub recovered: f32,
    pub critical: bool,
    /// Whether it knocks further, for a sprint.
    pub sprint: bool,
    /// How far from the player's feet it may land.
    pub reach: f64,
    /// Whether it hurts, and whether it pushes: a spear may do one and not the other.
    pub harms: bool,
    pub pushes: bool,
}

impl<'a> Swing<'a> {
    /// A plain full one.
    pub fn with(weapon: &'a Stack) -> Self {
        Self { weapon, damage: 1.0, recovered: 1.0, critical: false, sprint: false, reach: 6.0, harms: true, pushes: true }
    }
}

/// What came of a swing.
#[derive(Default)]
pub struct Done {
    /// There was somebody or something there.
    pub landed: bool,
    pub hurt: bool,
    /// Whether that was somebody living, whom a weapon wears on.
    pub alive: bool,
    /// The blow without what enchantments added, which a sweep goes by.
    pub plain: f32,
    /// Whether a mace came down hard, which breaks the player's fall.
    pub smashed: bool,
}

/// The push for a player struck from `(dx, dz)`: the blow's 0.4, which any further push halves
/// and then adds to, as `LivingEntity.knockback` does twice over. The further push goes the way
/// a striker faces, `aim` (`Player.causeExtraKnockback`), where there is one. The length of what
/// comes back, times 0.4, is how far across they go.
pub fn player_push((dx, dz): (f64, f64), push: f64, aim: Option<f32>) -> (f64, f64) {
    // (Two in the very same spot go any way.)
    let (dx, dz) = if dx.hypot(dz) < 1.0e-4 { f64::from(crate::enchant::chance(360)).to_radians().sin_cos() } else { (dx, dz) };
    let flat = dx.hypot(dz);
    let (dx, dz) = (dx / flat, dz / flat);
    if push <= 0.0 {
        return (dx, dz);
    }
    let (ax, az) = aim.map_or((dx, dz), facing);
    ((dx * 0.2 + ax * push) / 0.4, (dz * 0.2 + az * push) / 0.4)
}

/// Which way across a yaw looks.
pub fn facing(yaw: f32) -> (f64, f64) {
    let yaw = f64::from(yaw).to_radians();
    (-yaw.sin(), yaw.cos())
}

/// The kind of harm a weapon does in somebody's hand.
pub fn cause_of(weapon: &Stack, me: &Being) -> &'static str {
    // (What it says of itself goes before what it is.)
    if let Some(kind) = crate::uses::says(weapon, "damage_type").and_then(|t| crate::powers::harm_named(t.as_str()?)) {
        return kind;
    }
    match crate::drops::item_name(weapon.item).filter(|_| !weapon.is_empty()) {
        Some("mace") if me.goes.fell > SMASH && !me.goes.gliding => "mace_smash",
        _ => "player_attack",
    }
}

/// Whether one player's blow may land on another: teams with friendly fire off, and plugins, may stop it.
fn may_strike(shared: &Shared, name: &str, victim: Uuid) -> bool {
    let victim = shared.players.name_of_uuid(victim).unwrap_or_default();
    shared.scoreboard.may_hurt(name, &victim) && !(shared.plugins.wants("on_attack") && shared.plugins.on_attack(shared, name, &victim))
}

/// A blow at whatever has this entity id.
pub fn swing(shared: &Shared, me: &Being, target: i32, s: &Swing<'_>) -> Done {
    let by = (me.uuid, me.id);
    if crate::java::touched(shared, me.uuid, target, true, false) {
        return Done::default();
    }
    let victim = powers::being(shared, target);
    let cause = cause_of(s.weapon, me);
    let strike = victim.map(|victim| Strike { cause, victim, by: Some(me.clone()), direct: None, weapon: s.weapon });
    let mut plain = s.damage * crate::combat::charge(s.recovered);
    let mut boost = strike.as_ref().map_or(0.0, |k| k.weigh(shared, "damage", f64::from(s.damage)) as f32 - s.damage) * s.recovered;
    let smashes = cause == "mace_smash";
    if smashes {
        plain += smash_damage(me.goes.fell, strike.as_ref().map_or(0.0, |k| k.weigh(shared, "smash_damage_per_fallen_block", 0.0)));
    }
    if s.critical {
        plain *= 1.5;
    }
    if !s.harms {
        (plain, boost) = (0.0, 0.0);
    }
    let total = plain + boost;
    let mut done = Done { plain, ..Done::default() };
    // Things that are not alive, and the dragon.
    if s.pushes {
        let stood = shared.props.attack(shared, target, (by.0, me.pos), me.mode).unwrap_or(false);
        if stood || (me.mode != 2 && shared.mobs.cut_knot(shared, target)) || shared.shots.attack(shared, (me.pos.0, me.pos.1 + me.eye, me.pos.2), by, target) || shared.vehicles.attack(shared, me.pos, me.mode == 1, by, total, target) || shared.fight.attack(shared, by, me.pos, target, total) {
            return Done { landed: true, hurt: true, alive: strike.is_some(), ..done };
        }
    }
    let Some(strike) = strike else { return done };
    done.alive = true;
    // (One too weak to do any harm does nothing at all.)
    if s.harms && total <= 0.0 {
        return done;
    }
    // A blow's push: its own `knockback`, halved as the game does, plus the attacker's
    // attack_knockback attribute, plus a half more when sprinting (`LivingEntity.knockback`).
    let base = strike.weigh(shared, "knockback", 0.0) / 2.0
        + shared.players.attribute(by.0, "attack_knockback")
        + if s.sprint { 0.5 } else { 0.0 };
    let push = if s.pushes { base } else { 0.0 };
    let at = strike.victim.pos;
    let (dx, dy, dz) = (at.0 - me.pos.0, at.1 - me.pos.1, at.2 - me.pos.2);
    match strike.victim.who {
        Who::Player => {
            let victim = strike.victim.uuid;
            if victim == by.0 || strike.victim.dim != me.dim || strike.victim.mode == 3 || !shared.rules.on(crate::gamerules::rule::PVP) || (dx * dx + dy * dy + dz * dz).sqrt() > s.reach {
                return done;
            }
            done.landed = true;
            if strike.victim.mode != 1 && may_strike(shared, &me.name, victim) {
                let aside = crate::uses::knocks_aside(s.weapon);
                let weapon = if crate::enchant::on(s.weapon).is_empty() { Vec::new() } else { s.weapon.to_raw() };
                shared.players.strike(victim, Blow { amount: total, cause, by: by.1, striker: Some(Box::new(me.clone())), push: s.pushes.then(|| player_push((dx, dz), push, Some(me.rot.0))), weapon, aside, ..Blow::default() });
                if boost > 0.0 {
                    sparkle(shared, target, at);
                }
                done.hurt = true;
            }
        }
        _ => {
            let hurt = shared.mobs.attack_as(shared, cause, me.pos, by, target, total, s.weapon, boost, push, s.reach);
            (done.landed, done.hurt) = (hurt != Hurt::Missing, hurt == Hurt::Yes);
        }
    }
    if smashes && done.hurt {
        smash(shared, me, &strike.victim);
        done.smashed = true;
    }
    done
}

/// An enchanted weapon's blue sparks.
fn sparkle(shared: &Shared, entity_id: i32, at: V3) {
    use titan_protocol::packets::play::Animate;
    shared.players.broadcast_near(frame(&Animate { entity_id, action: Animate::MAGIC_CRITICAL_HIT }), at.0.floor() as i32, at.2.floor() as i32);
}

/// What a fall adds to a mace's blow: four a block for the first three, two for the next five,
/// and one after that, with `density` more for each (`MaceItem.getAttackDamageBonus`).
fn smash_damage(fell: f64, density: f64) -> f32 {
    let fall = if fell <= 3.0 {
        4.0 * fell
    } else if fell <= 8.0 {
        12.0 + 2.0 * (fell - 3.0)
    } else {
        22.0 + fell - 8.0
    };
    (fall + density * fell) as f32
}

/// A mace came down on somebody: it stops the fall, and throws whoever stands round them.
fn smash(shared: &Shared, me: &Being, struck: &Being) {
    let grounded = match struck.who {
        Who::Player => struck.goes.on_ground,
        _ => shared.mobs.on_ground(struck.id),
    };
    shared.players.fling(me.uuid, (me.goes.speed.0, 0.01, me.goes.speed.2));
    let sound = match (grounded, me.goes.fell > 5.0) {
        (false, _) => "item.mace.smash_air",
        (true, false) => "item.mace.smash_ground",
        (true, true) => "item.mace.smash_ground_heavy",
    };
    crate::sounds::play(shared, sound, sound_source::PLAYERS, me.pos, 1.0, 1.0);
    let at = struck.pos;
    let ground = (at.0.floor() as i32, (at.1 - 0.2).floor() as i32, at.2.floor() as i32);
    shared.players.broadcast_near(frame(&LevelEvent { event: 2013, pos: ground, data: 750 }), ground.0, ground.2);
    let power = |p: V3| {
        let d = (p.0 - at.0, p.1 - at.1, p.2 - at.2);
        let far = (d.0 * d.0 + d.1 * d.1 + d.2 * d.2).sqrt();
        let hard = (3.5 - far) * 0.7 * if me.goes.fell > 5.0 { 2.0 } else { 1.0 };
        (hard > 0.0 && far > 1.0e-4).then(|| (d.0 / far * hard, d.2 / far * hard))
    };
    let allied = |b: &Being| shared.scoreboard.team_of(&me.holder()).is_some_and(|t| shared.scoreboard.team_of(&b.holder()).is_some_and(|o| o.0 == t.0));
    for m in shared.mobs.seen() {
        if m.id == struck.id || m.owner == Some(me.uuid) {
            continue;
        }
        if let Some((x, z)) = power(m.pos).filter(|_| !allied(&select::creature(m.clone(), shared.dim))) {
            shared.mobs.fling(m.id, (x, 0.7, z));
        }
    }
    for p in select::everyone(shared) {
        if p.dim != shared.dim || p.id == struck.id || p.id == me.id || p.mode == 3 || (p.mode == 1 && p.goes.flying) || allied(&p) {
            continue;
        }
        if let Some((x, z)) = power(p.pos) {
            let keeps = 1.0 - shared.players.attribute(p.uuid, "knockback_resistance");
            shared.players.fling(p.uuid, (p.goes.speed.0 + x * keeps, p.goes.speed.1 + 0.7, p.goes.speed.2 + z * keeps));
        }
    }
}

/// A sword's sweep (`Player.doSweepAttack`): whatever lives within a block across and a quarter up
/// or down of the one struck, and within three blocks of the player, takes one plus the sweeping
/// edge share of the blow, weakened as the swing was, and a push of 0.4. Their own pets are spared.
pub fn sweep_round(shared: &Shared, slot: &PlayerSlot<'_>, struck: i32, base: f32, weapon: &Stack, recovered: f32) {
    let Some(me) = select::player_of(shared, slot.uuid()) else { return };
    let body = shared.mobs.body_of(struck).or_else(|| shared.players.target_by_entity(struck).map(|(_, at)| (at, 0.6, 1.8)));
    let Some((at, width, height)) = body else { return };
    let half = width / 2.0 + 1.0;
    let (lo, hi) = ((at.0 - half, at.1 - 0.25, at.2 - half), (at.0 + half, at.1 + height + 0.25, at.2 + half));
    let damage = 1.0 + slot.attribute("sweeping_damage_ratio") as f32 * base;
    let near = |p: V3| (p.0 - me.pos.0).powi(2) + (p.1 - me.pos.1).powi(2) + (p.2 - me.pos.2).powi(2) < 9.0;
    let enchanted = |victim: Being| Strike { cause: "player_attack", victim, by: Some(me.clone()), direct: None, weapon }.weigh(shared, "damage", f64::from(damage)) as f32 * recovered;
    for (id, pos) in shared.mobs.touching(lo, hi) {
        if id != struck && near(pos) && !shared.mobs.owned_by(id, slot.uuid()) && !crate::java::touched(shared, slot.uuid(), id, true, false) {
            if let Some(victim) = powers::being(shared, id) {
                shared.mobs.attack_with(shared, me.pos, (slot.uuid(), slot.entity_id()), id, enchanted(victim), weapon, 0.0, 0.4);
            }
        }
    }
    if shared.rules.on(crate::gamerules::rule::PVP) {
        for (uuid, pos) in shared.players.targets() {
            let inside = pos.0 + 0.3 > lo.0 && pos.0 - 0.3 < hi.0 && pos.2 + 0.3 > lo.2 && pos.2 - 0.3 < hi.2 && pos.1 + 1.8 > lo.1 && pos.1 < hi.1;
            if uuid == slot.uuid() || !inside || !near(pos) || shared.players.entity_id_of(uuid) == Some(struck) || !may_strike(shared, slot.name(), uuid) {
                continue;
            }
            let Some(victim) = select::player_of(shared, uuid) else { continue };
            let raw = if crate::enchant::on(weapon).is_empty() { Vec::new() } else { weapon.to_raw() };
            shared.players.strike(uuid, Blow { amount: enchanted(victim), cause: "player_attack", by: slot.entity_id(), striker: Some(Box::new(me.clone())), push: Some(player_push((pos.0 - me.pos.0, pos.2 - me.pos.2), 0.4, Some(me.rot.0))), weapon: raw, ..Blow::default() });
        }
    }
    // The sweep's arc, a block in front of them at waist height.
    let yaw = f64::from(slot.rotation().0).to_radians();
    let (dx, dz) = (-yaw.sin(), yaw.cos());
    crate::particles::show(shared, "sweep_attack", (me.pos.0 + dx, me.pos.1 + 0.9, me.pos.2 + dz), (dx as f32, 0.0, dz as f32), 0.0, 0);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mace_hits_harder_the_further_the_fall() {
        assert_eq!((smash_damage(2.0, 0.0), smash_damage(3.0, 0.0), smash_damage(8.0, 0.0), smash_damage(20.0, 0.0)), (8.0, 12.0, 22.0, 34.0));
        // Density five is worth three more for each block.
        assert_eq!(smash_damage(10.0, 3.0), 54.0);
    }

    #[test]
    fn a_further_push_halves_the_first() {
        assert_eq!(player_push((2.0, 0.0), 0.0, None), (1.0, 0.0));
        // The further push goes the way they face: here south, at somebody to the east.
        let (x, z) = player_push((2.0, 0.0), 1.0, Some(0.0));
        assert!((x - 0.5).abs() < 1e-9 && (z - 2.5).abs() < 1e-9);
        let (x, _) = player_push((2.0, 0.0), 1.0, None);
        assert!((x * 0.4 - 1.2).abs() < 1e-9);
    }
}
