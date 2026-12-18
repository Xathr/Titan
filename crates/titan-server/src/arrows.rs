//! Arrows in flight. Each client moves the arrows it is shown; the server
//! follows the same path to see what they hit.

use titan_protocol::packets::play::{RemoveEntities, SpawnObject};

use crate::players::frame;
use crate::state::Shared;

type Vec3 = (f64, f64, f64);

/// The arrow in the `minecraft:entity_type` registry.
const ARROW: i32 = 6;
/// Ticks before an arrow that hit nothing is taken away.
const LIFETIME: u32 = 100;

pub struct Arrow {
    id: i32,
    pos: Vec3,
    vel: Vec3,
    age: u32,
    damage: f32,
    /// The creature that shot it, which it cannot hit.
    owner: i32,
    /// What it does to whoever it hits (a stray's slows them).
    effect: Option<crate::effects::Effect>,
}

/// Looses an arrow from `from` with velocity `vel` (blocks a tick).
pub fn shoot(shared: &Shared, owner: i32, from: Vec3, vel: Vec3, damage: f32) {
    shoot_with(shared, owner, from, vel, damage, None);
}

/// Looses an arrow that gives `effect` to the player it hits.
pub fn shoot_with(shared: &Shared, owner: i32, from: Vec3, vel: Vec3, damage: f32, effect: Option<crate::effects::Effect>) {
    let id = shared.next_entity_id();
    let (yaw, pitch) = ((vel.0.atan2(vel.2)).to_degrees() as f32, (vel.1.atan2((vel.0 * vel.0 + vel.2 * vel.2).sqrt())).to_degrees() as f32);
    shared.players.broadcast_near(
        frame(&SpawnObject { entity_id: id, uuid: uuid::Uuid::from_u128(0xA220_0000_0000_0000_0000_0000_0000_0000 | id as u128), kind: ARROW, x: from.0, y: from.1, z: from.2, data: 0, velocity: vel, yaw, pitch }),
        from.0.floor() as i32,
        from.2.floor() as i32,
    );
    shared.arrows.lock().unwrap_or_else(|e| e.into_inner()).push(Arrow { id, pos: from, vel, age: 0, damage, owner, effect });
}

/// The velocity that sends an arrow from `from` towards `at`, the way a skeleton aims.
pub fn aim(from: Vec3, at: Vec3, speed: f64) -> Vec3 {
    let (dx, dz) = (at.0 - from.0, at.2 - from.2);
    let flat = (dx * dx + dz * dz).sqrt();
    // A little high, the further the more, to allow for the drop.
    let dy = at.1 - from.1 + flat * 0.2;
    let length = (dx * dx + dy * dy + dz * dz).sqrt().max(0.001);
    (dx / length * speed, dy / length * speed, dz / length * speed)
}

/// One tick of flight for every arrow.
pub fn tick(shared: &Shared) {
    let mut arrows = shared.arrows.lock().unwrap_or_else(|e| e.into_inner());
    if arrows.is_empty() {
        return;
    }
    let targets = shared.players.targets();
    let mut gone = Vec::new();
    arrows.retain_mut(|a| {
        a.age += 1;
        // In a few short steps, so a fast arrow does not pass through things.
        let steps = ((a.vel.0.abs().max(a.vel.1.abs()).max(a.vel.2.abs()) / 0.4).ceil() as i32).max(1);
        for _ in 0..steps {
            a.pos = (a.pos.0 + a.vel.0 / f64::from(steps), a.pos.1 + a.vel.1 / f64::from(steps), a.pos.2 + a.vel.2 / f64::from(steps));
            let cell = (a.pos.0.floor() as i32, a.pos.1.floor() as i32, a.pos.2.floor() as i32);
            let hit_player = targets.iter().find(|(_, p)| (p.0 - a.pos.0).abs() < 0.4 && (p.2 - a.pos.2).abs() < 0.4 && a.pos.1 >= p.1 && a.pos.1 <= p.1 + 1.8);
            if let Some((uuid, _)) = hit_player {
                let flat = (a.vel.0 * a.vel.0 + a.vel.2 * a.vel.2).sqrt().max(0.01);
                shared.players.hit_player(*uuid, a.damage, a.owner, (a.vel.0 / flat, a.vel.2 / flat));
                if let Some(effect) = a.effect {
                    shared.players.give_effect(*uuid, effect);
                }
                gone.push(a.id);
                return false;
            }
            let blocked = shared.world.is_resident(cell.0 >> 4, cell.2 >> 4) && !crate::mobs::passable(shared, cell.0, cell.1, cell.2) && shared.world.block_at(cell.0, cell.1, cell.2).is_some_and(|s| shared.world.blocks().fluid_of(s).is_none());
            if blocked {
                // A target block gives a signal by how well it was hit.
                crate::redstone::hit_target(shared, cell, a.pos);
            }
            if blocked || a.age > LIFETIME {
                if let Some(sound) = crate::sounds::id("entity.arrow.hit").filter(|_| blocked) {
                    shared.players.broadcast_near(frame(&titan_protocol::packets::play::Sound { sound, source: titan_protocol::packets::play::sound_source::NEUTRAL, pos: a.pos, volume: 1.0, pitch: 1.2 }), cell.0, cell.2);
                }
                gone.push(a.id);
                return false;
            }
        }
        // Slowed by the air and pulled down, as the game does it.
        a.vel = (a.vel.0 * 0.99, a.vel.1 * 0.99 - 0.05, a.vel.2 * 0.99);
        true
    });
    drop(arrows);
    if !gone.is_empty() {
        shared.players.broadcast(frame(&RemoveEntities { entity_ids: gone }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_arrow_is_aimed_at_its_target_and_a_little_above() {
        let v = aim((0.0, 64.0, 0.0), (10.0, 64.0, 0.0), 1.6);
        assert!(v.0 > 1.5 && v.1 > 0.2 && v.2.abs() < 1e-9);
        assert!(((v.0 * v.0 + v.1 * v.1 + v.2 * v.2).sqrt() - 1.6).abs() < 1e-9);
    }
}
