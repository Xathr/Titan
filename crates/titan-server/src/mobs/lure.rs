//! Food held out to animals (the game's `TemptGoal`), the cats and ocelots that shy from
//! whoever holds it and moves, and the ocelot that comes to trust.

use super::*;

/// The player whose food draws a cat or an ocelot, as it last saw them: where they stood and
/// which way they looked; and, for a cat, whom it has grown used to.
#[derive(Default)]
pub(super) struct Lure {
    at: (f64, f64, f64),
    look: (f32, f32),
    used_to: Option<Uuid>,
}

/// Food held out draws it, up to its tempt range (ten blocks by default) off, looking at
/// whoever holds it; when they put it away, or startle it, it pays no heed to food for five
/// seconds. True while it is drawn, and does nothing else.
pub(super) fn drawn(m: &mut Mob, holding: &[crate::players::Holding], ticks: i64, rng: &mut Rng) -> bool {
    let pos = m.pos;
    let d2 = |p: (f64, f64, f64)| (p.0 - pos.0).powi(2) + (p.1 - pos.1).powi(2) + (p.2 - pos.2).powi(2);
    let kind = m.kind;
    let range = m.marks.tempt.unwrap_or(10.0).max(0.0);
    let by = if m.view.calm > 0 {
        m.view.calm -= 1;
        None
    } else {
        let grown_cube = kind == Kind::SulfurCube && m.baby == 0;
        holding.iter().filter(|h| d2(h.1) < range * range && h.2.iter().flatten().any(|item| if grown_cube { cube::swallows(item) } else { kind.eats(item) })).min_by(|a, b| d2(a.1).total_cmp(&d2(b.1)))
    };
    if let Some(&(_, at, ..)) = by.filter(|h| !startled(m, h, d2(h.1), ticks, rng)) {
        if !m.view.tempted {
            m.view.lure.at = at;
        }
        m.view.tempted = true;
        m.view.flee = None;
        m.view.gaze = 1;
        m.view.gaze_player = false;
        m.view.gaze_at = (at.0, at.1 + 1.62, at.2);
        if d2(at) > 6.25 {
            m.target = Some((at.0, at.2));
            m.high = at.1;
            m.hunting = true;
            m.view.speed_mod = Some(goal_speed(kind, Goal::Tempt));
        } else {
            // Near enough: it stands and looks at them.
            m.target = None;
            m.path.clear();
            m.wait = 10;
        }
        return true;
    }
    if std::mem::take(&mut m.view.tempted) {
        m.view.calm = 100;
        m.target = None;
        m.path.clear();
    }
    false
}

/// Whether a wild cat, or an ocelot that trusts nobody, is put off by the player drawing it:
/// within six blocks they are to keep their place and not look about. It looks every other
/// tick, as the game has it.
fn startled(m: &mut Mob, by: &crate::players::Holding, away: f64, ticks: i64, rng: &mut Rng) -> bool {
    let shy = match m.kind {
        Kind::Ocelot => !m.view.quirk.trusting,
        Kind::Cat => !m.tamed && m.view.lure.used_to != Some(by.0),
        _ => return false,
    };
    if !m.view.tempted || (ticks + i64::from(m.id)) % 2 != 0 {
        return false;
    }
    let lure = &mut m.view.lure;
    if shy {
        if away < 36.0 {
            let moved = (by.1 .0 - lure.at.0).powi(2) + (by.1 .1 - lure.at.1).powi(2) + (by.1 .2 - lure.at.2).powi(2);
            if moved > 0.01 || (by.3 .0 - lure.look.0).abs() > 5.0 || (by.3 .1 - lure.look.1).abs() > 5.0 {
                return true;
            }
        } else {
            lure.at = by.1;
        }
        lure.look = by.3;
    }
    // A cat now and then grows used to whoever it is, or forgets it was.
    if m.kind == Kind::Cat {
        if lure.used_to.is_none() && rng.next() % 300 == 0 {
            lure.used_to = Some(by.0);
        } else if rng.next() % 250 == 0 {
            lure.used_to = None;
        }
    }
    false
}

/// Fish given to an ocelot that has come for it, by a player within three blocks: one time in
/// three it trusts players from then on. True if the fish was taken.
pub(super) fn trusts(shared: &Shared, m: &mut Mob, by: Uuid, food: &str, rng: &mut Rng) -> bool {
    if m.kind != Kind::Ocelot || m.view.quirk.trusting || !m.view.tempted || !m.kind.eats(food) {
        return false;
    }
    let near = shared.players.friend(by).is_some_and(|p| (p.0 - m.pos.0).powi(2) + (p.1 - m.pos.1).powi(2) + (p.2 - m.pos.2).powi(2) < 9.0);
    if !near {
        return false;
    }
    let won = rng.next() % 3 == 0;
    if won {
        m.view.quirk.trusting = true;
        shared.players.broadcast_near(frame(&SetEntityData { entity_id: m.id, entries: vec![DataEntry::Bool(quirks::OCELOT_TRUSTS, true)] }), cell(m.pos.0), cell(m.pos.2));
    }
    shared.players.broadcast_near(frame(&EntityEvent { entity_id: m.id, event: if won { 41 } else { 40 } }), cell(m.pos.0), cell(m.pos.2));
    true
}

#[cfg(test)]
mod tests {
    use super::super::tests::flat_with_a_player;
    use super::*;

    const WHO: Uuid = Uuid::from_u128(1);

    fn ocelot(shared: &Shared) -> Mob {
        Mob { baby: 0, ..make(shared, Kind::Ocelot, (0.5, -60.0, 0.5), None, &mut Rng(3)) }
    }

    #[test]
    fn an_ocelot_comes_to_fish_held_still_and_shies_from_who_moves() {
        let shared = flat_with_a_player();
        let mut rng = Rng(9);
        let mut m = ocelot(&shared);
        let fish = |x: f64, yaw: f32| [(WHO, (x, -60.0, 0.5), [Some("cod"), None], (yaw, 0.0))];
        assert!(!drawn(&mut m, &fish(11.5, 90.0), 0, &mut rng), "too far off");
        for t in 0..10 {
            assert!(drawn(&mut m, &fish(8.5 - 0.1 * t as f64, 90.0), t, &mut rng), "further than six blocks they may move");
        }
        assert!(m.hunting && m.target.is_some());
        m.pos.0 = 3.0;
        for t in 10..20 {
            assert!(drawn(&mut m, &fish(7.6, 91.0), t, &mut rng), "standing still");
        }
        let put_off = (20..22).any(|t| !drawn(&mut m, &fish(7.6, 120.0), t, &mut rng));
        assert!(put_off, "it shies when they turn");
        assert!((22..100).all(|t| !drawn(&mut m, &fish(7.6, 120.0), t, &mut rng)), "and takes no heed for a while");
        // One that trusts them does not mind.
        m.view.quirk.trusting = true;
        m.view.calm = 0;
        assert!((0..40).all(|t| drawn(&mut m, &fish(7.6 - 0.1 * f64::from(t as i32), t as f32 * 20.0), t, &mut rng)));
    }

    #[test]
    fn an_ocelot_fed_comes_to_trust_and_is_kept() {
        let shared = flat_with_a_player();
        let mut rng = Rng(5);
        let mut m = ocelot(&shared);
        let at = shared.players.friend(WHO).unwrap();
        m.pos = (at.0 + 1.0, at.1, at.2);
        assert!(!trusts(&shared, &mut m, WHO, "cod", &mut rng), "it has not come for it");
        m.view.tempted = true;
        assert!(!trusts(&shared, &mut m, WHO, "bread", &mut rng));
        assert!(m.kept_home().is_none());
        let fed = (0..200).take_while(|_| trusts(&shared, &mut m, WHO, "cod", &mut rng)).count();
        assert!(fed > 0 && fed < 100 && m.view.quirk.trusting, "{fed}");
        assert!(m.kept_home().is_some());
        assert!(dread_of(&m, &[], &[(WHO, at)], &Default::default()).is_none(), "nor does it run from them");
        assert!(Kept::from_game(&Kept::of(&m).to_game(), &mut rng).unwrap().mind.trusting);
    }
}
