//! What a few creatures do that no others do: an armadillo rolls into a ball when it is
//! frightened, a shulker that is badly hurt is suddenly somewhere else, a goat lowers its
//! head and rams whoever stands still near it, a llama spits back at what hurt it, and a
//! turtle that has mated goes home to dig its eggs into the sand.

use super::*;
use titan_protocol::packets::play::{EntityEvent, EntitySound, LevelEvent};

/// What such a creature keeps in mind.
#[derive(Default)]
pub(super) struct Quirk {
    /// An armadillo: how rolled up it is (see `IDLE` and the rest), for how long, and how
    /// many ticks more it holds that there is danger about.
    state: u8,
    in_state: u16,
    danger: u16,
    /// A panda: the ticks it has been rolling over (0 when it is not), whether it lies on
    /// its back, and the ticks before it may lie down again.
    roll: u8,
    on_back: bool,
    back_wait: u16,
    /// A goat: ticks until it may ram again (0 before it has been given a wait), the ram
    /// it is at, and which horns it has lost (1 the left, 2 the right).
    ram_in: u32,
    ram: Option<Ram>,
    pub(super) horns_lost: u8,
    /// A goat: ticks until its next long jump (0 before it has been given a wait).
    jump_in: u32,
    /// A llama: what hurt it, to be spat at, and in how many ticks.
    spit_at: Option<Foe>,
    spit_in: u8,
    /// A turtle: where it came into the world, whether it carries eggs (a frog too), and
    /// how long it has been digging.
    pub(super) home: Option<(i32, i32, i32)>,
    pub(super) egg: bool,
    digging: u16,
    /// An axolotl: ticks more it plays dead, and what hurt it, when.
    limp: u16,
    avenged: Option<(i32, i64)>,
    /// A panda in love with no bamboo about it, and the ticks until it says so again.
    pub(super) no_bamboo: bool,
    pub(super) unhappy: u16,
    /// A villager: ticks until it may next throw a hero a gift.
    gift_in: u32,
    /// A shulker: the side it sits against (the game's number for the direction; 0 is down).
    pub(super) face: u8,
    /// An ocelot fed until it trusts players.
    pub(super) trusting: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum Foe {
    Player(Uuid),
    Creature(i32),
}

/// A goat about to ram, or ramming.
struct Ram {
    at: Foe,
    /// The block its target stood in when it took aim: one that moves on is let be.
    spot: (i32, i32, i32),
    /// Ticks spent with its head down, then (once it charges) the way it runs and for how long.
    aimed: u16,
    charge: Option<(f64, f64)>,
    run: u16,
}

const IDLE: u8 = 0;
const ROLLING: u8 = 1;
const SCARED: u8 = 2;
const UNROLLING: u8 = 3;

/// The entity data of an armadillo's state and a shulker's side, and the numbers of their
/// kinds of data among the game's.
const ARMADILLO_STATE: (u8, i32) = (18, 36);
const SHULKER_FACE: (u8, i32) = (16, 12);
const GOAT_LEFT_HORN: u8 = 19;
pub(super) const OCELOT_TRUSTS: u8 = 18;
/// Where an axolotl's entity data says it is playing dead (after its colour).
const AXOLOTL_LIMP: u8 = 19;

fn says(shared: &Shared, m: &Mob, name: &str) {
    // A screaming goat uses its screaming sounds for everything it says.
    let scream = if m.kind == Kind::Goat && m.marks.has(SCREAMING) { name.replacen("entity.goat.", "entity.goat.screaming.", 1) } else { name.to_owned() };
    if let Some(sound) = crate::sounds::id(&scream) {
        shared.players.broadcast_near(frame(&EntitySound { sound, source: sound_source::NEUTRAL, entity_id: m.id, volume: 1.0, pitch: 1.0 }), cell(m.pos.0), cell(m.pos.2));
    }
}

fn shows(shared: &Shared, m: &Mob, entries: Vec<DataEntry>) {
    shared.players.broadcast_near(frame(&SetEntityData { entity_id: m.id, entries }), cell(m.pos.0), cell(m.pos.2));
}

fn stands_still(m: &mut Mob) {
    m.target = None;
    m.path.clear();
    m.wait = m.wait.max(2);
    (m.vel.0, m.vel.2) = (0.0, 0.0);
}

/// What players joining are told of it besides the usual.
pub(super) fn data(m: &Mob) -> Vec<DataEntry> {
    let q = &m.view.quirk;
    match m.kind {
        Kind::Armadillo if q.state != IDLE => vec![DataEntry::Raw(ARMADILLO_STATE.0, ARMADILLO_STATE.1, vec![q.state])],
        Kind::Axolotl if q.limp > 0 => vec![DataEntry::Bool(AXOLOTL_LIMP, true)],
        Kind::Ocelot if q.trusting => vec![DataEntry::Bool(OCELOT_TRUSTS, true)],
        Kind::Shulker if q.face != 0 => vec![DataEntry::Raw(SHULKER_FACE.0, SHULKER_FACE.1, vec![q.face])],
        Kind::Goat if q.horns_lost != 0 => (0..2).filter(|side| q.horns_lost >> side & 1 == 1).map(|side| DataEntry::Bool(GOAT_LEFT_HORN + side, false)).collect(),
        _ => Vec::new(),
    }
}

/// One tick of such a creature's own business. True while that is all it does: it is not
/// to wander, graze or follow anyone meanwhile.
pub(super) fn mind(shared: &Shared, m: &mut Mob, bodies: &[(i32, (f64, f64, f64), Kind)], targets: &[(Uuid, (f64, f64, f64))], blows: &mut Vec<Blow>, ticks: i64, rng: &mut Rng) -> bool {
    match m.kind {
        Kind::Armadillo => {
            // A grown one sheds a scute every five to ten minutes (`Armadillo.customServerAiStep`).
            if m.baby == 0 && shared.rules.on(crate::gamerules::rule::MOB_DROPS) {
                if m.charge == 0 {
                    m.charge = 6000 + (rng.next() % 6000) as u16;
                }
                m.charge -= 1;
                if m.charge == 0 {
                    super::touch::shed(shared, m);
                }
            }
            armadillo(shared, m, bodies, targets, ticks)
        }
        Kind::Goat => goat(shared, m, bodies, targets, blows, rng),
        Kind::Llama | Kind::TraderLlama => llama(shared, m, bodies, targets, blows),
        Kind::Turtle => turtle(shared, m, rng),
        Kind::Frog => frog(shared, m, ticks),
        Kind::Panda => {
            breeding::panda_wants_bamboo(shared, m);
            panda(shared, m, rng)
        }
        Kind::Villager => {
            gift(shared, m, ticks, rng);
            false
        }
        // Playing dead: ten seconds limp, mending a point every two and a half.
        Kind::Axolotl if m.view.quirk.limp > 0 => {
            m.view.quirk.limp -= 1;
            if m.view.quirk.limp % 50 == 0 {
                m.health = (m.health + 1.0).min(m.most_health());
            }
            if m.view.quirk.limp == 0 {
                shows(shared, m, vec![DataEntry::Bool(AXOLOTL_LIMP, false)]);
            }
            stands_still(m);
            true
        }
        _ => false,
    }
}

/// How much of a blow lands: a rolled-up armadillo's shell takes most of it.
pub(super) fn softened(m: &Mob, damage: f32) -> f32 {
    if m.kind == Kind::Armadillo && m.view.quirk.state != IDLE { ((damage - 1.0) / 2.0).max(0.0) } else { damage }
}

/// It was hurt and lives: by a player (`by`) or another creature (`other`), or by the world;
/// `bullet` if what struck it was a shulker's bullet. Gives where another of its kind is to
/// be made, if being hurt so made one: a shulker that a bullet sent elsewhere leaves one behind.
pub(super) fn hurt(shared: &Shared, m: &mut Mob, by: Option<Uuid>, other: Option<i32>, cause: &str, bullet: bool, rng: &mut Rng) -> Option<(f64, f64, f64)> {
    let foe = by.map(Foe::Player).or(other.filter(|id| *id != m.id).map(Foe::Creature));
    match m.kind {
        Kind::Armadillo => {
            if foe.is_some() {
                m.view.quirk.danger = 80;
                if may_stay_rolled(shared, m) {
                    roll_up(shared, m);
                }
            } else if matches!(cause, "in_fire" | "on_fire" | "lava" | "hot_floor" | "cactus" | "freeze" | "lightning_bolt" | "campfire") {
                roll_out(shared, m);
            }
        }
        Kind::Panda => {
            panda_gets_up(shared, m);
        }
        Kind::Shulker if m.health < m.most_health() * 0.5 && rng.next() % 4 == 0 => {
            teleport(shared, m, rng);
        }
        // Struck by a bullet while open, it goes elsewhere and may leave another where it was
        // (`Shulker.hitByShulkerBullet`): how shulkers multiply.
        Kind::Shulker if bullet && m.burst != 0 => {
            let was = m.pos;
            if teleport(shared, m, rng) {
                return Some(was);
            }
        }
        Kind::Axolotl => {
            // It remembers what hurt it, so its helper is rewarded for avenging it.
            if let Some(id) = other {
                m.view.quirk.avenged = Some((id, shared.world_ticks()));
            }
            // Hurt in the water by something living, one time in three an axolotl goes limp and
            // mends (`Axolotl.hurtServer` asks for a damage source with an entity, not the world).
            if m.view.quirk.limp == 0 && foe.is_some() && rng.next() % 3 == 0 && fluid_here(shared, cell(m.pos.0), cell(m.pos.1), cell(m.pos.2)).is_some() {
                m.view.quirk.limp = 200;
                m.panic = 0;
                shows(shared, m, vec![DataEntry::Bool(AXOLOTL_LIMP, true)]);
            }
        }
        Kind::Llama | Kind::TraderLlama if foe.is_some() => {
            m.view.quirk.spit_at = foe;
            m.view.quirk.spit_in = 10;
        }
        _ => {}
    }
    None
}

/// Whether an axolotl remembers this creature hurting it recently.
pub(super) fn avenges(m: &Mob, victim: i32, now: i64) -> bool {
    m.kind == Kind::Axolotl && m.view.quirk.avenged.is_some_and(|(hurt_by, when)| hurt_by == victim && now.saturating_sub(when) <= 1200)
}

// ---- Pandas (`Panda.sneeze`, `PandaRollGoal`, `handleRoll`) ----

const PANDA_ROLLS: u8 = 4;
const PANDA_ON_BACK: u8 = 16;

/// A panda on its back gets up (a player touched it, or something hurt it). Whether it was down.
pub(super) fn panda_gets_up(shared: &Shared, m: &mut Mob) -> bool {
    if !std::mem::take(&mut m.view.quirk.on_back) {
        return false;
    }
    m.view.quirk.back_wait = 200;
    shows(shared, m, vec![DataEntry::Byte(super::PANDA_FLAGS, 0)]);
    true
}

/// A baby sneezes; a playful panda (and now and then a baby) rolls over: a hop forward,
/// three more hops as it goes round, and up again after thirty-two ticks.
fn panda(shared: &Shared, m: &mut Mob, rng: &mut Rng) -> bool {
    let baby = m.baby != 0;
    if baby && m.baby != ALWAYS_A_BABY && panda_sneeze(shared, m, rng) {
        return true;
    }
    if m.view.quirk.roll > 0 {
        m.view.quirk.roll += 1;
        let step = m.view.quirk.roll;
        if step > 33 {
            m.view.quirk.roll = 0;
            shows(shared, m, vec![DataEntry::Byte(super::PANDA_FLAGS, 0)]);
            return false;
        }
        let angle = f64::from(m.yaw).to_radians();
        let reach = if baby { 0.1 } else { 0.2 };
        let ahead = (-angle.sin() * reach, angle.cos() * reach);
        m.vel = match step {
            2 => (ahead.0, 0.27, ahead.1),
            8 | 16 | 24 => (0.0, if m.on_ground { 0.27 } else { m.vel.1 }, 0.0),
            _ => (ahead.0, m.vel.1, ahead.1),
        };
        m.target = None;
        m.path.clear();
        return true;
    }
    // A lazy panda lies down on its back now and then, and stays there a good while: until one
    // time in two thousand it has had enough, or it is touched, hurt or in water
    // (`PandaLieOnBackGoal`). It waits ten seconds before lying down again.
    if m.view.quirk.on_back {
        let wet = super::fluid_here(shared, cell(m.pos.0), cell(m.pos.1), cell(m.pos.2)).is_some();
        if wet || m.angry > 0 || m.panic > 0 || rng.next() % 2000 == 1 {
            panda_gets_up(shared, m);
            return false;
        }
        m.target = None;
        m.path.clear();
        return true;
    }
    m.view.quirk.back_wait = m.view.quirk.back_wait.saturating_sub(1);
    let playful = super::panda_is(m, "playful");
    // (Not while it sits, eats, is angry or frightened, or is in love.)
    let free = m.on_ground && m.view.pose.is_none() && m.angry == 0 && m.panic == 0 && m.love == 0 && m.dead == 0;
    if free && !baby && m.view.quirk.back_wait == 0 && super::panda_is(m, "lazy") && rng.next() % 400 == 1 {
        m.view.quirk.on_back = true;
        m.target = None;
        m.path.clear();
        shows(shared, m, vec![DataEntry::Byte(super::PANDA_FLAGS, PANDA_ON_BACK)]);
        return true;
    }
    if free && (playful || baby) && ((playful && rng.next() % 60 == 1) || rng.next() % 500 == 1) {
        m.view.quirk.roll = 1;
        shows(shared, m, vec![DataEntry::Byte(super::PANDA_FLAGS, PANDA_ROLLS)]);
        return true;
    }
    false
}

/// A baby panda sneezes now and then (1 in 6000 a tick, 1 in 500 for a weak one),
/// waking the adult pandas round it and rarely leaving a slimeball behind.
fn panda_sneeze(shared: &Shared, m: &mut Mob, rng: &mut Rng) -> bool {
    const GENES: [&str; 7] = ["normal", "lazy", "worried", "playful", "brown", "weak", "aggressive"];
    let weak = |g: i32| GENES.get(g as usize).is_some_and(|n| *n == "weak");
    let weak = weak(m.look & 0xFF) || weak((m.look >> 8) & 0xFF);
    let odds = if weak { 500 } else { 6000 };
    if rng.next() % odds != 0 {
        return false;
    }
    says(shared, m, "entity.panda.pre_sneeze");
    // The sneeze itself comes a few ticks on; here it is simply sounded and worked out.
    says(shared, m, "entity.panda.sneeze");
    let at = (m.pos.0, m.pos.1 + 0.5, m.pos.2);
    if let Some(stacks) = crate::script::loot::named("gameplay/panda_sneeze", &crate::script::loot::Case::at(shared, at)) {
        for stack in stacks {
            shared.drops.spawn(&shared.players, shared.next_entity_id(), at, stack);
        }
    }
    false
}

// ---- Armadillos (`Armadillo`, `ArmadilloAi`) ----

fn set_state(shared: &Shared, m: &mut Mob, state: u8) {
    m.view.quirk.state = state;
    m.view.quirk.in_state = 0;
    shows(shared, m, vec![DataEntry::Raw(ARMADILLO_STATE.0, ARMADILLO_STATE.1, vec![state])]);
}

fn may_stay_rolled(shared: &Shared, m: &Mob) -> bool {
    m.view.lead.is_none() && m.rider.is_none() && m.mount.is_none() && fluid_here(shared, cell(m.pos.0), cell(m.pos.1), cell(m.pos.2)).is_none()
}

fn roll_up(shared: &Shared, m: &mut Mob) {
    if m.view.quirk.state == IDLE {
        m.love = 0;
        says(shared, m, "entity.armadillo.roll");
        set_state(shared, m, ROLLING);
    }
}

fn roll_out(shared: &Shared, m: &mut Mob) {
    if m.view.quirk.state != IDLE {
        says(shared, m, "entity.armadillo.unroll_finish");
        set_state(shared, m, IDLE);
    }
}

fn armadillo(shared: &Shared, m: &mut Mob, bodies: &[(i32, (f64, f64, f64), Kind)], targets: &[(Uuid, (f64, f64, f64))], ticks: i64) -> bool {
    // Once a second it looks about: a player running by, or anything undead, within seven
    // blocks (two up or down) frightens it for four seconds more.
    if (ticks + i64::from(m.id)).rem_euclid(20) == 0 {
        let near = |p: (f64, f64, f64)| (p.0 - m.pos.0).abs() < 7.5 && (p.2 - m.pos.2).abs() < 7.5 && (p.1 - m.pos.1).abs() < 3.0;
        let undead = bodies.iter().any(|b| b.0 != m.id && near(b.1) && crate::script::packs::in_tag("entity_type", "undead", b.2.name()));
        let runner = || {
            let running = shared.players.sprinting();
            targets.iter().any(|t| near(t.1) && running.contains(&t.0))
        };
        if undead || runner() {
            m.view.quirk.danger = 80;
        }
    }
    let q = &mut m.view.quirk;
    q.danger = q.danger.saturating_sub(1);
    q.in_state = q.in_state.saturating_add(1);
    let (state, in_state, danger) = (q.state, q.in_state, q.danger);
    let stay = may_stay_rolled(shared, m);
    match state {
        IDLE if danger > 0 && stay => roll_up(shared, m),
        ROLLING if in_state > 10 => set_state(shared, m, SCARED),
        SCARED if !stay => roll_out(shared, m),
        // The danger nearly forgotten, it peeps out; frightened again, it shuts itself back in.
        SCARED if danger < 30 => {
            says(shared, m, "entity.armadillo.unroll_start");
            set_state(shared, m, UNROLLING);
        }
        UNROLLING if danger > 30 => set_state(shared, m, SCARED),
        UNROLLING if in_state >= 30 => roll_out(shared, m),
        _ => {}
    }
    if m.view.quirk.state == IDLE {
        return false;
    }
    // (It does not bolt from what struck it: it shuts itself in.)
    m.panic = 0;
    stands_still(m);
    true
}

// ---- Shulkers (`Shulker.teleportSomewhere`) ----

/// The six sides, by the game's numbers for them: down, up, north, south, west, east.
const SIDES: [(i32, i32, i32); 6] = [(0, -1, 0), (0, 1, 0), (0, 0, -1), (0, 0, 1), (-1, 0, 0), (1, 0, 0)];

/// Whether a shulker can sit at `at` against one of its sides: a whole face there, and room to
/// open away from it.
pub(super) fn holds(shared: &Shared, at: (i32, i32, i32), side: usize) -> bool {
    let Some(d) = SIDES.get(side) else { return false };
    let state = |p: (i32, i32, i32)| shared.world.block_at_resident(p.0, p.1, p.2);
    // (Where it does not know what is there, it stays.)
    let (Some(here), Some(wall), Some(open)) = (state(at), state((at.0 + d.0, at.1 + d.1, at.2 + d.2)), state((at.0 - d.0, at.1 - d.1, at.2 - d.2))) else { return true };
    shared.world.blocks().is_air(here) && crate::support::sturdy(wall, (-d.0, -d.1, -d.2)) && physics::boxes_of(open).is_empty()
}

/// A shulker sits against another side.
pub(super) fn faces(shared: &Shared, m: &mut Mob, side: u8) {
    m.view.quirk.face = side;
    shows(shared, m, vec![DataEntry::Raw(SHULKER_FACE.0, SHULKER_FACE.1, vec![side])]);
}

/// Somewhere else within eight blocks, against whatever side there is to hold on to. Five tries.
pub(super) fn teleport(shared: &Shared, m: &mut Mob, rng: &mut Rng) -> bool {
    let blocks = shared.world.blocks();
    let old = (cell(m.pos.0), cell(m.pos.1), cell(m.pos.2));
    let (low, _) = shared.limits();
    let air = |p: (i32, i32, i32)| shared.world.block_at_resident(p.0, p.1, p.2).is_some_and(|s| blocks.is_air(s));
    for _ in 0..5 {
        let mut step = || (rng.next() % 17) as i32 - 8;
        let to = (old.0 + step(), old.1 + step(), old.2 + step());
        if to == old || to.1 <= low || !air(to) {
            continue;
        }
        // A side with a whole face to sit against, and room to open away from it.
        let side = SIDES.iter().position(|d| {
            let against = (to.0 + d.0, to.1 + d.1, to.2 + d.2);
            let holds = shared.world.block_at_resident(against.0, against.1, against.2).is_some_and(|s| crate::support::sturdy(s, (-d.0, -d.1, -d.2)));
            holds && air((to.0 - d.0, to.1 - d.1, to.2 - d.2))
        });
        let Some(side) = side else { continue };
        says(shared, m, "entity.shulker.teleport");
        let from = m.pos;
        m.pos = (f64::from(to.0) + 0.5, f64::from(to.1), f64::from(to.2) + 0.5);
        crate::happen::later(crate::happen::Of::Blink, || about![m.id, from.0, from.1, from.2, m.pos.0, m.pos.1, m.pos.2]);
        m.vel = (0.0, 0.0, 0.0);
        m.sent = m.pos;
        m.path.clear();
        m.target = None;
        m.view.quirk.face = side as u8;
        // (The game draws the trail between the two from how far apart they are.)
        let apart = ((to.0 - old.0 + 8) & 0xff) << 16 | ((to.1 - old.1 + 8) & 0xff) << 8 | ((to.2 - old.2 + 8) & 0xff);
        shared.players.broadcast_near(frame(&LevelEvent { event: 2016, pos: old, data: apart }), old.0, old.2);
        shared.players.broadcast(frame(&EntityPositionSync { entity_id: m.id, x: m.pos.0, y: m.pos.1, z: m.pos.2, yaw: m.yaw, pitch: 0.0, head_yaw: m.yaw, on_ground: true }));
        // Shut, and against its new side.
        shows(shared, m, vec![DataEntry::Raw(SHULKER_FACE.0, SHULKER_FACE.1, vec![side as u8]), DataEntry::Byte(SHULKER_PEEK, 0)]);
        return true;
    }
    false
}

// ---- Goats (`PrepareRamNearestTarget`, `RamTarget`) ----

/// Where whoever it is stands now, and how wide and tall they are.
fn body_of(at: Foe, bodies: &[(i32, (f64, f64, f64), Kind)], targets: &[(Uuid, (f64, f64, f64))]) -> Option<((f64, f64, f64), f64, f64)> {
    match at {
        Foe::Player(who) => targets.iter().find(|t| t.0 == who).map(|t| (t.1, 0.6, 1.8)),
        Foe::Creature(id) => bodies.iter().find(|b| b.0 == id).map(|b| (b.1, b.2.attr().width, b.2.attr().height)),
    }
}

fn spot_of(p: (f64, f64, f64)) -> (i32, i32, i32) {
    (cell(p.0), cell(p.1), cell(p.2))
}

fn end_ram(shared: &Shared, m: &mut Mob, wait: u32) {
    shared.players.broadcast_near(frame(&EntityEvent { entity_id: m.id, event: 59 }), cell(m.pos.0), cell(m.pos.2));
    m.view.quirk.ram = None;
    m.view.quirk.ram_in = wait.max(1);
    m.view.speed_mod = None;
}

fn goat(shared: &Shared, m: &mut Mob, bodies: &[(i32, (f64, f64, f64), Kind)], targets: &[(Uuid, (f64, f64, f64))], blows: &mut Vec<Blow>, rng: &mut Rng) -> bool {
    // Between rams: half a minute to five minutes.
    // (Half a minute to five minutes between rams; a screaming goat waits five to fifteen seconds: `GoatAi`.)
    let screams = m.marks.has(SCREAMING);
    let between = |rng: &mut Rng| if screams { 100 + (rng.next() % 201) as u32 } else { 600 + (rng.next() % 5401) as u32 };
    // A goat jumps high now and then, clearing a wall of three blocks.
    if m.on_ground && m.view.quirk.ram.is_none() {
        if m.view.quirk.jump_in == 0 {
            // (Every thirty seconds to a minute, as the game's `TIME_BETWEEN_LONG_JUMPS`.)
            m.view.quirk.jump_in = 600 + (rng.next() % 601) as u32;
        }
        m.view.quirk.jump_in -= 1;
        if m.view.quirk.jump_in == 0 {
            m.vel.1 = 0.9;
            m.on_ground = false;
        }
    }
    if m.view.quirk.ram.is_none() {
        let q = &mut m.view.quirk;
        if q.ram_in == 0 {
            q.ram_in = between(rng);
        }
        q.ram_in -= 1;
        if q.ram_in > 0 {
            return false;
        }
        // Whoever is nearest of those four to seven blocks off on its own level, a goat excepted.
        let flat = |p: (f64, f64, f64)| ((p.0 - m.pos.0).powi(2) + (p.2 - m.pos.2).powi(2)).sqrt();
        let fits = |p: (f64, f64, f64)| (4.0..=7.0).contains(&flat(p)) && (p.1 - m.pos.1).abs() < 1.0;
        let ready = m.panic == 0 && m.on_ground && m.love == 0 && m.view.lead.is_none() && m.rider.is_none();
        let players = targets.iter().filter(|t| fits(t.1)).map(|t| (Foe::Player(t.0), t.1));
        let creatures = bodies.iter().filter(|b| b.0 != m.id && b.2 != Kind::Goat && fits(b.1)).map(|b| (Foe::Creature(b.0), b.1));
        let Some((at, pos)) = players.chain(creatures).filter(|_| ready).min_by(|a, b| flat(a.1).total_cmp(&flat(b.1))) else {
            // Nobody to ram: it looks again in a second.
            m.view.quirk.ram_in = 20;
            return false;
        };
        m.view.quirk.ram = Some(Ram { at, spot: spot_of(pos), aimed: 0, charge: None, run: 0 });
        // Its head goes down.
        shared.players.broadcast_near(frame(&EntityEvent { entity_id: m.id, event: 58 }), cell(m.pos.0), cell(m.pos.2));
    }
    let baby = m.baby > 0;
    let Some(ram) = m.view.quirk.ram.as_mut() else { return false };
    let Some((pos, width, height)) = body_of(ram.at, bodies, targets) else {
        end_ram(shared, m, 200);
        return false;
    };
    let Some((dx, dz)) = ram.charge else {
        // Taking aim: a second with its head down, facing them. One who walks off is let be.
        if spot_of(pos) != ram.spot {
            end_ram(shared, m, 200);
            return false;
        }
        ram.aimed += 1;
        let aimed = ram.aimed;
        m.yaw = (-(pos.0 - m.pos.0)).atan2(pos.2 - m.pos.2).to_degrees() as f32;
        stands_still(m);
        if aimed >= if baby { 30 } else { 20 } {
            let far = ((pos.0 - m.pos.0).powi(2) + (pos.2 - m.pos.2).powi(2)).sqrt().max(0.01);
            if let Some(ram) = m.view.quirk.ram.as_mut() {
                ram.charge = Some(((pos.0 - m.pos.0) / far, (pos.2 - m.pos.2) / far));
            }
            says(shared, m, "entity.goat.prepare_ram");
        }
        return true;
    };
    // The charge: three times its walk, at where they stood and on to the far edge of that block.
    ram.run += 1;
    let (spot, at, run) = (ram.spot, ram.at, ram.run);
    let far_edge = |along: f64| if along.abs() < 0.3 { 0.0 } else { 0.5 * along.signum() };
    let end = (f64::from(spot.0) + 0.5 + far_edge(dx), f64::from(spot.2) + 0.5 + far_edge(dz));
    m.target = Some(end);
    m.high = f64::from(spot.1);
    m.hunting = true;
    m.wait = 0;
    m.view.speed_mod = Some(3.0);
    let reach = (m.kind.attr().width + width) / 2.0 + 0.1;
    let struck = (pos.0 - m.pos.0).abs() < reach && (pos.2 - m.pos.2).abs() < reach && pos.1 < m.pos.1 + m.kind.attr().height && pos.1 + height > m.pos.1;
    if struck {
        let (damage, force) = if baby { (1.0, 1.0) } else { (2.0, 2.5) };
        match at {
            // (A push of length one is the usual 0.4 of a blow.)
            Foe::Player(who) => shared.players.strike(who, crate::players::Blow { amount: damage, cause: "mob_attack_no_aggro", by: m.id, push: Some((dx * force / 0.4, dz * force / 0.4)), ..Default::default() }),
            Foe::Creature(id) => blows.push((id, damage, m.pos, ("mob_attack_no_aggro", Some(m.id)))),
        }
        says(shared, m, "entity.goat.ram_impact");
        end_ram(shared, m, between(rng));
        return true;
    }
    // Into something hard (a log, stone, ice...): a horn snaps off, if it has one left.
    let blocks = shared.world.blocks();
    let ahead = (cell(m.pos.0 + dx), cell(m.pos.1), cell(m.pos.2 + dz));
    let snaps = |y: i32| shared.world.block_at_resident(ahead.0, y, ahead.2).is_some_and(|s| crate::script::packs::in_tag("block", "snaps_goat_horn", blocks.name_of(s)));
    if snaps(ahead.1) || snaps(ahead.1 + 1) {
        says(shared, m, "entity.goat.ram_impact");
        if !baby && drop_horn(shared, m, rng) {
            says(shared, m, "entity.goat.horn_break");
        }
        end_ram(shared, m, between(rng));
        return true;
    }
    let there = (end.0 - m.pos.0).hypot(end.1 - m.pos.2) < 0.25;
    if there || run > 60 {
        end_ram(shared, m, between(rng));
    }
    true
}

/// One of its horns falls off as an item (`Goat.dropHorn`). False if it had none left.
fn drop_horn(shared: &Shared, m: &mut Mob, rng: &mut Rng) -> bool {
    let lost = m.view.quirk.horns_lost;
    let side = match lost {
        0 => (rng.next() % 2) as u8,
        1 => 1,
        2 => 0,
        _ => return false,
    };
    m.view.quirk.horns_lost |= 1 << side;
    shows(shared, m, vec![DataEntry::Bool(GOAT_LEFT_HORN + side, false)]);
    let Some(item) = crate::drops::item_named("goat_horn") else { return true };
    let sounds = ["ponder_goat_horn", "sing_goat_horn", "seek_goat_horn", "feel_goat_horn"];
    let instrument = format!("minecraft:{}", sounds[(rng.next() % 4) as usize]);
    let mut horn = crate::menu::Stack::new(item, 1);
    horn.data = crate::components::from_nbt(Some(&crate::nbt::Tag::Compound(vec![("minecraft:instrument".to_owned(), crate::nbt::Tag::String(instrument))])));
    shared.drops.spawn(&shared.players, shared.next_entity_id(), (m.pos.0, m.pos.1 + 0.5, m.pos.2), horn.to_raw());
    true
}

// ---- Llamas (`Llama.spit`) ----

/// Whether it is about to spit at somebody.
pub(super) fn spits(m: &Mob) -> bool {
    m.view.quirk.spit_at.is_some()
}

/// It will spit at them in so many ticks.
pub(super) fn spits_at(m: &mut Mob, who: super::foes::By, wait: u8) {
    m.view.quirk.spit_at = Some(match who {
        super::foes::By::Player(who) => Foe::Player(who),
        super::foes::By::Creature(id, ..) => Foe::Creature(id),
    });
    m.view.quirk.spit_in = wait;
}

/// It spits once at what hurt it, if that is still within twenty blocks, and then lets it be.
fn llama(shared: &Shared, m: &mut Mob, bodies: &[(i32, (f64, f64, f64), Kind)], targets: &[(Uuid, (f64, f64, f64))], _blows: &mut Vec<Blow>) -> bool {
    let Some(at) = m.view.quirk.spit_at else { return false };
    let Some((pos, _, height)) = body_of(at, bodies, targets) else {
        m.view.quirk.spit_at = None;
        return false;
    };
    m.view.quirk.spit_in = m.view.quirk.spit_in.saturating_sub(1);
    m.yaw = (-(pos.0 - m.pos.0)).atan2(pos.2 - m.pos.2).to_degrees() as f32;
    if m.view.quirk.spit_in > 0 {
        return false;
    }
    m.view.quirk.spit_at = None;
    let mouth = (m.pos.0, m.pos.1 + m.kind.attr().eye - 0.1, m.pos.2);
    let to = (pos.0, pos.1 + height * 0.6, pos.2);
    let far = ((to.0 - mouth.0).powi(2) + (to.1 - mouth.1).powi(2) + (to.2 - mouth.2).powi(2)).sqrt();
    if far > 20.0 {
        return false;
    }
    says(shared, m, "entity.llama.spit");
    // A real llama_spit entity flies at it, as in the game.
    shared.shots.fire(shared, crate::shots::Kind::Spit, m.id, mouth, to, None);
    false
}

// ---- Villagers (`GiveGiftToHero`) ----

/// A villager within five blocks of a hero of the village throws them something of its
/// trade, then not again for half a minute to five and a half.
fn gift(shared: &Shared, m: &mut Mob, ticks: i64, rng: &mut Rng) {
    m.view.quirk.gift_in = m.view.quirk.gift_in.saturating_sub(1);
    if m.view.quirk.gift_in > 0 || (ticks + i64::from(m.id)).rem_euclid(20) != 0 {
        return;
    }
    let near = |p: &(f64, f64, f64)| (p.0 - m.pos.0).powi(2) + (p.1 - m.pos.1).powi(2) + (p.2 - m.pos.2).powi(2) < 25.0;
    let Some(hero) = shared.players.heroes().into_iter().find(near) else { return };
    let job = m.trader.as_ref().map_or("none", |t| crate::trades::PROFESSIONS.get(usize::from(t.profession)).copied().unwrap_or("none"));
    let table = match job {
        _ if m.baby > 0 => "baby".to_owned(),
        "none" => "unemployed".to_owned(),
        // (A nitwit has nothing to give.)
        "nitwit" | "wandering_trader" => return,
        job => job.to_owned(),
    };
    m.view.quirk.gift_in = 600 + (rng.next() % 6001) as u32;
    let from = (m.pos.0, m.pos.1 + m.kind.attr().eye - 0.3, m.pos.2);
    let (dx, dy, dz) = (hero.0 - from.0, hero.1 + 1.0 - from.1, hero.2 - from.2);
    let far = (dx * dx + dy * dy + dz * dz).sqrt().max(0.01);
    for stack in crate::script::loot::gift(shared, &format!("gameplay/hero_of_the_village/{table}_gift"), m.pos) {
        shared.drops.spawn_moving(&shared.players, shared.next_entity_id(), from, (dx / far * 0.3, dy / far * 0.3 + 0.1, dz / far * 0.3), stack, 10);
    }
}

// ---- Turtles (`Turtle.TurtleLayEggGoal`) ----

/// One of a pair of turtles, or frogs, that have mated carries the eggs.
pub(super) fn with_egg(m: &mut Mob) {
    m.view.quirk.egg = true;
    m.view.quirk.digging = 0;
}

fn turtle(shared: &Shared, m: &mut Mob, rng: &mut Rng) -> bool {
    let here = spot_of(m.pos);
    let home = *m.view.quirk.home.get_or_insert(here);
    if !m.view.quirk.egg {
        return false;
    }
    let blocks = shared.world.blocks();
    let sand = |p: (i32, i32, i32)| shared.world.block_at_resident(p.0, p.1, p.2).is_some_and(|s| crate::script::packs::in_tag("block", "sand", blocks.name_of(s)));
    let open = |p: (i32, i32, i32)| shared.world.block_at_resident(p.0, p.1, p.2).is_some_and(|s| blocks.is_air(s));
    let on_sand = m.on_ground && sand((here.0, here.1 - 1, here.2)) && open(here);
    let close = (f64::from(home.0) + 0.5 - m.pos.0).hypot(f64::from(home.2) + 0.5 - m.pos.2) < 9.0;
    if !(on_sand && close) {
        // Home it goes, to the beach it was born on.
        m.view.quirk.digging = 0;
        m.target = Some((f64::from(home.0) + 0.5, f64::from(home.2) + 0.5));
        m.high = f64::from(home.1);
        m.hunting = true;
        m.view.speed_mod = Some(1.1);
        return true;
    }
    // On sand near home it digs for ten seconds, sand flying, and leaves one to four eggs.
    stands_still(m);
    m.view.quirk.digging += 1;
    let digging = m.view.quirk.digging;
    if digging == 1 {
        says(shared, m, "entity.turtle.lay_egg");
    }
    if digging % 5 == 0 {
        if let Some(under) = shared.world.block_at_resident(here.0, here.1 - 1, here.2) {
            shared.players.broadcast_near(frame(&LevelEvent { event: LevelEvent::BLOCK_BROKEN, pos: (here.0, here.1 - 1, here.2), data: i32::from(under) }), here.0, here.2);
        }
    }
    if digging > 200 {
        let eggs = (1 + rng.next() % 4).to_string();
        if let Some(egg) = blocks.state_of("turtle_egg") {
            let _ = shared.edit_block(here, blocks.changed(egg, &[("eggs", eggs.as_str())]));
        }
        m.view.quirk.egg = false;
        m.view.quirk.digging = 0;
        m.love = 0;
    }
    true
}

// ---- Frogs (`TryFindLandNearLiquid`, `TryLaySpawnOnFluidNearLand`) ----

/// A frog with spawn to lay looks for a bank to sit on, and lays it on the water beside it.
fn frog(shared: &Shared, m: &mut Mob, ticks: i64) -> bool {
    if !m.view.quirk.egg {
        return false;
    }
    let blocks = shared.world.blocks();
    let state = |p: (i32, i32, i32)| shared.world.block_at_resident(p.0, p.1, p.2);
    let bare = |p: (i32, i32, i32)| state(p).is_some_and(|s| crate::physics::boxes_of(s).is_empty());
    let water = |p: (i32, i32, i32)| state(p).is_some_and(|s| blocks.fluid_of(s) == Some((crate::fluid::Fluid::Water, 0)));
    let clear = |p: (i32, i32, i32)| state(p).is_some_and(|s| blocks.is_air(s));
    // Beside a place there is still water with nothing over it.
    let beside = |p: (i32, i32, i32)| [(0, -1), (0, 1), (-1, 0), (1, 0)].into_iter().map(|(x, z)| (p.0 + x, p.1, p.2 + z)).find(|&q| clear(q) && water((q.0, q.1 - 1, q.2)) && bare((q.0, q.1 - 1, q.2)));
    let here = spot_of(m.pos);
    if m.on_ground && !water(here) {
        if let Some((at, spawn)) = beside(here).zip(blocks.state_of("frogspawn")) {
            let _ = shared.edit_block(at, spawn);
            crate::redstone::sound(shared, "entity.frog.lay_spawn", at, 1.0, 1.0);
            m.view.quirk.egg = false;
            m.target = None;
            m.path.clear();
            return false;
        }
    }
    // Every two seconds it looks for the nearest bank within eight blocks.
    if (ticks + i64::from(m.id)) % 40 == 0 {
        let near = |r: i32| (-r..=r).flat_map(move |x| (-r..=r).flat_map(move |z| (-3..=3i32).map(move |y| (x, y, z))));
        let banks = near(8).filter(|d| (d.0, d.2) != (0, 0)).map(|d: (i32, i32, i32)| (d.0.abs() + d.1.abs() + d.2.abs(), (here.0 + d.0, here.1 + d.1, here.2 + d.2)));
        let bank = banks.filter(|(_, p)| bare(*p) && !water(*p) && !bare((p.0, p.1 - 1, p.2)) && beside(*p).is_some()).min_by_key(|b| b.0);
        m.view.quirk.home = bank.map(|b| b.1);
    }
    let Some(bank) = m.view.quirk.home else { return false };
    m.target = Some((f64::from(bank.0) + 0.5, f64::from(bank.2) + 0.5));
    m.high = f64::from(bank.1);
    m.hunting = true;
    m.view.speed_mod = Some(1.0);
    true
}

#[cfg(test)]
pub(super) fn ready_to_ram(m: &mut Mob) {
    m.view.quirk.ram_in = 1;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn world() -> std::sync::Arc<Shared> {
        crate::mobs::tests::flat_with_a_player()
    }

    /// The one creature of a kind, looked at or changed.
    fn with<T>(shared: &Shared, kind: Kind, f: impl FnOnce(&mut Mob) -> T) -> T {
        f(shared.mobs.state().list.iter_mut().find(|m| m.kind == kind && m.dead == 0).expect("one of that kind"))
    }

    fn run(shared: &Shared, from: i64, ticks: i64) {
        for t in from..from + ticks {
            shared.mobs.tick(shared, t);
        }
    }

    #[test]
    fn an_armadillo_struck_rolls_up_and_comes_out_when_it_is_quiet() {
        let shared = world();
        shared.mobs.summon(&shared, "armadillo", (30.5, -60.0, 30.5));
        let id = with(&shared, Kind::Armadillo, |m| m.id);
        let player = (Uuid::from_u128(1), 99);
        assert!(shared.mobs.harm(&shared, id, 2.0, "player_attack", Some(player), None));
        assert_eq!(with(&shared, Kind::Armadillo, |m| m.view.quirk.state), ROLLING);
        run(&shared, 1, 15);
        assert_eq!(with(&shared, Kind::Armadillo, |m| (m.view.quirk.state, m.panic)), (SCARED, 0));
        // In its shell a blow of five does it two: (5 - 1) / 2.
        let before = with(&shared, Kind::Armadillo, |m| m.health);
        assert!(shared.mobs.harm(&shared, id, 5.0, "player_attack", Some(player), None));
        assert!((before - with(&shared, Kind::Armadillo, |m| m.health) - 2.0).abs() < 0.01);
        let at = with(&shared, Kind::Armadillo, |m| m.pos);
        // Left alone it peeps out after a few seconds, and then walks on.
        run(&shared, 16, 55);
        assert_eq!(with(&shared, Kind::Armadillo, |m| m.view.quirk.state), UNROLLING);
        assert_eq!(with(&shared, Kind::Armadillo, |m| (m.pos.0, m.pos.2)), (at.0, at.2), "it has not stirred");
        run(&shared, 71, 35);
        assert_eq!(with(&shared, Kind::Armadillo, |m| m.view.quirk.state), IDLE);
        // Fire drives it out of its shell at once.
        shared.mobs.harm(&shared, id, 1.0, "player_attack", Some(player), None);
        run(&shared, 106, 15);
        assert_eq!(with(&shared, Kind::Armadillo, |m| m.view.quirk.state), SCARED);
        with(&shared, Kind::Armadillo, |m| m.hurt = 0);
        shared.mobs.harm(&shared, id, 1.0, "lava", None, None);
        assert_eq!(with(&shared, Kind::Armadillo, |m| m.view.quirk.state), IDLE);
    }

    #[test]
    fn pandas_do_as_their_genes_have_them() {
        let shared = world();
        let gene = |name: &str| super::super::PANDA_GENES.iter().position(|g| *g == name).unwrap() as i32;
        shared.mobs.summon(&shared, "panda", (30.5, -60.0, 30.5));
        let id = with(&shared, Kind::Panda, |m| {
            (m.look, m.baby, m.on_ground) = (gene("playful") | gene("playful") << 8, 0, true);
            m.id
        });
        // A playful one rolls over before long: a hop forward, and up again after thirty-two ticks.
        let mut state = shared.mobs.state();
        let State { list, rng, .. } = &mut *state;
        let m = list.iter_mut().find(|m| m.id == id).unwrap();
        let began = (0..2000).find(|_| panda(&shared, m, rng)).expect("it rolls");
        assert!(began < 1500);
        assert_eq!(m.view.quirk.roll, 1);
        assert!(panda(&shared, m, rng));
        assert!((m.vel.1 - 0.27).abs() < 1e-9 && (m.vel.0.powi(2) + m.vel.2.powi(2)).sqrt() > 0.19, "{:?}", m.vel);
        let mut rolling = 2;
        while m.view.quirk.roll > 0 {
            panda(&shared, m, rng);
            rolling += 1;
        }
        assert_eq!(rolling, 34);
        // One that is not playful (nor a baby) never does.
        m.look = gene("normal");
        assert!((0..3000).all(|_| !panda(&shared, m, rng)));
        // A lazy one lies down on its back sooner or later and stays there, until it is touched
        // or hurt; then it waits ten seconds before lying down again.
        m.look = gene("lazy");
        let lay = (0..20_000).find(|_| panda(&shared, m, rng) && m.view.quirk.on_back).expect("it lies down");
        assert!(lay > 0);
        assert!((0..50).all(|_| panda(&shared, m, rng)), "it stays down");
        assert!(panda_gets_up(&shared, m) && !panda_gets_up(&shared, m));
        assert_eq!(m.view.quirk.back_wait, 200);
        assert!((0..199).all(|_| !panda(&shared, m, rng) && !m.view.quirk.on_back), "not again at once");
        m.look = gene("normal");
        // A worried one keeps away from a player within eight blocks; another does not mind.
        let near = [(Uuid::from_u128(9), (m.pos.0 + 5.0, m.pos.1, m.pos.2))];
        let nobody = std::collections::HashSet::new();
        assert!(super::super::dread_of(m, &[], &near, &nobody).is_none());
        m.look = gene("worried");
        assert!(super::super::dread_of(m, &[], &near, &nobody).is_some());
        // Weak and brown show only when both genes carry them; the others when the main one does.
        m.look = gene("aggressive") | gene("normal") << 8;
        assert!(super::super::panda_is(m, "aggressive") && !super::super::panda_is(m, "worried"));
        m.look = gene("weak") | gene("normal") << 8;
        assert!(!super::super::panda_is(m, "weak"));
        drop(state);
        // Hurt by a player, a grown panda turns on them.
        with(&shared, Kind::Panda, |m| (m.look, m.hurt, m.health) = (gene("aggressive"), 0, 20.0));
        let who = Uuid::from_u128(9);
        assert!(shared.mobs.attack_with(&shared, (30.5, -60.0, 29.5), (who, 99), id, 1.0, &crate::menu::Stack::EMPTY, 0.0, 0.0));
        with(&shared, Kind::Panda, |m| assert!(m.angry > 0 && m.view.grudge == Some(who), "{} {:?}", m.angry, m.view.grudge));
    }

    #[test]
    fn shulkers_struck_by_a_bullet_while_open_multiply() {
        let shared = world();
        shared.mobs.summon(&shared, "shulker", (30.5, -60.0, 30.5));
        with(&shared, Kind::Shulker, |m| m.look = 105);
        let count = || shared.mobs.state().list.iter().filter(|m| m.kind == Kind::Shulker && m.dead == 0).count();
        let bullet = |shared: &Shared| {
            let (id, at) = {
                let mut state = shared.mobs.state();
                let m = state.list.iter_mut().find(|m| m.kind == Kind::Shulker && m.dead == 0).unwrap();
                (m.health, m.hurt) = (30.0, 0);
                (m.id, m.pos)
            };
            shared.mobs.shot(shared, id, at, (None, 0), 4.0, ("mob_projectile", "shulker_bullet"));
        };
        // Shut, a bullet only hurts it.
        for _ in 0..20 {
            bullet(&shared);
        }
        assert_eq!(count(), 1);
        // Open, it goes elsewhere and leaves another behind.
        for _ in 0..200 {
            shared.mobs.state().list.iter_mut().filter(|m| m.kind == Kind::Shulker).for_each(|m| m.burst = 1);
            bullet(&shared);
        }
        // (The one struck moves off each time, so they spread out as they multiply; with six
        // within eight blocks of where it was, none is left.)
        assert!((2..100).contains(&count()), "{} shulkers", count());
        // (Each is the colour of the one it came of.)
        assert!(shared.mobs.state().list.iter().filter(|m| m.kind == Kind::Shulker).all(|m| m.look == 105));
        // An arrow makes none.
        let before = count();
        for _ in 0..40 {
            let (id, at) = {
                let mut state = shared.mobs.state();
                let m = state.list.iter_mut().find(|m| m.kind == Kind::Shulker && m.dead == 0).unwrap();
                (m.health, m.hurt, m.burst) = (30.0, 0, 1);
                (m.id, m.pos)
            };
            shared.mobs.shot(&shared, id, at, (None, 0), 1.0, ("arrow", "arrow"));
        }
        assert_eq!(count(), before);
    }

    #[test]
    fn a_hurt_zombie_on_hard_calls_another_from_the_dark() {
        let shared = world();
        shared.set_day_time(18_000);
        let (mut found, mut tries) = (None, 0);
        {
            let mut state = shared.mobs.state();
            while found.is_none() && tries < 40 {
                found = reinforcement_spot(&shared, (30.5, -60.0, 30.5), &mut state.rng);
                tries += 1;
            }
        }
        let spot = found.expect("a dark spot on open ground at midnight");
        let (dx, dy, dz) = ((spot.0 - 30.5).abs(), (spot.1 + 60.0).abs(), (spot.2 - 30.5).abs());
        assert!(dx <= 40.0 && dz <= 40.0 && (dx >= 7.0 || dz >= 7.0 || dy >= 7.0), "{spot:?}");
        assert!(standable(&shared, cell(spot.0), cell(spot.1), cell(spot.2)));
        // No nearer than seven blocks to a player.
        let near_player = shared.players.targets().iter().any(|(_, p)| (p.0 - spot.0).powi(2) + (p.1 - spot.1).powi(2) + (p.2 - spot.2).powi(2) < 49.0);
        assert!(!near_player);
    }

    #[test]
    fn a_shulker_is_somewhere_else_against_something_to_hold_on_to() {
        let shared = world();
        shared.mobs.summon(&shared, "shulker", (30.5, -60.0, 30.5));
        // A wall to the east, for one that lands beside it.
        for y in -60..-52 {
            for z in 22..=38 {
                shared.edit_block((34, y, z), shared.world.blocks().state_of("stone").unwrap()).unwrap();
            }
        }
        let mut walls = 0;
        for _ in 0..40 {
            let mut state = shared.mobs.state();
            let State { list, rng, .. } = &mut *state;
            let m = list.iter_mut().find(|m| m.kind == Kind::Shulker).unwrap();
            let from = m.pos;
            if !teleport(&shared, m, rng) {
                continue;
            }
            let (to, side) = (m.pos, SIDES[usize::from(m.view.quirk.face)]);
            drop(state);
            assert!(to != from && (to.0 - from.0).abs() <= 8.0 && (to.1 - from.1).abs() <= 8.0 && (to.2 - from.2).abs() <= 8.0, "{from:?} to {to:?}");
            let against = (cell(to.0) + side.0, cell(to.1) + side.1, cell(to.2) + side.2);
            let block = shared.world.block_at(against.0, against.1, against.2).unwrap();
            assert!(crate::support::sturdy(block, (-side.0, -side.1, -side.2)), "nothing to hold on to at {against:?}");
            walls += usize::from(side.1 == 0);
        }
        assert!(walls > 0, "some of the forty were on the wall");
        // Badly hurt, one blow in four sends it off.
        let id = with(&shared, Kind::Shulker, |m| {
            m.health = 5.0;
            m.id
        });
        let mut moved = 0;
        for _ in 0..80 {
            let from = with(&shared, Kind::Shulker, |m| {
                m.hurt = 0;
                m.health = 5.0;
                m.pos
            });
            shared.mobs.harm(&shared, id, 0.5, "player_attack", Some((Uuid::from_u128(1), 99)), None);
            moved += usize::from(with(&shared, Kind::Shulker, |m| m.pos) != from);
        }
        assert!((5..=45).contains(&moved), "{moved} of 80");
    }

    #[test]
    fn a_goat_rams_whoever_stands_still_and_snaps_a_horn_on_a_log() {
        let shared = world();
        // The player stands at (12, -60, 12): a goat five blocks east of them.
        shared.players.set_game_mode_for_tests(Uuid::from_u128(1), 0);
        shared.mobs.summon(&shared, "goat", (17.5, -60.0, 12.5));
        with(&shared, Kind::Goat, ready_to_ram);
        // (It looks about once a second; then a second with its head down, and off.)
        let mut seen = (false, false);
        for t in 1..150 {
            shared.mobs.tick(&shared, t);
            let ram = with(&shared, Kind::Goat, |m| m.view.quirk.ram.as_ref().map(|r| r.charge.is_some()));
            seen = (seen.0 || ram == Some(false), seen.1 || ram == Some(true));
        }
        assert_eq!(seen, (true, true), "it took aim, then charged");
        let goat = with(&shared, Kind::Goat, |m| (m.view.quirk.ram.is_none(), m.view.quirk.ram_in, m.id));
        assert!(goat.0 && goat.1 >= 500, "{goat:?}");
        let blow = shared.players.take_harm_of(Uuid::from_u128(1)).expect("the player was rammed");
        assert_eq!(blow, (2.0, "mob_attack_no_aggro"));

        // A cow that stands still beyond a log: it runs into the log and loses a horn, which lies there as an item.
        shared.drops.swept();
        shared.mobs.summon(&shared, "cow", (29.5, -60.0, 12.5));
        shared.edit_block((27, -60, 12), shared.world.blocks().state_of("oak_log").unwrap()).unwrap();
        with(&shared, Kind::Goat, |m| {
            m.pos = (24.5, -60.0, 12.5);
            m.path.clear();
            m.target = None;
            ready_to_ram(m);
        });
        with(&shared, Kind::Cow, |m| m.marks.set |= NO_AI);
        run(&shared, 200, 120);
        assert_eq!(with(&shared, Kind::Goat, |m| m.view.quirk.horns_lost.count_ones()), 1);
        let horns: Vec<_> = shared.drops.swept().into_iter().filter(|s| crate::drops::item_name(crate::menu::Stack::from_raw(s).item) == Some("goat_horn")).collect();
        assert_eq!(horns.len(), 1);
        assert!(crate::menu::Stack::from_raw(&horns[0]).data.len() > 2, "it plays a tune");
    }

    #[test]
    fn a_tamed_cat_brings_its_owner_something_most_mornings() {
        let shared = world();
        shared.players.set_game_mode_for_tests(Uuid::from_u128(1), 0);
        shared.mobs.summon(&shared, "cat", (14.5, -60.0, 12.5));
        // Nobody's cat brings nothing.
        shared.mobs.morning_gifts(&shared, &[(12, -60, 12)]);
        assert!(shared.drops.swept().is_empty());
        with(&shared, Kind::Cat, |m| {
            m.tamed = true;
            m.owner = Some(Uuid::from_u128(1));
        });
        // (A cat brings its gift as its owner wakes: at dawn, when the game's timeline has the chance at seven in ten.)
        shared.set_clock_total(crate::clock::OVERWORLD, 24_000);
        let mut mornings = 0;
        for _ in 0..100 {
            shared.mobs.morning_gifts(&shared, &[(12, -60, 12)]);
            mornings += usize::from(!shared.drops.swept().is_empty());
        }
        assert!((50..=90).contains(&mornings), "{mornings} of 100");
        // Its owner slept somewhere else: nothing.
        shared.mobs.morning_gifts(&shared, &[(80, -60, 80)]);
        assert!(shared.drops.swept().is_empty());
    }

    #[test]
    fn what_is_shorn_brushed_and_tilled_comes_from_the_games_tables() {
        let shared = crate::mobs::tests::flat_with_a_player();
        let gives = |table: &str| -> Vec<(String, i32)> {
            crate::script::loot::named(table, &crate::script::loot::Case::at(&shared, (0.5, -60.0, 0.5)))
                .unwrap_or_else(|| panic!("no table {table}"))
                .iter()
                .map(|raw| (crate::container::item_of(raw).and_then(crate::drops::item_name).unwrap_or("?").to_owned(), crate::drops::count_of(raw) as i32))
                .collect()
        };
        assert_eq!(gives("shearing/snow_golem"), [("carved_pumpkin".to_owned(), 1)]);
        // (Five of them, one at a time, as the game drops them.)
        assert_eq!(gives("shearing/mooshroom/red"), vec![("red_mushroom".to_owned(), 1); 5]);
        // (Five of them, one at a time, as the game drops them.)
        assert_eq!(gives("shearing/mooshroom/brown"), vec![("brown_mushroom".to_owned(), 1); 5]);
        let bogged = gives("shearing/bogged");
        assert!(bogged.iter().map(|s| s.1).sum::<i32>() == 2 && bogged.iter().all(|s| s.0.ends_with("_mushroom")), "{bogged:?}");
        assert_eq!(gives("brush/armadillo"), [("armadillo_scute".to_owned(), 1)]);
        assert_eq!(gives("gameplay/armadillo_shed"), [("armadillo_scute".to_owned(), 1)]);
        assert_eq!(gives("till/rooted_dirt"), [("hanging_roots".to_owned(), 1)]);
        assert_eq!(gives("charged_creeper/zombie"), [("zombie_head".to_owned(), 1)]);
        assert_eq!(gives("charged_creeper/wither_skeleton"), [("wither_skeleton_skull".to_owned(), 1)]);
        // The tables that choose by the creature itself: a mooshroom's colour, the kind a blast killed.
        let about = |table: &str, kind: &str, look: i32| -> Vec<String> {
            shared.mobs.summon(&shared, kind, (40.5, -60.0, 40.5));
            let f = with(&shared, Kind::of_structure(kind).unwrap(), |m| {
                m.look = look;
                super::super::script::fallen(m, "explosion", None)
            });
            shared.mobs.state().list.retain(|m| m.id != f.seen.id);
            crate::script::loot::about(&shared, table, &f).unwrap_or_default().iter().map(|raw| crate::container::item_of(raw).and_then(crate::drops::item_name).unwrap_or("?").to_owned()).collect()
        };
        assert_eq!(about("shearing/mooshroom", "mooshroom", 0), vec!["red_mushroom"; 5]);
        assert_eq!(about("shearing/mooshroom", "mooshroom", 1), vec!["brown_mushroom"; 5]);
        assert_eq!(about("charged_creeper/root", "skeleton", 0), ["skeleton_skull"]);
        assert_eq!(about("charged_creeper/root", "piglin", 0), ["piglin_head"]);
        assert!(about("charged_creeper/root", "cow", 0).is_empty());
    }

    #[test]
    fn resistance_keeps_part_of_a_blow_off_a_creature() {
        let shared = crate::mobs::tests::flat_with_a_player();
        shared.mobs.summon(&shared, "cow", (30.5, -60.0, 30.5));
        shared.mobs.summon(&shared, "cow", (34.5, -60.0, 30.5));
        let cows: Vec<i32> = shared.mobs.state().list.iter().filter(|m| m.kind == Kind::Cow).map(|m| m.id).collect();
        let (plain, hardy) = (cows[0], cows[1]);
        // Resistance II: two fifths of a blow come to nothing.
        shared.mobs.state().list.iter_mut().find(|m| m.id == hardy).unwrap().view.under.push(crate::effects::Effect { id: crate::effects::id::RESISTANCE, amplifier: 1, ticks: 600, how: 0 });
        let who = Uuid::from_u128(77);
        let health = |id| shared.mobs.with(id, |m| m.health).unwrap();
        let (before_plain, before_hardy) = (health(plain), health(hardy));
        assert!(shared.mobs.attack_with(&shared, (30.5, -60.0, 29.5), (who, 99), plain, 5.0, &crate::menu::Stack::EMPTY, 0.0, 0.0));
        assert!(shared.mobs.attack_with(&shared, (34.5, -60.0, 29.5), (who, 99), hardy, 5.0, &crate::menu::Stack::EMPTY, 0.0, 0.0));
        assert!((before_plain - health(plain) - 5.0).abs() < 1e-4);
        assert!((before_hardy - health(hardy) - 3.0).abs() < 1e-4, "{}", before_hardy - health(hardy));
        // Whoever struck is told what was kept off: two points, counted in tenths.
        assert_eq!(shared.statistics.named(who, "minecraft.custom:minecraft.damage_dealt_resisted"), Some(20));
        assert_eq!(crate::statistics::custom_id("damage_dealt_absorbed"), Some(crate::statistics::custom::DAMAGE_DEALT_ABSORBED));
        assert_eq!(crate::statistics::custom_id("damage_dealt_resisted"), Some(crate::statistics::custom::DAMAGE_DEALT_RESISTED));
    }

    #[test]
    fn a_blast_is_told_as_whose_it_was_and_hurts_with_the_difficulty() {
        use crate::explosion::{By, Setter, explode, explode_as};
        use titan_protocol::text::TextPart;
        let shared = world();
        let me = Uuid::from_u128(1);
        shared.players.set_game_mode_for_tests(me, 0);
        let at = shared.players.targets_all().iter().find(|t| t.0 == me).unwrap().1;
        let beside = (at.0 + 1.5, at.1 + 0.5, at.2);
        let hit = |level: &str| {
            shared.rules.set_difficulty(level).unwrap();
            explode(&shared, beside, 3.0, By::Tnt);
            shared.players.take_blow(me).map_or(0.0, |b| b.amount)
        };
        let (easy, normal, hard) = (hit("easy"), hit("normal"), hit("hard"));
        assert!(normal > 2.0 && (easy - (normal / 2.0 + 1.0)).abs() < 1e-3 && (hard - normal * 1.5).abs() < 1e-3, "TNT too: {easy} {normal} {hard}");
        // A creeper's is a `player_explosion`, and it is named though it is gone.
        shared.mobs.summon(&shared, "creeper", beside);
        let id = with(&shared, Kind::Creeper, |m| m.id);
        {
            let mut state = shared.mobs.state();
            let i = state.list.iter().position(|m| m.id == id).unwrap();
            shared.mobs.remember_burst(&state.list[i]);
            state.list.remove(i);
        }
        explode_as(&shared, beside, 3.0, By::Monster, Setter::Creature(id), "creeper");
        let blow = shared.players.take_blow(me).unwrap();
        assert_eq!((blow.cause, blow.by), ("player_explosion", id));
        let (key, args) = crate::play::death_message_of(&shared, TextPart::Plain("Amy".to_owned()), blow.cause, Some(id));
        assert_eq!((key.as_str(), &args[1]), ("death.attack.explosion.player", &TextPart::Key("entity.minecraft.creeper".to_owned())));
    }

    #[test]
    fn a_charged_creeper_takes_one_head() {
        let shared = world();
        for x in [30.5, 31.5, 32.5] {
            shared.mobs.summon(&shared, "zombie", (x, -60.0, 31.5));
        }
        shared.mobs.summon(&shared, "creeper", (31.5, -60.0, 30.5));
        shared.drops.swept();
        // (As the tick does it when one goes off.)
        let at = (31.5, -60.0, 30.5);
        let near: Vec<(i32, &'static str, (f64, f64, f64))> = shared.mobs.state().list.iter().filter_map(|m| Some((m.id, head_of(m.kind)?, m.pos))).collect();
        assert_eq!(near.iter().filter(|n| n.1 == "zombie_head").count(), 3);
        assert_eq!(head_of(Kind::Cow), None);
        crate::explosion::explode(&shared, (at.0, at.1 + 0.5, at.2), CREEPER_POWER * 2.0, crate::explosion::By::Monster);
        let dead = near.iter().filter(|(id, ..)| shared.mobs.state().list.iter().all(|m| m.id != *id || m.dead > 0)).count();
        assert!(dead >= 3, "the blast kills what stands beside it: {dead}");
    }

    #[test]
    fn a_villager_throws_a_hero_a_gift_now_and_then() {
        let shared = world();
        shared.players.set_game_mode_for_tests(Uuid::from_u128(1), 0);
        shared.mobs.summon(&shared, "villager", (14.5, -60.0, 12.5));
        run(&shared, 1, 60);
        assert!(shared.drops.swept().is_empty(), "nobody is a hero yet");
        shared.players.set_hero_for_tests(Uuid::from_u128(1), Some(0));
        with(&shared, Kind::Villager, |m| m.pos = (13.5, -60.0, 12.5));
        run(&shared, 61, 40);
        assert_eq!(shared.drops.swept().len(), 1, "one gift");
        assert!(with(&shared, Kind::Villager, |m| m.view.quirk.gift_in) >= 500);
        run(&shared, 101, 100);
        assert!(shared.drops.swept().is_empty(), "and no more for a while");
    }

    #[test]
    fn a_box_of_blocks_read_at_once_is_what_they_are_one_by_one() {
        let shared = world();
        let blocks = shared.world.blocks();
        // Some edited chunks and some never touched, and the box hangs out under the world.
        for (pos, name) in [((3, -60, 3), "stone"), ((17, -58, -2), "oak_log"), ((-20, -61, 30), "red_bed"), ((40, -64, 40), "glass")] {
            shared.edit_block(pos, blocks.state_of(name).unwrap()).unwrap();
        }
        let (lo, hi) = ((-25, -70, -9), (45, -55, 44));
        let all = shared.world.box_resident(lo, hi);
        let (wide, deep) = ((hi.0 - lo.0 + 1) as usize, (hi.2 - lo.2 + 1) as usize);
        let mut some = 0;
        for y in lo.1..=hi.1 {
            for z in lo.2..=hi.2 {
                for x in lo.0..=hi.0 {
                    let got = all[((y - lo.1) as usize * deep + (z - lo.2) as usize) * wide + (x - lo.0) as usize];
                    assert_eq!(got, shared.world.block_at_resident(x, y, z), "at {x} {y} {z}");
                    some += usize::from(got.is_some_and(|s| !blocks.is_air(s)));
                }
            }
        }
        assert!(some > 1000);
        // And a search finds the same bed as before.
        assert_eq!(nearest_block(&shared, (-18, -60, 28), 16, |name, _, _| name.ends_with("_bed")), Some((-20, -61, 30)));
        assert_eq!(nearest_block(&shared, (100, -60, 100), 16, |name, _, _| name.ends_with("_bed")), None);
        // How long a search with nothing to find takes (it used to be milliseconds).
        let started = std::time::Instant::now();
        for _ in 0..100 {
            nearest_block(&shared, (0, -60, 0), 16, |name, _, _| name == "bell");
        }
        eprintln!("a search of 9,801 blocks: {:?}", started.elapsed() / 100);
    }

    #[test]
    fn a_creature_set_alight_is_shown_burning() {
        let shared = world();
        shared.mobs.summon(&shared, "pig", (12.5, -60.0, 14.5));
        let id = shared.mobs.state().list.iter().find(|m| m.kind == Kind::Pig).unwrap().id;
        let mut heard = shared.players.subscribe();
        shared.mobs.ignite(&shared, id, 100);
        // What players are told: its flags, with the burning one set.
        let mut want = Vec::new();
        titan_protocol::Encode::encode(&SetEntityData { entity_id: id, entries: vec![DataEntry::Byte(0, 1)] }, &mut want);
        let mut told = false;
        while let Ok(message) = heard.try_recv() {
            told |= message.frame.windows(want.len()).any(|w| w == &want[..]);
        }
        assert!(told, "the burning flag goes out set");
    }

    /// A mannequin's and a sitting panda's data, for the game's own code to read back (by
    /// hand): `TITAN_DATA_OUT=<file>`.
    #[test]
    fn a_mannequins_data_is_written_for_the_game_to_read() {
        let shared = world();
        shared.mobs.summon(&shared, "mannequin", (12.5, -60.0, 14.5));
        let mut state = shared.mobs.state();
        let m = state.list.iter_mut().find(|m| m.kind == Kind::Mannequin).expect("it is there");
        m.view.mannequin = super::super::mannequin_fields(&crate::script::snbt::parse("{id:\"mannequin\",pose:\"crouching\",hidden_layers:[\"cape\",\"hat\"],immovable:1b,main_hand:\"left\",profile:{name:\"Amy\"}}").unwrap());
        let entries = super::super::mannequin_data(m);
        assert!(entries.contains(&DataEntry::Byte(16, 0b011_1110)) && entries.contains(&DataEntry::Bool(18, true)) && entries.contains(&DataEntry::MainHand(0)));
        // (41 is a profile, as the game counts its kinds of data; it read all this back.)
        assert!(entries.iter().any(|e| matches!(e, DataEntry::Raw(17, 41, _))));
        if let Ok(path) = std::env::var("TITAN_DATA_OUT") {
            let mut text = String::new();
            for packet in [SetEntityData { entity_id: m.id, entries }, SetEntityData { entity_id: 9, entries: vec![DataEntry::Byte(super::super::PANDA_FLAGS, super::super::PANDA_SITS)] }] {
                let mut out = Vec::new();
                titan_protocol::Encode::encode(&packet, &mut out);
                text += &(out.iter().map(|b| format!("{b:02x}")).collect::<String>() + "\n");
            }
            std::fs::write(path, text).unwrap();
        }
    }

    #[test]
    fn a_llama_spits_back_once() {
        let shared = world();
        shared.players.set_game_mode_for_tests(Uuid::from_u128(1), 0);
        shared.mobs.summon(&shared, "llama", (15.5, -60.0, 12.5));
        let id = with(&shared, Kind::Llama, |m| m.id);
        shared.mobs.harm(&shared, id, 1.0, "player_attack", Some((Uuid::from_u128(1), 99)), None);
        run(&shared, 1, 9);
        assert_eq!(shared.players.take_harm_of(Uuid::from_u128(1)), None, "not yet");
        run(&shared, 10, 3);
        // The spit is a shot in flight: tick it on until it lands. (Shots
        // only go for survival players; the test player is creative by
        // default, so put them back in survival for the landing.)
        shared.players.set_game_mode_for_tests(Uuid::from_u128(1), 0);
        for _ in 0..10 {
            shared.shots.tick(&shared);
        }
        assert_eq!(shared.players.take_harm_of(Uuid::from_u128(1)), Some((1.0, "spit")));
        run(&shared, 13, 60);
        assert_eq!(shared.players.take_harm_of(Uuid::from_u128(1)), None, "once is enough");
    }

    #[test]
    fn a_turtle_that_has_mated_goes_home_and_lays_its_eggs_in_the_sand() {
        let shared = world();
        let sand = shared.world.blocks().state_of("sand").unwrap();
        for x in 28..=36 {
            for z in 28..=36 {
                shared.edit_block((x, -61, z), sand).unwrap();
            }
        }
        shared.mobs.summon(&shared, "turtle", (30.5, -60.0, 30.5));
        shared.mobs.summon(&shared, "turtle", (31.5, -60.0, 30.5));
        run(&shared, 1, 2);
        for m in shared.mobs.state().list.iter_mut() {
            m.love = 600;
            m.view.courting = 60;
        }
        run(&shared, 3, 3);
        let state = shared.mobs.state();
        assert_eq!(state.list.iter().filter(|m| m.kind == Kind::Turtle).count(), 2, "no young there and then");
        assert_eq!(state.list.iter().filter(|m| m.view.quirk.egg).count(), 1);
        drop(state);
        run(&shared, 6, 260);
        assert_eq!(shared.mobs.state().list.iter().filter(|m| m.view.quirk.egg).count(), 0, "laid");
        let blocks = shared.world.blocks();
        let eggs: Vec<_> = (28..=36).flat_map(|x| (28..=36).map(move |z| (x, z))).filter_map(|(x, z)| shared.world.block_at(x, -60, z).filter(|s| blocks.name_of(*s) == "turtle_egg")).collect();
        assert_eq!(eggs.len(), 1);
        assert!(matches!(blocks.property(eggs[0], "eggs"), Some("1" | "2" | "3" | "4")));
    }

    #[test]
    fn an_axolotl_plays_dead_only_when_hurt_in_water_by_an_entity() {
        let shared = world();
        let water = shared.world.blocks().parse_state("water").unwrap();
        shared.edit_block((30, -60, 30), water).unwrap();
        shared.mobs.summon(&shared, "axolotl", (30.5, -60.0, 30.5));
        let id = with(&shared, Kind::Axolotl, |m| m.id);
        let who = Uuid::from_u128(1);
        let mut played = 0;
        for _ in 0..100 {
            with(&shared, Kind::Axolotl, |m| (m.health, m.hurt, m.view.quirk.limp) = (10.0, 0, 0));
            let _ = shared.mobs.harm(&shared, id, 1.0, "lava", None, None);
            assert_eq!(with(&shared, Kind::Axolotl, |m| m.view.quirk.limp), 0, "not from the world");
            with(&shared, Kind::Axolotl, |m| m.hurt = 0);
            let _ = shared.mobs.harm(&shared, id, 1.0, "player_attack", Some((who, 99)), None);
            played += usize::from(with(&shared, Kind::Axolotl, |m| m.view.quirk.limp) > 0);
        }
        // (A chance in nine or so each time.)
        assert!((1..60).contains(&played), "it plays dead when hurt by a player");
    }
}
