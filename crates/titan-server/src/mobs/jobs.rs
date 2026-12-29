//! What a villager lives by: its bed, bell and workstation (`AcquirePoi`), the job a workstation
//! gives it and how it loses one, what it does there, and a farmer's work in the fields.

use super::*;
use crate::places::{self, BED, BELL};

type Pos = (i32, i32, i32);

/// The game's `Villager` inventory.
const POCKETS: usize = 8;

/// A place it could not get to, and when it may try again (`AcquirePoi.JitteredLinearRetry`).
#[derive(Debug)]
struct Try {
    at: Pos,
    last: i64,
    next: i64,
    delay: i64,
}

/// When it next looks for something, and where it has failed to get.
#[derive(Default, Debug)]
struct Look {
    next: i64,
    tries: Vec<Try>,
}

/// What a farmer is at in the fields.
#[derive(Default, Debug)]
enum Task {
    #[default]
    None,
    /// Picking and sowing round it: the spot now, the spots there are, and how long it has been at it.
    Fields { spot: Option<Pos>, spots: Vec<Pos>, worked: u16 },
    /// Bone meal on a crop: which, when it next may, and how long it has been at it.
    Meal { crop: Pos, next: i64, worked: u16 },
}

/// What a villager is after.
#[derive(Default, Debug)]
pub(super) struct Seeker {
    /// The workstation it has its eye on and is going to, and for how long it has.
    site: Option<Pos>,
    going: u16,
    bed: Look,
    bell: Look,
    work: Look,
    /// When it last worked.
    worked: Option<i64>,
    /// Where it is walking to about its work, and for how many ticks yet.
    errand: Option<(Pos, u16)>,
    task: Task,
    /// When a farmer may next begin in the fields, walk to its composter or its land, and use bone meal.
    fields_from: i64,
    stroll_from: [i64; 2],
    meal_from: i64,
}

fn seeker(m: &mut Mob) -> &mut Seeker {
    m.view.seeker.get_or_insert_with(Default::default)
}

/// The workstation a villager is on its way to take.
pub(super) fn site(m: &Mob) -> Option<Pos> {
    m.view.seeker.as_ref()?.site
}

/// How far it is from the middle of a block (`closerToCenterThan`).
fn off(m: &Mob, p: Pos) -> f64 {
    ((f64::from(p.0) + 0.5 - m.pos.0).powi(2) + (f64::from(p.1) + 0.5 - m.pos.1).powi(2) + (f64::from(p.2) + 0.5 - m.pos.2).powi(2)).sqrt()
}

pub(super) fn job(m: &Mob) -> u8 {
    m.trader.as_ref().map_or(0, |t| t.profession)
}

fn is_farmer(m: &Mob) -> bool {
    crate::trades::PROFESSIONS.get(usize::from(job(m))) == Some(&"farmer")
}

fn tell(shared: &Shared, m: &Mob, event: u8) {
    shared.players.broadcast_near(frame(&EntityEvent { entity_id: m.id, event }), cell(m.pos.0), cell(m.pos.2));
}

/// Whether it can get beside a place.
fn reaches(shared: &Shared, m: &Mob, at: Pos) -> bool {
    pathfind::find(shared, &walker_of(shared, m), at, 1).is_some_and(|(_, there)| there)
}

/// A bed nobody has taken nor lies in, that this one can get to.
pub(super) fn free_bed(shared: &Shared, m: &Mob, taken: &std::collections::HashSet<Pos>) -> Option<Pos> {
    let here = (cell(m.pos.0), cell(m.pos.1), cell(m.pos.2));
    shared.places.near(shared, here, |p, k| k == BED && !taken.contains(&p)).into_iter().map(|(p, _)| p).filter(|&p| empty_bed(shared, p)).take(5).find(|&p| reaches(shared, m, p))
}

fn empty_bed(shared: &Shared, p: Pos) -> bool {
    shared.world.block_at_resident(p.0, p.1, p.2).is_some_and(|s| shared.world.blocks().property(s, "occupied") == Some("false"))
}

/// One look round for a place (`AcquirePoi`): every one to two seconds, the five nearest it has
/// not lately failed to get to.
fn acquire(shared: &Shared, m: &mut Mob, which: impl Fn(&mut Seeker) -> &mut Look, wanted: impl Fn(Pos, u8) -> bool, rng: &mut Rng) -> Option<Pos> {
    let now = shared.world_ticks();
    let look = which(seeker(m));
    if look.next == 0 {
        look.next = now + 1 + (rng.next() % 20) as i64;
        return None;
    }
    if now < look.next || !shared.mobs.may_search() {
        return None;
    }
    look.next = now + 20 + (rng.next() % 20) as i64;
    look.tries.retain(|t| now - t.last < 400);
    let resting: Vec<Pos> = look.tries.iter().filter(|t| now < t.next).map(|t| t.at).collect();
    let here = (cell(m.pos.0), cell(m.pos.1), cell(m.pos.2));
    let all: Vec<Pos> = shared.places.near(shared, here, |p, k| wanted(p, k) && !resting.contains(&p)).into_iter().map(|(p, _)| p).take(5).collect();
    let look = which(seeker(m));
    for t in look.tries.iter_mut().filter(|t| all.contains(&t.at)) {
        t.delay = (t.delay + 40 + (rng.next() % 40) as i64).min(400);
        (t.last, t.next) = (now, now + t.delay);
    }
    if let Some(&found) = all.iter().find(|&&p| reaches(shared, m, p)) {
        which(seeker(m)).tries.clear();
        return Some(found);
    }
    let look = which(seeker(m));
    for at in all {
        if !look.tries.iter().any(|t| t.at == at) {
            let delay = 40 + (rng.next() % 40) as i64;
            look.tries.push(Try { at, last: now, next: now + delay, delay });
        }
    }
    None
}

/// What it does whatever the hour: it finds a bed, a bell and a workstation, takes the job of the
/// one it gets to, and loses the job if its workstation goes before it has traded.
pub(super) fn settle(shared: &Shared, m: &mut Mob, village: &mut Village<'_>, rng: &mut Rng) {
    if m.work.is_some_and(|w| off(m, w) < 16.0 && places::at(shared, w).is_some_and(|k| k != job(m))) {
        m.work = None;
    }
    if site(m).is_some_and(|w| off(m, w) < 16.0 && places::at(shared, w).is_some_and(|k| !takes(m, k))) {
        seeker(m).site = None;
    }
    if m.meet.is_some_and(|b| off(m, b) < 16.0 && places::at(shared, b).is_some_and(|k| k != BELL)) {
        m.meet = None;
    }
    let grown = m.baby == 0;
    if m.bed.is_none() {
        let taken = &*village.beds;
        m.bed = acquire(shared, m, |s| &mut s.bed, |p, k| k == BED && !taken.contains(&p) && empty_bed(shared, p), rng);
        if let Some(bed) = m.bed {
            village.beds.insert(bed);
            tell(shared, m, 14);
        }
    }
    if grown && m.meet.is_none() {
        m.meet = acquire(shared, m, |s| &mut s.bell, |p, k| k == BELL && !village.claimed.contains(&p), rng);
        if m.meet.is_some() {
            tell(shared, m, 14);
        }
    }
    if grown && m.work.is_none() && site(m).is_none() {
        let mine = job(m);
        let taken = &*village.claimed;
        let found = acquire(shared, m, |s| &mut s.work, |p, k| fits(mine, k) && !taken.contains(&p), rng);
        if let Some(at) = found {
            village.claimed.insert(at);
            let s = seeker(m);
            (s.site, s.going) = (found, 0);
        }
    }
    // Close enough, it is its own, and the job with it (`AssignProfessionFromJobSite`).
    if let Some(at) = site(m).filter(|&at| off(m, at) < 2.0) {
        seeker(m).site = None;
        m.work = Some(at);
        tell(shared, m, 14);
        if let Some(profession) = places::at(shared, at).filter(|k| job(m) == 0 && fits(0, *k)) {
            let mut origin = Homeland { shared, at: m.pos, kind: m.look as u8 };
            m.trader = Some(Box::new(crate::trades::Trader::new(profession, &mut |n| (rng.next() % n.max(1) as u64) as usize, &mut origin)));
            show_villager(shared, m);
        }
    }
    // Without one, and never having traded, it has no job (`ResetProfession`).
    if m.work.is_none() && m.trader.as_ref().is_some_and(|t| fits(0, t.profession) && t.xp == 0 && t.level <= 1) {
        m.trader = None;
        show_villager(shared, m);
    }
}

/// Whether one of this job (0 for none yet) works at such a place.
fn fits(mine: u8, kind: u8) -> bool {
    let job = kind != 0 && kind < BED;
    let nitwit = crate::trades::PROFESSIONS.get(usize::from(kind)) == Some(&"nitwit") || usize::from(kind) >= crate::trades::PROFESSIONS.len() || kind == crate::trades::WANDERING;
    job && !nitwit && (mine == 0 || mine == kind)
}

fn takes(m: &Mob, kind: u8) -> bool {
    fits(job(m), kind)
}

/// On its way to a workstation it would take, for a minute at most (`GoToPotentialJobSite`).
pub(super) fn goes_to_site(shared: &Shared, m: &mut Mob, activity: &str, rng: &mut Rng) -> bool {
    let Some(at) = site(m).filter(|_| matches!(activity, "idle" | "work" | "play")) else { return false };
    let s = seeker(m);
    s.going += 1;
    if s.going > 1200 {
        s.site = None;
        return false;
    }
    head_to(m, at, 0.5, shared.world_ticks(), rng);
    true
}

/// Villagers close to each other settle who has which workstation: one with the job but no place
/// is let have it by one without a job yet (`YieldJobSite`), and of two at one, the more
/// practised keeps it (`PoiCompetitorScan`).
pub(super) fn share_out(shared: &Shared, list: &mut [Mob]) {
    let folk: Vec<usize> = (0..list.len()).filter(|&i| list[i].kind == Kind::Villager && list[i].dead == 0 && list[i].baby == 0).collect();
    let near = |a: &Mob, b: &Mob| (a.pos.0 - b.pos.0).abs() <= 16.0 && (a.pos.1 - b.pos.1).abs() <= 16.0 && (a.pos.2 - b.pos.2).abs() <= 16.0;
    for &i in &folk {
        if let Some(at) = site(&list[i]).filter(|_| job(&list[i]) == 0)
            && let Some(kind) = places::at(shared, at)
            && let Some(&j) = folk.iter().find(|&&j| j != i && near(&list[i], &list[j]) && site(&list[j]).is_none() && job(&list[j]) == kind && (list[j].work == Some(at) || list[j].work.is_none() && reaches(shared, &list[j], at)))
        {
            seeker(&mut list[i]).site = None;
            if list[j].work.is_none() {
                let s = seeker(&mut list[j]);
                (s.site, s.going) = (Some(at), 0);
            }
        }
        if let Some(at) = list[i].work
            && let Some(&j) = folk.iter().find(|&&j| j != i && list[j].work == Some(at) && near(&list[i], &list[j]))
        {
            let xp = |k: usize| list[k].trader.as_ref().map_or(0, |t| t.xp);
            let loser = if xp(i) > xp(j) { j } else { i };
            list[loser].work = None;
        }
    }
}

// --- at work -------------------------------------------------------------------

/// Its working hours: at its workstation, and a farmer on its land.
pub(super) fn works(shared: &Shared, m: &mut Mob, ticks: i64, rng: &mut Rng) -> bool {
    let Some(work) = m.work else { return false };
    if !is_farmer(m) {
        work_at(shared, m, work, rng);
        head_to(m, work, 1.5, ticks, rng);
        return true;
    }
    farms(shared, m, work, ticks, rng)
}

/// At its workstation it works now and then (`WorkAtPoi`), and restocks what has run out.
fn work_at(shared: &Shared, m: &mut Mob, work: Pos, rng: &mut Rng) -> bool {
    let now = shared.world_ticks();
    if seeker(m).worked.is_some_and(|t| now - t < 300) || rng.next() % 2 != 0 || off(m, work) >= 1.73 {
        return false;
    }
    seeker(m).worked = Some(now);
    let job = crate::trades::PROFESSIONS.get(usize::from(job(m))).copied().unwrap_or("none");
    if let Some(sound) = crate::sounds::id(&format!("entity.villager.work_{job}")) {
        shared.players.broadcast_near(frame(&EntitySound { sound, source: sound_source::NEUTRAL, entity_id: m.id, volume: 1.0, pitch: 1.0 }), work.0, work.2);
    }
    if job == "farmer" {
        bakes(shared, m);
        composts(shared, m, work);
    }
    if let Some(mut t) = m.trader.take() {
        repute::of(m).restock(&mut t, now, shared.clock_total(crate::clock::OVERWORLD).div_euclid(24_000));
        m.trader = Some(t);
    }
    true
}

/// Bread of its wheat, three loaves at most and none while it has plenty.
fn bakes(shared: &Shared, m: &mut Mob) {
    let loaves = (count(m, "wheat") / 3).min(3);
    if count(m, "bread") > 36 || loaves == 0 {
        return;
    }
    take(m, "wheat", loaves * 3);
    if let Some(bread) = crate::drops::item_named("bread")
        && let Some(left) = stow(m, crate::drops::stack_of(bread, loaves))
    {
        shared.drops.spawn(&shared.players, shared.next_entity_id(), (m.pos.0, m.pos.1 + 0.5, m.pos.2), left);
    }
}

/// Its spare seeds go in the composter, all but ten of a kind and twenty at once; what the
/// composter has made comes out first (`WorkAtComposter`).
fn composts(shared: &Shared, m: &Mob, work: Pos) {
    let blocks = shared.world.blocks();
    let Some(state) = shared.world.block_at_resident(work.0, work.1, work.2).filter(|s| blocks.name_of(*s) == "composter") else { return };
    let ready = blocks.property(state, "level") == Some("8");
    if !ready && !SPARE.iter().any(|s| count(m, s) > 10) {
        return;
    }
    let id = m.id;
    let to = blocks.changed(state, &[("level", if ready { "0" } else { "1" })]);
    shared.mobs.would(shared, m, work, to, move |shared| {
        if ready {
            crate::farming::empty_composter(shared, work);
            if let Some(meal) = crate::drops::item_named("bone_meal") {
                shared.drops.spawn(&shared.players, shared.next_entity_id(), (f64::from(work.0) + 0.5, f64::from(work.1) + 1.01, f64::from(work.2) + 0.5), crate::drops::stack_of(meal, 1));
            }
            crate::farming::play(shared, "block.composter.empty", work);
        }
        let mut rose = false;
        for _ in 0..20 {
            let Some(seed) = shared.mobs.with(id, |m| SPARE.into_iter().find(|s| count(m, s) > 10).inspect(|s| take(m, s, 1))).flatten() else { break };
            rose |= crate::farming::into_composter(shared, work, seed);
            let level = shared.world.block_at_resident(work.0, work.1, work.2).and_then(|s| shared.world.blocks().property(s, "level"));
            if matches!(level, None | Some("7" | "8")) {
                break;
            }
        }
        shared.players.broadcast_near(frame(&titan_protocol::packets::play::LevelEvent { event: 1500, pos: work, data: i32::from(rose) }), work.0, work.2);
    });
}

const SPARE: [&str; 2] = ["wheat_seeds", "beetroot_seeds"];

/// A farmer's day: one thing after another, drawn as the game draws them (`getWorkPackage`).
fn farms(shared: &Shared, m: &mut Mob, work: Pos, ticks: i64, rng: &mut Rng) -> bool {
    let now = shared.world_ticks();
    match std::mem::take(&mut seeker(m).task) {
        Task::None => {}
        Task::Fields { spot, spots, worked } => {
            tends(shared, m, spot, spots, worked, rng);
            return true;
        }
        Task::Meal { crop, next, worked } => {
            feeds(shared, m, crop, next, worked, rng);
            return true;
        }
    }
    if let Some((to, left)) = seeker(m).errand {
        let there = off(m, to) < 1.2 || left == 0;
        seeker(m).errand = (!there).then(|| (to, left - 1));
        if !there {
            head_to(m, to, 0.3, ticks, rng);
            return true;
        }
        (m.target, m.hunting) = (None, false);
        m.path.clear();
    }
    // Too far off, it comes back first.
    if off(m, work) > 9.0 {
        seeker(m).errand = Some((work, 200));
        return true;
    }
    let mut choices = [(0u8, 7u32), (1, 2), (2, 5), (3, 5), (4, 2), (5, 4)].to_vec();
    while !choices.is_empty() {
        let mut roll = (rng.next() % u64::from(choices.iter().map(|c| c.1).sum::<u32>())) as u32;
        let i = choices.iter().position(|c| if roll < c.1 { true } else { roll -= c.1; false }).unwrap_or(0);
        let begun = match choices.swap_remove(i).0 {
            0 => work_at(shared, m, work, rng),
            1 => off(m, work) < 4.0 && {
                let to = (cell(m.pos.0) + (rng.next() % 17) as i32 - 8, cell(m.pos.1), cell(m.pos.2) + (rng.next() % 17) as i32 - 8);
                seeker(m).errand = Some((to, 100));
                true
            },
            2 => strolls(m, 0, now, 80, Some(work)),
            3 => {
                let land = off(m, work) < 6.0 && seeker(m).stroll_from[1] < now;
                let land = if land { land_near(shared, m, rng) } else { None };
                strolls(m, 1, now, 100, land)
            }
            4 => begins_fields(shared, m, rng),
            _ => begins_meal(shared, m, ticks, rng),
        };
        if begun {
            return true;
        }
    }
    (m.target, m.hunting, m.wait) = (None, false, 10);
    true
}

fn strolls(m: &mut Mob, which: usize, now: i64, rest: i64, to: Option<Pos>) -> bool {
    let s = seeker(m);
    let Some(to) = to.filter(|_| s.stroll_from[which] < now) else { return false };
    s.stroll_from[which] = now + rest;
    s.errand = Some((to, 150));
    true
}

/// Some farmland within four blocks (`SecondaryPoiSensor`), and the spot above it.
fn land_near(shared: &Shared, m: &Mob, rng: &mut Rng) -> Option<Pos> {
    let (x, y, z) = (cell(m.pos.0), cell(m.pos.1), cell(m.pos.2));
    let mut land = Vec::new();
    for (dx, dy, dz) in (-4..=4).flat_map(|dx| (-2..=2).flat_map(move |dy| (-4..=4).map(move |dz| (dx, dy, dz)))) {
        let p = (x + dx, y + dy, z + dz);
        if block_here(shared, p.0, p.1, p.2) == "farmland" {
            land.push((p.0, p.1 + 1, p.2));
        }
    }
    (!land.is_empty()).then(|| land[(rng.next() % land.len() as u64) as usize])
}

/// The spots within a block of it that pass `test`.
fn round(m: &Mob, test: impl Fn(Pos) -> bool) -> Vec<Pos> {
    // (Farmland is a sixteenth lower than a block: what stands on it is in the crop's own cell.)
    let (x, y, z) = (cell(m.pos.0), cell(m.pos.1 + 0.07), cell(m.pos.2));
    (-1..=1).flat_map(|dx| (-1..=1).flat_map(move |dy| (-1..=1).map(move |dz| (x + dx, y + dy, z + dz)))).filter(|p| test(*p)).collect()
}

fn pick(spots: &[Pos], rng: &mut Rng) -> Option<Pos> {
    (!spots.is_empty()).then(|| spots[(rng.next() % spots.len() as u64) as usize])
}

/// How a crop stands (the game's `CropBlock`): `Some(true)` ripe.
fn crop(shared: &Shared, p: Pos) -> Option<bool> {
    let blocks = shared.world.blocks();
    let state = shared.world.block_at_resident(p.0, p.1, p.2)?;
    let last = match blocks.name_of(state) {
        "wheat" | "carrots" | "potatoes" => "7",
        "beetroots" => "3",
        // (It grows into a flower, and is never ripe itself.)
        "torchflower_crop" => "2",
        _ => return None,
    };
    Some(blocks.property(state, "age") == Some(last))
}

/// Bare farmland to sow.
fn bare(shared: &Shared, p: Pos) -> bool {
    block_here(shared, p.0, p.1, p.2) == "air" && block_here(shared, p.0, p.1 - 1, p.2) == "farmland"
}

fn begins_fields(shared: &Shared, m: &mut Mob, rng: &mut Rng) -> bool {
    if !shared.rules.on(crate::gamerules::rule::MOB_GRIEFING) || shared.world_ticks() <= seeker(m).fields_from || land_near(shared, m, rng).is_none() {
        return false;
    }
    let spots = round(m, |p| crop(shared, p) == Some(true) || bare(shared, p));
    let spot = pick(&spots, rng);
    if spot.is_some() {
        seeker(m).task = Task::Fields { spot, spots, worked: 0 };
    }
    spot.is_some()
}

/// Ripe crops round it are broken off and bare farmland sown with what it has, for ten seconds
/// (`HarvestFarmland`).
fn tends(shared: &Shared, m: &mut Mob, mut spot: Option<Pos>, mut spots: Vec<Pos>, worked: u16, rng: &mut Rng) {
    let now = shared.world_ticks();
    let blocks = shared.world.blocks();
    let from = seeker(m).fields_from;
    if worked >= 200 || spot.is_none() {
        (m.target, m.hunting) = (None, false);
        m.path.clear();
        seeker(m).fields_from = now + 40;
        return;
    }
    if let Some(at) = spot {
        if off(m, at) >= 1.0 {
            head_to(m, at, 0.3, now, rng);
        } else if now > from {
            m.target = None;
            match crop(shared, at) {
                Some(true) => {
                    let state = shared.world.block_at_resident(at.0, at.1, at.2).unwrap_or(0);
                    shared.mobs.would(shared, m, at, 0, move |shared| {
                        shared.players.broadcast_near(frame(&titan_protocol::packets::play::LevelEvent { event: 2001, pos: at, data: i32::from(state) }), at.0, at.2);
                        if shared.edit_block(at, 0).is_ok() {
                            crate::building::let_fall(shared, at, state);
                        }
                    });
                }
                Some(false) => {
                    spots.retain(|p| *p != at);
                    spot = pick(&spots, rng);
                    if spot.is_some() {
                        seeker(m).fields_from = now + 20;
                    }
                }
                None if bare(shared, at) => {
                    let seed = pockets(m).iter().find_map(|s| {
                        let item = crate::drops::item_name(crate::container::item_of(s)?)?;
                        Some((item, sown(item)?))
                    });
                    if let Some((item, state)) = seed.and_then(|(item, crop)| Some((item, blocks.parse_state(crop).ok()?))) {
                        take(m, item, 1);
                        shared.mobs.would(shared, m, at, state, move |shared| {
                            if shared.edit_block(at, state).is_ok() {
                                crate::farming::play(shared, "item.crop.plant", at);
                            }
                        });
                    }
                }
                None => {}
            }
        }
    }
    seeker(m).task = Task::Fields { spot, spots, worked: worked + 1 };
}

/// What a seed is sown as (`villager_plantable_seeds`).
fn sown(item: &str) -> Option<&'static str> {
    if !crate::script::packs::in_tag("item", "villager_plantable_seeds", item) {
        return None;
    }
    Some(match item {
        "wheat_seeds" => "wheat",
        "potato" => "potatoes",
        "carrot" => "carrots",
        "beetroot_seeds" => "beetroots",
        "torchflower_seeds" => "torchflower_crop",
        "pitcher_pod" => "pitcher_crop[half=lower]",
        _ => return None,
    })
}

fn begins_meal(shared: &Shared, m: &mut Mob, ticks: i64, rng: &mut Rng) -> bool {
    let now = shared.world_ticks();
    if (ticks + i64::from(m.id)) % 10 != 0 || now < seeker(m).meal_from || count(m, "bone_meal") == 0 {
        return false;
    }
    let Some(crop) = pick(&round(m, |p| crop(shared, p) == Some(false)), rng) else { return false };
    holds_meal(shared, m, true);
    seeker(m).task = Task::Meal { crop, next: now, worked: 0 };
    true
}

fn holds_meal(shared: &Shared, m: &Mob, holds: bool) {
    let stack = crate::drops::item_named("bone_meal").filter(|_| holds).map_or_else(|| vec![0], |i| crate::drops::stack_of(i, 1));
    shared.players.broadcast_near(frame(&titan_protocol::packets::play::SetEquipment { entity_id: m.id, entries: vec![(0, stack)] }), cell(m.pos.0), cell(m.pos.2));
}

/// Bone meal on the crops round it, one every two seconds (`UseBonemeal`).
fn feeds(shared: &Shared, m: &mut Mob, mut at: Pos, mut next: i64, mut worked: u16, rng: &mut Rng) {
    let now = shared.world_ticks();
    let more = crop(shared, at) == Some(false) || {
        let other = pick(&round(m, |p| crop(shared, p) == Some(false)), rng);
        at = other.unwrap_or(at);
        other.is_some()
    };
    if worked >= 80 || !more {
        holds_meal(shared, m, false);
        (m.target, m.hunting) = (None, false);
        m.path.clear();
        seeker(m).meal_from = now + 160;
        return;
    }
    if off(m, at) >= 1.0 {
        head_to(m, at, 0.3, now, rng);
        // (On the way it does not tire of it, but nor does it try for ever.)
        worked += u16::from(now % 4 == 0);
    } else if now >= next {
        m.target = None;
        if count(m, "bone_meal") > 0 {
            take(m, "bone_meal", 1);
            let state = shared.world.block_at_resident(at.0, at.1, at.2).unwrap_or(0);
            shared.mobs.would(shared, m, at, state, move |shared| {
                crate::farming::bone_meal_at(shared, at);
            });
            next = now + 40;
            at = pick(&round(m, |p| crop(shared, p) == Some(false)), rng).unwrap_or(at);
        }
        worked += 1;
    }
    seeker(m).task = Task::Meal { crop: at, next, worked };
}

// --- its pockets ---------------------------------------------------------------

fn pockets(m: &mut Mob) -> &mut Vec<Vec<u8>> {
    let all = m.pack.get_or_insert_with(Vec::new);
    all.resize_with(POCKETS, || vec![0]);
    all
}

/// Whether a pocketed stack is this item.
fn is(stack: &[u8], item: &str) -> bool {
    crate::container::item_of(stack).and_then(crate::drops::item_name) == Some(item)
}

fn count(m: &Mob, item: &str) -> u32 {
    m.pack.iter().flatten().filter(|s| is(s, item)).map(|s| crate::drops::count_of(s)).sum()
}

fn take(m: &mut Mob, item: &str, mut amount: u32) {
    for stack in pockets(m).iter_mut().rev().filter(|s| is(s, item)) {
        let has = crate::drops::count_of(stack);
        let gone = has.min(amount);
        *stack = with_count(stack, has - gone).filter(|_| has > gone).unwrap_or_else(|| vec![0]);
        amount -= gone;
    }
}

/// Puts a stack in its pockets; what there is no room for comes back.
fn stow(m: &mut Mob, stack: Vec<u8>) -> Option<Vec<u8>> {
    deposit(pockets(m), stack)
}

/// How much of a stack it has room for.
fn room(m: &Mob, stack: &[u8]) -> u32 {
    let most = crate::iteminfo::most(&crate::menu::Stack::from_raw(stack));
    let Some(pack) = &m.pack else { return most };
    let one = with_count(stack, 1);
    let free = POCKETS.saturating_sub(pack.len()) as u32 * most;
    free + pack.iter().map(|s| if crate::container::item_of(s).is_none() { most } else if with_count(s, 1) == one { most.saturating_sub(crate::drops::count_of(s)) } else { 0 }).sum::<u32>()
}

/// What one of an item feeds a villager (the `villager_food` component).
fn feeds_by(stack: &[u8]) -> i32 {
    let own = crate::menu::Stack::from_raw(stack);
    if own.data.len() > 2
        && let Some((_, v)) = crate::components::to_nbt(&own.data).iter().find(|(k, _)| k == "minecraft:villager_food")
    {
        return v.get("nutrition").and_then(crate::nbt::Tag::as_int).unwrap_or(0).max(0);
    }
    match crate::container::item_of(stack).and_then(crate::drops::item_name) {
        Some("bread") => 4,
        Some("carrot" | "potato" | "beetroot") => 1,
        _ => 0,
    }
}

/// The food in its pockets, in points.
fn larder(m: &Mob) -> i32 {
    m.pack.iter().flatten().map(|s| crate::drops::count_of(s) as i32 * feeds_by(s)).sum()
}

/// Whether it has eaten, or has to eat, enough for a child.
pub(super) fn well_fed(m: &Mob) -> bool {
    i32::from(m.food) + larder(m) >= 12
}

/// It eats till it is full, and the child takes twelve points of it (`eatAndDigestFood`).
pub(super) fn eats(m: &mut Mob) {
    let mut food = i32::from(m.food);
    for stack in pockets(m) {
        let worth = feeds_by(stack);
        while food < 12 && worth > 0 && crate::container::item_of(stack).is_some() {
            food += worth;
            let left = crate::drops::count_of(stack) - 1;
            *stack = with_count(stack, left).filter(|_| left > 0).unwrap_or_else(|| vec![0]);
        }
    }
    m.food = (food - 12).clamp(0, 127) as u8;
}

/// What a farmer has asked for besides food (`VillagerProfession.requestedItems`).
fn asks_for(job: u8, item: &str) -> bool {
    crate::trades::PROFESSIONS.get(usize::from(job)) == Some(&"farmer") && matches!(item, "wheat" | "wheat_seeds" | "beetroot_seeds" | "bone_meal")
}

fn wants(m: &Mob, stack: &[u8]) -> bool {
    let Some(item) = crate::container::item_of(stack).and_then(crate::drops::item_name) else { return false };
    (crate::script::packs::in_tag("item", "villager_picks_up", item) || asks_for(job(m), item) || feeds_by(stack) > 0) && room(m, stack) > 0
}

/// It picks up what it can use beside it, and goes to what lies within four blocks.
pub(super) fn gathers(shared: &Shared, m: &mut Mob) {
    if (m.view.tick + m.id as u32) % 4 != 0 || !shared.rules.on(crate::gamerules::rule::MOB_GRIEFING) {
        return;
    }
    let tall = m.kind.attr().height;
    let middle = (m.pos.0, m.pos.1 + tall / 2.0, m.pos.2);
    if let Some((id, _, stack)) = shared.drops.nearest_like(middle, (1.3 + 0.125, tall / 2.0 + 0.125), true, |s| wants(m, s)) {
        let most = room(m, &stack);
        if let Some(got) = shared.drops.take_some(&shared.players, id, m.id, most) {
            stow(m, got);
        }
    } else if m.target.is_none()
        && m.view.customer.is_none()
        && let Some((_, at, _)) = shared.drops.nearest_like(m.pos, (4.0, 4.0), true, |s| wants(m, s)).filter(|(_, at, _)| in_sight(shared, (m.pos.0, m.pos.1 + m.kind.attr().eye, m.pos.2), (at.0, at.1 + 0.2, at.2)))
    {
        m.view.goal = Some(at);
        m.target = Some((at.0, at.2));
        (m.repath, m.wait) = (0, 0);
        m.path.clear();
    }
}

/// Villagers standing together off their work throw each other what the other could use
/// (`TradeWithVillager`): food where there is plenty, a farmer its wheat, and seeds to a farmer.
pub(super) fn hand_round(shared: &Shared, list: &mut [Mob]) {
    let folk: Vec<usize> = (0..list.len()).filter(|&i| list[i].kind == Kind::Villager && list[i].dead == 0 && !list[i].asleep && list[i].panic == 0).collect();
    for &i in &folk {
        if list[i].pack.is_none() {
            continue;
        }
        let Some(&j) = folk.iter().find(|&&j| j != i && {
                let (a, b) = (list[i].pos, list[j].pos);
                (a.0 - b.0).powi(2) + (a.1 - b.1).powi(2) + (a.2 - b.2).powi(2) <= 5.0
            }) else { continue };
        let spot = Some((cell(list[i].pos.0), cell(list[i].pos.1), cell(list[i].pos.2)));
        if !matches!(crate::environment::word(shared, "gameplay/villager_activity", spot).as_str(), "idle" | "meet") {
            continue;
        }
        let (mine, theirs) = (job(&list[i]), job(&list[j]));
        let farmer = is_farmer(&list[i]);
        let food = larder(&list[i]) >= 24 && (farmer || larder(&list[j]) < 12);
        let wheat = farmer && count(&list[i], "wheat") > 32;
        let to = list[j].pos;
        let m = &mut list[i];
        if food {
            throws_half(shared, m, to, |s| feeds_by(s) > 0);
        }
        if wheat {
            throws_half(shared, m, to, |s| is(s, "wheat"));
        }
        throws_half(shared, m, to, |s| crate::container::item_of(s).and_then(crate::drops::item_name).is_some_and(|n| asks_for(theirs, n) && !asks_for(mine, n)));
    }
}

/// Half of the first stack that passes `test`, if it is more than half full; else what is over 24 of it.
fn throws_half(shared: &Shared, m: &mut Mob, to: (f64, f64, f64), test: impl Fn(&[u8]) -> bool) {
    let mut thrown = None;
    for stack in pockets(m).iter_mut().filter(|s| crate::container::item_of(s).is_some() && test(s)) {
        let has = crate::drops::count_of(stack);
        let gone = if has > crate::iteminfo::most(&crate::menu::Stack::from_raw(stack)) / 2 { has / 2 } else { has.saturating_sub(24) };
        if gone > 0 {
            thrown = with_count(stack, gone);
            *stack = with_count(stack, has - gone).filter(|_| has > gone).unwrap_or_else(|| vec![0]);
            break;
        }
    }
    let Some(stack) = thrown else { return };
    // `BehaviorUtils.throwItem`.
    let from = (m.pos.0, m.pos.1 + m.kind.attr().eye - 0.3, m.pos.2);
    let d = (to.0 - m.pos.0, to.1 - m.pos.1, to.2 - m.pos.2);
    let k = 0.3 / (d.0 * d.0 + d.1 * d.1 + d.2 * d.2).sqrt().max(1e-5);
    shared.drops.spawn_moving(&shared.players, shared.next_entity_id(), from, (d.0 * k, d.1 * k, d.2 * k), stack, 10);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mobs::tests::flat_with_a_player;

    fn put(shared: &Shared, p: Pos, name: &str) {
        shared.edit_block(p, shared.world.blocks().parse_state(name).unwrap()).unwrap();
    }

    fn villager(shared: &std::sync::Arc<Shared>, at: (f64, f64, f64)) -> i32 {
        let mut state = shared.mobs.state();
        let m = make(shared, Kind::Villager, at, Some((1, 1)), &mut Rng(5));
        let id = m.id;
        state.list.push(m);
        id
    }

    fn run(shared: &std::sync::Arc<Shared>, ticks: i64) {
        for _ in 0..ticks {
            let now = shared.advance_world();
            shared.mobs.tick(shared, now);
            shared.drops.tick(shared);
        }
    }

    fn job_of(shared: &Shared, id: i32) -> &'static str {
        shared.mobs.with(id, |m| crate::trades::PROFESSIONS[usize::from(job(m))]).unwrap()
    }

    fn morning(shared: &Shared) {
        shared.set_day_time(3000);
    }

    #[test]
    fn a_villager_takes_the_job_of_a_workstation_and_loses_it_with_it() {
        let shared = flat_with_a_player();
        morning(&shared);
        let id = villager(&shared, (20.5, -60.0, 20.5));
        run(&shared, 60);
        assert_eq!(job_of(&shared, id), "none");
        put(&shared, (30, -60, 20), "lectern");
        run(&shared, 500);
        assert_eq!(job_of(&shared, id), "librarian");
        assert!(shared.mobs.with(id, |m| m.work == Some((30, -60, 20)) && m.trader.as_ref().unwrap().trades()).unwrap());
        // It goes, and so does the job; another takes its place.
        put(&shared, (30, -60, 20), "air");
        run(&shared, 5);
        assert_eq!(job_of(&shared, id), "none");
        put(&shared, (26, -60, 20), "loom");
        run(&shared, 500);
        assert_eq!(job_of(&shared, id), "shepherd");
        // Once it has traded it keeps the job whatever becomes of the loom.
        shared.mobs.with(id, |m| m.trader.as_mut().unwrap().xp = 2);
        put(&shared, (26, -60, 20), "smoker");
        run(&shared, 300);
        assert_eq!((job_of(&shared, id), shared.mobs.with(id, |m| m.work).unwrap()), ("shepherd", None));
    }

    #[test]
    fn one_workstation_is_one_villagers_and_a_nitwit_or_child_takes_none() {
        let shared = flat_with_a_player();
        morning(&shared);
        let ids = [18.5, 20.5, 22.5, 24.5].map(|x| villager(&shared, (x, -60.0, 20.5)));
        shared.mobs.with(ids[2], |m| m.trader = Some(Box::new(crate::trades::Trader::new(11, &mut |_| 0, &mut crate::trades::Plains))));
        shared.mobs.with(ids[3], |m| m.baby = 20_000);
        put(&shared, (21, -60, 24), "barrel");
        run(&shared, 500);
        let jobs = ids.map(|id| job_of(&shared, id));
        assert_eq!(jobs.iter().filter(|j| **j == "fisherman").count(), 1, "{jobs:?}");
        assert_eq!((jobs[2], jobs[3]), ("nitwit", "none"));
    }

    #[test]
    fn a_walled_off_workstation_is_not_taken() {
        let shared = flat_with_a_player();
        morning(&shared);
        for (dx, dy, dz) in (-2..=2).flat_map(|x| (0..=3).flat_map(move |y| (-2..=2).map(move |z| (x, y, z)))).filter(|p: &Pos| p.0.abs() == 2 || p.2.abs() == 2 || p.1 == 3) {
            put(&shared, (30 + dx, -60 + dy, 20 + dz), "stone");
        }
        put(&shared, (30, -60, 20), "lectern");
        let id = villager(&shared, (20.5, -60.0, 20.5));
        run(&shared, 200);
        assert_eq!((job_of(&shared, id), shared.mobs.with(id, |m| site(m)).unwrap()), ("none", None));
    }

    #[test]
    fn a_farmer_sows_bare_land_feeds_it_and_fills_its_composter() {
        let shared = flat_with_a_player();
        morning(&shared);
        let stack = |name: &str, n: u32| crate::drops::stack_of(crate::drops::item_named(name).unwrap(), n);
        for (x, z) in (28..=32).flat_map(|x| (28..=32).map(move |z| (x, z))).filter(|p| *p != (30, 30)) {
            put(&shared, (x, -61, z), "farmland[moisture=7]");
        }
        put(&shared, (30, -60, 30), "composter");
        let id = villager(&shared, (29.5, -60.0, 29.5));
        shared.mobs.with(id, |m| {
            m.trader = Some(Box::new(crate::trades::Trader::new(5, &mut |_| 0, &mut crate::trades::Plains)));
            m.work = Some((30, -60, 30));
            for s in [stack("wheat_seeds", 64), stack("bone_meal", 8), stack("wheat", 9)] {
                assert!(stow(m, s).is_none());
            }
        });
        run(&shared, 3000);
        morning(&shared);
        run(&shared, 3000);
        let sown = (28..=32).flat_map(|x| (28..=32).map(move |z| (x, z))).filter(|&(x, z)| block_here(&shared, x, -60, z) == "wheat").count();
        assert!(sown >= 4, "sown: {sown}");
        let (seeds, meal, bread) = shared.mobs.with(id, |m| (count(m, "wheat_seeds"), count(m, "bone_meal"), count(m, "bread"))).unwrap();
        assert!(meal < 8, "bone meal left: {meal}");
        assert!(seeds + (sown as u32) < 64, "some went in the composter: {seeds} and {sown} sown");
        assert!(bread >= 3, "bread: {bread}");
        // Its pockets are kept with it.
        let kept = shared.mobs.with(id, |m| Kept::of(m)).unwrap();
        let back = Kept::from_game(&kept.to_game(), &mut Rng(1)).unwrap();
        let full = |k: &Kept| k.pack.iter().flatten().filter(|s| crate::container::item_of(s).is_some()).cloned().collect::<Vec<_>>();
        assert_eq!((full(&back), back.work), (full(&kept), kept.work));
    }

    #[test]
    fn villagers_share_their_food() {
        let shared = flat_with_a_player();
        shared.set_day_time(10_500);
        let ids = [20.5, 21.5].map(|x| villager(&shared, (x, -60.0, 20.5)));
        shared.mobs.with(ids[0], |m| stow(m, crate::drops::stack_of(crate::drops::item_named("bread").unwrap(), 40)));
        for _ in 0..200 {
            run(&shared, 1);
            // (They stay together till it is thrown.)
            if shared.mobs.with(ids[0], |m| count(m, "bread")) == Some(40) {
                for (id, x) in ids.into_iter().zip([20.5, 21.5]) {
                    shared.mobs.with(id, |m| (m.pos, m.target) = ((x, -60.0, 20.5), None));
                }
            }
        }
        assert!(shared.mobs.with(ids[1], |m| larder(m) >= 12).unwrap());
    }
}
