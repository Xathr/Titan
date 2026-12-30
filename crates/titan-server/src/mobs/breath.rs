//! Creatures want for air: with their eyes under water they run out of breath in fifteen
//! seconds and drown, and inside a solid block they suffocate (the game's
//! `LivingEntity.baseTick`).

use super::*;

/// How many ticks of air a creature has.
fn air(kind: Kind) -> u16 {
    if kind == Kind::Dolphin { 4800 } else { 300 }
}

/// Whether water does one no harm: it breathes there, or never needs to.
fn at_home(m: &Mob) -> bool {
    m.kind == Kind::IronGolem || m.kind == Kind::SulfurCube && cube::full(m) || crate::script::packs::in_tag("entity_type", "can_breathe_under_water", m.kind.name())
}

/// Whether nobody could see out of a block: a whole one that lets no light through.
fn smothers(shared: &Shared, at: (i32, i32, i32)) -> bool {
    let blocks = shared.world.blocks();
    let whole = |s: u16| blocks.dampening(s) >= 15 && [(0, 1, 0), (0, -1, 0), (0, 0, -1), (1, 0, 0)].into_iter().all(|side| crate::support::sturdy(s, side));
    shared.world.block_at_resident(at.0, at.1, at.2).is_some_and(whole)
}

/// How high its eyes are: a young one's are half way down.
pub(super) fn eyes(m: &Mob) -> f64 {
    m.kind.attr().eye * if m.baby > 0 { 0.5 } else { 1.0 } * m.marks.scale.unwrap_or(1.0)
}

pub(super) fn tick(shared: &Shared, m: &mut Mob, ticks: i64, blows: &mut Vec<Blow>) {
    let eye = (cell(m.pos.0), cell(m.pos.1 + eyes(m)), cell(m.pos.2));
    let at = m.pos;
    let state = shared.world.block_at_resident(eye.0, eye.1, eye.2).unwrap_or(0);
    let under = state != 0 && {
        // (Up to the water's own surface, which in the topmost block is a little lower.)
        let top = if water_at(shared, eye.0, eye.1 + 1, eye.2) { 1.0 } else { 8.0 / 9.0 };
        water_at(shared, eye.0, eye.1, eye.2) && shared.world.blocks().name_of(state) != "bubble_column" && at.1 + eyes(m) < f64::from(eye.1) + top
    };
    let most = air(m.kind);
    if !under || m.view.wanting > 0 && m.kind == Kind::Dolphin && !water_at(shared, eye.0, eye.1 + 1, eye.2) {
        m.view.wanting = if m.kind == Kind::Dolphin { 0 } else { m.view.wanting.min(most).saturating_sub(4) };
    } else if !at_home(m) && !m.view.under.iter().any(|e| Some(e.id) == crate::effects::effect_id("water_breathing")) {
        // (More oxygen: a breath lasts longer, by chance.)
        let bonus = m.marks.own(own::OXYGEN_BONUS).unwrap_or(0.0);
        if bonus <= 0.0 || shared.drops.roll() < 1.0 / (bonus + 1.0) {
            m.view.wanting += 1;
        }
        // A dolphin comes up in time.
        if m.kind == Kind::Dolphin && m.view.wanting > most - 140 {
            m.view.ways.drive = Some(((at.0, at.1 + 8.0, at.2), 1.0));
        }
        if m.view.wanting >= most + 20 {
            m.view.wanting = most;
            shared.players.broadcast_near(frame(&EntityEvent { entity_id: m.id, event: 67 }), eye.0, eye.2);
            blows.push((m.id, 2.0, at, ("drown", None)));
        }
    }
    // (A blow lands at most every half second, so that is how often it is looked at.)
    if (ticks + i64::from(m.id)) % 10 == 0 && !matches!(m.kind, Kind::Vex | Kind::Shulker) && !m.asleep {
        let half = m.kind.attr().width * if m.baby > 0 { 0.2 } else { 0.4 };
        let (west, east, north, south) = (cell(at.0 - half), cell(at.0 + half), cell(at.2 - half), cell(at.2 + half));
        // (Those that swim and fly are not held off walls by their whole width here, as the game
        // does: they are in one only when all of them is.)
        let loose = m.kind.flies() || m.kind.swims() || water_at(shared, eye.0, cell(at.1 + 0.3), eye.2);
        let walled = if loose { smothers(shared, eye) && smothers(shared, (eye.0, cell(at.1), eye.2)) } else { (west..=east).any(|x| (north..=south).any(|z| smothers(shared, (x, eye.1, z)))) };
        if walled {
            blows.push((m.id, 1.0, at, ("in_wall", None)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mobs::tests::flat_with_a_player;

    fn put(shared: &Shared, kind: Kind, at: (f64, f64, f64), young: bool) -> i32 {
        let mut m = make(shared, kind, at, Some((0, 0)), &mut Rng(3));
        m.baby = if young { GROW_TICKS } else { 0 };
        let id = m.id;
        shared.mobs.state().list.push(m);
        id
    }

    fn fill(shared: &Shared, lo: (i32, i32, i32), hi: (i32, i32, i32), what: &str) {
        let state = shared.world.blocks().parse_state(what).unwrap();
        for x in lo.0..=hi.0 {
            for y in lo.1..=hi.1 {
                for z in lo.2..=hi.2 {
                    shared.edit_block((x, y, z), state).unwrap();
                }
            }
        }
    }

    #[test]
    fn a_creature_held_under_water_drowns_and_one_that_swims_does_not() {
        let shared = flat_with_a_player();
        // A tank, one end of it with a lid on.
        fill(&shared, (0, -60, 0), (10, -55, 6), "stone");
        fill(&shared, (1, -60, 1), (9, -56, 5), "water");
        fill(&shared, (1, -60, 3), (9, -55, 3), "stone");
        fill(&shared, (1, -57, 1), (9, -55, 2), "stone");
        fill(&shared, (1, -55, 4), (9, -55, 5), "air");
        let held = put(&shared, Kind::Villager, (3.5, -60.0, 1.9), false);
        let dead = put(&shared, Kind::Skeleton, (6.5, -60.0, 1.9), false);
        let floats: Vec<i32> = [(Kind::Pig, false), (Kind::Cow, true), (Kind::Chicken, true), (Kind::Sheep, false)].into_iter().enumerate().map(|(i, (kind, young))| put(&shared, kind, (2.0 + 2.0 * i as f64, -58.0, 5.0), young)).collect();
        let hp = |id: i32| shared.mobs.with(id, |m| m.health);
        for tick in 0..310 {
            shared.mobs.tick(&shared, tick);
        }
        assert_eq!(hp(held), Some(20.0), "it still has breath");
        for tick in 310..770 {
            shared.mobs.tick(&shared, tick);
            // (Nothing that comes by may bite them.)
            shared.mobs.state().list.retain(|m| m.id == held || m.id == dead || floats.contains(&m.id));
        }
        assert!(hp(held).is_none_or(|h| h <= 0.0), "{:?}", hp(held));
        assert_eq!(hp(dead), Some(20.0));
        for &id in &floats {
            assert_eq!(shared.mobs.with(id, |m| m.health == m.most_health()), Some(true), "{} keeps its head out", id - floats[0]);
        }
    }

    #[test]
    fn a_creature_suffocates_in_a_wall_but_not_under_glass() {
        let shared = flat_with_a_player();
        fill(&shared, (2, -60, 2), (6, -57, 6), "stone");
        fill(&shared, (12, -60, 2), (16, -57, 6), "glass");
        let buried = put(&shared, Kind::Pig, (4.5, -60.0, 4.5), false);
        let glazed = put(&shared, Kind::Pig, (14.5, -60.0, 4.5), false);
        for tick in 0..40 {
            shared.mobs.tick(&shared, tick);
        }
        assert!(shared.mobs.with(buried, |m| m.health).unwrap() < 9.0);
        assert_eq!(shared.mobs.with(glazed, |m| m.health), Some(10.0));
        // What swims about a small pond, and flies about a small room, comes to no harm.
        fill(&shared, (0, -60, 20), (6, -56, 26), "stone");
        fill(&shared, (1, -59, 21), (5, -57, 25), "water");
        fill(&shared, (10, -60, 20), (18, -52, 28), "stone");
        fill(&shared, (11, -59, 21), (17, -53, 27), "air");
        let ones: Vec<i32> = [Kind::Cod, Kind::Salmon, Kind::Squid, Kind::Axolotl, Kind::Pufferfish].into_iter().map(|k| put(&shared, k, (3.5, -58.0, 23.5), false))
            .chain([Kind::Bat, Kind::Parrot, Kind::Bee, Kind::Allay, Kind::Blaze].into_iter().map(|k| put(&shared, k, (14.5, -57.0, 24.5), false))).collect();
        for tick in 40..1500 {
            shared.mobs.tick(&shared, tick);
            for &id in &ones {
                // (An axolotl goes for fish: only the walls count here.)
                shared.mobs.with(id, |m| {
                    let eye = (cell(m.pos.0), cell(m.pos.1 + eyes(m)), cell(m.pos.2));
                    assert!(!(smothers(&shared, eye) && smothers(&shared, (eye.0, cell(m.pos.1), eye.2))), "{:?} at {:?}", m.kind, m.pos);
                });
            }
        }
    }

    #[test]
    fn one_without_a_mind_drowns_and_chokes_where_it_stands() {
        for what in ["water", "stone"] {
            let shared = flat_with_a_player();
            let id = put(&shared, Kind::Pig, (20.5, -60.0, 12.5), false);
            fill(&shared, (19, -60, 11), (21, -58, 13), what);
            shared.mobs.with(id, |m| {
                m.marks.set |= NO_AI;
                m.view.wanting = 310;
            });
            for t in 0..60 {
                shared.mobs.tick(&shared, t);
            }
            let (health, pos) = shared.mobs.with(id, |m| (m.health, m.pos)).unwrap();
            assert!(health < 10.0, "{what}: {health}");
            assert_eq!(pos, (20.5, -60.0, 12.5), "{what}");
        }
    }
}
