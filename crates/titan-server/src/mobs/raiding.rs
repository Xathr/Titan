//! Raiders: what makes a place a village, the waves that come at one, and how
//! they make their way through it (`Raider` and its goals, `Raid.spawnGroup`).

use std::collections::HashSet;
use std::sync::Arc;

use titan_protocol::packets::play::{DataEntry, EntitySound, SetEntityData, SetPassengers, sound_source};
use uuid::Uuid;

use super::{Kept, Kind, Mob, Mobs, Rng, SILENT, State, cell, gear, gear_packet, make, spot_by};
use crate::players::frame;
use crate::state::Shared;

type Pos = (i32, i32, i32);

/// Whether it cheers (`Raider.IS_CELEBRATING`).
const CHEERING: u8 = 16;

/// Each raider and how many of it come in waves one to seven (`Raid.RaiderType`).
const WAVES: [(Kind, [u32; 8]); 5] = [
    (Kind::Vindicator, [0, 0, 2, 0, 1, 4, 2, 5]),
    (Kind::Evoker, [0, 0, 0, 0, 0, 1, 1, 2]),
    (Kind::Pillager, [0, 4, 3, 3, 4, 4, 4, 2]),
    (Kind::Witch, [0, 0, 0, 0, 3, 0, 0, 1]),
    (Kind::Ravager, [0, 0, 0, 1, 0, 1, 0, 2]),
];

/// A raid under way, as its raiders know it.
#[derive(Clone, Debug)]
pub struct Going {
    pub id: i32,
    pub center: Pos,
    /// Won or lost.
    pub over: bool,
    pub lost: bool,
    /// The beds round about, which raiders go through the village by.
    pub beds: Arc<Vec<Pos>>,
    /// The sections with a villager's place in them.
    pub village: Arc<HashSet<Pos>>,
}

/// A wave to be made.
pub struct Wave {
    pub raid: i32,
    pub number: u32,
    /// How many waves there are on this difficulty, a bonus one aside, and whether this is that one.
    pub groups: u32,
    pub bonus: bool,
    pub omen: u8,
    pub at: Pos,
}

/// Where a raider is making for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Step {
    Village,
    Bed(Pos),
    /// Along with its patrol.
    Patrol,
    /// To its leader's banner, lying there.
    Banner,
}

/// A raider's part in a raid.
#[derive(Clone, Debug, Default)]
pub(super) struct Band {
    /// The raid it is in, and the wave it came with.
    pub member: Option<(i32, i32)>,
    /// It walks the land with a patrol.
    pub patrol: bool,
    /// Where its patrol goes.
    pub way: Option<Pos>,
    /// Ticks before it looks for a way again, having found none.
    cool: u32,
    step: Option<Step>,
    /// The beds it has been to last.
    visited: Vec<Pos>,
    cheering: bool,
    /// Where it last set out from with its patrol.
    from: (f64, f64),
    outside: u8,
}

/// Whether a creature is one of those that raid (`Raider`).
fn raids(kind: Kind) -> bool {
    matches!(kind, Kind::Pillager | Kind::Vindicator | Kind::Evoker | Kind::Witch | Kind::Ravager | Kind::Illusioner)
}

pub(super) fn section(p: Pos) -> Pos {
    (p.0 >> 4, p.1 >> 4, p.2 >> 4)
}

pub(super) fn at(p: (f64, f64, f64)) -> Pos {
    (cell(p.0), cell(p.1), cell(p.2))
}

/// How far apart two blocks are, squared.
fn far(a: Pos, b: Pos) -> i64 {
    let d = |a: i32, b: i32| i64::from(a - b).pow(2);
    d(a.0, b.0) + d(a.1, b.1) + d(a.2, b.2)
}

/// Whether `pos` is in a village (`ServerLevel.isVillage`): a section with a villager's place
/// in it, or next to one.
pub fn in_village(village: &HashSet<Pos>, pos: Pos) -> bool {
    near_village(village, pos, 1)
}

/// Whether there is a villager's place within so many sections (`isCloseToVillage`).
pub(super) fn near_village(village: &HashSet<Pos>, pos: Pos, sections: i32) -> bool {
    let s = section(pos);
    village.iter().any(|v| (v.0 - s.0).abs() <= sections && (v.1 - s.1).abs() <= sections && (v.2 - s.2).abs() <= sections)
}

/// The places villagers call theirs. One that has found none yet counts where it stands.
pub(super) fn claims(list: &[Mob], away: &std::collections::HashMap<(i32, i32), Vec<Kept>>) -> Vec<Pos> {
    let mut out = Vec::new();
    let mut add = |own: [Option<Pos>; 3], pos| {
        let before = out.len();
        out.extend(own.into_iter().flatten());
        if out.len() == before {
            out.push(at(pos));
        }
    };
    for m in list.iter().filter(|m| m.kind == Kind::Villager && m.dead == 0) {
        add([m.bed, m.work, m.meet], m.pos);
    }
    for k in away.values().flatten().filter(|k| k.kind == Kind::Villager) {
        add([k.bed, k.work, None], k.pos);
    }
    out
}

/// How many more than usual of a kind may come with a wave, at most (`Raid.getPotentialBonusSpawns`).
fn more(kind: Kind, wave: u32, bonus: bool, difficulty: u8) -> u64 {
    match kind {
        Kind::Witch => u64::from(difficulty > 1 && wave > 2 && wave != 4),
        Kind::Vindicator | Kind::Pillager => if difficulty > 2 { 2 } else { 1 },
        Kind::Ravager => u64::from(difficulty > 1 && bonus),
        _ => 0,
    }
}

impl Mobs {
    /// The sections with a villager's place in them.
    pub fn villages(&self) -> HashSet<Pos> {
        let state = self.state();
        claims(&state.list, &state.away).into_iter().map(section).collect()
    }

    /// The middle of the villagers' places within 64 blocks of `pos`, where a raid on them centres.
    pub fn village_middle(&self, pos: Pos) -> Option<Pos> {
        let state = self.state();
        let near: HashSet<Pos> = claims(&state.list, &state.away).into_iter().filter(|p| far(*p, pos) <= 64 * 64).collect();
        let n = near.len() as f64;
        let mean = |of: fn(&Pos) -> i32| cell(near.iter().map(|p| f64::from(of(p))).sum::<f64>() / n);
        (n > 0.0).then(|| (mean(|p| p.0), mean(|p| p.1), mean(|p| p.2)))
    }

    /// Tells the raiders how their raids go.
    pub fn brief(&self, going: Vec<Going>) {
        *self.raids.lock().unwrap_or_else(|e| e.into_inner()) = going;
    }

    /// How many are left of a raid, and the health they have between them.
    pub fn raiders_left(&self, raid: i32) -> (u32, f32) {
        let state = self.state();
        let here = state.list.iter().filter(|m| m.dead == 0 && m.view.band.member.is_some_and(|r| r.0 == raid)).map(|m| m.health);
        let away = state.away.values().flatten().filter(|k| k.mind.raid.is_some_and(|r| r.0 == raid)).map(|k| k.health);
        here.chain(away).fold((0, 0.0), |(n, sum), health| (n + 1, sum + health))
    }

    /// Lets go of raiders that strayed too far from a raid, and has those about that are in none
    /// join it (`Raid.updateRaiders`, `Raider.aiStep`). Returns what that makes of its health.
    pub fn raiders_gather(&self, g: &Going, wave: i32) -> f32 {
        let mut change = 0.0;
        for m in self.state().list.iter_mut().filter(|m| m.dead == 0 && raids(m.kind)) {
            let gap = far(at(m.pos), g.center);
            let idle = m.idle > 1200;
            match m.view.band.member {
                Some((raid, _)) if raid == g.id => {
                    if idle && !in_village(&g.village, at(m.pos)) {
                        m.view.band.outside += 1;
                    }
                    if gap >= 112 * 112 || m.view.band.outside >= 30 {
                        m.view.band = Band::default();
                        change -= m.health;
                    }
                }
                // (A witch out on its own has no part in raids.)
                None if gap < 96 * 96 && !idle && m.kind != Kind::Witch => {
                    m.view.band.member = Some((g.id, wave));
                    change += m.health;
                }
                _ => {}
            }
        }
        change
    }

    /// A raid is over and forgotten: those left of it are raiders no more.
    pub fn raiders_disband(&self, shared: &Shared, raid: i32) {
        let mut state = self.state();
        for m in state.list.iter_mut().filter(|m| m.view.band.member.is_some_and(|r| r.0 == raid)) {
            if m.view.band.cheering {
                cheer(shared, m, false);
            }
            m.view.band = Band::default();
        }
        for k in state.away.values_mut().flatten().filter(|k| k.mind.raid.is_some_and(|r| r.0 == raid)) {
            k.mind.raid = None;
        }
    }

    /// A wave comes (`Raid.spawnGroup`). Returns the health they have between them.
    pub fn raiders_come(&self, shared: &Shared, wave: &Wave) -> f32 {
        let difficulty = shared.rules.difficulty();
        let spot = (f64::from(wave.at.0) + 0.5, f64::from(wave.at.1) + 1.0, f64::from(wave.at.2) + 0.5);
        // Stronger omens enchant more of them.
        let odds = [0.0, 0.0, 0.1, 0.25, 0.5, 0.75][usize::from(wave.omen.min(5))];
        let mut state = self.state();
        let State { list, rng, .. } = &mut *state;
        let mut health = 0.0;
        let mut led = false;
        let mut come = |list: &mut Vec<Mob>, kind: Kind, leads: bool, mount: Option<i32>, rng: &mut Rng| {
            let mut m = make(shared, kind, spot, None, rng);
            m.baby = 0;
            gear::for_raid(&mut m, wave.number, odds, leads, rng);
            shared.players.broadcast(frame(&gear_packet(&m)));
            m.view.band.member = Some((wave.raid, wave.number as i32));
            m.on_ground = true;
            m.wait = 0;
            m.mount = mount;
            health += m.health;
            let id = m.id;
            list.push(m);
            id
        };
        for (kind, counts) in WAVES {
            let usual = counts[(if wave.bonus { wave.groups } else { wave.number } as usize).min(7)];
            let most = more(kind, wave.number, wave.bonus, difficulty);
            let extra = if most > 0 { rng.next() % (most + 1) } else { 0 };
            for i in 0..u64::from(usual) + extra {
                // The first that can lead them does.
                let leads = !led && matches!(kind, Kind::Vindicator | Kind::Evoker | Kind::Pillager);
                led |= leads;
                let id = come(list, kind, leads, None, rng);
                // Later ravagers have somebody on their backs.
                let rider = match wave.number {
                    _ if kind != Kind::Ravager => None,
                    5 => Some(Kind::Pillager),
                    7.. if i == 0 => Some(Kind::Evoker),
                    7.. => Some(Kind::Vindicator),
                    _ => None,
                };
                if let Some(rider) = rider {
                    let rider = come(list, rider, false, Some(id), rng);
                    shared.players.broadcast(frame(&SetPassengers { vehicle: id, passengers: vec![rider] }));
                }
            }
        }
        health
    }

    /// The living raiders of a raid, for tests.
    #[cfg(test)]
    pub fn raiders_for_tests(&self, raid: i32) -> Vec<(i32, &'static str, Option<i32>)> {
        self.state().list.iter().filter(|m| m.dead == 0 && m.view.band.member.is_some_and(|r| r.0 == raid)).map(|m| (m.id, m.kind.name(), m.mount)).collect()
    }
}

/// Whether what somebody killed was in a raid, and which.
pub(super) fn raid_of(m: &Mob) -> Option<i32> {
    m.view.band.member.map(|r| r.0)
}

/// Whether a creature is in a raid that is still being fought.
pub(super) fn fighting(shared: &Shared, m: &Mob) -> bool {
    m.view.band.member.is_some_and(|(id, _)| shared.mobs.raids.lock().unwrap_or_else(|e| e.into_inner()).iter().any(|g| g.id == id && !g.over))
}

fn cheer(shared: &Shared, m: &mut Mob, on: bool) {
    m.view.band.cheering = on;
    shared.players.broadcast_near(frame(&SetEntityData { entity_id: m.id, entries: vec![DataEntry::Bool(CHEERING, on)] }), cell(m.pos.0), cell(m.pos.2));
}

/// Walks to a spot, at so many times its own speed.
pub(super) fn walk(m: &mut Mob, to: (f64, f64, f64), step: Option<Step>) {
    m.target = Some((to.0, to.2));
    m.view.goal = Some(to);
    m.view.band.step = step;
    m.wait = 0;
    m.repath = 0;
    m.path.clear();
}

/// What a raider with nobody to go for does: it makes for the village, then goes from bed to
/// bed in it (`PathfindToRaidGoal`, `RaiderMoveThroughVillageGoal`), and cheers when the village
/// has fallen (`RaiderCelebration`).
pub(super) fn march(shared: &Shared, m: &mut Mob, rng: &mut Rng) {
    let Some((id, _)) = m.view.band.member else { return };
    let Some(g) = shared.mobs.raids.lock().unwrap_or_else(|e| e.into_inner()).iter().find(|g| g.id == id).cloned() else { return };
    let free = !m.hunting && m.view.flee.is_none();
    if (free && g.lost) != m.view.band.cheering {
        cheer(shared, m, free && g.lost);
    }
    if m.view.band.cheering {
        (m.target, m.wait, m.view.band.step) = (None, 2, None);
        if !m.marks.has(SILENT) && rng.next() % 100 == 0 {
            let name = if m.kind == Kind::Illusioner { "entity.illusioner.ambient".to_owned() } else { format!("entity.{}.celebrate", m.kind.name()) };
            if let Some(sound) = crate::sounds::id(&name) {
                shared.players.broadcast_near(frame(&EntitySound { sound, source: sound_source::HOSTILE, entity_id: m.id, volume: 1.0, pitch: 1.0 }), cell(m.pos.0), cell(m.pos.2));
            }
        }
        if m.mount.is_none() && m.on_ground && rng.next() % 50 == 0 {
            m.vel.1 = 0.42;
            m.on_ground = false;
        }
        return;
    }
    if g.over || !free || m.mount.is_some() {
        m.view.band.step = None;
        return;
    }
    if m.view.band.step == Some(Step::Banner) && m.target.is_some() {
        m.view.speed_mod = Some(1.15);
        return;
    }
    let middle = |p: Pos| (f64::from(p.0) + 0.5, f64::from(p.1), f64::from(p.2) + 0.5);
    let here = at(m.pos);
    if let Some(Step::Bed(bed)) = m.view.band.step {
        let to = middle(bed);
        let gap = (to.0 - m.pos.0).powi(2) + (to.1 + 0.5 - m.pos.1).powi(2) + (to.2 - m.pos.2).powi(2);
        if gap < (m.kind.attr().width + 1.0).powi(2) {
            m.view.band.visited.push(bed);
            (m.view.band.step, m.target) = (None, None);
        } else if m.target.is_some() {
            m.view.speed_mod = Some(1.05);
            return;
        } else {
            // Its way ended short of the bed: on, a stretch at a time.
            let toward = (to.0 - m.pos.0, to.2 - m.pos.2);
            let next = spot_by(shared, m, (16, 7), toward, std::f64::consts::PI / 10.0, rng).or_else(|| spot_by(shared, m, (8, 7), toward, std::f64::consts::FRAC_PI_2, rng));
            m.view.band.step = None;
            if let Some(next) = next {
                walk(m, next, Some(Step::Bed(bed)));
                m.view.speed_mod = Some(1.05);
                return;
            }
        }
    }
    let inside = in_village(&g.village, here);
    if m.view.band.step == Some(Step::Village) && m.target.is_some() && !inside {
        m.view.speed_mod = Some(1.0);
        return;
    }
    if !inside {
        let to = middle(g.center);
        if let Some(next) = spot_by(shared, m, (15, 4), (to.0 - m.pos.0, to.2 - m.pos.2), std::f64::consts::FRAC_PI_2, rng) {
            walk(m, next, Some(Step::Village));
            m.view.speed_mod = Some(1.0);
        }
        return;
    }
    if m.view.band.visited.len() > 2 {
        m.view.band.visited.remove(0);
    }
    let beds: Vec<Pos> = g.beds.iter().copied().filter(|b| far(*b, here) <= 48 * 48 && !m.view.band.visited.contains(b)).collect();
    if !beds.is_empty() {
        let bed = beds[(rng.next() % beds.len() as u64) as usize];
        walk(m, middle(bed), Some(Step::Bed(bed)));
        m.view.speed_mod = Some(1.05);
    }
}

/// Whether a kind may lead a patrol or a wave (`canBeLeader`).
fn can_lead(kind: Kind) -> bool {
    matches!(kind, Kind::Pillager | Kind::Vindicator | Kind::Evoker | Kind::Illusioner)
}

fn leads(m: &Mob) -> bool {
    m.gear.iter().any(gear::Piece::ominous_banner)
}

/// One on patrol, between looking for a way: at its patrol's pace, or standing by.
pub(super) fn on_patrol(m: &mut Mob) {
    if m.hunting || m.view.flee.is_some() || m.view.band.way.is_none() {
        m.view.band.step = None;
    } else if m.target.is_none() && m.view.band.cool == 0 {
        m.wait = m.wait.max(2);
    } else if m.view.band.step == Some(Step::Patrol) {
        // (The captain a little slower, so the others keep up.)
        m.view.speed_mod = Some(if leads(m) { 0.595 } else { 0.7 });
    }
}

/// How often those on patrol and those without a leader are gone through, in ticks.
pub(super) const LOOK_EVERY: i64 = 5;

/// Patrols walk on (`LongDistancePatrolGoal`): the captain picks somewhere far off and goes
/// there ten blocks at a time, and the rest go where it goes.
pub(super) fn patrols(shared: &Shared, list: &mut [Mob], rng: &mut Rng) {
    for i in 0..list.len() {
        let m = &mut list[i];
        m.view.band.cool = m.view.band.cool.saturating_sub(LOOK_EVERY as u32);
        if !m.view.band.patrol || m.dead > 0 || m.hunting || m.view.flee.is_some() || m.target.is_some() || m.rider.is_some() || m.view.band.cool > 0 {
            continue;
        }
        let Some(way) = m.view.band.way else { continue };
        let (id, here, captain) = (m.id, m.pos, leads(m));
        let fellows: Vec<usize> = (0..list.len())
            .filter(|&j| {
                let o = &list[j];
                o.id != id && o.dead == 0 && raids(o.kind) && !fighting(shared, o) && (o.pos.0 - here.0).abs() <= 16.5 && (o.pos.1 - here.1).abs() <= 17.0 && (o.pos.2 - here.2).abs() <= 16.5
            })
            .collect();
        let m = &mut list[i];
        if fellows.is_empty() {
            (m.view.band.patrol, m.view.band.step) = (false, None);
            continue;
        }
        let to = (f64::from(way.0) + 0.5, f64::from(way.1), f64::from(way.2) + 0.5);
        let off = (here.0 - to.0, here.1 - to.1, here.2 - to.2);
        if captain && off.0 * off.0 + off.1 * off.1 + off.2 * off.2 < 100.0 {
            m.view.band.way = Some(far_off(here, rng));
            continue;
        }
        // It bears to one side of straight there (the game turns by 90, in radians).
        let (sin, cos) = 90f64.sin_cos();
        let aim = (to.0 + (off.0 * cos + off.2 * sin) * 0.4 - here.0, to.1 + off.1 * 0.4 - here.1, to.2 + (off.2 * cos - off.0 * sin) * 0.4 - here.2);
        let long = (aim.0 * aim.0 + aim.1 * aim.1 + aim.2 * aim.2).sqrt().max(1e-4);
        let (x, z) = (cell(here.0 + aim.0 / long * 10.0), cell(here.2 + aim.2 / long * 10.0));
        let ground = shared.world.is_resident(x >> 4, z >> 4).then(|| shared.world.top_block(x, z)).flatten();
        let Some((top, _)) = ground.filter(|_| m.view.band.step != Some(Step::Patrol) || (here.0 - m.view.band.from.0).hypot(here.2 - m.view.band.from.1) > 1.0) else {
            // It got nowhere: off somewhere near instead, and on again in ten seconds.
            (m.view.band.cool, m.view.band.step, m.wait) = (200, None, 0);
            continue;
        };
        m.view.band.from = (here.0, here.2);
        walk(m, (f64::from(x) + 0.5, f64::from(top + 1), f64::from(z) + 0.5), Some(Step::Patrol));
        if captain {
            for j in fellows {
                (list[j].view.band.way, list[j].view.band.patrol) = (Some((x, top + 1, z)), true);
            }
        }
    }
}

/// Somewhere up to 500 blocks off along each way, for a patrol to go (`findPatrolTarget`).
pub(super) fn far_off(from: (f64, f64, f64), rng: &mut Rng) -> Pos {
    let mut off = || (rng.next() % 1000) as i32 - 500;
    (cell(from.0) + off(), cell(from.1), cell(from.2) + off())
}

/// A wave whose leader has fallen has another as soon as one of it gets to the banner
/// (`ObtainRaidLeaderBannerGoal`).
pub(super) fn follow_banners(shared: &Shared, list: &mut [Mob], rng: &mut Rng) {
    if !list.iter().any(|m| m.view.band.member.is_some()) {
        return;
    }
    let mut led: HashSet<(i32, i32)> = list.iter().filter(|m| m.dead == 0 && leads(m)).filter_map(|m| m.view.band.member).collect();
    let banner = gear::Piece::captains().stack().to_raw();
    for m in list.iter_mut() {
        let Some(wave) = m.view.band.member else { continue };
        if m.dead > 0 || m.hunting || m.mount.is_some() || m.view.band.cool > 0 || !can_lead(m.kind) || led.contains(&wave) || !fighting(shared, m) {
            continue;
        }
        let range = m.kind.attr().follow;
        let Some((id, spot, _)) = shared.drops.nearest_like(m.pos, (range, 8.0), true, |s| s == banner) else { continue };
        let gap = (spot.0 - m.pos.0).powi(2) + (spot.1 - m.pos.1).powi(2) + (spot.2 - m.pos.2).powi(2);
        if gap >= 2.0 {
            if m.view.band.step != Some(Step::Banner) {
                walk(m, spot, Some(Step::Banner));
            } else if m.target.is_none() {
                // No way there: not for half a minute.
                (m.view.band.cool, m.view.band.step) = (600, None);
            }
            continue;
        }
        shared.drops.taken_by(&shared.players, id, m.id, false);
        if let Some(i) = m.gear.iter().position(|p| p.0 == gear::HEAD) {
            let old = m.gear.remove(i);
            if ((rng.unit() - 0.1).max(0.0) as f32) < old.chance() {
                shared.drops.spawn(&shared.players, shared.next_entity_id(), m.pos, old.stack().to_raw());
            }
        }
        m.gear.push(gear::Piece::captains());
        shared.players.broadcast(frame(&gear_packet(m)));
        (m.view.band.step, m.target) = (None, None);
        led.insert(wave);
    }
}

/// Kept with a creature: its raid and wave.
pub(super) fn to_game(raid: Option<(i32, i32)>, out: &mut Vec<(String, crate::nbt::Tag)>) {
    use crate::nbt::Tag;
    if let Some((id, wave)) = raid {
        out.extend([("RaidId".to_owned(), Tag::Int(id)), ("Wave".to_owned(), Tag::Int(wave)), ("CanJoinRaid".to_owned(), Tag::Byte(1))]);
    }
}

pub(super) fn from_game(tag: &crate::nbt::Tag) -> Option<(i32, i32)> {
    let number = |key: &str| tag.get(key).and_then(crate::script::snbt::number).map(|n| n as i32);
    Some((number("RaidId")?, number("Wave").unwrap_or(0)))
}

/// Who struck down a raider is a hero, should the village stand.
pub(super) fn felled(shared: &Shared, m: &Mob, by: Option<(Uuid, i32)>) {
    if let (Some(raid), Some((who, _))) = (raid_of(m), by) {
        shared.raids.felled(raid, who);
    }
}


#[cfg(test)]
mod tests {
    use super::super::tests::flat_with_a_player;
    use super::*;

    #[test]
    fn a_patrol_follows_its_captain_and_ends_when_one_is_left() {
        let shared = flat_with_a_player();
        let mut rng = Rng(5);
        let mut list: Vec<Mob> = (0..3).map(|i| make(&shared, Kind::Pillager, (12.5 + f64::from(i), -60.0, 12.5), None, &mut rng)).collect();
        for m in &mut list {
            m.gear.retain(|p| p.0 != gear::HEAD);
            m.view.band.patrol = true;
        }
        list[0].gear.push(gear::Piece::captains());
        list[0].view.band.way = Some((300, -60, 12));
        patrols(&shared, &mut list, &mut rng);
        let to = list[0].target.expect("off it goes");
        assert!(((to.0 - 12.5).hypot(to.1 - 12.5) - 10.0).abs() < 1.5, "{to:?}");
        assert_eq!(list[1].view.band.way.map(|w| (f64::from(w.0) + 0.5, f64::from(w.2) + 0.5)), Some(to), "and they after it");
        assert!(list[1].target.is_some());
        on_patrol(&mut list[0]);
        on_patrol(&mut list[1]);
        assert_eq!((list[0].view.speed_mod, list[1].view.speed_mod), (Some(0.595), Some(0.7)));
        list.truncate(1);
        list[0].target = None;
        patrols(&shared, &mut list, &mut rng);
        assert!(!list[0].view.band.patrol);
    }

    #[test]
    fn a_wave_without_a_leader_takes_up_its_banner() {
        let shared = flat_with_a_player();
        let mut rng = Rng(5);
        shared.mobs.brief(vec![Going { id: 1, center: (12, -60, 12), over: false, lost: false, beds: Arc::default(), village: Arc::default() }]);
        let mut list: Vec<Mob> = [Kind::Ravager, Kind::Pillager].iter().map(|k| make(&shared, *k, (12.5, -60.0, 12.5), None, &mut rng)).collect();
        for m in &mut list {
            m.view.band.member = Some((1, 2));
        }
        let banner = gear::Piece::captains().stack().to_raw();
        shared.drops.spawn_moving(&shared.players, shared.next_entity_id(), (18.5, -60.0, 12.5), (0.0, 0.0, 0.0), banner, 0);
        follow_banners(&shared, &mut list, &mut rng);
        assert!(list[0].target.is_none() && list[1].target == Some((18.5, 12.5)), "a ravager cannot lead");
        list[1].pos = (18.5, -60.0, 12.0);
        follow_banners(&shared, &mut list, &mut rng);
        assert!(leads(&list[1]) && shared.drops.positions().is_empty());
    }
}
