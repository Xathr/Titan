//! Camels sit down and get up again as they please, carry two, and dash (the game's `Camel`).

use super::copper::heard;
use super::*;

const DASHES: u8 = 19;
/// Since when it has stood, or (below nought) sat: where that is, and the number of its kind.
const SINCE: (u8, i32) = (20, 2);
const STANDS: i32 = 0;
const SITS: i32 = 10;

#[derive(Default)]
pub(super) struct Hump {
    /// The world's time when it last got up, or that when it last sat down, below nought.
    pub since: i64,
    /// Its rider is pressing forwards.
    pub onward: bool,
    dashing: bool,
    dash_wait: u8,
}

pub(super) fn is(kind: Kind) -> bool {
    matches!(kind, Kind::Camel | Kind::CamelHusk)
}

fn sits(m: &Mob) -> bool {
    m.view.hump.since < 0
}

fn been(shared: &Shared, m: &Mob) -> i64 {
    shared.world_ticks() - m.view.hump.since.abs()
}

/// Half way up or down.
fn moving(shared: &Shared, m: &Mob) -> bool {
    m.view.hump.since != 0 && been(shared, m) < if sits(m) { 40 } else { 52 }
}

/// Sitting, or getting up or down, it goes nowhere.
pub(super) fn still(shared: &Shared, m: &Mob) -> bool {
    is(m.kind) && (sits(m) || moving(shared, m))
}

pub(super) fn data(m: &Mob) -> Vec<DataEntry> {
    if !is(m.kind) || m.view.hump.since == 0 {
        return Vec::new();
    }
    let mut since = Vec::new();
    titan_protocol::WriteExt::write_varlong(&mut since, m.view.hump.since);
    vec![DataEntry::Pose(if sits(m) { SITS } else { STANDS }), DataEntry::Raw(SINCE.0, SINCE.1, since)]
}

fn changes(shared: &Shared, m: &mut Mob, since: i64) {
    m.view.hump.since = since;
    shared.players.broadcast_near(frame(&SetEntityData { entity_id: m.id, entries: data(m) }), cell(m.pos.0), cell(m.pos.2));
}

fn sound(m: &Mob, what: &str) -> String {
    format!("entity.{}.{what}", m.kind.name())
}

fn stands_up(shared: &Shared, m: &mut Mob) {
    heard(shared, m, &sound(m, "stand"));
    changes(shared, m, shared.world_ticks().max(1));
}

/// Hurt, or in the water, it is up at once.
pub(super) fn springs_up(shared: &Shared, m: &mut Mob) {
    if is(m.kind) && still(shared, m) {
        changes(shared, m, (shared.world_ticks() - 53).max(1));
    }
}

/// Its lead went taut.
pub(super) fn pulled(shared: &Shared, m: &mut Mob) {
    if is(m.kind) && sits(m) && !moving(shared, m) {
        stands_up(shared, m);
    }
}

pub(super) fn tick(shared: &Shared, m: &mut Mob, carries: bool, rng: &mut Rng) {
    let feet = (cell(m.pos.0), cell(m.pos.1), cell(m.pos.2));
    let wet = water_at(shared, feet.0, cell(m.pos.1 + 0.1), feet.2);
    let hump = &mut m.view.hump;
    if hump.dash_wait > 0 {
        hump.dash_wait -= 1;
        let (over, ready) = (hump.dashing && hump.dash_wait < 50, hump.dash_wait == 0);
        if over && (wet || firm(shared, feet.0, cell(m.pos.1 - 0.1), feet.2)) {
            m.view.hump.dashing = false;
            shared.players.broadcast_near(frame(&SetEntityData { entity_id: m.id, entries: vec![DataEntry::Bool(DASHES, false)] }), feet.0, feet.2);
        }
        if ready {
            heard(shared, m, &sound(m, "dash_ready"));
        }
    }
    if wet && sits(m) {
        springs_up(shared, m);
    }
    let led = m.rider.is_some() && m.saddled;
    if still(shared, m) {
        m.wait = m.wait.max(5);
    }
    if moving(shared, m) {
        return;
    }
    if sits(m) && (led && m.view.hump.onward || !led && m.view.lead.is_none() && m.target.is_some()) {
        return stands_up(shared, m);
    }
    // One of four things it may do next, each taking it a couple of seconds.
    let idle = m.target.is_none() && m.panic == 0 && m.love == 0 && !m.view.tempted;
    if idle && !led && !carries && !wet && m.view.lead.is_none() && m.mount.is_none() && (m.on_ground || sits(m)) && been(shared, m) >= 400 && rng.next() % if sits(m) { 45 } else { 180 } == 0 {
        if sits(m) {
            return stands_up(shared, m);
        }
        heard(shared, m, &sound(m, "sit"));
        m.path.clear();
        changes(shared, m, -shared.world_ticks().max(1));
    }
}

impl Mobs {
    /// The rider of a creature pressed the keys they go by, or let go.
    pub fn press(&self, rider: Uuid, onward: bool) {
        if let Some(m) = self.state().list.iter_mut().find(|m| is(m.kind) && m.rider.is_some_and(|r| r.0 == rider)) {
            m.view.hump.onward = onward;
        }
    }

    /// The rider of a creature sets it leaping: a camel dashes (their game moves it).
    pub fn leaps(&self, shared: &Shared, rider: Uuid) {
        let mut state = self.state();
        let Some(m) = state.list.iter_mut().find(|m| is(m.kind) && m.saddled && m.rider.is_some_and(|r| r.0 == rider)) else { return };
        if m.view.hump.dash_wait > 0 || still(shared, m) {
            return;
        }
        heard(shared, m, &sound(m, "dash"));
        crate::vibrations::emit(shared, "entity_action", m.pos, crate::vibrations::Who::Creature(m.id));
        (m.view.hump.dashing, m.view.hump.dash_wait) = (true, 55);
        shared.players.broadcast_near(frame(&SetEntityData { entity_id: m.id, entries: vec![DataEntry::Bool(DASHES, true)] }), cell(m.pos.0), cell(m.pos.2));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mobs::tests::flat_with_a_player;

    #[test]
    fn a_camel_sits_by_itself_gets_up_for_its_rider_and_carries_two() {
        let shared = flat_with_a_player();
        let mut m = make(&shared, Kind::Camel, (4.5, -60.0, 4.5), Some((0, 0)), &mut Rng(3));
        m.baby = 0;
        let id = m.id;
        shared.mobs.state().list.push(m);
        let run = |ticks: i64| {
            for _ in 0..ticks {
                shared.advance_world();
                shared.mobs.tick(&shared, shared.world_ticks());
            }
        };
        let up = || shared.mobs.with(id, |m| !sits(m)).unwrap();
        run(300);
        assert!(up(), "it has not stood long enough");
        for _ in 0..8000 {
            run(1);
            if !up() {
                break;
            }
        }
        assert!(!up());
        run(41);
        let at = shared.mobs.with(id, |m| m.pos).unwrap();
        // Two get on with no saddle, and a third does not.
        let who = |n: u128| (Uuid::from_u128(n), 100 + n as i32);
        assert_eq!(shared.mobs.ride(&shared, who(7), id, &crate::menu::Stack::EMPTY), Some(false));
        assert_eq!(shared.mobs.ride(&shared, who(8), id, &crate::menu::Stack::EMPTY), Some(false));
        assert_eq!(shared.mobs.ride(&shared, who(9), id, &crate::menu::Stack::EMPTY), None);
        assert!(shared.mobs.steer(&shared, who(7).0, at, 0.0).is_none(), "nobody steers it bareback");
        shared.mobs.with(id, |m| m.saddled = true);
        run(20);
        assert!(!up() && shared.mobs.with(id, |m| m.pos) == Some(at));
        shared.mobs.press(who(7).0, true);
        run(1);
        assert!(up());
        shared.mobs.leaps(&shared, who(7).0);
        assert!(!shared.mobs.with(id, |m| m.view.hump.dashing).unwrap(), "still getting up");
        run(60);
        shared.mobs.leaps(&shared, who(7).0);
        assert!(shared.mobs.with(id, |m| m.view.hump.dashing).unwrap());
        run(8);
        assert!(!shared.mobs.with(id, |m| m.view.hump.dashing).unwrap());
    }
}
