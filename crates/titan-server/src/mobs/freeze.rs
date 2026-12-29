//! Creatures and the cold (the end of `LivingEntity.aiStep`, `ConversionTracker`): in powder
//! snow, or under the freezing effect, they freeze in seven seconds, go slower meanwhile and
//! are hurt after; skeletons that stay in the snow turn into strays, and zombies into frostbites.

use super::*;

/// Ticks to freeze through, which are also those before one begins to turn.
const THROUGH: u8 = 140;
/// Ticks of turning.
const TURNING: u16 = 300;

/// What powder snow turns a creature into, and the number of the sound of it.
fn turns_into(kind: Kind) -> Option<(Kind, i32)> {
    Some(match kind {
        Kind::Zombie => (Kind::Frostbite, 1056),
        Kind::Husk => (Kind::Zombie, 1041),
        Kind::Drowned => (Kind::Zombie, 1058),
        Kind::Skeleton => (Kind::Stray, 1048),
        _ => return None,
    })
}

fn immune(m: &Mob) -> bool {
    matches!(m.kind, Kind::PolarBear | Kind::SnowGolem | Kind::Wither) || crate::script::packs::in_tag("entity_type", "immune_to_freezing", m.kind.name())
}

/// One tick of it. What the creature turns into, if it does now.
pub(super) fn tick(shared: &Shared, m: &mut Mob, blows: &mut Vec<Blow>, ticks: i64) -> Option<Kind> {
    let (x, z) = (cell(m.pos.0), cell(m.pos.2));
    let snow = [0.0, m.kind.attr().eye].iter().any(|up| block_here(shared, x, cell(m.pos.1 + up), z) == "powder_snow");
    let effect = m.view.under.iter().any(|e| e.id == crate::effects::id::FREEZING);
    if !snow && !effect && m.view.frozen == 0 && m.view.chill == 0 {
        return None;
    }
    let warm = m.gear.iter().any(|p| p.1.starts_with("leather_"));
    let mut into = None;
    if let Some((kind, sound)) = turns_into(m.kind) {
        let was = m.view.chill > u16::from(THROUGH);
        m.view.chill = if snow && !warm { m.view.chill + 1 } else { 0 };
        let turning = m.view.chill > u16::from(THROUGH);
        if was != turning {
            // (They shake as they turn.)
            let place = if m.kind == Kind::Skeleton { 16 } else { 19 };
            shared.players.broadcast_near(frame(&SetEntityData { entity_id: m.id, entries: vec![DataEntry::Bool(place, turning)] }), x, z);
        }
        if m.view.chill > u16::from(THROUGH) + TURNING {
            shared.players.broadcast_near(frame(&titan_protocol::packets::play::LevelEvent { event: sound, pos: (x, cell(m.pos.1), z), data: 0 }), x, z);
            into = Some(kind);
        }
    }
    let can = !warm && !immune(m);
    let before = m.view.frozen;
    // The game's `increaseFreezing` adds one tick whether one is in powder snow, frozen, or both.
    m.view.frozen = if can && (snow || effect) { (before + 1).min(THROUGH) } else { before.saturating_sub(2) };
    if before != m.view.frozen && (before == 0 || m.view.frozen == 0 || m.view.frozen % 20 == 0 || m.view.frozen == THROUGH || before == THROUGH) {
        shared.players.broadcast_near(frame(&SetEntityData { entity_id: m.id, entries: vec![DataEntry::Int(7, i32::from(m.view.frozen))] }), x, z);
    }
    if can && m.view.frozen == THROUGH && (ticks + i64::from(m.id)) % 40 == 0 && shared.rules.on(crate::gamerules::rule::FREEZE_DAMAGE) {
        let hard = if matches!(m.kind, Kind::Strider | Kind::Blaze | Kind::MagmaCube) { 5.0 } else { 1.0 };
        blows.push((m.id, if effect { 1.5 } else { 1.0 } * hard, m.pos, ("freeze", None)));
    }
    into
}

/// How much slower it goes for the cold.
pub(super) fn drag(m: &Mob) -> f64 {
    0.05 * f64::from(m.view.frozen) / f64::from(THROUGH)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_zombie_in_powder_snow_freezes_and_turns_and_a_polar_bear_does_not() {
        let shared = crate::script::tests::flat(None);
        let snow = shared.world.blocks().state_of("powder_snow").unwrap();
        for y in [-60, -59] {
            shared.edit_block((8, y, 8), snow).unwrap();
        }
        let mut rng = Rng(3);
        let mut blows = Vec::new();
        let mut zombie = make(&shared, Kind::Zombie, (8.5, -60.0, 8.5), None, &mut rng);
        zombie.gear.clear();
        let turned = (1..1000).find(|t| tick(&shared, &mut zombie, &mut blows, *t).is_some_and(|k| k == Kind::Frostbite));
        assert_eq!(turned, Some(441));
        assert!(blows.is_empty() && zombie.view.frozen == 0, "the undead do not feel it");
        // A cow is hurt every two seconds once frozen through.
        let mut cow = make(&shared, Kind::Cow, (8.5, -60.0, 8.5), None, &mut rng);
        assert!((1..442).all(|t| tick(&shared, &mut cow, &mut blows, t).is_none()));
        assert!((7..=8).contains(&blows.len()) && blows.iter().all(|b| b.1 == 1.0 && b.3.0 == "freeze"), "{}", blows.len());
        assert!((drag(&cow) - 0.05).abs() < 1e-9);
        blows.clear();
        let mut bear = make(&shared, Kind::PolarBear, (8.5, -60.0, 8.5), None, &mut rng);
        assert!((1..500).all(|t| tick(&shared, &mut bear, &mut blows, t).is_none()) && blows.is_empty() && bear.view.frozen == 0);
        // Out of it, it thaws.
        cow.pos.0 = 12.5;
        for t in 0..70 {
            tick(&shared, &mut cow, &mut blows, t);
        }
        assert_eq!(cow.view.frozen, 0);
    }

    #[test]
    fn powder_snow_and_freezing_together_freeze_in_seven_seconds() {
        let shared = crate::script::tests::flat(None);
        let snow = shared.world.blocks().state_of("powder_snow").unwrap();
        shared.edit_block((8, -60, 8), snow).unwrap();
        let mut rng = Rng(3);
        let mut blows = Vec::new();
        let mut cow = make(&shared, Kind::Cow, (8.5, -60.0, 8.5), None, &mut rng);
        cow.gear.clear();
        cow.view.under.push(crate::effects::Effect { id: crate::effects::id::FREEZING, amplifier: 0, ticks: 1000, how: 0 });
        for t in 1..=i64::from(THROUGH) {
            assert!(tick(&shared, &mut cow, &mut blows, t).is_none());
            assert_eq!(i64::from(cow.view.frozen), t.min(i64::from(THROUGH)), "tick {t}");
        }
        assert_eq!(cow.view.frozen, THROUGH);
    }

    #[test]
    fn a_fox_takes_up_food_for_what_it_holds_and_eats_it() {
        let shared = crate::script::tests::flat(None);
        let mut rng = Rng(3);
        let mut fox = make(&shared, Kind::Fox, (8.5, -60.0, 8.5), None, &mut rng);
        fox.gear = vec![(0, "feather").into()];
        fox.on_ground = true;
        let item = |name: &str| crate::drops::stack_of(crate::drops::item_named(name).unwrap(), 2);
        shared.drops.spawn_moving(&shared.players, 900, (8.5, -60.0, 8.5), (0.0, 0.0, 0.0), item("sweet_berries"), 0);
        gear::fox_mouth(&shared, &mut fox, true, &mut rng);
        assert!(fox.holds("sweet_berries"));
        let lies: Vec<_> = crate::things::seen(&shared).into_iter().filter(|b| b.kind == "item").collect();
        assert_eq!(lies.len(), 2, "the other berry, and the feather it spat out");
        fox.pos.0 = 40.5;
        for _ in 0..600 {
            gear::fox_mouth(&shared, &mut fox, true, &mut rng);
        }
        assert!(fox.holds("sweet_berries"));
        gear::fox_mouth(&shared, &mut fox, true, &mut rng);
        assert!(fox.gear.is_empty(), "eaten");
    }

    #[test]
    fn one_piglin_in_five_is_a_baby_with_empty_hands() {
        let shared = crate::script::tests::flat(None);
        let mut rng = Rng(9);
        let all: Vec<Mob> = (0..400).map(|_| make(&shared, Kind::Piglin, (8.5, -60.0, 8.5), None, &mut rng)).collect();
        let babies = all.iter().filter(|m| m.baby == ALWAYS_A_BABY).count();
        assert!((55..110).contains(&babies), "{babies}");
        assert!(all.iter().all(|m| (m.baby > 0) == m.gear.is_empty()));
        assert!(matches!(baby_data(&all[0]), DataEntry::Bool(17, _)));
    }
}
