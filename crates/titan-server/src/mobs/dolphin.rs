//! Dolphins: fed a fish, one leads the way to the nearest shipwreck or ocean ruin; it swims
//! with players who swim, lending them speed, and plays with things in the water
//! (the game's `Dolphin` and its goals).

use super::copper::heard;
use super::*;

type V3 = (f64, f64, f64);

const GOT_FISH: u8 = 18;
/// Its speed at an unhurried swim, in blocks a tick.
const SPEED: f64 = 0.24;

/// What was found once the search is over: where (east and south), if anywhere.
type Found = std::sync::OnceLock<Option<(i32, i32)>>;

/// What a dolphin has in mind.
#[derive(Default)]
pub(super) struct Dolphin {
    pub fed: bool,
    /// Where it leads, once that is worked out (in the background), if there is anything.
    leads: Option<std::sync::Arc<Found>>,
    /// The next bit of the way there, and how long it has been at it.
    way: Option<(V3, u16)>,
    /// Who it swims with.
    with: Option<Uuid>,
    /// How long it has had the thing in its mouth, and before it goes for another.
    toy: u8,
    bored: u16,
}

pub(super) fn look(m: &Mob) -> Option<DataEntry> {
    (m.kind == Kind::Dolphin && m.view.dolphin.fed).then_some(DataEntry::Bool(GOT_FISH, true))
}

/// Given a fish or done leading.
pub(super) fn set_fed(shared: &Shared, m: &mut Mob, fed: bool) {
    m.view.dolphin.fed = fed;
    m.view.dolphin.leads = None;
    m.view.dolphin.way = None;
    shared.players.broadcast_near(frame(&SetEntityData { entity_id: m.id, entries: vec![DataEntry::Bool(GOT_FISH, fed)] }), cell(m.pos.0), cell(m.pos.2));
}

fn sparkle(shared: &Shared, m: &Mob) {
    shared.players.broadcast_near(frame(&EntityEvent { entity_id: m.id, event: 38 }), cell(m.pos.0), cell(m.pos.2));
}

/// The way to what it leads to: some water up to sixteen blocks nearer it.
fn way_to(shared: &Shared, from: V3, to: (i32, i32), rng: &mut Rng) -> Option<V3> {
    let straight = (f64::from(to.1) + 0.5 - from.2).atan2(f64::from(to.0) + 0.5 - from.0);
    for (reach, up, wide) in [(16.0, 1.0, std::f64::consts::FRAC_PI_8), (8.0, 4.0, std::f64::consts::FRAC_PI_2), (8.0, 5.0, std::f64::consts::FRAC_PI_2)] {
        for _ in 0..10 {
            let (angle, far) = (straight + rng.range(-wide, wide), rng.range(0.3, 1.0) * reach);
            let at = (from.0 + angle.cos() * far, from.1 + rng.range(-up, up), from.2 + angle.sin() * far);
            if water_at(shared, cell(at.0), cell(at.1), cell(at.2)) && in_sight(shared, (from.0, from.1 + 0.3, from.2), at) {
                return Some(at);
            }
        }
    }
    None
}

/// Where it goes this tick and how fast, if it has something in mind.
pub(super) fn mind(shared: &Shared, m: &mut Mob, rng: &mut Rng) -> Option<(V3, f64)> {
    toss(shared, m, rng);
    if m.view.dolphin.fed {
        return lead(shared, m, rng);
    }
    let d2 = |p: V3| (p.0 - m.pos.0).powi(2) + (p.1 - m.pos.1).powi(2) + (p.2 - m.pos.2).powi(2);
    // (Not one it is angry with.)
    let swimmers: Vec<_> = shared.players.swimmers().into_iter().filter(|(who, _)| m.angry == 0 || m.prey != Some(*who)).collect();
    let with = m.view.dolphin.with;
    let reach = |who: Uuid| if with == Some(who) { 256.0 } else { 100.0 };
    let near = swimmers.into_iter().filter(|(who, at)| d2(*at) < reach(*who)).min_by(|a, b| (with != Some(a.0)).cmp(&(with != Some(b.0))).then(d2(a.1).total_cmp(&d2(b.1))));
    m.view.dolphin.with = near.map(|n| n.0);
    if let Some((who, at)) = near {
        if with != Some(who) || rng.next() % 6 == 0 {
            if let Some(id) = crate::effects::effect_id("dolphins_grace") {
                shared.players.give_effect(who, crate::effects::Effect { id, amplifier: 0, ticks: 100, how: 0 });
            }
        }
        return Some((if d2(at) < 6.25 { m.pos } else { at }, 4.0 * SPEED));
    }
    if m.hunting || m.held().is_some() {
        return None;
    }
    m.view.dolphin.bored = m.view.dolphin.bored.saturating_sub(1);
    if m.view.dolphin.bored > 0 {
        return None;
    }
    let (id, at, _) = shared.drops.nearest_like(m.pos, (8.0, 8.0), true, |_| true)?;
    if !water_at(shared, cell(at.0), cell(at.1 + 0.1), cell(at.2)) {
        return None;
    }
    if (at.0 - m.pos.0).abs() < 1.5 && (at.2 - m.pos.2).abs() < 1.5 && (at.1 - m.pos.1).abs() < 0.8 && shared.rules.on(crate::gamerules::rule::MOB_GRIEFING) {
        if let Some(stack) = shared.drops.take_some(&shared.players, id, m.id, u32::MAX) {
            m.gear.extend(gear::Piece::of(0, crate::menu::Stack::from_raw(&stack), gear::KEPT));
            script::show_gear(shared, m, &[]);
            heard(shared, m, "entity.dolphin.play");
            m.view.dolphin.toy = 3;
        }
        return None;
    }
    Some((at, 1.2 * SPEED))
}

/// What it has in its mouth it lets go of again, ahead of it.
fn toss(shared: &Shared, m: &mut Mob, rng: &mut Rng) {
    if m.view.dolphin.toy > 0 {
        m.view.dolphin.toy -= 1;
        return;
    }
    let Some(stack) = m.held().map(gear::Piece::stack) else { return };
    m.gear.retain(|g| g.0 != 0);
    script::show_gear(shared, m, &[0]);
    let (yaw, dir, off) = (f64::from(m.yaw).to_radians(), rng.range(0.0, std::f64::consts::TAU), rng.range(0.0, 0.02));
    let vel = (-yaw.sin() * 0.3 + dir.cos() * off, 0.0, yaw.cos() * 0.3 + dir.sin() * off);
    shared.drops.spawn_moving(&shared.players, shared.next_entity_id(), (m.pos.0, m.pos.1, m.pos.2), vel, stack.to_raw(), 40);
    m.view.dolphin.bored = (rng.next() % 100) as u16;
}

fn lead(shared: &Shared, m: &mut Mob, rng: &mut Rng) -> Option<(V3, f64)> {
    let Some(found) = m.view.dolphin.leads.clone() else {
        // Looking for it takes a while, so not in the tick.
        let slot = std::sync::Arc::new(std::sync::OnceLock::new());
        m.view.dolphin.leads = Some(slot.clone());
        let at = (cell(m.pos.0), cell(m.pos.2));
        match shared.world.structure_finder() {
            Some(finder) => {
                std::thread::spawn(move || {
                    let names = crate::extras::get().names_in("worldgen/structure", &"#minecraft:dolphin_located".into());
                    let far = |p: &(i32, i32)| i64::from(p.0 - at.0).pow(2) + i64::from(p.1 - at.1).pow(2);
                    let nearest = names.iter().filter_map(|n| finder.nearest(n.trim_start_matches("minecraft:"), at.0, at.1)).min_by_key(far);
                    let _ = slot.set(nearest);
                });
            }
            None => drop(slot.set(None)),
        }
        return None;
    };
    let to = match found.get() {
        None => return None,
        Some(None) => {
            set_fed(shared, m, false);
            return None;
        }
        Some(Some(to)) => *to,
    };
    if (f64::from(to.0) + 0.5 - m.pos.0).hypot(f64::from(to.1) + 0.5 - m.pos.2) < 4.0 {
        set_fed(shared, m, false);
        return None;
    }
    let there = |at: V3| (at.0 - m.pos.0).hypot(at.2 - m.pos.2) < 1.0;
    let way = match m.view.dolphin.way {
        Some((at, left)) if left > 0 && !there(at) => Some((at, left - 1)),
        None => {
            sparkle(shared, m);
            way_to(shared, m.pos, to, rng).map(|at| (at, 100))
        }
        _ => way_to(shared, m.pos, to, rng).map(|at| (at, 100)),
    };
    if rng.next() % 80 == 0 {
        sparkle(shared, m);
    }
    let Some((at, _)) = way else {
        // No way on through the water.
        set_fed(shared, m, false);
        return None;
    };
    m.view.dolphin.way = way;
    Some((at, 1.3 * SPEED))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::menu::Stack;
    use crate::mobs::touch::{Reach, Took};

    fn pool(shared: &Shared) {
        let water = shared.world.blocks().state_of("water").unwrap();
        for (x, y, z) in (12..=30).flat_map(|x| (-60..=-56).flat_map(move |y| (8..=16).map(move |z| (x, y, z)))) {
            shared.edit_block((x, y, z), water).unwrap();
        }
    }

    fn placed(shared: &Shared, name: &str, at: V3) -> i32 {
        shared.mobs.summon(shared, name, at);
        shared.mobs.state().list.last().unwrap().id
    }

    #[test]
    fn a_dolphin_plays_with_things_in_the_water() {
        let shared = crate::mobs::tests::flat_with_a_player();
        pool(&shared);
        let id = placed(&shared, "dolphin", (20.5, -58.5, 12.5));
        let shell = crate::drops::stack_of(crate::drops::item_named("nautilus_shell").unwrap(), 1);
        shared.drops.spawn(&shared.players, shared.next_entity_id(), (25.5, -58.0, 12.5), shell);
        let mut held = false;
        for t in 1..=300 {
            shared.drops.tick(&shared);
            shared.mobs.tick(&shared, t);
            held |= shared.mobs.with(id, |m| m.holds("nautilus_shell")).unwrap();
        }
        assert!(held);
        assert_eq!(shared.drops.positions().len() + usize::from(shared.mobs.with(id, |m| m.holds("nautilus_shell")).unwrap()), 1);
    }

    #[test]
    fn a_fed_dolphin_leads_on_and_forgets_it_where_there_is_nothing() {
        let shared = crate::mobs::tests::flat_with_a_player();
        pool(&shared);
        let id = placed(&shared, "dolphin", (14.5, -58.5, 12.5));
        let cod = Stack::new(crate::drops::item_named("cod").unwrap(), 2);
        assert_eq!(shared.mobs.touch(&shared, &Reach { who: Uuid::from_u128(1), held: &cod, sneaking: false, creative: false }, id), Some(Took::One));
        // As if a wreck was found to the east.
        let slot = std::sync::Arc::new(std::sync::OnceLock::new());
        slot.set(Some((27, 12))).unwrap();
        shared.mobs.with(id, |m| m.view.dolphin.leads = Some(slot)).unwrap();
        for t in 1..=200 {
            shared.mobs.tick(&shared, t);
            if !shared.mobs.with(id, |m| m.view.dolphin.fed).unwrap() {
                break;
            }
        }
        let (fed, x) = shared.mobs.with(id, |m| (m.view.dolphin.fed, m.pos.0)).unwrap();
        assert!(!fed && x > 22.0, "{fed} {x}");
    }

    #[test]
    fn fish_die_on_land() {
        let shared = crate::mobs::tests::flat_with_a_player();
        let cod = placed(&shared, "cod", (20.5, -60.0, 12.5));
        let dolphin = placed(&shared, "dolphin", (22.5, -60.0, 16.5));
        for t in 1..=400 {
            shared.mobs.tick(&shared, t);
        }
        assert!(shared.mobs.with(cod, |m| m.dead > 0) != Some(false));
        assert_eq!(shared.mobs.with(dolphin, |m| m.health), Some(10.0));
    }
}
