//! Creatures that fight creatures, by the goals the game gives each: whom a monster goes for
//! when no player is about (`NearestAttackableTargetGoal`), how it turns on whatever hurt it
//! and calls its kind to help (`HurtByTargetGoal`), and which creatures run from harm
//! instead (`PanicGoal`).

use std::collections::HashSet;

use uuid::Uuid;

use super::{ANGRY_TICKS, Kind, Mob, Rng, View, cell, dark_here, in_sight, water_at};
use crate::state::Shared;

/// A creature about: its id, where it is, and what.
type Body = (i32, Spot, Kind);
/// Whether one kind comes to another's help.
type Kin = fn(Kind, Kind) -> bool;

type Spot = (f64, f64, f64);
/// Where the living creatures are: id, place and kind.
pub(super) type Bodies = [(i32, Spot, Kind)];

/// How long (in ticks) one is remembered unseen: one it chose, and one that hurt it.
const UNSEEN: u16 = 60;
const UNSEEN_HURT: u16 = 300;

/// Who hurt a creature: a player, or another creature.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum By {
    Player(Uuid),
    Creature(i32, Kind, Uuid),
}

/// The creature one is after now.
#[derive(Clone, Copy)]
pub(super) struct Quarry {
    pub id: i32,
    pub uuid: Uuid,
    pub at: Spot,
    pub kind: Kind,
}

fn undead_walker(kind: Kind) -> bool {
    matches!(kind, Kind::Zombie | Kind::Husk | Kind::ZombieVillager | Kind::Drowned)
}

/// The skeletons, whatever they hold.
pub(super) fn archer(kind: Kind) -> bool {
    matches!(kind, Kind::Skeleton | Kind::Stray | Kind::Bogged | Kind::Parched | Kind::WitherSkeleton)
}

fn piglin(kind: Kind) -> bool {
    matches!(kind, Kind::Piglin | Kind::PiglinBrute)
}

/// Whether one turns on a creature of kind `by` that hurt it.
fn turns_on(m: &Mob, by: Kind) -> bool {
    match m.kind {
        Kind::Drowned | Kind::Shulker => by != m.kind,
        kind if kind.raider() => !by.raider(),
        kind if piglin(kind) => !piglin(by) && !(m.baby > 0),
        Kind::Hoglin | Kind::Zoglin => by != m.kind && m.baby == 0,
        Kind::ZombifiedPiglin | Kind::Frostbite | Kind::Blaze | Kind::Creeper | Kind::Enderman | Kind::Endermite | Kind::Silverfish | Kind::Spider | Kind::CaveSpider | Kind::Wither | Kind::Wolf | Kind::Bee | Kind::PolarBear | Kind::IronGolem => true,
        Kind::Dolphin => m.baby == 0 && !matches!(by, Kind::Guardian | Kind::ElderGuardian),
        Kind::Rabbit => super::ways::killer(m),
        kind => undead_walker(kind) || archer(kind),
    }
}

/// Whether harm of this kind makes one run about.
fn panics(shared: &Shared, m: &Mob, cause: &str) -> bool {
    match m.kind {
        // (Grown ones run only from fire, lava and the like.)
        Kind::Wolf => crate::powers::harm_is(shared, cause, "panic_environmental_causes"),
        Kind::PolarBear if m.baby == 0 => crate::powers::harm_is(shared, cause, "panic_environmental_causes"),
        Kind::PolarBear => crate::powers::harm_is(shared, cause, "panic_causes"),
        Kind::IronGolem | Kind::SnowGolem | Kind::Bat | Kind::Dolphin | Kind::Axolotl | Kind::Ocelot | Kind::Giant => false,
        Kind::Villager => true,
        kind if kind.hostile() || kind.neutral() => false,
        _ => crate::powers::harm_is(shared, cause, "panic_causes"),
    }
}

/// Hurt by a creature, or by nobody: it turns on it, or runs, or takes no notice.
pub(super) fn struck(shared: &Shared, m: &mut Mob, by: Option<By>, cause: &str) {
    if let Some(By::Creature(id, kind, uuid)) = by {
        if turns_on(m, kind) {
            // (A cub runs, and leaves it to the grown ones.)
            if !(m.kind == Kind::PolarBear && m.baby > 0) {
                goes_for(m, id, uuid, true);
                return;
            }
        }
    }
    if panics(shared, m, cause) {
        // For as long as the game remembers the blow (two seconds), from spot to spot near it.
        m.panic = 40;
        m.target = None;
        m.path.clear();
        m.wait = 0;
    }
}

fn goes_for(m: &mut Mob, id: i32, uuid: Uuid, hurt: bool) {
    (m.view.foe, m.view.foe_uuid, m.view.foe_hurt) = (Some(id), uuid, hurt);
    (m.prey, m.unseen, m.view.grudge) = (None, 0, None);
    if (m.kind.neutral() || m.kind == Kind::Dolphin) && !m.tamed {
        m.angry = ANGRY_TICKS;
    }
}

/// How far across a creature calls its own kind when hurt, and which others heed it.
fn heeded(m: &Mob) -> Option<(f64, f64, Kin)> {
    let follow = m.kind.attr().follow;
    match m.kind {
        // (The other undead are zombies too, and answer a zombie; it does not answer them.)
        Kind::Zombie => Some((follow, 10.0, |_, other| undead_walker(other))),
        Kind::Husk | Kind::ZombieVillager | Kind::Drowned | Kind::Frostbite | Kind::Blaze | Kind::Endermite | Kind::Silverfish | Kind::Evoker | Kind::Illusioner | Kind::Pillager | Kind::Vindicator | Kind::Ravager | Kind::Vex | Kind::Shulker => Some((follow, 10.0, |me, other| me == other)),
        kind if piglin(kind) => Some((16.0, 16.0, |_, other| piglin(other))),
        Kind::Hoglin if m.baby == 0 => Some((16.0, 16.0, |me, other| me == other)),
        Kind::Dolphin if m.baby == 0 => Some((follow, 10.0, |me, other| me == other)),
        Kind::Rabbit if super::ways::killer(m) => Some((follow, 10.0, |me, other| me == other)),
        Kind::PolarBear if m.baby > 0 => Some((follow, 10.0, |me, other| me == other)),
        _ => None,
    }
}

/// One was hurt: those of its kind near it with nobody to go for go for whoever did it.
pub(super) fn rally(shared: &Shared, list: &mut [Mob], id: i32, by: By, rng: &mut Rng) {
    if matches!(by, By::Player(_)) && shared.rules.on(crate::gamerules::rule::UNIVERSAL_ANGER) {
        return;
    }
    let Some(m) = list.iter().find(|m| m.id == id) else { return };
    if matches!(by, By::Creature(_, kind, _) if !turns_on(m, kind)) {
        return;
    }
    // Piglins that hoglins outnumber keep away from them a while instead (`broadcastRetreat`).
    if let (Kind::Piglin, 0, By::Creature(hoglin, Kind::Hoglin, _)) = (m.kind, m.baby, by) {
        let at = m.pos;
        if outnumbered(list, at) {
            for o in list.iter_mut().filter(|o| o.kind == Kind::Piglin && o.dead == 0 && o.baby == 0 && d3(o.pos, at) <= 256.0) {
                forget(o);
                o.target = None;
                o.view.shun = Some((hoglin, 100 + (rng.next() % 301) as u32));
                o.view.hunted = Some(rest(rng));
            }
            return;
        }
    }
    let Some((across, up, heeds)) = heeded(m) else { return };
    let (at, kind) = (m.pos, m.kind);
    for o in list.iter_mut() {
        if o.id == id || o.dead > 0 || !heeds(kind, o.kind) || o.prey.is_some() || o.view.foe.is_some() || (piglin(o.kind) || matches!(o.kind, Kind::Hoglin | Kind::PolarBear | Kind::Dolphin)) && o.baby > 0 || o.kind == Kind::Rabbit && !super::ways::killer(o) {
            continue;
        }
        if (o.pos.0 - at.0).abs() > across || (o.pos.2 - at.2).abs() > across || (o.pos.1 - at.1).abs() > up {
            continue;
        }
        match by {
            By::Player(who) => {
                (o.prey, o.unseen) = (Some(who), 0);
                if piglin(o.kind) || matches!(o.kind, Kind::PolarBear | Kind::Dolphin) {
                    (o.angry, o.view.grudge) = (ANGRY_TICKS, Some(who));
                }
            }
            By::Creature(foe, _, uuid) if foe != o.id => goes_for(o, foe, uuid, false),
            By::Creature(..) => {}
        }
    }
}

/// Whether a kind of creature goes for another of its own accord: how readily (less is sooner),
/// and whether it has to see it. `child`: the other is not grown up.
fn hunts(m: &Mob, other: Kind, child: bool) -> Option<(u8, bool)> {
    let folk = matches!(other, Kind::Villager | Kind::WanderingTrader);
    let golem = other == Kind::IronGolem;
    let hatchling = other == Kind::Turtle && child;
    match m.kind {
        Kind::Drowned if other == Kind::Axolotl => Some((3, true)),
        Kind::Rabbit => (super::ways::killer(m) && other == Kind::Wolf).then_some((3, true)),
        kind if undead_walker(kind) || kind == Kind::Frostbite => match () {
            _ if folk => Some((3, false)),
            _ if golem => Some((3, true)),
            _ => hatchling.then_some((5, true)),
        },
        Kind::WitherSkeleton if piglin(other) => Some((3, true)),
        kind if archer(kind) => (golem || hatchling).then_some((3, true)),
        Kind::Spider | Kind::CaveSpider | Kind::Slime | Kind::MagmaCube => golem.then_some((3, true)),
        Kind::Pillager => (folk || golem).then_some((3, golem)),
        Kind::Vindicator if folk || golem => Some((3, true)),
        // (Johnny goes for anything but his own.)
        Kind::Vindicator => (m.view.habit.johnny && !illager(other)).then_some((4, true)),
        Kind::Evoker | Kind::Illusioner => (folk || golem).then_some((3, false)),
        Kind::Ravager => (golem || folk && !child).then_some((4, true)),
        Kind::Guardian | Kind::ElderGuardian => matches!(other, Kind::Squid | Kind::GlowSquid | Kind::Axolotl).then_some((1, true)),
        Kind::Enderman => (other == Kind::Endermite).then_some((3, true)),
        // (Withered things are what a piglin hates most.)
        Kind::Piglin | Kind::PiglinBrute if m.baby == 0 => matches!(other, Kind::WitherSkeleton | Kind::Wither).then_some((1, true)),
        Kind::Zoglin if m.baby == 0 => (!matches!(other, Kind::Zoglin | Kind::Creeper)).then_some((3, true)),
        _ => None,
    }
}

fn illager(kind: Kind) -> bool {
    matches!(kind, Kind::Vindicator | Kind::Evoker | Kind::Illusioner | Kind::Pillager)
}

/// Whether a kind ever goes for creatures of its own accord.
fn hunter(kind: Kind) -> bool {
    undead_walker(kind) || archer(kind) || piglin(kind) || matches!(kind, Kind::Rabbit | Kind::Frostbite | Kind::Spider | Kind::CaveSpider | Kind::Slime | Kind::MagmaCube | Kind::Pillager | Kind::Vindicator | Kind::Evoker | Kind::Illusioner | Kind::Ravager | Kind::Guardian | Kind::ElderGuardian | Kind::Enderman | Kind::Zoglin)
}

fn d3(a: Spot, b: Spot) -> f64 {
    (a.0 - b.0).powi(2) + (a.1 - b.1).powi(2) + (a.2 - b.2).powi(2)
}

fn sees(shared: &Shared, m: &Mob, at: Spot, kind: Kind) -> bool {
    m.kind.senses_unseen() || in_sight(shared, (m.pos.0, m.pos.1 + m.kind.attr().eye, m.pos.2), (at.0, at.1 + kind.attr().eye, at.2))
}

/// The creature one is after already, if it still is: there, within range, and seen not too long ago.
pub(super) fn kept(shared: &Shared, m: &mut Mob, bodies: &Bodies, young: &HashSet<i32>, ticks: i64, rng: &mut Rng) -> Option<Quarry> {
    let id = m.view.foe?;
    let range = m.kind.attr().follow.max(8.0);
    let found = bodies.iter().find(|b| b.0 == id).filter(|b| d3(b.1, m.pos) <= range * range);
    if let Some(&(id, at, kind)) = found {
        let heed = m.view.foe_hurt || hunts(m, kind, young.contains(&id)).is_none_or(|h| h.1);
        if heed && (ticks + i64::from(m.id)).rem_euclid(5) == 0 {
            m.unseen = if sees(shared, m, at, kind) { 0 } else { m.unseen + 5 };
        }
        let bored = matches!(m.kind, Kind::Spider | Kind::CaveSpider) && rng.next() % 100 == 0 && !dark_here(shared, m);
        if m.unseen <= if m.view.foe_hurt { UNSEEN_HURT } else { UNSEEN } && !bored {
            return Some(Quarry { id, uuid: m.view.foe_uuid, at, kind });
        }
    }
    forget(m);
    None
}

/// It leaves the creature it was after alone.
pub(super) fn forget(m: &mut Mob) {
    if m.view.foe.take().is_some() && (m.kind.neutral() || m.kind == Kind::Dolphin) && m.prey.is_none() && m.view.grudge.is_none() {
        m.angry = 0;
    }
    m.view.foe_hurt = false;
}

/// Now and then one with nobody to go for looks about for a creature it hunts, the nearest first.
pub(super) fn look(shared: &Shared, m: &mut Mob, bodies: &Bodies, young: &HashSet<i32>, rng: &mut Rng) -> Option<Quarry> {
    if !hunter(m.kind) || rng.next() % 10 != 0 {
        return None;
    }
    if matches!(m.kind, Kind::Spider | Kind::CaveSpider) && !dark_here(shared, m) {
        return None;
    }
    let range = m.kind.attr().follow.max(8.0);
    let mut near: Vec<(u8, f64, bool, &Body)> = bodies
        .iter()
        .filter(|b| b.0 != m.id)
        .filter_map(|b| {
            let far = d3(b.1, m.pos);
            if far > range * range {
                return None;
            }
            let (order, see) = hunts(m, b.2, young.contains(&b.0))?;
            Some((order, far, see, b))
        })
        .collect();
    near.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
    let guardian = matches!(m.kind, Kind::Guardian | Kind::ElderGuardian);
    // (Hatchlings are safe in the water; a guardian leaves be what is right beside it.)
    let fits = |&(_, far, see, b): &(u8, f64, bool, &(i32, Spot, Kind))| (b.2 != Kind::Turtle || !water_at(shared, cell(b.1.0), cell(b.1.1 + 0.1), cell(b.1.2))) && (!guardian || far > 9.0) && (!see || sees(shared, m, b.1, b.2));
    let &(id, at, kind) = near.into_iter().find(fits)?.3;
    goes_for(m, id, Uuid::nil(), false);
    Some(Quarry { id, uuid: Uuid::nil(), at, kind })
}

/// Piglins that have not hunted for a while go for a hoglin together (`StartHuntingHoglin`);
/// those of a bastion never do. Asked once a second.
pub(super) fn hunt(shared: &Shared, list: &mut [Mob], rng: &mut Rng) {
    let grown = |m: &Mob, kind: Kind| m.kind == kind && m.dead == 0 && m.baby == 0;
    for i in 0..list.len() {
        if let Some((hoglin, left)) = list[i].view.shun {
            let enough = !outnumbered(list, list[i].pos);
            list[i].view.shun = (left > 20 && !enough).then(|| (hoglin, left - 20));
        }
    }
    let mut start: Option<(i32, Spot, i32, Uuid)> = None;
    for i in 0..list.len() {
        if !grown(&list[i], Kind::Piglin) || list[i].home.is_some() {
            continue;
        }
        // (A new one waits before its first.)
        let left = list[i].view.hunted.map_or_else(|| rest(rng), |left| left.saturating_sub(20));
        list[i].view.hunted = Some(left);
        let m = &list[i];
        if start.is_some() || left > 0 || m.view.foe.is_some() || m.prey.is_some() || m.admire > 0 {
            continue;
        }
        let near = |o: &Mob| d3(o.pos, m.pos) <= 256.0;
        if list.iter().any(|o| grown(o, Kind::Piglin) && near(o) && o.view.hunted.is_some_and(|l| l > 0)) {
            continue;
        }
        let game = list.iter().filter(|o| grown(o, Kind::Hoglin) && o.home.is_none() && near(o)).min_by(|a, b| d3(a.pos, m.pos).total_cmp(&d3(b.pos, m.pos)));
        start = game.filter(|o| sees(shared, m, o.pos, o.kind)).map(|o| (m.id, m.pos, o.id, o.uuid));
    }
    let Some((_, at, hoglin, uuid)) = start else { return };
    for m in list.iter_mut().filter(|m| grown(m, Kind::Piglin) && m.home.is_none() && d3(m.pos, at) <= 256.0) {
        m.view.hunted = Some(rest(rng));
        if m.prey.is_none() && !m.view.foe_hurt {
            goes_for(m, hoglin, uuid, true);
        }
    }
}

/// Whether there are more grown hoglins about a piglin than grown piglins.
fn outnumbered(list: &[Mob], at: Spot) -> bool {
    let count = |which: fn(Kind) -> bool| list.iter().filter(|o| which(o.kind) && o.dead == 0 && o.baby == 0 && d3(o.pos, at) <= 256.0).count();
    count(|k| k == Kind::Hoglin) > count(piglin)
}

/// How long piglins leave hoglins be: half a minute to two.
fn rest(rng: &mut Rng) -> u32 {
    600 + (rng.next() % 1801) as u32
}

/// Whether a creature is near enough to another to strike it (`isWithinMeleeAttackRange`).
pub(super) fn within(m: &Mob, at: Spot, kind: Kind) -> bool {
    let (a, f) = (m.kind.attr(), kind.attr());
    let reach = a.width / 2.0 + (2.04f64).sqrt() - 0.6 + f.width / 2.0;
    (at.0 - m.pos.0).abs() < reach && (at.2 - m.pos.2).abs() < reach && at.1 < m.pos.1 + a.height && m.pos.1 < at.1 + f.height
}

/// Whether the evoker's own fangs leave a creature be: its fellows.
pub(super) fn fellow(kind: Kind) -> bool {
    kind.raider()
}

impl View {
    /// A player hurt it: no creature is its foe now.
    pub(super) fn drops_foe(&mut self) {
        (self.foe, self.foe_hurt) = (None, false);
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::flat_with_a_player;
    use super::super::{Wound, make};
    use super::*;

    fn put(shared: &Shared, kind: Kind, at: Spot) -> i32 {
        let mut m = make(shared, kind, at, Some((0, 0)), &mut Rng(3));
        m.baby = 0;
        let id = m.id;
        shared.mobs.state().list.push(m);
        id
    }

    fn foe(shared: &Shared, id: i32) -> Option<i32> {
        shared.mobs.with(id, |m| m.view.foe).unwrap()
    }

    fn hit(shared: &Shared, id: i32, by: Option<(Uuid, i32)>, other: Option<i32>, cause: &'static str) {
        let from = shared.mobs.with(id, |m| m.pos).unwrap();
        shared.mobs.wound(shared, id, &Wound { from, by, cause, damage: 1.0, reach: f64::MAX, push: 0.0, weapon: None, direct: None, other });
    }

    #[test]
    fn a_stray_arrow_starts_a_fight_and_kin_join_it() {
        let shared = flat_with_a_player();
        let skeleton = put(&shared, Kind::Skeleton, (4.5, -60.0, 4.5));
        let zombie = put(&shared, Kind::Zombie, (8.5, -60.0, 4.5));
        let husk = put(&shared, Kind::Husk, (9.5, -60.0, 4.5));
        let creeper = put(&shared, Kind::Creeper, (9.5, -60.0, 5.5));
        hit(&shared, zombie, None, Some(skeleton), "arrow");
        assert_eq!(shared.mobs.with(zombie, |m| (m.view.foe, m.view.foe_hurt, m.panic)), Some((Some(skeleton), true, 0)));
        assert_eq!((foe(&shared, husk), foe(&shared, creeper)), (Some(skeleton), None), "a husk answers a zombie");
        // The husk's own cry is for husks alone, and raiders never fall out among themselves.
        let (one, two) = (put(&shared, Kind::Husk, (20.5, -60.0, 4.5)), put(&shared, Kind::Zombie, (21.5, -60.0, 4.5)));
        hit(&shared, one, None, Some(creeper), "mob_attack");
        assert_eq!((foe(&shared, one), foe(&shared, two)), (Some(creeper), None));
        let (pillager, ravager) = (put(&shared, Kind::Pillager, (30.5, -60.0, 4.5)), put(&shared, Kind::Ravager, (33.5, -60.0, 4.5)));
        hit(&shared, ravager, None, Some(pillager), "arrow");
        assert_eq!(foe(&shared, ravager), None);
        // A player's blow lets go of the creature, and calls the rest of its kind.
        let who = (Uuid::from_u128(1), 99);
        let third = put(&shared, Kind::Zombie, (10.5, -60.0, 8.5));
        shared.mobs.with(zombie, |m| m.hurt = 0);
        hit(&shared, zombie, Some(who), None, "player_attack");
        assert_eq!(shared.mobs.with(zombie, |m| (m.view.foe, m.prey)), Some((None, Some(who.0))));
        assert_eq!(shared.mobs.with(third, |m| m.prey), Some(Some(who.0)));
    }

    #[test]
    fn animals_run_from_harm_and_monsters_do_not() {
        let shared = flat_with_a_player();
        for (kind, cause, runs) in [(Kind::Cow, "mob_attack", true), (Kind::Cow, "fall", false), (Kind::Zombie, "on_fire", false), (Kind::Wolf, "on_fire", true), (Kind::Wolf, "arrow", false), (Kind::SnowGolem, "mob_attack", false)] {
            let id = put(&shared, kind, (6.5, -60.0, 6.5));
            hit(&shared, id, None, None, cause);
            assert_eq!(shared.mobs.with(id, |m| m.panic > 0), Some(runs), "{kind:?} hurt by {cause}");
        }
    }

    #[test]
    fn monsters_hunt_whom_the_games_do() {
        let shared = flat_with_a_player();
        shared.set_day_time(18_000);
        let at = |kind: Kind, id: i32| [(id, (10.5, -60.0, 4.5), kind)];
        let finds = |kind: Kind, other: Kind, child: bool| {
            let mut m = make(&shared, kind, (4.5, -60.0, 4.5), Some((0, 0)), &mut Rng(3));
            m.baby = 0;
            let young: HashSet<i32> = child.then_some(-5).into_iter().collect();
            let mut rng = Rng(11);
            (0..400).any(|_| look(&shared, &mut m, &at(other, -5), &young, &mut rng).is_some())
        };
        for (kind, other, child, does) in [
            (Kind::Zombie, Kind::Villager, true, true),
            (Kind::Zombie, Kind::Turtle, true, true),
            (Kind::Zombie, Kind::Turtle, false, false),
            (Kind::Skeleton, Kind::IronGolem, false, true),
            (Kind::Skeleton, Kind::Villager, false, false),
            (Kind::Spider, Kind::IronGolem, false, true),
            (Kind::MagmaCube, Kind::IronGolem, false, true),
            (Kind::Ravager, Kind::Villager, true, false),
            (Kind::Ravager, Kind::Villager, false, true),
            (Kind::Drowned, Kind::Axolotl, false, true),
            (Kind::Enderman, Kind::Endermite, false, true),
            (Kind::Witch, Kind::Villager, false, false),
            (Kind::Creeper, Kind::IronGolem, false, false),
            (Kind::WitherSkeleton, Kind::Piglin, false, true),
        ] {
            assert_eq!(finds(kind, other, child), does, "{kind:?} and {other:?}, child {child}");
        }
    }

    #[test]
    fn piglins_that_hoglins_outnumber_run() {
        let shared = flat_with_a_player();
        let piglin = put(&shared, Kind::Piglin, (3.5, -60.0, 3.5));
        let hoglins = [put(&shared, Kind::Hoglin, (5.5, -60.0, 3.5)), put(&shared, Kind::Hoglin, (6.5, -60.0, 3.5))];
        let mut state = shared.mobs.state();
        let list = &mut state.list;
        rally(&shared, list, piglin, By::Creature(hoglins[0], Kind::Hoglin, Uuid::nil()), &mut Rng(1));
        let bodies: Vec<_> = list.iter().map(|m| (m.id, m.pos, m.kind)).collect();
        assert_eq!(list[0].view.shun.map(|s| s.0), Some(hoglins[0]));
        assert!(list[0].view.foe.is_none() && super::super::dread_of(&list[0], &bodies, &[], &Default::default()).is_some());
        // One of them gone, it is even.
        list.pop();
        hunt(&shared, list, &mut Rng(1));
        assert!(list[0].view.shun.is_none());
    }

    #[test]
    fn piglins_hunt_a_hoglin_together() {
        let shared = flat_with_a_player();
        let ids = [put(&shared, Kind::Piglin, (3.5, -60.0, 3.5)), put(&shared, Kind::Piglin, (5.5, -60.0, 3.5))];
        let hoglin = put(&shared, Kind::Hoglin, (8.5, -60.0, 3.5));
        let mut state = shared.mobs.state();
        let list = &mut state.list;
        hunt(&shared, list, &mut Rng(1));
        assert!(list.iter().all(|m| m.view.foe.is_none()), "those of a structure do not");
        list.iter_mut().for_each(|m| m.home = None);
        hunt(&shared, list, &mut Rng(1));
        assert!(list.iter().all(|m| m.view.foe.is_none()), "nor do new ones for a while");
        list.iter_mut().for_each(|m| m.view.hunted = m.view.hunted.map(|_| 20));
        hunt(&shared, list, &mut Rng(1));
        assert!(list.iter().filter(|m| ids.contains(&m.id)).all(|m| m.view.foe == Some(hoglin) && m.view.hunted >= Some(600)));
    }

    #[test]
    fn a_skeleton_shoots_at_a_golem_which_comes_for_it() {
        let shared = flat_with_a_player();
        shared.set_day_time(18_000);
        let skeleton = put(&shared, Kind::Skeleton, (4.5, -60.0, 4.5));
        shared.mobs.with(skeleton, |m| m.gear = vec![super::super::Piece::of(0, crate::menu::Stack::new(crate::drops::item_named("bow").unwrap(), 1), 0.0).unwrap()]);
        let golem = put(&shared, Kind::IronGolem, (14.5, -60.0, 4.5));
        shared.mobs.with(golem, |m| m.marks.set |= super::super::PLAYER_MADE);
        let mut shot = false;
        for t in 1..=600 {
            shared.mobs.tick(&shared, t);
            crate::arrows::tick(&shared);
            shot |= shared.mobs.with(golem, |m| m.health < 100.0) == Some(true);
            if shared.mobs.with(skeleton, |m| m.health < 20.0) != Some(false) {
                break;
            }
        }
        assert!(shot, "its arrows hit");
        assert!(shared.mobs.with(skeleton, |m| m.health < 20.0) != Some(false), "and the golem got to it");
    }
}
