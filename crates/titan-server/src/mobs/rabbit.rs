//! Rabbits go by hops (the game's `RabbitMoveControl` and `RabbitJumpControl`): on the
//! ground they stand still, and between hops they rest ten ticks, or three when fleeing.

use super::*;
use titan_protocol::packets::play::{EntityEvent, EntitySound};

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
    fn a_rabbit_hops_and_rests_at_the_games_pace() {
        let (strolled, up) = run(0.6, 100);
        assert!((2.0..12.0).contains(&strolled) && (10..80).contains(&up), "strolling: {strolled} blocks, {up} ticks aloft");
        let (fled, up) = run(2.2, 100);
        assert!((18.0..36.0).contains(&fled) && up > 40, "fleeing: {fled} blocks, {up} ticks aloft");
    }
}
