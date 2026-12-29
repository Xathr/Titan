//! How a breeze fights (the game's `BreezeAi`): it slides about whoever it is after, shoots
//! gusts of wind at them, and leaps over them in one long bound; and what is shot at it
//! flies back.

use super::copper::heard;
use super::*;

type Spot = (f64, f64, f64);

const STANDS: u8 = 0;
const LEAPS: u8 = 6;
const SLIDES: u8 = 15;
const SHOOTS: u8 = 16;
const INHALES: u8 = 17;
/// The angles it may leap at, in degrees.
const ANGLES: [f64; 5] = [40.0, 55.0, 60.0, 75.0, 80.0];
/// How fast it can leap off (0.058 of how far it follows).
const FASTEST: f64 = 1.4;

#[derive(Default)]
pub(super) struct Gale {
    /// What it is doing, for how many ticks so far, and where it is off to.
    pub pose: u8,
    held: u8,
    aim: Option<Spot>,
    /// How long yet it means to shoot; and the ticks before it may shoot and leap again.
    shoots: u8,
    shoot_wait: u8,
    leap_wait: u8,
}

fn poses(shared: &Shared, m: &mut Mob, pose: u8) {
    m.view.gale.held = 0;
    if m.view.gale.pose != pose {
        m.view.gale.pose = pose;
        shared.players.broadcast_near(frame(&SetEntityData { entity_id: m.id, entries: vec![DataEntry::Pose(i32::from(pose))] }), cell(m.pos.0), cell(m.pos.2));
    }
}

/// One in the middle of a bound goes through the air unslowed.
pub(super) fn bounding(m: &Mob) -> Option<physics::Ball> {
    (m.view.gale.pose == LEAPS && !m.on_ground).then_some(physics::Ball { bounce: 0.0, friction: 0.0, drag: 0.0, floats: false })
}

/// A spot four to eight blocks behind them, or thereabouts.
fn behind(at: Spot, facing: f32, rng: &mut Rng) -> Spot {
    // (Spread as a bell curve is, by 45 degrees.)
    let bell = (0..12).map(|_| rng.unit()).sum::<f64>() - 6.0;
    let angle = (f64::from(facing) + 180.0 + bell * 45.0).to_radians();
    let far = 4.0 + rng.unit() * 4.0;
    (at.0 - angle.sin() * far, at.1, at.2 + angle.cos() * far)
}

/// The nearest ground under a spot within ten blocks, or else over it.
fn surface(shared: &Shared, at: Spot) -> Option<Spot> {
    let (x, y, z) = (cell(at.0), cell(at.1), cell(at.2));
    let on = |y: &i32| !passable(shared, x, y - 1, z) && passable(shared, x, *y, z);
    let y = (y - 9..=y).rev().find(on).or_else(|| (y + 1..=y + 10).find(on))?;
    Some((f64::from(x) + 0.5, f64::from(y), f64::from(z) + 0.5))
}

/// How it has to leap off at an angle to come down at `to`, if it can that fast
/// (`LongJumpUtil.calculateJumpVectorForAngle`).
fn leap(from: Spot, to: Spot, angle: f64, gravity: f64) -> Option<Spot> {
    let flat = (to.0 - from.0).hypot(to.2 - from.2);
    if flat < 0.51 {
        return None;
    }
    let (ux, uz) = ((to.0 - from.0) / flat, (to.2 - from.2) / flat);
    let (far, up) = (flat - 0.5, to.1 - from.1);
    let angle = angle.to_radians();
    let square = far * far * gravity / (far * (2.0 * angle).sin() - 2.0 * up * angle.cos().powi(2));
    let speed = square.sqrt();
    (square >= 0.0 && speed <= FASTEST).then(|| {
        let speed = speed * 0.95;
        (ux * speed * angle.cos(), speed * angle.sin(), uz * speed * angle.cos())
    })
}

/// Where to leap to: behind whoever it is after, if there is room over it and a way there.
fn aims(shared: &Shared, m: &Mob, them: Spot, facing: f32, rng: &mut Rng) -> Option<Spot> {
    let far = d2(them, m.pos).sqrt();
    let here = (cell(m.pos.0), cell(m.pos.1), cell(m.pos.2));
    if !m.on_ground || far <= 4.0 || far > 24.0 || block_here(shared, here.0, here.1, here.2) == "honey_block" {
        return None;
    }
    let open = |y: i32| shared.world.block_at_resident(here.0, y, here.2).is_some_and(|s| shared.world.blocks().is_air(s)) || water_at(shared, here.0, y, here.2);
    if !(1..=4).all(|up| open(here.1 + up)) {
        return None;
    }
    let to = surface(shared, behind(them, facing, rng))?;
    if matches!(block_here(shared, cell(to.0), cell(to.1) - 1, cell(to.2)), "magma_block" | "campfire" | "soul_campfire" | "cactus" | "lava" | "powder_snow") {
        return None;
    }
    let eye = (m.pos.0, m.pos.1 + 0.1, m.pos.2);
    (in_sight(shared, eye, (to.0, to.1 + 0.5, to.2)) || in_sight(shared, eye, (to.0, to.1 + 4.5, to.2))).then_some(to)
}

fn d2(a: Spot, b: Spot) -> f64 {
    (a.0 - b.0).powi(2) + (a.1 - b.1).powi(2) + (a.2 - b.2).powi(2)
}

fn faces(m: &mut Mob, at: Spot) {
    m.yaw = (-(at.0 - m.pos.0)).atan2(at.2 - m.pos.2).to_degrees() as f32;
}

/// One tick of it with somebody to go for: where they are, and which way they face.
pub(super) fn fights(shared: &Shared, m: &mut Mob, them: Spot, facing: f32, rng: &mut Rng) {
    let wet = water_at(shared, cell(m.pos.0), cell(m.pos.1 + 0.1), cell(m.pos.2));
    m.target = None;
    let gale = &mut m.view.gale;
    gale.held = gale.held.saturating_add(1);
    gale.shoots = gale.shoots.saturating_sub(1);
    gale.shoot_wait = gale.shoot_wait.saturating_sub(1);
    gale.leap_wait = gale.leap_wait.saturating_sub(1);
    let Gale { pose, held, aim, shoots, shoot_wait, leap_wait } = *gale;
    match pose {
        INHALES => {
            m.path.clear();
            if held < 10 {
                return;
            }
            let start = rng.next() as usize;
            let way = aim.and_then(|to| (0..ANGLES.len()).find_map(|i| leap(m.pos, to, ANGLES[(start + i) % ANGLES.len()], m.kind.attr().gravity)));
            m.view.gale.aim = None;
            match way {
                Some(way) => {
                    heard(shared, m, "entity.breeze.jump");
                    poses(shared, m, LEAPS);
                    (m.vel, m.on_ground) = (way, false);
                }
                None => {
                    m.view.gale.leap_wait = 10;
                    poses(shared, m, STANDS);
                }
            }
        }
        LEAPS => lands(shared, m, wet),
        SHOOTS => {
            m.path.clear();
            faces(m, them);
            if held == 15 {
                let mouth = (m.pos.0, m.pos.1 + m.kind.attr().height / 2.0 + 0.3, m.pos.2);
                shared.shots.fire(shared, crate::shots::Kind::WindCharge, m.id, mouth, (them.0, them.1 + 0.54, them.2), None);
                heard(shared, m, "entity.breeze.shoot");
            } else if held >= 20 {
                (m.view.gale.shoots, m.view.gale.shoot_wait) = (0, 10);
                poses(shared, m, STANDS);
            }
        }
        SLIDES => {
            let there = aim.is_none_or(|to| (to.0 - m.pos.0).hypot(to.2 - m.pos.2) < 1.5);
            if there || held > 40 {
                m.view.gale.shoots = 60;
                m.view.gale.aim = None;
                m.path.clear();
                poses(shared, m, STANDS);
            } else if let Some(to) = aim {
                m.target = Some((to.0, to.2));
                m.high = to.1;
                m.view.speed_mod = Some(0.6);
            }
        }
        _ => {
            faces(m, them);
            if shoots > 0 && shoot_wait == 0 && d2(them, m.pos) < 256.0 {
                heard(shared, m, "entity.breeze.inhale");
                poses(shared, m, SHOOTS);
            } else if shoots > 0 {
                // (It waits to shoot.)
            } else if wet || m.mount.is_some() || m.view.under.iter().any(|e| e.id == crate::effects::id::LEVITATION) {
                m.view.gale.shoots = 60;
            } else if leap_wait > 0 || !m.on_ground {
            } else if let Some(to) = aims(shared, m, them, facing, rng) {
                m.view.gale.aim = Some(to);
                faces(m, to);
                heard(shared, m, "entity.breeze.charge");
                poses(shared, m, INHALES);
            } else {
                // Off to one side: away from them when they are close, else about them.
                let away = (d2(them, m.pos) < 16.0).then(|| {
                    let far = (m.pos.0 - them.0).hypot(m.pos.2 - them.2).max(0.01);
                    let much = 2.0 + rng.unit() * 3.0;
                    (m.pos.0 + (m.pos.0 - them.0) / far * much + rng.range(-1.5, 1.5), m.pos.1, m.pos.2 + (m.pos.2 - them.2) / far * much + rng.range(-1.5, 1.5))
                });
                let away = away.and_then(|to| surface(shared, to)).filter(|to| d2(*to, them) > d2(m.pos, them) && in_sight(shared, (m.pos.0, m.pos.1 + 0.5, m.pos.2), (to.0, to.1 + 0.5, to.2)));
                let to = away.unwrap_or_else(|| {
                    if rng.next() % 2 == 0 {
                        return behind(them, facing, rng);
                    }
                    let far = d2(them, m.pos).sqrt().max(0.01);
                    let much = (far - 8.0 + rng.unit() * 4.0) / far;
                    (m.pos.0 + (them.0 - m.pos.0) * much, m.pos.1, m.pos.2 + (them.2 - m.pos.2) * much)
                });
                m.view.gale.aim = Some(surface(shared, to).unwrap_or(to));
                m.path.clear();
                m.repath = 0;
                heard(shared, m, "entity.breeze.slide");
                poses(shared, m, SLIDES);
            }
        }
    }
}

/// Down from a bound, on the ground or in water: it means to shoot next.
fn lands(shared: &Shared, m: &mut Mob, wet: bool) {
    if m.on_ground && m.view.gale.held > 1 || wet && m.view.gale.held > 10 {
        heard(shared, m, "entity.breeze.land");
        (m.view.gale.leap_wait, m.view.gale.shoots) = (if m.hurt > 0 { 2 } else { 10 }, 100);
        poses(shared, m, STANDS);
    }
}

/// With nobody to go for any more it stands easy, once it is down.
pub(super) fn rests(shared: &Shared, m: &mut Mob) {
    match m.view.gale.pose {
        STANDS => {}
        LEAPS => {
            m.view.gale.held = m.view.gale.held.saturating_add(1);
            lands(shared, m, water_at(shared, cell(m.pos.0), cell(m.pos.1 + 0.1), cell(m.pos.2)));
        }
        _ => {
            m.view.gale.aim = None;
            poses(shared, m, STANDS);
        }
    }
}

impl Mobs {
    /// Whether what flew at a creature flies back off it instead of hitting it: off a breeze.
    pub fn turns_back(&self, shared: &Shared, id: i32) -> bool {
        self.with(id, |m| {
            let turns = crate::script::packs::in_tag("entity_type", "deflects_projectiles", m.kind.name());
            if turns {
                heard(shared, m, "entity.breeze.deflect");
            }
            turns
        }) == Some(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mobs::tests::flat_with_a_player;

    #[test]
    fn a_leap_comes_down_where_it_was_aimed() {
        for angle in ANGLES {
            let from = (0.5, 64.0, 0.5);
            let Some(mut vel) = leap(from, (9.5, 64.0, 0.5), angle, 0.08) else { continue };
            assert!((vel.0.powi(2) + vel.1.powi(2)).sqrt() <= FASTEST);
            let mut at = from;
            while vel.1 > 0.0 || at.1 > 64.0 {
                at = (at.0 + vel.0, at.1 + vel.1, at.2);
                vel.1 -= 0.08;
            }
            assert!((at.0 - 9.0).abs() < 1.5, "{angle}: {at:?}");
        }
        assert_eq!(leap((0.0, 0.0, 0.0), (90.0, 0.0, 0.0), 40.0, 0.08), None);
    }

    #[test]
    fn a_breeze_slides_shoots_and_leaps_and_arrows_fly_back_off_it() {
        let shared = flat_with_a_player();
        shared.players.set_game_mode_for_tests(Uuid::from_u128(1), 0);
        let m = make(&shared, Kind::Breeze, (9.5, -60.0, 12.0), Some((0, 0)), &mut Rng(3));
        let id = m.id;
        shared.mobs.state().list.push(m);
        assert!(shared.mobs.turns_back(&shared, id));
        let mut seen = std::collections::HashSet::new();
        let mut top: f64 = -60.0;
        for t in 0..900 {
            shared.mobs.tick(&shared, t);
            let (pose, y, health) = shared.mobs.with(id, |m| (m.view.gale.pose, m.pos.1, m.health)).expect("it is about");
            seen.insert(pose);
            top = top.max(y);
            assert_eq!(health, 30.0);
        }
        for pose in [STANDS, SLIDES, SHOOTS, INHALES, LEAPS] {
            assert!(seen.contains(&pose), "{pose} of {seen:?}");
        }
        assert!(top > -58.0, "it got to {top}");
    }
}
