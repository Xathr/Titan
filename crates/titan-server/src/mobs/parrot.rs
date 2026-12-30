//! Parrots: a tamed one flies after its owner and rides on their shoulder until they fall, swim,
//! fly, sleep or are hurt; all of them repeat the monsters they hear (the game's `Parrot`,
//! `LandOnOwnersShoulderGoal` and `ServerPlayer.handleShoulderEntities`).

use super::copper::heard;
use super::*;

type V3 = (f64, f64, f64);

/// How long one is off a shoulder before it lands on one again.
const OFF_FOR: u32 = 100;

/// What a parrot has in mind.
#[derive(Default)]
pub(super) struct Parrot {
    /// On its way to its owner.
    following: bool,
    /// Where it flies of its own accord, and for how much longer it tries.
    drift: Option<(V3, u16)>,
}

fn d2(a: V3, b: V3) -> f64 {
    (a.0 - b.0).powi(2) + (a.1 - b.1).powi(2) + (a.2 - b.2).powi(2)
}

/// Somewhere to sit in a tree near it: air over leaves or a log.
fn tree(shared: &Shared, from: V3) -> Option<V3> {
    let blocks = shared.world.blocks();
    let air = |x, y, z| shared.world.block_at_resident(x, y, z).is_some_and(|s| blocks.is_air(s));
    let near = |v: f64, by: f64| cell(v - by)..=cell(v + by);
    for z in near(from.2, 3.0) {
        for y in near(from.1, 6.0) {
            for x in near(from.0, 3.0) {
                if (x, y, z) == (cell(from.0), cell(from.1), cell(from.2)) || !air(x, y, z) || !air(x, y + 1, z) {
                    continue;
                }
                let below = block_here(shared, x, y - 1, z);
                if below.ends_with("_leaves") || crate::script::packs::in_tag("block", "logs", below) {
                    return Some((f64::from(x) + 0.5, f64::from(y), f64::from(z) + 0.5));
                }
            }
        }
    }
    None
}

/// Somewhere to stand by its owner, for a pet left far behind (`TamableAnimal.teleportToAroundBlockPos`).
pub(super) fn beside(shared: &Shared, owner: V3, flies: bool, rng: &mut Rng) -> Option<V3> {
    let at = (cell(owner.0), cell(owner.1), cell(owner.2));
    let mut some = |reach: i32| (rng.next() % (2 * reach as u64 + 1)) as i32 - reach;
    (0..10).find_map(|_| {
        let (dx, dz) = (some(3), some(3));
        let (x, y, z) = (at.0 + dx, at.1 + some(1), at.2 + dz);
        let stands = firm(shared, x, y - 1, z) && passable(shared, x, y, z) && passable(shared, x, y + 1, z) && !water_at(shared, x, y, z) && !lava_at(shared, x, y, z);
        let good = (dx.abs() >= 2 || dz.abs() >= 2) && stands && (flies || !block_here(shared, x, y - 1, z).ends_with("_leaves"));
        good.then_some((f64::from(x) + 0.5, f64::from(y), f64::from(z) + 0.5))
    })
}

fn pitch(rng: &mut Rng) -> f32 {
    ((rng.unit() - rng.unit()) * 0.2 + 1.0) as f32
}

/// The sound a parrot makes of a monster.
fn mimics(kind: Kind) -> Option<String> {
    let name = if kind == Kind::CaveSpider { "spider" } else { kind.name() };
    Some(format!("entity.parrot.imitate.{name}")).filter(|n| crate::sounds::id(n).is_some())
}

/// Every so often a parrot repeats a monster within twenty blocks: which ones those near `at` are.
fn copies(monsters: &[(V3, String)], at: V3, rng: &mut Rng) -> Option<String> {
    if rng.next() % 2 != 0 {
        return None;
    }
    let near: Vec<&String> = monsters.iter().filter(|(p, _)| (p.0 - at.0).abs() < 20.5 && (p.1 - at.1).abs() < 21.0 && (p.2 - at.2).abs() < 20.5).map(|m| &m.1).collect();
    near.get((rng.next() % near.len().max(1) as u64) as usize).map(|n| (*n).clone())
}

/// A tick of a parrot: where it goes, and its flight.
pub(super) fn fly(shared: &Shared, m: &mut Mob, rng: &mut Rng) {
    let before = m.pos;
    let far = |to: V3, m: &Mob| d2(to, m.pos).sqrt();
    let still = m.tamed && m.sitting;
    let led = m.view.lead.is_some();
    let owner = m.owner.filter(|_| m.tamed && !still && !led).and_then(|o| shared.players.friend(o));
    let mut goal = None;
    if still {
        m.view.parrot = Parrot::default();
    } else if m.panic > 0 {
        let (to, _) = *m.view.parrot.drift.get_or_insert_with(|| (allay::spot(shared, m.pos, 5, rng), 100));
        goal = Some((to, 1.25));
    } else if let Some(at) = owner.filter(|at| far(*at, m) > if m.view.parrot.following { 0.5 } else { 5.0 }) {
        m.view.parrot.drift = None;
        m.view.parrot.following = true;
        if far(at, m) >= 12.0 {
            if let Some(to) = beside(shared, at, true, rng) {
                (m.pos, m.vel) = (to, (0.0, 0.0, 0.0));
                m.view.parrot.following = false;
                m.dirty = true;
                return;
            }
        }
        goal = Some((at, 1.0));
    } else {
        m.view.parrot.following = false;
        if m.view.parrot.drift.is_none() && rng.next() % 120 == 0 {
            m.view.parrot.drift = Some((tree(shared, m.pos).unwrap_or_else(|| allay::spot(shared, m.pos, 8, rng)), 300));
        }
        goal = m.view.parrot.drift.map(|(to, _)| (to, 1.0));
    }
    m.view.parrot.drift = m.view.parrot.drift.and_then(|(to, left)| (left > 0 && far(to, m) > 0.4).then(|| (to, left - 1)));
    if let Some((to, speed)) = goal {
        // Its speed in the air (0.4) pushes it on, and as much again up or down.
        let d = (to.0 - m.pos.0, to.1 - m.pos.1, to.2 - m.pos.2);
        let (across, push) = (d.0.hypot(d.2), 0.008 * speed);
        if across > 0.05 {
            m.vel.0 += d.0 / across * push;
            m.vel.2 += d.2 / across * push;
            m.yaw = turn_towards(m.yaw, (d.2.atan2(d.0).to_degrees() - 90.0) as f32, 90.0);
        }
        if d.1.abs() > 0.05 || m.on_ground {
            m.vel.1 += if d.1 > -0.05 { push } else { -push };
        }
    }
    let world = physics::World { shared, on_lava: false };
    let mut body = physics::Body { pos: m.pos, vel: m.vel, on_ground: m.on_ground, ..Default::default() };
    let build = physics::Build { width: m.kind.attr().width, height: m.kind.attr().height, step: 0.6, jump: 0.0, gravity: 0.0, on_lava: false, low: false, feel: Default::default() };
    physics::move_body(&world, &mut body, &build);
    // Something in its way: over it.
    if body.horizontal_collision && goal.is_some() {
        body.vel.1 = body.vel.1.max(0.0) + 0.05;
    }
    let wet = water_at(shared, cell(m.pos.0), cell(m.pos.1 + 0.3), cell(m.pos.2));
    let drag = if wet { 0.8 } else if body.on_ground { 0.546 } else { 0.91 };
    let mut up = body.vel.1;
    if goal.is_none() {
        up += if wet { 0.04 } else { -0.08 };
    }
    up *= if wet { 0.8 } else { 0.91 };
    if !body.on_ground && up < 0.0 {
        up *= 0.6;
    }
    m.pos = body.pos;
    m.vel = (body.vel.0 * drag, up, body.vel.2 * drag);
    m.on_ground = body.on_ground;
    m.fall = 0.0;
    m.dirty = m.pos != before;
}

/// Once a tick, after the creatures' turns: parrots land on their owners' shoulders and leave
/// them, and those there and elsewhere repeat what they hear.
pub(super) fn tick(shared: &Shared, list: &mut Vec<Mob>, rng: &mut Rng) {
    let perched = shared.players.perched();
    let parrots = list.iter().any(|m| m.kind == Kind::Parrot && m.dead == 0);
    if !parrots && perched.is_empty() {
        return;
    }
    let mut landed = Vec::new();
    for m in list.iter().filter(|m| m.kind == Kind::Parrot && m.tamed && m.dead == 0 && !m.sitting && m.view.lead.is_none() && m.mount.is_none() && m.view.tick > OFF_FOR) {
        let Some((owner, at)) = m.owner.and_then(|o| Some((o, shared.players.shoulder_free(o)?))) else { continue };
        let touching = (m.pos.0 - at.0).abs() < 0.55 && (m.pos.2 - at.2).abs() < 0.55 && m.pos.1 < at.1 + 1.8 && at.1 < m.pos.1 + m.kind.attr().height;
        if touching && !sodden(shared, at) && shared.vehicles.mount_id(owner).is_none() && !list.iter().any(|o| o.rider.is_some_and(|r| r.0 == owner)) && shared.players.perch(owner, Kept::of(m).to_game(), m.look) {
            landed.push(m.id);
        }
    }
    if !landed.is_empty() {
        list.retain(|m| !landed.contains(&m.id));
        shared.players.broadcast(frame(&RemoveEntities { entity_ids: landed }));
    }
    let mut monsters: Option<Vec<(V3, String)>> = None;
    let mut heard_near = |list: &[Mob], at: V3, rng: &mut Rng| copies(monsters.get_or_insert_with(|| list.iter().filter(|m| m.dead == 0 && !m.marks.has(SILENT)).filter_map(|m| Some((m.pos, mimics(m.kind)?))).collect()), at, rng);
    for i in 0..list.len() {
        if list[i].kind == Kind::Parrot && list[i].dead == 0 && !list[i].marks.has(SILENT) && rng.next() % 400 == 0 {
            if let Some(name) = heard_near(list, list[i].pos, rng) {
                crate::sounds::play(shared, &name, sound_source::NEUTRAL, list[i].pos, 0.7, pitch(rng));
            }
        }
    }
    for (owner, at, count, off) in perched {
        for _ in 0..count {
            if rng.next() % 200 == 0 {
                let (name, loud) = heard_near(list, at, rng).map_or_else(|| ("entity.parrot.ambient".to_owned(), 1.0), |n| (n, 0.7));
                crate::sounds::play(shared, &name, sound_source::PLAYERS, at, loud, pitch(rng));
            }
        }
        if off || sodden(shared, at) {
            get_off(shared, list, owner, rng);
        }
    }
}

/// Whether a player there is in water or powder snow.
fn sodden(shared: &Shared, at: V3) -> bool {
    let feet = (cell(at.0), cell(at.1 + 0.1), cell(at.2));
    water_at(shared, feet.0, feet.1, feet.2) || block_here(shared, feet.0, feet.1, feet.2) == "powder_snow"
}

fn get_off(shared: &Shared, list: &mut Vec<Mob>, owner: Uuid, rng: &mut Rng) {
    let Some((at, tags)) = shared.players.shake_off(owner) else { return };
    for tag in tags {
        let Some(kept) = Kept::from_game(&tag, rng) else { continue };
        let mut m = back(shared, Kept { pos: (at.0, at.1 + 0.7, at.2), tamed: true, owner: Some(owner), ..kept }, None, rng);
        m.sitting = false;
        m.on_ground = false;
        list.push(m);
    }
}

impl Mobs {
    /// A player was hurt: the parrots on their shoulders take off.
    pub fn off_shoulders(&self, shared: &Shared, owner: Uuid) {
        if shared.players.perched().iter().any(|p| p.0 == owner) {
            let mut state = self.state();
            let State { list, rng, .. } = &mut *state;
            get_off(shared, list, owner, rng);
        }
    }
}

/// Fed a biscuit, which is the death of it.
pub(super) fn poisoned(shared: &Shared, m: &mut Mob) {
    heard(shared, m, "entity.parrot.eat");
    m.harm = m.harm.max(1000.0);
}

#[cfg(test)]
mod tests {
    use super::*;

    const ME: Uuid = Uuid::from_u128(1);

    fn run(shared: &Shared, ticks: i64) {
        for t in 1..=ticks {
            shared.mobs.tick(shared, t);
        }
    }

    #[test]
    fn a_tamed_parrot_comes_and_sits_on_a_shoulder_till_it_is_shaken_off() {
        let shared = crate::mobs::tests::flat_with_a_player();
        shared.players.set_game_mode_for_tests(ME, 0);
        shared.mobs.summon(&shared, "parrot", (5.5, -60.0, 12.0));
        let id = {
            let mut state = shared.mobs.state();
            let m = state.list.last_mut().unwrap();
            (m.tamed, m.owner, m.look, m.name) = (true, Some(ME), 3, Some("Polly".to_owned()));
            m.id
        };
        let there = |shared: &Shared| shared.mobs.state().list.iter().any(|m| m.kind == Kind::Parrot);
        for _ in 0..800 {
            if !there(&shared) {
                break;
            }
            run(&shared, 1);
        }
        assert!(!there(&shared), "it lands on them: {:?}", shared.mobs.state().list.iter().find(|m| m.id == id).map(|m| m.pos));
        assert_eq!(shared.players.perched().iter().map(|p| p.2).collect::<Vec<_>>(), [1]);
        // Not in the first second.
        shared.mobs.off_shoulders(&shared, ME);
        assert!(!there(&shared));
        std::thread::sleep(std::time::Duration::from_millis(1100));
        shared.mobs.off_shoulders(&shared, ME);
        assert!(shared.players.perched().is_empty());
        let state = shared.mobs.state();
        let m = state.list.iter().find(|m| m.kind == Kind::Parrot).unwrap();
        assert_eq!((m.tamed, m.owner, m.look, m.name.as_deref()), (true, Some(ME), 3, Some("Polly")));
    }

    #[test]
    fn blocks_hurt_creatures() {
        let shared = crate::mobs::tests::flat_with_a_player();
        let blocks = shared.world.blocks();
        for (block, kind, hurt) in [("cactus", "cow", true), ("campfire[lit=true]", "cow", true), ("campfire[lit=false]", "cow", false), ("wither_rose", "cow", true), ("wither_rose", "wither_skeleton", false), ("air", "cow", false)] {
            shared.mobs.state().list.clear();
            shared.edit_block((5, -60, 5), blocks.parse_state(block).unwrap()).unwrap();
            shared.mobs.summon(&shared, kind, if block == "cactus" { (4.6125, -60.0, 5.5) } else { (5.5, -60.0, 5.5) });
            let full = shared.mobs.state().list[0].health;
            run(&shared, 12);
            let state = shared.mobs.state();
            assert_eq!(state.list.first().is_none_or(|m| m.health < full), hurt, "{kind} by {block}");
        }
    }

    #[test]
    fn what_they_repeat() {
        assert_eq!(mimics(Kind::CaveSpider).as_deref(), Some("entity.parrot.imitate.spider"));
        assert!(mimics(Kind::Creeper).is_some() && mimics(Kind::Cow).is_none());
    }
}
