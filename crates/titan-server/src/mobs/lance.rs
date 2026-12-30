//! Creatures with a spear in hand: they come on, lower it, run at whoever they are after, go by,
//! turn and run again, and make off a little way once they tire of holding it out
//! (`SpearUseGoal`, and a piglin's `SpearAttack`).

use std::collections::HashMap;

use titan_protocol::packets::play::{DataEntry, EntityEvent, SetEntityData};
use uuid::Uuid;

use super::{Kind, LIVING_FLAGS, Mob, Rng, Style, cell, foes, spot_by};
use crate::arrows::meets;
use crate::players::frame;
use crate::state::Shared;
use crate::weapons::{Spear, When, mob_reach, spear};

type Spot = (f64, f64, f64);

/// How far it comes before it lowers its spear.
const NEAR: f64 = 10.0;
/// How near it runs before it goes by.
const PAST: f64 = 2.0;
/// The longest it makes off for.
const FLEES: u32 = 100;

/// One charge.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Lance {
    /// How long the spear has been down, and how long it stays so (0 before the charge).
    down: i32,
    lasts: i32,
    /// How long it has been making off, once the spear is up again.
    flees: u32,
    away: Option<Spot>,
    /// Where it and its quarry were a tick ago, and for how long it has stood still.
    was: Option<(Spot, Spot)>,
    stood: u32,
    /// Whom it struck, by entity id, and how far into the charge.
    struck: Vec<(i32, i32)>,
}

/// Whom a spear ran into, for what comes of it once the creatures are let go of.
#[derive(Default)]
pub(super) struct Hits {
    pub creatures: Vec<super::Blow>,
    pub players: Vec<(Uuid, crate::players::Blow)>,
    /// Those thrown off what they ride, by entity id.
    pub unseated: Vec<(i32, Option<Uuid>)>,
}

/// Where a rider that is after somebody has what it rides go.
pub(super) struct Orders {
    pub target: Option<(f64, f64)>,
    pub high: f64,
    pub pace: Option<f64>,
    pub strafe: Option<(f64, f64, f64)>,
}

/// What each creature carrying another is told by the one who steers it (the first; the slimes
/// steer nothing). Those without orders go where they like, but strike nobody.
pub(super) fn orders(list: &[Mob]) -> HashMap<i32, Option<Orders>> {
    let mut all = HashMap::new();
    for m in list.iter().filter(|m| m.dead == 0 && !m.kind.hops()) {
        if let Some(mount) = m.mount {
            all.entry(mount).or_insert_with(|| m.hunting.then_some(Orders { target: m.target, high: m.high, pace: m.view.speed_mod, strafe: m.view.strafe }));
        }
    }
    all
}

/// Whether a kind runs at others with a spear, given one.
fn runs(kind: Kind) -> bool {
    matches!(kind, Kind::Zombie | Kind::Husk | Kind::ZombieVillager | Kind::ZombifiedPiglin | Kind::Piglin)
}

/// The spear it runs at others with, if it has one.
pub(super) fn held(m: &Mob) -> Option<Spear> {
    if !runs(m.kind) {
        return None;
    }
    spear(&m.held()?.stack())
}

/// How much faster what it rides goes for a charge (`chargeSpeedModifier`).
fn hurry(mount: Option<Kind>) -> f64 {
    match mount {
        Some(Kind::CamelHusk) => 4.0,
        Some(Kind::ZombieHorse) => 1.4,
        _ => 1.0,
    }
}

fn lowered(shared: &Shared, m: &Mob, down: bool) {
    shared.players.broadcast_near(frame(&SetEntityData { entity_id: m.id, entries: vec![DataEntry::Byte(LIVING_FLAGS, u8::from(down))] }), cell(m.pos.0), cell(m.pos.2));
}

/// Nobody left to run at, or no spear to do it with.
pub(super) fn gives_up(shared: &Shared, m: &mut Mob) {
    if m.view.lance.take().is_some_and(|l| l.lasts > l.down) {
        lowered(shared, m, false);
    }
}

/// A spot between so far and so far from where it is, away from its quarry.
fn off(shared: &Shared, m: &Mob, from: Spot, (least, most): (f64, f64), rng: &mut Rng) -> Option<Spot> {
    if most <= 0.0 {
        return None;
    }
    let way = (m.pos.0 - from.0, m.pos.2 - from.2);
    let far = |s: Spot| (s.0 - m.pos.0).hypot(s.2 - m.pos.2);
    // (The last of a few that is far enough, else the best there was.)
    let mut found = None;
    for _ in 0..4 {
        let spot = spot_by(shared, m, (most.ceil() as i32, 7), way, std::f64::consts::FRAC_PI_2, rng);
        found = spot.or(found);
        if found.is_some_and(|s| far(s) >= least) {
            break;
        }
    }
    found
}

/// A tick of it, after somebody at `p` whose eyes are `eye` up.
pub(super) fn charges(shared: &Shared, m: &mut Mob, s: &Spear, p: Spot, mount: Option<Kind>, rng: &mut Rng) {
    let mut l = m.view.lance.take().unwrap_or_default();
    let d2 = (p.0 - m.pos.0).powi(2) + (p.1 - m.pos.1).powi(2) + (p.2 - m.pos.2).powi(2);
    let (far, wide) = (d2.sqrt(), if m.mount.is_some() { 2.0 } else { 0.0 });
    m.view.speed_mod = Some(hurry(mount));
    let moved = l.was.map_or(1.0, |w| (m.pos.0 - w.0.0).hypot(m.pos.2 - w.0.2));
    l.stood = if moved < 0.01 { l.stood + 1 } else { 0 };
    if l.lasts == 0 {
        if far > NEAR {
            m.target = Some((p.0, p.2));
            m.view.lance = Some(l);
            return;
        }
        l.lasts = s.delay + s.hurts.as_ref().map_or(0, |w: &When| w.ticks);
        lowered(shared, m, true);
    }
    if l.down < l.lasts {
        l.down += 1;
        if l.down >= l.lasts {
            lowered(shared, m, false);
            l.away = off(shared, m, p, ((9.0 + wide - far).max(0.0), (11.0 + wide - far).max(1.0)), rng);
            l.flees = 1;
        }
    }
    if l.flees > 0 {
        l.flees += 1;
        if l.flees > FLEES {
            return;
        }
    }
    let there = |a: Spot| (a.0 - m.pos.0).hypot(a.2 - m.pos.2) < 1.0;
    let stuck = l.stood > 20;
    if let Some(a) = l.away {
        (m.target, m.high) = (Some((a.0, a.2)), a.1);
        if there(a) || stuck {
            if l.flees > 0 {
                return;
            }
            (l.away, l.stood) = (None, 0);
        }
    } else {
        m.target = Some((p.0, p.2));
        if far < PAST || stuck {
            (l.away, l.stood) = (off(shared, m, p, (6.0 + wide - far, 7.0 + wide - far), rng), 0);
        }
    }
    m.view.lance = Some(l);
}

/// What its spear meets as it goes (`KineticWeapon.damageEntities`): `p` is where its quarry is
/// and `eyes` how high up it looks at them.
pub(super) fn meets_with(shared: &Shared, m: &mut Mob, s: &Spear, quarry: (i32, Spot, f64), bodies: &[(i32, Spot, Kind)], targets: &[(Uuid, Spot)], hits: &mut Hits) {
    let (whose, p, eye) = quarry;
    let Some(mut l) = m.view.lance.take() else { return };
    let (before, here) = (l.was.replace((m.pos, p)), m.pos);
    let ticks = l.down - s.delay;
    let (Some(before), true) = (before, l.down < l.lasts && ticks >= 0) else {
        m.view.lance = Some(l);
        return;
    };
    let from = (here.0, here.1 + m.kind.attr().eye, here.2);
    let to = (p.0 - from.0, p.1 + eye - from.1, p.2 - from.2);
    let long = (to.0 * to.0 + to.1 * to.1 + to.2 * to.2).sqrt().max(1e-6);
    let gaze = (to.0 / long, to.1 / long, to.2 / long);
    // It looks at its quarry, but goes the way its body is turned: a rider's is turned as it looks.
    let level = (1.0 - gaze.1 * gaze.1).max(0.0).sqrt();
    let turned = f64::from(m.yaw).to_radians();
    let way = if m.mount.is_some() { gaze } else { (-turned.sin() * level, gaze.1, turned.cos() * level) };
    let along = |a: Spot, b: Spot| (way.0 * (b.0 - a.0) + way.1 * (b.1 - a.1) + way.2 * (b.2 - a.2)) * 20.0;
    let speed = along(before.0, here);
    let weapon = m.held().map(super::Piece::stack).unwrap_or_default();
    let (least, most, margin) = mob_reach(&weapon).unwrap_or((0.0, 3.0, 0.0));
    let line = (gaze.0 * most, gaze.1 * most, gaze.2 * most);
    let wall = crate::arrows::blocked(shared, from, line).map_or(1.0, |b| b.0);
    let touched = |at: Spot, (wide, tall): (f64, f64)| {
        let half = wide / 2.0 + margin;
        meets(from, line, (at.0 - half, at.1 - margin, at.2 - half), (at.0 + half, at.1 + tall + margin, at.2 + half)).is_some_and(|t| t <= wall && t * most >= least - margin)
    };
    let creatures = bodies.iter().filter(|b| b.0 != m.id && Some(b.0) != m.mount && touched(b.1, (b.2.attr().width, b.2.attr().height))).map(|b| (b.0, None, b.1));
    let players = targets.iter().filter(|t| touched(t.1, (0.6, 1.8))).filter_map(|t| Some((shared.players.entity_id_of(t.0)?, Some(t.0), t.1)));
    let met: Vec<(i32, Option<Uuid>, Spot)> = creatures.chain(players).collect();
    let base = m.marks.attack.map_or_else(|| if let Style::Melee(d) = m.style() { d } else { 2.0 }, |own| own as f32) + super::might(m);
    let cause = crate::uses::says(&weapon, "damage_type").and_then(|t| crate::powers::harm_named(t.as_str()?)).unwrap_or("mob_attack");
    let enchanted = m.enchanted_weapon();
    let mut struck = false;
    for (id, player, at) in met {
        if l.struck.iter().any(|x| x.0 == id && l.down - x.1 < s.rests) {
            continue;
        }
        l.struck.retain(|x| x.0 != id);
        l.struck.push((id, l.down));
        let closing = (speed - if id == whose { along(before.1, p) } else { 0.0 }).max(0.0);
        // (Creatures need a fifth of the speed.)
        let now = |w: &Option<When>| w.as_ref().is_some_and(|w| w.holds(ticks, speed * 5.0, closing * 5.0));
        let (unseats, throws, hurts) = (now(&s.unseats), now(&s.throws), now(&s.hurts));
        struck |= unseats || throws || hurts;
        if unseats {
            hits.unseated.push((id, player));
        }
        if !hurts {
            continue;
        }
        let damage = base + (closing * s.harm).floor() as f32;
        let Some(player) = player else {
            hits.creatures.push((id, damage, here, (cause, Some(m.id))));
            continue;
        };
        let (dx, dz) = (at.0 - here.0, at.2 - here.2);
        let (across, much) = (dx.hypot(dz).max(0.01), if throws { 2.0 } else { 1.0 });
        hits.players.push((player, crate::players::Blow {
            amount: shared.rules.monster_damage(damage),
            cause,
            by: m.id,
            push: Some((dx / across * much, dz / across * much)),
            unweighed: enchanted.is_some().then_some(damage),
            weapon: enchanted.as_ref().map(|w| w.to_raw()).unwrap_or_default(),
            ..Default::default()
        }));
    }
    if struck {
        shared.players.broadcast_near(frame(&EntityEvent { entity_id: m.id, event: 2 }), cell(here.0), cell(here.2));
    }
    m.view.lance = Some(l);
}

/// How far across it strikes from its body's edge, and from how near it cannot
/// (`Mob.isWithinMeleeAttackRange`).
pub(super) fn grasp(m: &Mob) -> (f64, f64) {
    m.held().and_then(|g| mob_reach(&g.stack())).map_or(((2.04f64).sqrt() - 0.6, 0.0), |(least, most, _)| (most, least))
}

/// Whether a creature at this height and so far off across is within its grasp.
pub(super) fn grasps(m: &Mob, at: Spot, (wide, tall): (f64, f64)) -> bool {
    let a = m.kind.attr();
    let (most, least) = grasp(m);
    let touches = |reach: f64| {
        let reach = a.width / 2.0 + reach + wide / 2.0;
        (at.0 - m.pos.0).abs() < reach && (at.2 - m.pos.2).abs() < reach && at.1 < m.pos.1 + a.height && m.pos.1 < at.1 + tall
    };
    touches(most) && !(least > 0.0 && touches(least))
}

/// How high up a quarry's eyes are.
pub(super) fn eyes_of(quarry: Option<&foes::Quarry>) -> f64 {
    quarry.map_or(1.62, |q| q.kind.attr().eye)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_zombie_with_a_spear_charges_goes_by_and_its_horse_goes_where_it_says() {
        for mounted in [false, true] {
            let shared = super::super::tests::flat_with_a_player();
            let who = Uuid::from_u128(1);
            shared.players.set_game_mode_for_tests(who, 0);
            let say = |line: &str| crate::script::tests::say(&shared, line);
            say("summon zombie 20.5 -60 12.0 {Tags:[z],PersistenceRequired:1b,equipment:{mainhand:{id:iron_spear},head:{id:stone}}}").unwrap();
            if mounted {
                say("summon zombie_horse 20.5 -60 12.0 {Tags:[h],PersistenceRequired:1b,equipment:{head:{id:stone},body:{id:iron_horse_armor}}}").unwrap();
                say("ride @e[tag=z,limit=1] mount @e[tag=h,limit=1]").unwrap();
            }
            let id = crate::script::select::others(&shared, Some("zombie"))[0].id;
            let (mut lowered, mut by, mut hurt_at, mut near, mut far) = (false, false, None, f64::MAX, 0.0f64);
            for t in 0..400 {
                shared.mobs.tick(&shared, t);
                let (pos, down, away) = shared.mobs.with(id, |m| (m.pos, m.view.lance.as_ref().is_some_and(|l| l.lasts > 0), m.view.lance.as_ref().is_some_and(|l| l.away.is_some()))).unwrap();
                let d = (pos.0 - 12.0).hypot(pos.2 - 12.0);
                lowered |= down;
                near = near.min(d);
                if away {
                    by = true;
                    far = far.max(d);
                }
                if let (Some(blow), None) = (shared.players.take_blow(who), &hurt_at) {
                    hurt_at = Some((d, blow.cause, blow.amount));
                }
            }
            assert!(lowered && by && near < 3.0, "mounted {mounted}: {lowered} {by} {near}");
            assert!(far > 4.0, "it goes by, and turns: {far}");
            assert!(hurt_at.is_some_and(|(d, cause, much)| d < 3.5 && cause == "spear" && much >= 5.0), "mounted {mounted}: {hurt_at:?}");
        }
    }
}
