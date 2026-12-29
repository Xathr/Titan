//! The warden (`Warden`, `WardenAi`, `AngerManagement`): blind, it goes by what it hears, smells
//! and bumps into. Each of these makes it angrier with whoever it was, and it calms down slowly;
//! with one it is angry enough with it roars and goes for them, be it a player or a creature.
//! With nothing to go by it looks where the last sound came from, sniffs about, and after a
//! minute digs itself in again.

use super::*;
use crate::script::uuid_of;
use crate::vibrations::{self, Heard, Who};

type V3 = (f64, f64, f64);

/// How angry it must be to be worked up, and to go for somebody (`AngerLevel`), and at most.
const AGITATED: u16 = 40;
const ANGRY: u16 = 80;
const MOST: u16 = 150;
/// How much angrier a sound, a smell or a touch makes it.
const ANNOYED: u16 = 35;
/// What is left alone it digs in after.
const DIGS: u16 = 1200;

/// What it is angry about, and what it is doing about it. Times are in ticks left.
#[derive(Debug)]
pub(super) struct Wrath {
    /// Whom it is angry with, and how much.
    suspects: Vec<(Who, u16)>,
    /// Whom it goes for, and whom it is roaring at.
    foe: Option<Who>,
    roars_at: Option<Who>,
    /// Where something was, and how long it still cares.
    disturbed: Option<((i32, i32, i32), u16)>,
    /// A vibration on its way.
    coming: Option<(u16, Heard)>,
    deaf: u16,
    shot_at: u16,
    touched: u16,
    sniffs: u16,
    digs: u16,
    /// How long it has not been able to get to its foe.
    stuck: u16,
}

impl Default for Wrath {
    fn default() -> Self {
        Self { suspects: Vec::new(), foe: None, roars_at: None, disturbed: None, coming: None, deaf: 0, shot_at: 0, touched: 0, sniffs: 0, digs: DIGS, stuck: 0 }
    }
}

/// Who is about, for it: players it may go for, and the creatures.
pub(super) struct About<'a> {
    pub players: &'a [(Uuid, V3)],
    pub bodies: &'a [(i32, V3, Kind)],
    /// Creatures nothing can hurt.
    pub spared: &'a std::collections::HashSet<i32>,
    pub heard: &'a [Heard],
}

impl About<'_> {
    /// Where one it could go for is (`canTargetEntity`).
    fn find(&self, who: Who) -> Option<(V3, f64)> {
        match who {
            Who::Player(id) => self.players.iter().find(|p| p.0 == id).map(|p| (p.1, 0.6)),
            Who::Creature(id) => self.bodies.iter().find(|b| b.0 == id && b.2 != Kind::Warden && !self.spared.contains(&id)).map(|b| (b.1, b.2.attr().width)),
            Who::Nobody => None,
        }
    }
}

/// Its blows with a sonic boom: for whom, how hard and where from; and how it throws them.
pub(super) struct Booms<'a> {
    pub blows: &'a mut Vec<Blow>,
    pub thrown: &'a mut Vec<(i32, V3)>,
}

fn wrath(m: &mut Mob) -> &mut Wrath {
    m.view.wrath.get_or_insert_with(Default::default)
}

fn cry(shared: &Shared, m: &Mob, sound: &str, volume: f32) {
    if let Some(sound) = crate::sounds::id(sound) {
        shared.players.broadcast_near(frame(&EntitySound { sound, source: sound_source::HOSTILE, entity_id: m.id, volume, pitch: 1.0 }), cell(m.pos.0), cell(m.pos.2));
    }
}

impl Wrath {
    /// Whom it is angriest with: those it would go for before the others, players before
    /// creatures (`AngerManagement.Sorter`).
    fn worst(&self) -> Option<(Who, u16)> {
        self.suspects.iter().copied().max_by_key(|(who, anger)| (*anger >= ANGRY, *anger >= ANGRY && who.player().is_some(), *anger))
    }

    /// How angry it shows itself: with the one it goes for, or at all.
    fn anger(&self) -> u16 {
        match self.foe {
            Some(foe) => self.with(foe),
            None => self.suspects.iter().map(|s| s.1).max().unwrap_or(0),
        }
    }

    fn with(&self, who: Who) -> u16 {
        self.suspects.iter().find(|s| s.0 == who).map_or(0, |s| s.1)
    }

    fn annoy(&mut self, who: Who, by: u16) {
        self.digs = DIGS;
        let hunts_player = matches!(self.foe, Some(Who::Player(_)));
        let now = (self.with(who) + by).min(MOST);
        match self.suspects.iter_mut().find(|s| s.0 == who) {
            Some(s) => s.1 = now,
            None => self.suspects.push((who, now)),
        }
        // A player it is angry with comes before the creature it was after.
        if who.player().is_some() && !hunts_player && now >= ANGRY {
            self.foe = None;
        }
    }

    /// Something was there: it goes to look, unless it has somebody to go for.
    fn disturb(&mut self, at: V3) {
        if self.foe.is_some() || self.worst().is_some_and(|w| w.1 >= ANGRY) {
            return;
        }
        self.digs = DIGS;
        self.sniffs = 100;
        self.disturbed = Some(((cell(at.0), cell(at.1), cell(at.2)), 100));
    }

    fn goes_for(&mut self, who: Who) {
        (self.foe, self.roars_at, self.stuck) = (Some(who), None, 0);
    }

    /// The players it is angry with, as the game keeps them.
    pub(super) fn to_game(&self) -> crate::nbt::Tag {
        use crate::nbt::Tag;
        let one = |(who, anger): &(Who, u16)| {
            let v = who.player()?.as_u128();
            let id = Tag::IntArray(vec![(v >> 96) as i32, (v >> 64) as i32, (v >> 32) as i32, v as i32]);
            Some(crate::nbt::compound([("uuid", id), ("anger", Tag::Int(i32::from(*anger)))]))
        };
        crate::nbt::compound([("suspects", Tag::List(self.suspects.iter().filter_map(one).collect()))])
    }

    pub(super) fn from_game(tag: &crate::nbt::Tag) -> Option<Box<Self>> {
        use crate::nbt::Tag;
        let suspects: Vec<_> = tag.get("suspects")?.as_list()?.iter().filter_map(|s| Some((Who::Player(uuid_of(s.get("uuid")?)?), s.get("anger").and_then(Tag::as_int)?.clamp(0, i32::from(MOST)) as u16))).collect();
        (!suspects.is_empty()).then(|| Box::new(Self { suspects, ..Self::default() }))
    }
}

/// The sound it makes now and then, by how angry it is.
pub(super) fn mutters(m: &Mob) -> Option<&'static str> {
    if m.view.pose.is_some_and(|p| p.0 != POSE_SNIFFING) {
        return None;
    }
    Some(match m.view.wrath.as_ref().map_or(0, |w| w.anger()) {
        ANGRY.. => "entity.warden.angry",
        AGITATED.. => "entity.warden.agitated",
        _ => "entity.warden.ambient",
    })
}

/// It makes known that it noticed something.
fn listens(shared: &Shared, m: &Mob) {
    if !m.view.pose.is_some_and(|p| p.0 == POSE_ROARING) {
        let calm = m.view.wrath.as_ref().is_none_or(|w| w.anger() < AGITATED);
        cry(shared, m, if calm { "entity.warden.listening" } else { "entity.warden.listening_angry" }, 10.0);
    }
}

/// Somebody hurt it: it is angry with them at once, and goes for them without a roar if it was a
/// blow or they are close.
pub(super) fn struck(m: &mut Mob, by: Who, at: Option<V3>, direct: bool) {
    if by == Who::Nobody || by == Who::Creature(m.id) || dug_in(m) {
        return;
    }
    let close = at.is_some_and(|p| vibrations::distance(p, m.pos) < 5.0);
    let w = wrath(m);
    w.annoy(by, ANGRY + 20);
    if w.foe.is_none() && (direct || close) {
        w.goes_for(by);
        m.view.sonic_wait = 200;
        if m.view.pose.is_some() {
            // (What it was at is over.)
            m.view.pose = Some((m.view.pose.unwrap_or_default().0, 1));
        }
    }
}

/// It has landed a blow.
pub(super) fn hits(shared: &Shared, m: &mut Mob) {
    m.cooldown = 18;
    m.view.sonic_wait = 40;
    shared.players.broadcast_near(frame(&EntityEvent { entity_id: m.id, event: 4 }), cell(m.pos.0), cell(m.pos.2));
    cry(shared, m, "entity.warden.attack_impact", 10.0);
}

/// Whether it stands still at what it is doing. (It goes to look at a noise while it still sniffs.)
pub(super) fn holds(m: &Mob) -> bool {
    m.view.sonic > 0 || m.view.pose.is_some_and(|p| p.0 != POSE_SNIFFING || m.view.wrath.as_ref().is_none_or(|w| w.disturbed.is_none()))
}

pub(super) fn dug_in(m: &Mob) -> bool {
    m.view.pose.is_some_and(|p| matches!(p.0, POSE_EMERGING | POSE_DIGGING))
}

/// What it hears: the nearest there is, on its way as many ticks as it is blocks off.
fn hears(shared: &Shared, m: &mut Mob, about: &About<'_>) {
    let id = m.id;
    let ear = (m.pos.0, m.pos.1 + m.kind.attr().eye, m.pos.2);
    if m.view.wrath.as_ref().is_some_and(|w| w.coming.is_some() || w.deaf > 0) || dug_in(m) {
        return;
    }
    let minds = |who: Who| match who {
        Who::Nobody => true,
        // (Things thrown and the like are no living thing, and heard all the same.)
        Who::Creature(c) => c != id && !about.bodies.iter().any(|b| b.0 == c && (b.2 == Kind::Warden || about.spared.contains(&c))),
        Who::Player(_) => about.find(who).is_some(),
    };
    let best = about
        .heard
        .iter()
        .filter(|h| minds(h.who))
        .map(|h| (vibrations::distance(h.at, ear), h))
        .filter(|(far, h)| *far <= 16.0 && !vibrations::muffled(shared, h.at, ear))
        .min_by(|a, b| a.0.total_cmp(&b.0).then(vibrations::frequency(b.1.name).cmp(&vibrations::frequency(a.1.name))));
    if let Some((far, h)) = best {
        vibrations::show(shared, h.at, Err((id, m.kind.attr().eye as f32)), far.floor() as i32);
        wrath(m).coming = Some((far.floor() as u16, *h));
    }
}

/// A vibration has come to it.
fn receives(shared: &Shared, m: &mut Mob, h: Heard, about: &About<'_>) {
    wrath(m).deaf = 40;
    shared.players.broadcast_near(frame(&EntityEvent { entity_id: m.id, event: 61 }), cell(m.pos.0), cell(m.pos.2));
    cry(shared, m, "entity.warden.tendril_clicks", 5.0);
    let (at, mut from, mut annoyed) = (m.pos, h.at, false);
    let shooter = h.thrown.filter(|w| *w != Who::Nobody);
    let w = wrath(m);
    if let Some(shooter) = shooter {
        // A first shot it may be fooled by; at the next it knows where they stand.
        if let Some((p, _)) = about.find(shooter).filter(|(p, _)| vibrations::distance(*p, at) < 30.0) {
            if w.shot_at > 0 {
                from = p;
                w.annoy(shooter, ANNOYED);
            } else {
                w.annoy(shooter, 10);
            }
            annoyed = true;
        }
        w.shot_at = 100;
    } else if about.find(h.who).is_some() {
        w.annoy(h.who, ANNOYED);
        annoyed = true;
    }
    let worst = w.worst();
    if w.anger() < ANGRY && (shooter.is_some() || worst.is_none_or(|(who, _)| who == h.who)) {
        w.disturb(from);
    }
    if annoyed {
        listens(shared, m);
    }
}

/// It dies down, or is over with those it cannot go for any more.
fn calms(shared: &Shared, m: &mut Mob, about: &About<'_>) {
    let w = wrath(m);
    w.suspects.retain_mut(|(who, anger)| {
        *anger = anger.saturating_sub(1);
        // (A player away from here is not forgotten.)
        *anger > 0 && (about.find(*who).is_some() || who.player().is_some_and(|p| shared.players.game_mode_of(p).is_none_or(|g| g == 0 || g == 2)))
    });
    shows(shared, m);
}

/// Its heart beats the faster the angrier it is.
fn shows(shared: &Shared, m: &Mob) {
    let anger = m.view.wrath.as_ref().map_or(0, |w| w.anger());
    shared.players.broadcast_near(frame(&SetEntityData { entity_id: m.id, entries: vec![DataEntry::Int(MOB_FLAGS + 1, i32::from(anger))] }), cell(m.pos.0), cell(m.pos.2));
}

/// The nearest it could smell, a player before a creature (`WardenEntitySensor`).
fn nearest(m: &Mob, about: &About<'_>) -> Option<(Who, V3)> {
    let near = |p: &V3| vibrations::distance(*p, m.pos);
    let players = about.players.iter().map(|p| (Who::Player(p.0), p.1)).filter(|p| near(&p.1) <= 24.0).min_by(|a, b| near(&a.1).total_cmp(&near(&b.1)));
    players.or_else(|| about.bodies.iter().filter(|b| b.0 != m.id).map(|b| (Who::Creature(b.0), b.1)).filter(|p| near(&p.1) <= 24.0 && about.find(p.0).is_some()).min_by(|a, b| near(&a.1).total_cmp(&near(&b.1))))
}

/// Whoever walks into it.
fn touches(shared: &Shared, m: &mut Mob, about: &About<'_>) {
    let (half, tall) = (m.kind.attr().width / 2.0, m.kind.attr().height);
    let touching = |p: V3, wide: f64| (p.0 - m.pos.0).abs() < half + wide / 2.0 && (p.2 - m.pos.2).abs() < half + wide / 2.0 && p.1 < m.pos.1 + tall && m.pos.1 < p.1 + 1.0;
    let all = about.players.iter().map(|p| Who::Player(p.0)).chain(about.bodies.iter().filter(|b| b.0 != m.id).map(|b| Who::Creature(b.0)));
    let found = all.filter_map(|who| about.find(who).map(|(p, wide)| (who, p, wide))).find(|&(_, p, wide)| touching(p, wide));
    if let Some((who, p, _)) = found {
        let w = wrath(m);
        w.touched = 20;
        w.annoy(who, ANNOYED);
        w.disturb(p);
        listens(shared, m);
    }
}

fn poses(shared: &Shared, m: &mut Mob, pose: u8, ticks: u8) {
    warden_pose(shared, m, pose, ticks);
    m.hunting = false;
}

/// One tick of it. True once it has dug itself in, and is gone.
pub(super) fn tick(shared: &Shared, m: &mut Mob, about: &About<'_>, out: &mut Booms<'_>, ticks: i64, rng: &mut Rng) -> bool {
    m.view.sonic_wait = m.view.sonic_wait.saturating_sub(1);
    let persistent = m.stays();
    let w = wrath(m);
    for left in [&mut w.deaf, &mut w.shot_at, &mut w.touched, &mut w.sniffs, &mut w.digs] {
        *left = left.saturating_sub(1);
    }
    if persistent {
        w.digs = DIGS;
    }
    w.disturbed = w.disturbed.filter(|d| d.1 > 1).map(|(at, left)| (at, left - 1));
    let arrived = match w.coming.take() {
        Some((0 | 1, h)) => Some(h),
        Some((left, h)) => {
            w.coming = Some((left - 1, h));
            None
        }
        None => None,
    };
    if let Some(h) = arrived {
        receives(shared, m, h, about);
    }
    hears(shared, m, about);
    if (ticks + i64::from(m.id)) % 20 == 0 {
        calms(shared, m, about);
    }
    if !dug_in(m) && wrath(m).touched == 0 {
        touches(shared, m, about);
    }
    // Its foe is let be when dead, away or in creative, or once it is no longer angry with them.
    let w = wrath(m);
    if let Some(foe) = w.foe {
        w.digs = DIGS;
        if about.find(foe).is_none() || w.with(foe) < ANGRY {
            w.foe = None;
            if about.find(foe).is_none() {
                w.suspects.retain(|s| s.0 != foe);
            }
        }
    }
    let angry_at = w.worst().filter(|x| x.1 >= ANGRY && about.find(x.0).is_some()).map(|x| x.0);
    if let Some((pose, left)) = m.view.pose {
        // (Sniffing is cut short by somebody to roar at.)
        if pose == POSE_SNIFFING && angry_at.is_some() {
            m.view.pose = None;
        } else {
            if pose == POSE_ROARING && left == 84 - 25 {
                cry(shared, m, "entity.warden.roar", 3.0);
            }
            if left > 1 {
                m.view.pose = Some((pose, left - 1));
                return false;
            }
            m.view.pose = None;
            shared.players.broadcast_near(frame(&SetEntityData { entity_id: m.id, entries: vec![DataEntry::Pose(0)] }), cell(m.pos.0), cell(m.pos.2));
            match pose {
                POSE_DIGGING => return true,
                POSE_ROARING => {
                    if let Some(who) = wrath(m).roars_at.take() {
                        wrath(m).goes_for(who);
                        m.view.sonic_wait = 200;
                    }
                }
                POSE_SNIFFING => {
                    if let Some((who, p)) = nearest(m, about) {
                        let close = (p.0 - m.pos.0).hypot(p.2 - m.pos.2) < 6.0 && (p.1 - m.pos.1).abs() < 20.0;
                        let w = wrath(m);
                        if close {
                            w.annoy(who, ANNOYED);
                        }
                        if w.disturbed.is_none() {
                            w.disturb(p);
                        }
                        if close {
                            listens(shared, m);
                        }
                    }
                }
                _ => {}
            }
            return false;
        }
    }
    if wrath(m).foe.is_none() {
        m.view.sonic = 0;
        if wrath(m).digs == 0 && angry_at.is_none() && m.on_ground {
            // Left alone a minute, it digs back down (five seconds), and is gone.
            poses(shared, m, POSE_DIGGING, 100);
            cry(shared, m, "entity.warden.dig", 5.0);
        } else if let Some(who) = angry_at {
            if let Some((p, _)) = about.find(who) {
                m.yaw = (-(p.0 - m.pos.0)).atan2(p.2 - m.pos.2).to_degrees() as f32;
            }
            wrath(m).roars_at = Some(who);
            wrath(m).annoy(who, 20);
            poses(shared, m, POSE_ROARING, 84);
        } else if wrath(m).sniffs == 0 && wrath(m).disturbed.is_none() && nearest(m, about).is_some() {
            wrath(m).sniffs = 100 + (rng.next() % 101) as u16;
            poses(shared, m, POSE_SNIFFING, 84);
            cry(shared, m, "entity.warden.sniff", 5.0);
        }
        return false;
    }
    if m.view.sonic > 0 {
        m.view.sonic -= 1;
        if m.view.sonic == 60 - 34 {
            booms(shared, m, about, out);
        }
        if m.view.sonic == 0 {
            m.view.sonic_wait = 40;
        }
    }
    false
}

/// The sonic boom goes off at its foe, if still within fifteen blocks across and twenty up or down.
fn booms(shared: &Shared, m: &mut Mob, about: &About<'_>, out: &mut Booms<'_>) {
    let Some(foe) = wrath(m).foe else { return };
    let Some((p, _)) = about.find(foe).filter(|(p, _)| (p.0 - m.pos.0).hypot(p.2 - m.pos.2) < 15.0 && (p.1 - m.pos.1).abs() < 20.0) else { return };
    let eye = match foe {
        Who::Creature(id) => about.bodies.iter().find(|b| b.0 == id).map_or(1.0, |b| b.2.attr().eye),
        _ => 1.62,
    };
    let from = (m.pos.0, m.pos.1 + 1.6, m.pos.2);
    let to = (p.0, p.1 + eye, p.2);
    let far = vibrations::distance(from, to).max(0.01);
    let way = ((to.0 - from.0) / far, (to.1 - from.1) / far, (to.2 - from.2) / far);
    for i in 1..far.floor() as i32 + 7 {
        let f = f64::from(i);
        crate::particles::show(shared, "sonic_boom", (from.0 + way.0 * f, from.1 + way.1 * f, from.2 + way.2 * f), (0.0, 0.0, 0.0), 0.0, 1);
    }
    cry(shared, m, "entity.warden.sonic_boom", 3.0);
    let push = (way.0 * 2.5, way.1 * 0.5, way.2 * 2.5);
    match foe {
        Who::Player(id) => {
            shared.players.harm_player_by(id, shared.rules.monster_damage(10.0), "sonic_boom", m.id);
            shared.players.push(id, push);
        }
        Who::Creature(id) => {
            out.blows.push((id, 10.0, m.pos, ("sonic_boom", Some(m.id))));
            out.thrown.push((id, push));
        }
        Who::Nobody => {}
    }
}

/// The player it goes for, for the hunting every creature does alike.
pub(super) fn prey(m: &mut Mob, players: &[(Uuid, V3)]) -> Option<(Uuid, V3, f64)> {
    let foe = m.view.wrath.as_ref().and_then(|w| w.foe).filter(|_| m.view.pose.is_none());
    m.prey = foe.and_then(Who::player);
    players.iter().find(|p| Some(p.0) == m.prey).map(|p| (p.0, p.1, (p.1.0 - m.pos.0).powi(2) + (p.1.2 - m.pos.2).powi(2)))
}

/// The creature it goes for.
pub(super) fn quarry(m: &mut Mob, bodies: &[(i32, V3, Kind)]) -> Option<foes::Quarry> {
    let foe = m.view.wrath.as_ref().and_then(|w| w.foe).filter(|_| m.view.pose.is_none());
    let found = match foe {
        Some(Who::Creature(id)) => bodies.iter().find(|b| b.0 == id),
        _ => None,
    };
    m.view.foe = found.map(|b| b.0);
    found.map(|b| foes::Quarry { id: b.0, uuid: Uuid::nil(), at: b.1, kind: b.2 })
}

/// It goes to where something was.
pub(super) fn looks_into(m: &mut Mob, ticks: i64, rng: &mut Rng) {
    if m.view.pose.is_some_and(|p| p.0 != POSE_SNIFFING) {
        return;
    }
    if let Some((at, _)) = m.view.wrath.as_ref().and_then(|w| w.disturbed) {
        if gap(m.pos, at) <= 4.0 {
            // There: nothing to be seen.
            m.view.wrath.as_mut().into_iter().for_each(|w| w.disturbed = None);
            m.target = None;
            return;
        }
        head_to(m, at, 2.0, ticks, rng);
        m.hunting = false;
        m.view.speed_mod = Some(0.7);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mobs::tests::flat_with_a_player;

    fn warden(shared: &std::sync::Arc<Shared>, at: V3) -> i32 {
        let mut state = shared.mobs.state();
        let mut m = make(shared, Kind::Warden, at, None, &mut Rng(5));
        m.on_ground = true;
        let id = m.id;
        state.list.push(m);
        id
    }

    fn run(shared: &std::sync::Arc<Shared>, ticks: i64) {
        for _ in 0..ticks {
            let now = shared.advance_world();
            crate::vibrations::tick(shared, now);
            shared.mobs.tick(shared, now);
        }
    }

    fn anger(shared: &Shared, id: i32, who: Who) -> u16 {
        shared.mobs.with(id, |m| m.view.wrath.as_ref().map_or(0, |w| w.with(who))).unwrap()
    }

    #[test]
    fn it_hears_a_player_goes_to_look_and_roars_once_it_has_had_enough() {
        let shared = flat_with_a_player();
        let near = Uuid::from_u128(1);
        shared.players.set_game_mode_for_tests(near, 0);
        let id = warden(&shared, (22.5, -60.0, 12.5));
        run(&shared, 2);
        // One noise: a little angry, and it goes to see.
        crate::vibrations::emit(&shared, "eat", (12.0, -60.0, 12.0), Who::Player(near));
        run(&shared, 14);
        assert!((34..=35).contains(&anger(&shared, id, Who::Player(near))), "{}", anger(&shared, id, Who::Player(near)));
        assert!(shared.mobs.with(id, |m| m.view.wrath.as_ref().unwrap().disturbed.is_some() && m.target.is_some() && !m.hunting).unwrap());
        // It hears nothing more for two seconds.
        crate::vibrations::emit(&shared, "eat", (12.0, -60.0, 12.0), Who::Player(near));
        run(&shared, 14);
        assert!(anger(&shared, id, Who::Player(near)) <= 35);
        let mut roared = false;
        for _ in 0..4 {
            crate::vibrations::emit(&shared, "eat", (12.0, -60.0, 12.0), Who::Player(near));
            run(&shared, 45);
            roared |= shared.mobs.with(id, |m| m.view.pose.is_some_and(|p| p.0 == POSE_ROARING)).unwrap();
        }
        assert!(roared);
        run(&shared, 90);
        assert!(shared.mobs.with(id, |m| m.hunting && m.prey == Some(near)).unwrap(), "after them");
    }

    #[test]
    fn wool_keeps_a_noise_from_it_and_creative_players_are_not_minded() {
        let shared = flat_with_a_player();
        let near = Uuid::from_u128(1);
        let id = warden(&shared, (22.5, -60.0, 12.5));
        run(&shared, 2);
        crate::vibrations::emit(&shared, "eat", (12.0, -60.0, 12.0), Who::Player(near));
        run(&shared, 14);
        assert_eq!(anger(&shared, id, Who::Player(near)), 0, "in creative");
        shared.players.set_game_mode_for_tests(near, 0);
        let wool = shared.world.blocks().state_of("white_wool").unwrap();
        for (y, z) in (-60..=-55).flat_map(|y| (4..=20).map(move |z| (y, z))) {
            shared.edit_block((17, y, z), wool).unwrap();
        }
        crate::vibrations::emit(&shared, "eat", (12.0, -60.0, 12.0), Who::Player(near));
        run(&shared, 14);
        assert_eq!(anger(&shared, id, Who::Player(near)), 0, "behind wool");
    }

    #[test]
    fn it_goes_for_a_creature_that_hurt_it() {
        let shared = flat_with_a_player();
        let id = warden(&shared, (22.5, -60.0, 32.5));
        shared.mobs.summon(&shared, "iron_golem", (24.0, -60.0, 32.5));
        let golem = shared.mobs.state().list.iter().find(|m| m.kind == Kind::IronGolem).unwrap().id;
        shared.mobs.with(id, |m| struck(m, Who::Creature(golem), Some((24.0, -60.0, 32.5)), true));
        let full = shared.mobs.with(golem, |m| m.health).unwrap();
        run(&shared, 60);
        assert!(shared.mobs.with(golem, |m| m.health).is_none_or(|h| h < full), "the golem is struck");
    }

    #[test]
    fn left_alone_it_digs_in_and_a_named_one_stays() {
        let shared = flat_with_a_player();
        let id = warden(&shared, (22.5, -60.0, 90.5));
        let named = warden(&shared, (22.5, -60.0, 100.5));
        shared.mobs.with(named, |m| m.name = Some("Ward".to_owned()));
        for _ in 0..1400 {
            run(&shared, 1);
            // (Nobody comes by.)
            shared.mobs.state().list.retain(|m| m.kind == Kind::Warden);
        }
        assert!(shared.mobs.with(id, |_| ()).is_none(), "gone");
        assert!(shared.mobs.with(named, |_| ()).is_some());
    }

    #[test]
    fn its_anger_is_kept_and_players_come_first() {
        let (a, b) = (Who::Player(Uuid::from_u128(7)), Who::Creature(9));
        let mut w = Wrath::default();
        w.annoy(b, 150);
        w.annoy(a, 60);
        assert_eq!(w.worst(), Some((b, 150)));
        w.goes_for(b);
        w.annoy(a, 30);
        assert_eq!((w.worst(), w.foe), (Some((a, 90)), None));
        let back = Wrath::from_game(&w.to_game()).unwrap();
        assert_eq!(back.suspects, vec![(a, 90)]);
    }
}
