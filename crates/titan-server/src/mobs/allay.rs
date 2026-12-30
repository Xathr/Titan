//! Allays: given one of something, one gathers more of the same and brings them to whoever
//! gave it, or to a note block it heard; it dances by a playing jukebox, and a dancing one
//! given an amethyst shard becomes two (the game's `Allay` and `AllayAi`).

use super::copper::heard;
use super::touch::{Reach, Took};
use super::*;
use crate::menu::Stack;

type V3 = (f64, f64, f64);
type Pos = (i32, i32, i32);

const DANCING: u8 = 16;
const CAN_DOUBLE: u8 = 17;
/// How long before it can be doubled again.
const DOUBLE_AGAIN: i64 = 6000;
/// How long it keeps to a note block after hearing it last.
const NOTE_KEPT: u16 = 600;

/// What an allay has in mind.
#[derive(Default)]
pub(super) struct Allay {
    /// The note block it takes things to, and for how much longer.
    note: Option<(Pos, u16)>,
    jukebox: Option<Pos>,
    dancing: bool,
    /// Ticks before it gathers again after throwing something.
    sated: u16,
    /// Where it drifts to, and how long it has been at that or resting.
    drift: Option<V3>,
    rest: u16,
}

fn d2(a: V3, b: V3) -> f64 {
    (a.0 - b.0).powi(2) + (a.1 - b.1).powi(2) + (a.2 - b.2).powi(2)
}

impl Allay {
    pub fn note(&self) -> Option<(Pos, u16)> {
        self.note
    }

    pub fn set_note(&mut self, note: Option<(Pos, u16)>) {
        self.note = note;
    }
}

/// Whether it can be doubled now.
fn can_double(shared: &Shared, m: &Mob) -> bool {
    copper::when(m).is_none_or(|t| shared.world_ticks() >= t)
}

/// What players are told of it.
pub(super) fn look(m: &Mob) -> Vec<DataEntry> {
    if m.kind != Kind::Allay {
        return Vec::new();
    }
    let mut out = Vec::new();
    if m.view.allay.dancing {
        out.push(DataEntry::Bool(DANCING, true));
    }
    if m.work.is_some() {
        out.push(DataEntry::Bool(CAN_DOUBLE, false));
    }
    out
}

fn show(shared: &Shared, m: &Mob, entry: DataEntry) {
    shared.players.broadcast_near(frame(&SetEntityData { entity_id: m.id, entries: vec![entry] }), cell(m.pos.0), cell(m.pos.2));
}

fn dance(shared: &Shared, m: &mut Mob, dancing: bool) {
    if m.view.allay.dancing != dancing {
        m.view.allay.dancing = dancing;
        show(shared, m, DataEntry::Bool(DANCING, dancing));
    }
}

/// The one stack it has gathered.
fn gathered(m: &Mob) -> Option<&Vec<u8>> {
    m.pack.as_ref()?.first().filter(|s| crate::container::item_of(s).is_some())
}

/// How much more of a stack it can hold.
fn room(m: &Mob, stack: &[u8]) -> u32 {
    let most = crate::iteminfo::most(&Stack::from_raw(stack));
    let Some(has) = gathered(m) else { return most };
    let same = |s: &[u8]| crate::drops::with_count(s, 1);
    if same(has) == same(stack) { most.saturating_sub(crate::drops::count_of(has)) } else { 0 }
}

/// Whether it would pick this up: the same as it holds (and the same potion), with room left.
fn wants(m: &Mob, held: &[u8], stack: &[u8]) -> bool {
    crate::container::item_of(held) == crate::container::item_of(stack) && crate::effects::potion_of(held) == crate::effects::potion_of(stack) && room(m, stack) > 0
}

/// A note block played near it: it keeps to the first it hears for as long as that goes on.
pub(super) fn hears(m: &mut Mob, note: Pos) {
    if m.view.allay.note.is_none_or(|(at, _)| at == note) {
        m.view.allay.note = Some((note, NOTE_KEPT));
    }
}

/// Where it brings things: the note block it likes, or its player (their eyes).
fn delivers_to(shared: &Shared, m: &mut Mob) -> Option<V3> {
    if let Some((at, _)) = m.view.allay.note {
        let middle = (f64::from(at.0) + 0.5, f64::from(at.1) + 1.5, f64::from(at.2) + 0.5);
        if d2(middle, m.pos) <= 1024.0 * 1024.0 && block_here(shared, at.0, at.1, at.2) == "note_block" {
            return Some(middle);
        }
        m.view.allay.note = None;
    }
    let feet = shared.players.friend(m.owner?)?;
    (d2(feet, m.pos) < 64.0 * 64.0).then_some((feet.0, feet.1 + 1.62, feet.2))
}

fn throw(shared: &Shared, m: &Mob, stack: Vec<u8>, to: V3) {
    let from = (m.pos.0, m.pos.1 + 0.16, m.pos.2);
    let d = (to.0 - m.pos.0, to.1 - m.pos.1, to.2 - m.pos.2);
    let far = (d.0 * d.0 + d.1 * d.1 + d.2 * d.2).sqrt();
    let k = if far < 1e-5 { 0.0 } else { 1.0 / far };
    shared.drops.spawn_thrown_by(&shared.players, shared.next_entity_id(), from, (d.0 * k * 0.2, d.1 * k * 0.3, d.2 * k * 0.2), stack, 10, "allay");
}

/// A tick of an allay: what it does, and its flight.
pub(super) fn fly(shared: &Shared, m: &mut Mob, rng: &mut Rng) {
    let before = m.pos;
    let now = shared.world_ticks();
    m.view.allay.sated = m.view.allay.sated.saturating_sub(1);
    m.view.allay.note = m.view.allay.note.and_then(|(at, left)| Some((at, left.checked_sub(1).filter(|l| *l > 0)?)));
    if m.view.tick % 10 == 0 {
        m.health = (m.health + 1.0).min(m.most_health());
    }
    if m.work.is_some() && can_double(shared, m) {
        m.work = None;
        show(shared, m, DataEntry::Bool(CAN_DOUBLE, true));
    }
    // Every second it notices the jukebox it dances to stop, or another start.
    if m.view.tick % 20 == 0 {
        let playing = |at: Pos| shared.world.entities().jukebox(at).is_some_and(|j| j.since.is_some());
        let close = |at: Pos| d2((f64::from(at.0) + 0.5, f64::from(at.1) + 0.5, f64::from(at.2) + 0.5), m.pos) < 100.0;
        if !m.view.allay.jukebox.is_some_and(|at| playing(at) && close(at)) {
            m.view.allay.jukebox = shared.world.entities().all_jukeboxes().into_iter().find(|(at, j)| j.since.is_some() && close(*at)).map(|(at, _)| at);
        }
        let dancing = m.view.allay.jukebox.is_some();
        if m.panic == 0 || !dancing {
            dance(shared, m, dancing);
        }
    }
    if m.panic > 0 {
        dance(shared, m, false);
    }
    let held = m.held().map(|p| p.stack().to_raw());
    let gathers = m.view.allay.sated == 0 && shared.rules.on(crate::gamerules::rule::MOB_GRIEFING);
    let mut seen = None;
    if let Some(held) = held.filter(|_| gathers) {
        // What it can reach it takes, as much as it has room for.
        if let Some((id, _, stack)) = shared.drops.nearest_like(m.pos, (1.175, 1.6), true, |s| wants(m, &held, s)) {
            let most = room(m, &stack);
            if let Some(got) = shared.drops.take_some(&shared.players, id, m.id, most) {
                let had = gathered(m).map_or(0, |s| crate::drops::count_of(s));
                let all = crate::drops::with_count(&got, had + crate::drops::count_of(&got));
                m.pack = all.map(|s| vec![s]);
            }
        }
        let eye = (m.pos.0, m.pos.1 + 0.36, m.pos.2);
        seen = shared.drops.nearest_like(m.pos, (32.0, 16.0), false, |s| wants(m, &held, s)).map(|(_, at, _)| at).filter(|at| in_sight(shared, eye, (at.0, at.1 + 0.2, at.2)));
    }
    let note_target = m.view.allay.note.map(|(at, _)| at).filter(|&at| block_here(shared, at.0, at.1, at.2) == "note_block");
    let home = delivers_to(shared, m);
    if let (Some(stack), Some(to)) = (gathered(m).cloned(), home) {
        // By whom it brings them to, it throws them over one at a time.
        if d2(to, (m.pos.0, m.pos.1 + 0.36, m.pos.2)) < 9.0 {
            if let Some(one) = crate::drops::with_count(&stack, 1) {
                // Delivering to a note block tells the allay's player (`allay_drop_item_on_block`).
                if let Some(at) = note_target
                    && let Some(owner) = m.owner
                    && let Some(player) = shared.players.friend(owner)
                    && d2(player, m.pos) < 64.0 * 64.0
                    && let Some(state) = shared.world.block_at(at.0, at.1, at.2)
                    && let Some(item) = crate::container::item_of(&one).and_then(crate::drops::item_name)
                {
                    let blocks = shared.world.blocks();
                    crate::advancements::award(shared, owner, "allay_drop_item_on_block", &crate::advancements::Event { item: Some(item), block: Some((blocks, state)), ..Default::default() });
                }
                throw(shared, m, one, (to.0, to.1 + 1.0, to.2));
            }
            let left = crate::drops::count_of(&stack).saturating_sub(1);
            m.pack = (left > 0).then(|| crate::drops::with_count(&stack, left)).flatten().map(|s| vec![s]);
            m.view.allay.sated = 60;
            if now % 7 == 0 && rng.unit() < 0.9 {
                heard(shared, m, "entity.allay.item_thrown");
            }
        }
    }
    // Where to, how fast, and how near is near enough.
    let far = |to: V3| d2(to, m.pos).sqrt();
    let goal = if m.panic > 0 {
        let to = *m.view.allay.drift.get_or_insert_with(|| spot(shared, m.pos, 5, rng));
        Some((to, 2.5, 0.5))
    } else if let Some(at) = seen {
        m.view.allay.drift = None;
        Some((at, 1.75, 0.0))
    } else if let Some(to) = home.filter(|to| gathered(m).is_some() || far(*to) > 16.0) {
        m.view.allay.drift = None;
        Some((to, 2.25, if gathered(m).is_some() { 2.0 } else { 4.0 }))
    } else {
        if m.view.allay.rest > 0 {
            m.view.allay.rest -= 1;
        } else if m.view.allay.drift.is_none() && rng.next() % 2 == 0 {
            m.view.allay.drift = Some(spot(shared, m.pos, 10, rng));
            m.view.allay.rest = 200;
        } else {
            m.view.allay.drift = None;
            m.view.allay.rest = 30 + (rng.next() % 31) as u16;
        }
        m.view.allay.drift.map(|to| (to, 1.0, 0.5))
    };
    match goal {
        Some((to, _, near)) if far(to) <= f64::max(near, 0.05) => {
            if m.view.allay.drift.take().is_some() {
                m.view.allay.rest = 30 + (rng.next() % 31) as u16;
            }
        }
        Some((to, speed, _)) => {
            // Its push along the way there is its flying speed (0.1) by how hurried it is, squared.
            let d = (to.0 - m.pos.0, to.1 - m.pos.1, to.2 - m.pos.2);
            let length = far(to);
            let push = 0.0098 * speed * speed * length.min(1.0) / length;
            m.vel = (m.vel.0 + d.0 * push, m.vel.1 + d.1 * push, m.vel.2 + d.2 * push);
            if d.0.abs() + d.2.abs() > 0.1 {
                m.yaw = turn_towards(m.yaw, (d.2.atan2(d.0).to_degrees() - 90.0) as f32, 90.0);
            }
        }
        None => {}
    }
    let world = physics::World { shared, on_lava: false };
    let mut body = physics::Body { pos: m.pos, vel: m.vel, ..Default::default() };
    let build = physics::Build { width: 0.35, height: 0.6, step: 0.0, jump: 0.0, gravity: 0.0, on_lava: false, low: false, feel: Default::default() };
    physics::move_body(&world, &mut body, &build);
    // Something in its way: over it.
    if body.horizontal_collision && goal.is_some() {
        body.vel.1 += 0.05;
    }
    let drag = if water_at(shared, cell(m.pos.0), cell(m.pos.1 + 0.3), cell(m.pos.2)) { 0.8 } else { 0.91 };
    m.pos = body.pos;
    m.vel = (body.vel.0 * drag, body.vel.1 * drag, body.vel.2 * drag);
    m.on_ground = false;
    m.fall = 0.0;
    m.dirty = m.pos != before;
}

/// Somewhere open to fly to, up to `reach` blocks off.
pub(super) fn spot(shared: &Shared, from: V3, reach: i32, rng: &mut Rng) -> V3 {
    let within = f64::from(reach);
    for _ in 0..10 {
        let (x, z) = (cell(from.0 + rng.range(-within, within)), cell(from.2 + rng.range(-within, within)));
        let low = cell(from.1) + (rng.next() % 15) as i32 - 9;
        if let Some(y) = (low..low + 12).find(|y| passable(shared, x, *y, z) && !water_at(shared, x, *y, z)) {
            return (f64::from(x) + 0.5, f64::from(y) + 0.3, f64::from(z) + 0.5);
        }
    }
    from
}

/// Something held out to it.
pub(super) fn touched(shared: &Shared, m: &mut Mob, by: &Reach<'_>) -> Option<Took> {
    if let Some(piece) = m.held().map(gear::Piece::stack) {
        // An empty hand has back what it was given, and all it has gathered falls.
        if !by.held.is_empty() {
            return None;
        }
        m.gear.retain(|g| g.0 != 0);
        script::show_gear(shared, m, &[0]);
        heard(shared, m, "entity.allay.item_taken");
        for stack in m.pack.take().into_iter().flatten().filter(|s| crate::container::item_of(s).is_some()) {
            throw(shared, m, stack, m.pos);
        }
        m.owner = None;
        return Some(Took::Given(piece));
    }
    if by.held.is_empty() {
        return None;
    }
    m.gear.extend(gear::Piece::of(0, Stack { count: 1, ..by.held.clone() }, gear::KEPT));
    script::show_gear(shared, m, &[]);
    heard(shared, m, "entity.allay.item_given");
    m.owner = Some(by.who);
    Some(Took::One)
}

/// Whether this would double it now.
pub(super) fn doubles(shared: &Shared, m: &Mob, name: &str) -> bool {
    m.kind == Kind::Allay && m.view.allay.dancing && crate::script::packs::in_tag("item", "duplicates_allays", name) && can_double(shared, m)
}

/// A dancing one becomes two, neither of which can be doubled again for a while.
pub(super) fn double(shared: &Shared, m: &mut Mob, rng: &mut Rng) -> Mob {
    let again = shared.world_ticks() + DOUBLE_AGAIN;
    let mut other = make(shared, Kind::Allay, m.pos, m.home, rng);
    other.marks.set |= STAYS;
    for one in [&mut *m, &mut other] {
        copper::set_when(one, again);
        show(shared, one, DataEntry::Bool(CAN_DOUBLE, false));
    }
    shared.players.broadcast_near(frame(&EntityEvent { entity_id: m.id, event: 18 }), cell(m.pos.0), cell(m.pos.2));
    heard(shared, m, "block.amethyst_block.chime");
    other
}

#[cfg(test)]
mod tests {
    use super::*;

    const ME: Uuid = Uuid::from_u128(1);

    fn stack(name: &str, count: u32) -> Vec<u8> {
        crate::drops::stack_of(crate::drops::item_named(name).unwrap(), count)
    }

    fn placed(shared: &Shared, name: &str, at: V3) -> i32 {
        shared.mobs.summon(shared, name, at);
        shared.mobs.state().list.last().unwrap().id
    }

    #[test]
    fn an_allay_gathers_what_it_was_given_and_brings_it() {
        let shared = crate::mobs::tests::flat_with_a_player();
        shared.players.set_game_mode("Near", 0);
        let id = placed(&shared, "allay", (16.5, -59.0, 12.5));
        let give = |held: &Stack| shared.mobs.touch(&shared, &Reach { who: ME, held, sneaking: false, creative: false }, id);
        assert_eq!(give(&Stack::from_raw(&stack("cobblestone", 5))), Some(Took::One));
        assert_eq!(give(&Stack::from_raw(&stack("dirt", 1))), None);
        // Its own player cannot hurt it.
        shared.mobs.hurt(&shared, (12.0, -60.0, 12.0), (Some((ME, 0)), "player_attack"), id, 5.0, 9.0);
        assert_eq!(shared.mobs.with(id, |m| m.health), Some(20.0));
        shared.drops.spawn(&shared.players, shared.next_entity_id(), (24.5, -59.9, 12.5), stack("cobblestone", 3));
        shared.drops.spawn(&shared.players, shared.next_entity_id(), (24.5, -59.9, 14.5), stack("dirt", 3));
        let mut had = 0;
        for t in 1..=400 {
            shared.drops.tick(&shared);
            shared.mobs.tick(&shared, t);
            had = had.max(shared.mobs.with(id, |m| gathered(m).map_or(0, |s| crate::drops::count_of(s))).unwrap());
        }
        assert_eq!(had, 3, "it took the cobblestone and nothing else");
        assert!(shared.mobs.with(id, |m| gathered(m).is_none()).unwrap(), "it threw them over");
        // Back it comes with an empty hand.
        assert!(matches!(give(&Stack::EMPTY), Some(Took::Given(s)) if s.count == 1));
        assert_eq!(shared.mobs.with(id, |m| m.owner), Some(None));
    }

    #[test]
    fn a_dancing_allay_doubles() {
        let shared = crate::mobs::tests::flat_with_a_player();
        let id = placed(&shared, "allay", (16.5, -59.0, 12.5));
        let shard = Stack::from_raw(&stack("amethyst_shard", 2));
        shared.mobs.with(id, |m| m.view.allay.dancing = true);
        let count = || shared.mobs.state().list.iter().filter(|m| m.kind == Kind::Allay).count();
        let give = || shared.mobs.touch(&shared, &Reach { who: ME, held: &shard, sneaking: false, creative: false }, id);
        assert_eq!((give(), count()), (Some(Took::One), 2));
        // Not again so soon: it holds the shard instead.
        assert_eq!((give(), count()), (Some(Took::One), 2));
        assert!(shared.mobs.with(id, |m| m.holds("amethyst_shard")).unwrap());
    }

    #[test]
    fn a_note_block_draws_what_it_brings() {
        let shared = crate::mobs::tests::flat_with_a_player();
        let note = shared.world.blocks().state_of("note_block").unwrap();
        shared.edit_block((20, -60, 20), note).unwrap();
        let id = placed(&shared, "allay", (16.5, -59.0, 16.5));
        shared.mobs.with(id, |m| m.pack = Some(vec![stack("dirt", 2)]));
        crate::redstone::play_note(&shared, (20, -60, 20));
        for t in 1..=150 {
            shared.mobs.tick(&shared, t);
        }
        assert_eq!(shared.drops.swept().len(), 2);
    }
}
