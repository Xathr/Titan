//! Rabbits go by hops (the game's `RabbitMoveControl` and `RabbitJumpControl`): on the
//! ground they stand still, and between hops they rest ten ticks, or three when fleeing.

use super::*;
use titan_protocol::packets::play::{EntityEvent, EntitySound, LevelEvent};

/// How fast one goes in water, times its speed.
const PADDLES: f64 = 1.5;
/// Fleeing or panicking, as a factor of its speed: past this it rests less.
const FLEES: f64 = 2.2;

/// One tick of how it means to move: held still on the ground, or off on its next hop.
/// Returns how high the hop goes, if it makes one.
pub(super) fn hop(shared: &Shared, m: &mut Mob, intent: &mut physics::Intent, wet: bool, rng: &mut Rng) -> Option<f64> {
    if wet {
        intent.speed = intent.speed.min(PADDLES * m.speed());
        return None;
    }
    if !m.on_ground {
        return None;
    }
    m.burst = m.burst.saturating_sub(1);
    intent.jump = m.burst == 0 && intent.speed > 0.0;
    if !intent.jump {
        intent.speed = 0.0;
        return None;
    }
    let up = m.view.bumped || m.path.last().is_some_and(|w| f64::from(w.1) > m.pos.1 + 0.5);
    let mut power = if up {
        0.5
    } else if hurry(m, intent.speed) <= 0.6 + 1e-6 {
        0.2
    } else {
        0.3
    };
    // From (nearly) standing it kicks off, more upwards than on.
    if m.vel.0 * m.vel.0 + m.vel.2 * m.vel.2 < 0.01 {
        let rise: f64 = if m.baby > 0 { 0.5 } else { 1.5 };
        let kick = 0.1 / rise.hypot(1.0);
        power += rise * kick;
        let (sin, cos) = (f64::from(m.yaw.to_radians().sin()), f64::from(m.yaw.to_radians().cos()));
        m.vel.0 -= sin * kick;
        m.vel.2 += cos * kick;
    }
    let (x, z) = (cell(m.pos.0), cell(m.pos.2));
    // (Their games show the hop on hearing of it.)
    shared.players.broadcast_near(frame(&EntityEvent { entity_id: m.id, event: 1 }), x, z);
    if let Some(sound) = crate::sounds::id("entity.rabbit.jump") {
        let pitch = ((rng.unit() - rng.unit()) * 0.2 + 1.0) * 0.8;
        shared.players.broadcast_near(frame(&EntitySound { sound, source: sound_source::NEUTRAL, entity_id: m.id, volume: 1.0, pitch: pitch as f32 }), x, z);
    }
    Some(power)
}

/// It came down from a hop, made at this speed: how long it rests.
pub(super) fn rest(m: &mut Mob, speed: f64) {
    m.burst = if hurry(m, speed) < FLEES - 1e-6 { 11 } else { 4 };
}

fn hurry(m: &Mob, speed: f64) -> f64 {
    speed / m.speed().max(1e-6)
}

/// What a rabbit remembers of the carrots it goes for (the game's `RaidGardenGoal`).
#[derive(Clone, Debug, Default)]
pub(super) struct Raid {
    /// Ticks till it looks about for carrots again.
    look: u32,
    /// It has just had one, and wants no more till this is down to nothing.
    full: u32,
    /// It is on its way to some.
    going: bool,
}

/// Now and then a hungry one looks for ripe carrots within sixteen blocks and heads for them;
/// if it is among them already it has a bite, and they are a step younger.
pub(super) fn raid(shared: &Shared, m: &mut Mob, rng: &mut Rng) {
    m.view.raid.full = m.view.raid.full.saturating_sub((rng.next() % 3) as u32);
    m.view.raid.going &= m.target.is_some();
    if m.view.raid.going {
        m.view.speed_mod = Some(0.7);
    }
    if m.view.raid.look > 0 {
        m.view.raid.look -= 1;
        return;
    }
    if !shared.rules.on(crate::gamerules::rule::MOB_GRIEFING) {
        return;
    }
    m.view.raid.look = 200 + (rng.next() % 200) as u32;
    if m.view.raid.full > 0 {
        return;
    }
    let blocks = shared.world.blocks();
    let feet = (cell(m.pos.0), cell(m.pos.1), cell(m.pos.2));
    let ripe = |at: (i32, i32, i32)| {
        let state = shared.world.block_at_resident(at.0, at.1, at.2)?;
        let under = shared.world.block_at_resident(at.0, at.1 - 1, at.2)?;
        (blocks.name_of(state) == "carrots" && blocks.property(state, "age") == Some("7") && crate::script::packs::in_tag("block", "supports_crops", blocks.name_of(under))).then_some(state)
    };
    // The nearest on its own level, or else a block up or down.
    let found = [0, 1, -1].into_iter().find_map(|dy| {
        (-15..=15)
            .flat_map(|dx| (-15..=15).map(move |dz| (feet.0 + dx, feet.1 + dy, feet.2 + dz)))
            .filter_map(|at| ripe(at).map(|state| (at, state)))
            .min_by_key(|(at, _)| (at.0 - feet.0).abs().max((at.2 - feet.2).abs()))
    });
    let Some((at, state)) = found else { return };
    let middle = (f64::from(at.0) + 0.5, f64::from(at.1) + 0.5, f64::from(at.2) + 0.5);
    if (middle.0 - m.pos.0).powi(2) + (middle.1 - m.pos.1).powi(2) + (middle.2 - m.pos.2).powi(2) < 1.0 {
        let eaten = blocks.changed(state, &[("age", "6")]);
        shared.mobs.would(shared, m, at, eaten, move |shared| {
            if shared.edit_block(at, eaten).is_ok() {
                shared.players.broadcast_near(frame(&LevelEvent { event: LevelEvent::BLOCK_BROKEN, pos: at, data: i32::from(state) }), at.0, at.2);
            }
        });
        m.view.raid.full = 40;
        m.view.raid.look = 20;
    } else {
        m.target = Some((middle.0, middle.2));
        m.view.goal = Some((middle.0, f64::from(at.1), middle.2));
        m.repath = 0;
        m.view.raid.going = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How far one gets in `ticks` ticks going straight on at a pace, and in how many it is off the ground.
    fn run(factor: f64, ticks: usize) -> (f64, usize) {
        let shared = crate::mobs::tests::flat_with_a_player();
        let mut rng = Rng(5);
        let mut m = make(&shared, Kind::Rabbit, (0.5, -60.0, 0.5), Some((0, 0)), &mut rng);
        (m.on_ground, m.baby, m.yaw) = (true, 0, -90.0);
        let mut aloft = 0;
        for _ in 0..ticks {
            m.hunting = true;
            m.view.speed_mod = Some(factor);
            (m.target, m.high) = (Some((m.pos.0 + 8.0, 0.5)), -60.0);
            step(&shared, &mut m, &mut rng);
            aloft += usize::from(!m.on_ground);
        }
        (m.pos.0 - 0.5, aloft)
    }

    #[test]
    fn a_rabbit_finds_carrots_and_eats_them() {
        let shared = crate::mobs::tests::flat_with_a_player();
        let blocks = shared.world.blocks();
        for x in 4..7 {
            shared.edit_block((x, -61, 4), blocks.state_of("farmland").unwrap()).unwrap();
            let carrots = blocks.state_of("carrots").unwrap();
            shared.edit_block((x, -60, 4), blocks.changed(carrots, &[("age", "7")])).unwrap();
        }
        let mut rng = Rng(5);
        let mut m = make(&shared, Kind::Rabbit, (0.5, -60.0, 0.5), Some((0, 0)), &mut rng);
        m.on_ground = true;
        let bitten = || (4..7).any(|x| shared.world.block_at(x, -60, 4).is_some_and(|s| blocks.property(s, "age") == Some("6")));
        for _ in 0..6000 {
            m.view.speed_mod = None;
            raid(&shared, &mut m, &mut rng);
            step(&shared, &mut m, &mut rng);
            shared.mobs.grant(&shared);
            if bitten() {
                return;
            }
        }
        panic!("it never got to the carrots: {:?}", m.pos);
    }

    #[test]
    fn a_rabbit_hops_and_rests_at_the_games_pace() {
        let (strolled, up) = run(0.6, 100);
        assert!((2.0..12.0).contains(&strolled) && (10..80).contains(&up), "strolling: {strolled} blocks, {up} ticks aloft");
        let (fled, up) = run(2.2, 100);
        assert!((18.0..36.0).contains(&fled) && up > 40, "fleeing: {fled} blocks, {up} ticks aloft");
    }
}
