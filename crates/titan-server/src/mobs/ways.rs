//! Ways of their own that some creatures have, each from the game's class for it: fish keep
//! away from players, a pufferfish blows itself up, squid squirt ink and make off, bats hang
//! and rest, sheep graze, a shulker finds another wall, bears stand over their cubs.

use super::copper::heard;
use super::*;

type Spot = (f64, f64, f64);

const PUFFED: u8 = 17;
const BAT_FLAGS: u8 = 16;
const BEAR_STANDS: u8 = 18;
/// How long a creature remembers who last hurt it.
const REMEMBERS: u8 = 100;
/// How long a sheep has its head down, and how much of that is left as it swallows.
const GRAZES: u8 = 40;
const SWALLOWS: u8 = 4;
/// What the killer rabbit is among rabbits.
pub(super) const KILLER: i32 = 99;

/// What such a creature has in mind.
#[derive(Default)]
pub(super) struct Ways {
    /// Where one in the water is making for in its fright, and how fast (against its usual pace).
    pub drive: Option<(Spot, f64)>,
    /// A squid: who struck it, and how long yet it minds.
    fled: Option<(foes::By, u8)>,
    /// A pufferfish: how far blown up it is (0 to 2), how long it has been scared, how long it
    /// has been calm since, and the ticks before it stings again.
    pub puffed: u8,
    scared: u8,
    calm: u8,
    stung: u8,
    /// A bat hanging from the block over it.
    pub hangs: bool,
    /// How long yet a sheep has its head down.
    grazes: u8,
    /// How long yet a hoglin that smelt something it cannot stand leaves everyone alone.
    pub pacified: u16,
    /// A bear up on its hind legs, and the ticks before it growls again.
    stands: bool,
    growls: u8,
    /// A wandering trader: who last struck it, and when.
    struck: Option<(foes::By, i64)>,
    /// A trader's llama: the last blow to its trader it knows of.
    defended: Option<i64>,
}

fn d2(a: Spot, b: Spot) -> f64 {
    (a.0 - b.0).powi(2) + (a.1 - b.1).powi(2) + (a.2 - b.2).powi(2)
}

fn near(m: &Mob) -> (i32, i32) {
    (cell(m.pos.0), cell(m.pos.2))
}

fn shows(shared: &Shared, m: &Mob, entry: DataEntry) {
    let (x, z) = near(m);
    shared.players.broadcast_near(frame(&SetEntityData { entity_id: m.id, entries: vec![entry] }), x, z);
}

/// What players are told of it as they come near.
pub(super) fn data(m: &Mob) -> Option<DataEntry> {
    match m.kind {
        Kind::Pufferfish if m.view.ways.puffed > 0 => Some(DataEntry::Int(PUFFED, i32::from(m.view.ways.puffed))),
        Kind::Bat if m.view.ways.hangs => Some(DataEntry::Byte(BAT_FLAGS, 1)),
        _ => None,
    }
}

pub(super) fn fish(kind: Kind) -> bool {
    matches!(kind, Kind::Cod | Kind::Salmon | Kind::TropicalFish | Kind::Pufferfish)
}

pub(super) fn killer(m: &Mob) -> bool {
    m.kind == Kind::Rabbit && m.look == KILLER
}

/// A killer rabbit has a name of its own, unless it was given another.
pub(super) fn named(m: &mut Mob) {
    if killer(m) && m.name.is_none() {
        m.name = Some("The Killer Bunny".to_owned());
    }
}

/// The experience in a creature a player killed (`getBaseExperienceReward`).
pub(super) fn experience(m: &Mob, rng: &mut Rng) -> u32 {
    let few = |rng: &mut Rng| 1 + (rng.next() % 3) as u32;
    let young = m.baby > 0;
    let base = match m.kind {
        Kind::Hoglin => return if young { 3 } else { 5 },
        // (Golems and the like, and people, have none.)
        Kind::IronGolem | Kind::SnowGolem | Kind::CopperGolem | Kind::Bat | Kind::Villager | Kind::WanderingTrader | Kind::Allay | Kind::Creaking | Kind::Tadpole => return 0,
        Kind::Slime | Kind::MagmaCube => u32::from(m.size),
        Kind::SulfurCube => return if young { 0 } else { 1 + (rng.next() % 2) as u32 },
        Kind::Piglin => return 5,
        Kind::Zombie | Kind::Husk | Kind::Drowned | Kind::ZombieVillager | Kind::ZombifiedPiglin | Kind::Frostbite if young => 12,
        Kind::Wither => 50,
        Kind::PiglinBrute | Kind::Ravager => 20,
        Kind::Blaze | Kind::Breeze | Kind::Evoker | Kind::Guardian | Kind::ElderGuardian => 10,
        Kind::Endermite | Kind::Vex => 3,
        kind if kind.hostile() || matches!(kind, Kind::Giant | Kind::Enderman | Kind::ZombifiedPiglin) => 5,
        _ if young => return 0,
        _ => return few(rng),
    };
    // Each thing it wears or holds that it might have dropped is worth a little more.
    base + m.gear.iter().filter(|g| g.0 != SADDLE_SLOT && g.chance() <= 1.0).map(|_| few(rng)).sum::<u32>()
}

/// It was struck by a player or another creature.
pub(super) fn hurt(shared: &Shared, m: &mut Mob, by: Option<foes::By>, rng: &mut Rng) {
    match m.kind {
        Kind::Bat => wake(shared, m, false),
        Kind::Camel | Kind::CamelHusk => camel::springs_up(shared, m),
        Kind::WanderingTrader => m.view.ways.struck = by.map(|b| (b, shared.world_ticks())),
        Kind::Squid | Kind::GlowSquid if by.is_some() => {
            m.view.ways.fled = by.map(|b| (b, REMEMBERS));
            let glow = m.kind == Kind::GlowSquid;
            heard(shared, m, if glow { "entity.glow_squid.squirt" } else { "entity.squid.squirt" });
            // Out of its underside, which is behind it as it swims.
            let speed = (m.vel.0.powi(2) + m.vel.1.powi(2) + m.vel.2.powi(2)).sqrt();
            let back = if speed > 0.01 { (-m.vel.0 / speed, -m.vel.1 / speed, -m.vel.2 / speed) } else { (0.0, -1.0, 0.0) };
            let mouth = (m.pos.0 + back.0, m.pos.1 + back.1 + 0.5, m.pos.2 + back.2);
            for _ in 0..30 {
                let far = 0.3 + rng.unit() * 2.0;
                let mut way = |along: f64| ((along + rng.range(-0.3, 0.3)) * far) as f32;
                let way = (way(back.0), way(back.1), way(back.2));
                crate::particles::show(shared, if glow { "glow_squid_ink" } else { "squid_ink" }, mouth, way, 0.1, 0);
            }
        }
        _ => {}
    }
}

/// One tick of such a creature's own business. True while that is all it does.
pub(super) fn mind(shared: &Shared, m: &mut Mob, about: &Seen<'_>, blows: &mut Vec<Blow>, doses: &mut Vec<(i32, crate::effects::Effect)>, rng: &mut Rng) -> bool {
    let turn = (about.ticks + i64::from(m.id)).rem_euclid(20);
    match m.kind {
        kind if fish(kind) => {
            if kind == Kind::Pufferfish {
                puff(shared, m, about, blows, doses);
            }
            keep_away(shared, m, about, turn, rng);
        }
        Kind::Squid | Kind::GlowSquid => make_off(shared, m, about),
        // A dolphin keeps clear of guardians.
        Kind::Dolphin if turn % 2 == 0 => {
            let guardian = about.bodies.iter().filter(|b| matches!(b.2, Kind::Guardian | Kind::ElderGuardian) && d2(b.1, m.pos) < 64.0).min_by(|a, b| d2(a.1, m.pos).total_cmp(&d2(b.1, m.pos)));
            m.view.ways.drive = guardian.and_then(|g| m.view.ways.drive.or_else(|| water_away(shared, m, g.1, rng).map(|to| (to, 1.0))));
        }
        Kind::Bat => bat(shared, m, about, rng),
        Kind::Sniffer => sniffing::mind(shared, m, rng),
        Kind::Llama | Kind::TraderLlama => llama(shared, m, about, rng),
        Kind::Sheep => return graze(shared, m, turn, rng),
        Kind::Shulker if m.on_ground || turn % 4 == 0 => hold_on(shared, m, rng),
        Kind::PolarBear => bear(shared, m, about, turn),
        // It is always in a temper.
        Kind::Rabbit if killer(m) => m.angry = ANGRY_TICKS,
        Kind::Drowned if about.bright && m.target.is_none() && m.prey.is_none() && !water_at(shared, cell(m.pos.0), cell(m.pos.1 + 0.3), cell(m.pos.2)) => to_water(shared, m, rng),
        Kind::Hoglin => {
            let ways = &mut m.view.ways;
            ways.pacified = ways.pacified.saturating_sub(1);
            if turn == 0 {
                m.view.repellent = repellent_near(shared, m.pos, hoglins_shun);
                if m.view.repellent.is_some() {
                    m.view.ways.pacified = 200;
                    (m.prey, m.angry, m.love) = (None, 0, 0);
                    foes::forget(m);
                }
            }
        }
        _ => {}
    }
    false
}

/// What there is about it.
pub(super) struct Seen<'a> {
    pub bodies: &'a foes::Bodies,
    /// The players creatures may go for.
    pub targets: &'a [(Uuid, Spot)],
    pub young: &'a std::collections::HashSet<i32>,
    /// The tame ones, and whose they are.
    pub tame: &'a std::collections::HashMap<i32, (Kind, Option<Uuid>)>,
    pub wronged: &'a [Wronged],
    /// Whether it is broad day.
    pub bright: bool,
    pub ticks: i64,
}

/// A wandering trader, who struck it, and when.
pub(super) type Wronged = (Uuid, foes::By, i64);

pub(super) fn wronged(m: &Mob) -> Option<Wronged> {
    m.view.ways.struck.map(|(by, when)| (m.uuid, by, when))
}

/// Those that open wooden doors in their way, and shut them after them.
pub(super) fn opens_doors(kind: Kind) -> bool {
    matches!(kind, Kind::Villager | Kind::Piglin | Kind::PiglinBrute)
}

/// A llama spits at wild wolves within ten blocks; one on a trader's lead at whoever strikes
/// the trader too, and a trader's llama at zombies and illagers besides.
fn llama(shared: &Shared, m: &mut Mob, about: &Seen<'_>, rng: &mut Rng) {
    if m.kind == Kind::TraderLlama && let Some(leads::End::Being(trader)) = m.view.lead.as_ref().map(|l| l.to)
        && let Some((_, by, when)) = about.wronged.iter().find(|w| w.0 == trader && Some(w.2) != m.view.ways.defended)
    {
        m.view.ways.defended = Some(*when);
        if !matches!(by, foes::By::Creature(_, Kind::TraderLlama, _)) {
            quirks::spits_at(m, *by, 10);
        }
        return;
    }
    if m.panic > 0 || quirks::spits(m) || rng.next() % 16 != 0 {
        return;
    }
    let foe = |b: &&(i32, Spot, Kind)| match b.2 {
        Kind::Wolf => !about.tame.contains_key(&b.0) && d2(b.1, m.pos) < 100.0,
        Kind::Zombie | Kind::Husk | Kind::Drowned | Kind::ZombieVillager | Kind::Vindicator | Kind::Evoker | Kind::Illusioner | Kind::Pillager => {
            m.kind == Kind::TraderLlama && d2(b.1, m.pos) < 400.0 && in_sight(shared, (m.pos.0, m.pos.1 + m.kind.attr().eye, m.pos.2), (b.1.0, b.1.1 + 1.0, b.1.2))
        }
        _ => false,
    };
    if let Some(b) = about.bodies.iter().filter(foe).min_by(|a, b| d2(a.1, m.pos).total_cmp(&d2(b.1, m.pos))) {
        quirks::spits_at(m, foes::By::Creature(b.0, b.2, Uuid::nil()), 40);
    }
}

/// What hoglins cannot stand (the game's `hoglin_repellents`).
pub(super) fn hoglins_shun(_: &Shared, _: u16, name: &str) -> bool {
    matches!(name, "warped_fungus" | "potted_warped_fungus" | "nether_portal" | "respawn_anchor")
}

/// Somewhere in the water further from `from`: no more than a right angle off straight away.
fn water_away(shared: &Shared, m: &Mob, from: Spot, rng: &mut Rng) -> Option<Spot> {
    let straight = (m.pos.2 - from.2).atan2(m.pos.0 - from.0);
    (0..10).find_map(|_| {
        let (angle, far) = (straight + rng.range(-1.0, 1.0) * std::f64::consts::FRAC_PI_2, rng.unit().sqrt() * 16.0);
        let to = (m.pos.0 + angle.cos() * far, m.pos.1 + rng.range(-7.0, 7.0), m.pos.2 + angle.sin() * far);
        let good = water_at(shared, cell(to.0), cell(to.1 + 0.3), cell(to.2)) && d2(to, from) > d2(m.pos, from);
        (good && in_sight(shared, (m.pos.0, m.pos.1 + 0.3, m.pos.2), (to.0, to.1 + 0.3, to.2))).then_some(to)
    })
}

/// A fish keeps eight blocks from players, and darts about for a while once hurt.
fn keep_away(shared: &Shared, m: &mut Mob, about: &Seen<'_>, turn: i64, rng: &mut Rng) {
    if m.view.ways.drive.is_some_and(|(to, _)| d2(to, m.pos) < 1.0) {
        m.view.ways.drive = None;
    }
    if m.panic > 0 {
        if m.view.ways.drive.is_none() {
            let to = (m.pos.0 + rng.range(-5.0, 5.0), m.pos.1 + rng.range(-4.0, 4.0), m.pos.2 + rng.range(-5.0, 5.0));
            m.view.ways.drive = water_at(shared, cell(to.0), cell(to.1 + 0.3), cell(to.2)).then_some((to, 1.25));
        }
        return;
    }
    if turn % 2 != 0 {
        return;
    }
    let who = about.targets.iter().filter(|t| (t.1.1 - m.pos.1).abs() < 4.0 && d2(t.1, m.pos) < 64.0).min_by(|a, b| d2(a.1, m.pos).total_cmp(&d2(b.1, m.pos)));
    match (who, m.view.ways.drive) {
        (Some(&(_, at)), Some((to, _))) => m.view.ways.drive = Some((to, if d2(at, m.pos) < 49.0 { 1.4 } else { 1.6 })),
        (Some(&(_, at)), None) if in_sight(shared, (m.pos.0, m.pos.1 + 0.3, m.pos.2), (at.0, at.1 + 1.62, at.2)) => m.view.ways.drive = water_away(shared, m, at, rng).map(|to| (to, 1.6)),
        _ => {}
    }
}

/// A squid makes off from whoever struck it while they are within ten blocks.
fn make_off(shared: &Shared, m: &mut Mob, about: &Seen<'_>) {
    m.view.ways.drive = None;
    let Some((by, left)) = m.view.ways.fled else { return };
    m.view.ways.fled = (left > 1).then(|| (by, left - 1));
    let at = match by {
        foes::By::Player(who) => about.targets.iter().find(|t| t.0 == who).map(|t| t.1),
        foes::By::Creature(id, ..) => about.bodies.iter().find(|b| b.0 == id).map(|b| b.1),
    };
    let Some(at) = at.filter(|at| d2(*at, m.pos) < 100.0) else { return };
    let away = (m.pos.0 - at.0, m.pos.1 - at.1, m.pos.2 - at.2);
    let far = d2(at, m.pos).sqrt().max(0.01);
    // The further off it is already, the less it hurries.
    let pace = 3.0 - if far > 5.0 { (far - 5.0) / 5.0 } else { 0.0 };
    // (It does not leap out of the water.)
    let out = !water_at(shared, cell(m.pos.0 + away.0), cell(m.pos.1 + away.1), cell(m.pos.2 + away.2));
    let up = if out && away.1 > 0.0 { 0.0 } else { away.1 };
    m.view.ways.drive = Some(((m.pos.0 + away.0 * 10.0, m.pos.1 + up * 10.0, m.pos.2 + away.2 * 10.0), pace / 20.0));
}

/// Those a pufferfish minds: all but the sea's own (`not_scary_for_pufferfish`).
fn scares(kind: Kind) -> bool {
    !crate::script::packs::in_tag("entity_type", "not_scary_for_pufferfish", kind.name())
}

fn puffs(shared: &Shared, m: &mut Mob, to: u8) {
    heard(shared, m, if to > m.view.ways.puffed { "entity.puffer_fish.blow_up" } else { "entity.puffer_fish.blow_out" });
    m.view.ways.puffed = to;
    shows(shared, m, DataEntry::Int(PUFFED, i32::from(to)));
}

/// A pufferfish blows itself up while anyone it minds is within two blocks, in two goes, and
/// stings what touches it meanwhile; left alone, it goes down again.
fn puff(shared: &Shared, m: &mut Mob, about: &Seen<'_>, blows: &mut Vec<Blow>, doses: &mut Vec<(i32, crate::effects::Effect)>) {
    // (It is half its size when flat, and seven tenths half blown up.)
    let size = |m: &Mob| m.kind.attr().width * [0.5, 0.7, 1.0][usize::from(m.view.ways.puffed.min(2))];
    let touches = |m: &Mob, at: Spot, (width, height): (f64, f64), (across, up): (f64, f64)| {
        let wide = size(m) / 2.0 + across + width / 2.0;
        (at.0 - m.pos.0).abs() < wide && (at.2 - m.pos.2).abs() < wide && at.1 < m.pos.1 + size(m) + up && m.pos.1 - up < at.1 + height
    };
    let of = |kind: Kind| (kind.attr().width, kind.attr().height);
    let person = (0.6, 1.8);
    if (about.ticks + i64::from(m.id)) % 2 == 0 {
        let scared = about.targets.iter().any(|t| touches(m, t.1, person, (2.0, 2.0))) || about.bodies.iter().any(|b| b.0 != m.id && touches(m, b.1, of(b.2), (2.0, 2.0)) && scares(b.2));
        match (scared, m.view.ways.scared) {
            (true, 0) => (m.view.ways.scared, m.view.ways.calm) = (1, 0),
            (false, _) => m.view.ways.scared = 0,
            _ => {}
        }
    }
    let Ways { puffed, scared, calm, .. } = m.view.ways;
    if scared > 0 {
        if puffed == 0 {
            puffs(shared, m, 1);
        } else if scared > 40 && puffed == 1 {
            puffs(shared, m, 2);
        }
        m.view.ways.scared = scared.saturating_add(1);
    } else if puffed > 0 {
        if calm > 60 && puffed == 2 {
            puffs(shared, m, 1);
        } else if calm > 100 && puffed == 1 {
            puffs(shared, m, 0);
        }
        m.view.ways.calm = calm.saturating_add(1);
    }
    m.view.ways.stung = m.view.ways.stung.saturating_sub(1);
    let puffed = m.view.ways.puffed;
    if puffed == 0 || m.view.ways.stung > 0 {
        return;
    }
    let (harm, Some(id)) = (1.0 + f32::from(puffed), crate::effects::effect_id("poison")) else { return };
    let poison = || crate::effects::Effect { id, amplifier: 0, ticks: 60 * i32::from(puffed), how: 0 };
    let mut stings = false;
    for b in about.bodies.iter().filter(|b| b.0 != m.id && touches(m, b.1, of(b.2), (0.3, 0.3)) && scares(b.2)) {
        blows.push((b.0, harm, m.pos, ("mob_attack", Some(m.id))));
        doses.push((b.0, poison()));
        stings = true;
    }
    for (who, _) in about.targets.iter().filter(|t| touches(m, t.1, person, (1.0, 0.5))) {
        shared.players.hit_player(*who, shared.rules.monster_damage(harm), m.id, (0.0, 0.0));
        shared.players.give_effect(*who, poison());
        if let Some(id) = shared.players.entity_id_of(*who) {
            shared.players.send_to(id, frame(&titan_protocol::packets::play::GameEvent { event: 9, value: 0.0 }));
        }
        stings = true;
    }
    if stings {
        m.view.ways.stung = 10;
        heard(shared, m, "entity.puffer_fish.sting");
    }
}

/// A bat lets go of what it hangs from; `startled`: with the flutter players hear.
fn wake(shared: &Shared, m: &mut Mob, startled: bool) {
    if !std::mem::take(&mut m.view.ways.hangs) {
        return;
    }
    shows(shared, m, DataEntry::Byte(BAT_FLAGS, 0));
    if startled && !m.marks.has(SILENT) {
        let (x, z) = near(m);
        shared.players.broadcast_near(frame(&titan_protocol::packets::play::LevelEvent { event: 1025, pos: (x, cell(m.pos.1), z), data: 0 }), x, z);
    }
}

/// A bat hangs from a solid block, looking about, until someone comes within four blocks; one
/// that flies settles under such a block now and then.
fn bat(shared: &Shared, m: &mut Mob, about: &Seen<'_>, rng: &mut Rng) {
    let ceiling = |m: &Mob| crate::redstone::conducts(shared, (cell(m.pos.0), cell(m.pos.1) + 1, cell(m.pos.2)));
    if m.view.ways.hangs {
        if !ceiling(m) || about.targets.iter().any(|t| d2(t.1, m.pos) < 16.0) {
            wake(shared, m, true);
        } else if rng.next() % 200 == 0 {
            m.yaw = rng.range(0.0, 360.0) as f32;
        }
    } else if rng.next() % 100 == 0 && ceiling(m) {
        m.view.ways.hangs = true;
        shows(shared, m, DataEntry::Byte(BAT_FLAGS, 1));
    }
}

/// A hanging bat's tick: up against the ceiling, still.
pub(super) fn hang(m: &mut Mob) {
    let at = m.pos.1.floor() + 1.0 - m.kind.attr().height;
    m.dirty = m.pos.1 != at;
    m.pos.1 = at;
    m.vel = (0.0, 0.0, 0.0);
    m.on_ground = false;
}

/// A sheep eats the grass it stands in or on now and then, a lamb twenty times as often; its
/// wool grows back, and a lamb grows up a minute sooner (the game's `EatBlockGoal`).
fn graze(shared: &Shared, m: &mut Mob, turn: i64, rng: &mut Rng) -> bool {
    let feet = (cell(m.pos.0), cell(m.pos.1), cell(m.pos.2));
    let under = (feet.0, feet.1 - 1, feet.2);
    let tasty = |name: &str| crate::script::packs::in_tag("block", "edible_for_sheep", name);
    let grass = || block_here(shared, under.0, under.1, under.2) == "grass_block";
    if m.view.ways.grazes == 0 {
        let every = if m.baby > 0 { 50 } else { 1000 };
        if turn % 2 != 0 || m.panic > 0 || m.love > 0 || m.view.tempted || rng.next() % every != 0 || !(tasty(block_here(shared, feet.0, feet.1, feet.2)) || grass()) {
            return false;
        }
        m.view.ways.grazes = GRAZES;
        shared.players.broadcast_near(frame(&EntityEvent { entity_id: m.id, event: 10 }), feet.0, feet.2);
    }
    if m.panic > 0 {
        m.view.ways.grazes = 0;
        return false;
    }
    m.view.ways.grazes -= 1;
    (m.target, m.hunting) = (None, false);
    m.path.clear();
    m.wait = m.wait.max(1);
    if m.view.ways.grazes != SWALLOWS {
        return true;
    }
    let plant = tasty(block_here(shared, feet.0, feet.1, feet.2));
    if !plant && !grass() {
        return true;
    }
    let (at, left) = if plant { (feet, 0) } else { (under, shared.world.blocks().state_of("dirt").unwrap_or(0)) };
    if shared.rules.on(crate::gamerules::rule::MOB_GRIEFING) {
        shared.mobs.would(shared, m, at, left, move |shared| {
            let was = shared.world.block_at_resident(at.0, at.1, at.2).unwrap_or(0);
            shared.players.broadcast_near(frame(&titan_protocol::packets::play::LevelEvent { event: 2001, pos: at, data: i32::from(was) }), at.0, at.2);
            let _ = shared.edit_block(at, left);
        });
    }
    if m.baby > 0 && m.baby != ALWAYS_A_BABY {
        m.baby = m.baby.saturating_sub(1200).max(1);
    }
    if std::mem::take(&mut m.sheared) {
        crate::happen::later(crate::happen::Of::Regrow, || about![m.id]);
        let (x, z) = near(m);
        shared.players.broadcast_near(frame(&SetEntityData { entity_id: m.id, entries: variety_data(m) }), x, z);
    }
    true
}

/// The colour a sheep is born with, by how warm the land is.
pub(super) fn fleece(warmth: &str, rng: &mut Rng) -> i32 {
    let [white, pink, grey, silver, brown, black] = [0, 6, 7, 8, 12, 15];
    // Four rare colours (three of them one in twenty, the last three in a hundred), and the usual one.
    let (rare, usual) = match warmth {
        "warm" => ([grey, silver, white, black], brown),
        "cold" => ([silver, grey, white, brown], black),
        _ => ([black, grey, silver, brown], white),
    };
    match rng.next() % 100 {
        n @ 0..15 => rare[n as usize / 5],
        15..18 => rare[3],
        _ if rng.next() % 500 == 0 => pink,
        _ => usual,
    }
}

/// A shulker whose wall is gone takes hold of another where it is, or goes elsewhere.
fn hold_on(shared: &Shared, m: &mut Mob, rng: &mut Rng) {
    if m.mount.is_some() || m.dead > 0 {
        return;
    }
    let at = (cell(m.pos.0), cell(m.pos.1), cell(m.pos.2));
    if quirks::holds(shared, at, usize::from(m.view.quirk.face)) {
        return;
    }
    match (0..6).find(|side| quirks::holds(shared, at, *side)) {
        Some(side) => quirks::faces(shared, m, side as u8),
        None => {
            quirks::teleport(shared, m, rng);
        }
    }
}

/// A grown bear goes for players near a cub (within eight blocks of the bear), and rears up
/// at whoever it is after once they are close.
fn bear(shared: &Shared, m: &mut Mob, about: &Seen<'_>, turn: i64) {
    if m.baby == 0 && m.angry == 0 && turn == 0 {
        let cub = about.bodies.iter().any(|b| b.2 == Kind::PolarBear && about.young.contains(&b.0) && (b.1.0 - m.pos.0).abs() < 9.0 && (b.1.1 - m.pos.1).abs() < 5.0 && (b.1.2 - m.pos.2).abs() < 9.0);
        let eye = (m.pos.0, m.pos.1 + m.kind.attr().eye, m.pos.2);
        let reach = m.kind.attr().follow / 2.0;
        let who = about.targets.iter().filter(|t| cub && d2(t.1, m.pos) < reach * reach && in_sight(shared, eye, (t.1.0, t.1.1 + 1.62, t.1.2))).min_by(|a, b| d2(a.1, m.pos).total_cmp(&d2(b.1, m.pos)));
        if let Some((who, _)) = who {
            (m.angry, m.prey, m.view.grudge, m.unseen) = (ANGRY_TICKS, Some(*who), Some(*who), 0);
        }
    }
    let close = m.kind.attr().width + 3.0;
    let stands = m.baby == 0 && m.hunting && m.cooldown <= 10 && m.target.is_some_and(|t| d2((t.0, m.high, t.1), m.pos) < close * close);
    m.view.ways.growls = m.view.ways.growls.saturating_sub(1);
    if stands && m.view.ways.growls == 0 {
        m.view.ways.growls = 40;
        heard(shared, m, "entity.polar_bear.warning");
    }
    if stands != m.view.ways.stands {
        m.view.ways.stands = stands;
        shows(shared, m, DataEntry::Bool(BEAR_STANDS, stands));
    }
}

/// By day a drowned makes for water (`DrownedGoToWaterGoal`).
fn to_water(shared: &Shared, m: &mut Mob, rng: &mut Rng) {
    let at = (cell(m.pos.0), cell(m.pos.1), cell(m.pos.2));
    let mut off = |n: u64| (rng.next() % n) as i32;
    let found = (0..10).map(|_| (at.0 + off(20) - 10, at.1 + 2 - off(8), at.2 + off(20) - 10)).find(|p| water_at(shared, p.0, p.1, p.2));
    if let Some(p) = found {
        let to = (f64::from(p.0) + 0.5, f64::from(p.1), f64::from(p.2) + 0.5);
        (m.target, m.view.goal, m.repath, m.wait) = (Some((to.0, to.2)), Some(to), 0, 0);
    }
}

/// How a hoglin (or zoglin) hits: how hard, and how what it hits is thrown (`HoglinBase`).
pub(super) fn tosses(m: &Mob, at: Spot, rng: &mut Rng) -> (f32, Spot) {
    if m.baby > 0 {
        return (0.5, (0.0, 0.0, 0.0));
    }
    let strength = m.marks.attack.unwrap_or(6.0) as f32;
    let harm = strength / 2.0 + (rng.next() % (strength as u64).max(1)) as f32;
    let (dx, dz) = (at.0 - m.pos.0, at.2 - m.pos.2);
    let far = dx.hypot(dz).max(0.01);
    // (Turned by up to ten radians either way, as the game has it: that is, anywhere.)
    let turn = (rng.next() % 21) as f64 - 10.0;
    let across = (rng.unit() * 0.5 + 0.2) / far;
    let (sin, cos) = turn.sin_cos();
    (harm, ((dx * cos + dz * sin) * across, rng.unit() * 0.5, (dz * cos - dx * sin) * across))
}

/// How long a hoglin rests between blows.
pub(super) fn rests(m: &Mob) -> u32 {
    if m.baby > 0 { 15 } else { 40 }
}

#[cfg(test)]
impl super::Mobs {
    /// How plain a player is to a kind of creature.
    pub fn seen_by(shared: &Shared, who: Uuid, kind: &str) -> f64 {
        Veils::now(shared).of(who, super::ALL_KINDS.into_iter().find(|k| k.name() == kind).unwrap())
    }
}

/// How plain a player is to creatures, against someone in full view (`getVisibilityPercent`).
#[derive(Default)]
pub(super) struct Veils(std::collections::HashMap<Uuid, (f64, Vec<crate::nbt::Tag>)>);

impl Veils {
    pub fn now(shared: &Shared) -> Self {
        Self(shared.players.veils())
    }

    /// The part of its usual range at which a creature notices them.
    pub fn of(&self, who: Uuid, by: Kind) -> f64 {
        let Some((seen, masks)) = self.0.get(&who) else { return 1.0 };
        let fooled = |mask: &&crate::nbt::Tag| mask.get("targeting_entity_types").is_some_and(|set| crate::uses::among(set, "entity_type", by.name()));
        let by_masks: f64 = masks.iter().filter(fooled).filter_map(|mask| mask.get("visibility").and_then(crate::script::snbt::number)).product();
        (seen * by_masks).clamp(0.0, 10.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mobs::tests::flat_with_a_player;

    /// Where the player stands, on a floor at -60.
    const THEM: Spot = (12.0, -60.0, 12.0);

    fn put(shared: &Shared, kind: Kind, at: Spot) -> i32 {
        let mut m = make(shared, kind, at, Some((0, 0)), &mut Rng(3));
        m.baby = 0;
        let id = m.id;
        shared.mobs.state().list.push(m);
        id
    }

    fn see<T>(shared: &Shared, id: i32, f: impl FnOnce(&mut Mob) -> T) -> T {
        shared.mobs.with(id, f).expect("it is about")
    }

    fn run(shared: &Shared, from: i64, ticks: i64) {
        for t in from..from + ticks {
            shared.mobs.tick(shared, t);
        }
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

    /// A pool with the player beside it, in survival.
    fn pool() -> std::sync::Arc<Shared> {
        let shared = flat_with_a_player();
        shared.players.set_game_mode_for_tests(Uuid::from_u128(1), 0);
        fill(&shared, (-13, -60, -1), (11, -59, 25), "stone");
        fill(&shared, (-12, -60, 0), (10, -59, 24), "water");
        // (So that they see each other.)
        fill(&shared, (11, -59, 8), (11, -59, 16), "air");
        shared
    }

    fn strike(shared: &Shared, id: i32, by: Option<(Uuid, i32)>, other: Option<i32>) {
        let from = see(shared, id, |m| m.pos);
        shared.mobs.wound(shared, id, &Wound { from, by, cause: "player_attack", damage: 1.0, reach: f64::MAX, push: 0.0, weapon: None, direct: None, other });
    }

    #[test]
    fn a_fish_keeps_away_from_a_player_and_a_pufferfish_blows_up() {
        let shared = pool();
        let cod = put(&shared, Kind::Cod, (8.5, -59.5, 12.5));
        let puffer = put(&shared, Kind::Pufferfish, (10.4, -59.5, 12.0));
        let mut most = 0;
        for t in 0..60 {
            run(&shared, t, 1);
            most = most.max(see(&shared, puffer, |m| m.view.ways.puffed));
            // (Held where it is.)
            see(&shared, puffer, |m| m.pos = (10.4, -59.5, 12.0));
        }
        assert_eq!(most, 2);
        let at = see(&shared, cod, |m| m.pos);
        assert!(d2(at, THEM) > 36.0, "{at:?}");
        // Left alone it goes down again.
        for t in 60..200 {
            see(&shared, puffer, |m| m.pos = (0.5, -59.5, 5.0));
            run(&shared, t, 1);
        }
        assert_eq!(see(&shared, puffer, |m| m.view.ways.puffed), 0);
    }

    #[test]
    fn a_squid_struck_makes_off() {
        let shared = pool();
        let squid = put(&shared, Kind::Squid, (7.5, -59.8, 12.5));
        strike(&shared, squid, Some((Uuid::from_u128(1), 1)), None);
        assert!(see(&shared, squid, |m| m.view.ways.fled.is_some()));
        let before = d2(see(&shared, squid, |m| m.pos), THEM);
        run(&shared, 0, 60);
        assert!(d2(see(&shared, squid, |m| m.pos), THEM) > before + 10.0);
    }

    #[test]
    fn a_bat_hangs_until_somebody_comes_near() {
        let shared = flat_with_a_player();
        shared.players.set_game_mode_for_tests(Uuid::from_u128(1), 0);
        fill(&shared, (0, -57, 0), (4, -57, 4), "stone");
        let bat = put(&shared, Kind::Bat, (2.5, -58.0, 2.5));
        run(&shared, 0, 20);
        assert!(see(&shared, bat, |m| m.view.ways.hangs));
        fill(&shared, (10, -57, 10), (13, -57, 13), "stone");
        see(&shared, bat, |m| m.pos = (12.5, -58.0, 12.5));
        run(&shared, 20, 3);
        assert!(!see(&shared, bat, |m| m.view.ways.hangs));
    }

    #[test]
    fn a_lamb_eats_the_grass_it_stands_on_and_grows_sooner() {
        let shared = flat_with_a_player();
        fill(&shared, (0, -61, 0), (6, -61, 6), "grass_block");
        let lamb = put(&shared, Kind::Sheep, (3.5, -60.0, 3.5));
        see(&shared, lamb, |m| m.baby = 20_000);
        run(&shared, 0, 1200);
        let left = see(&shared, lamb, |m| m.baby);
        assert!(left < 20_000 - 1200 - 1199, "{left}");
        assert!((-20..=20).any(|x| (-20..=20).any(|z| block_here(&shared, x, -61, z) == "dirt")));
    }

    #[test]
    fn a_shulker_takes_hold_elsewhere_when_its_wall_goes() {
        let shared = flat_with_a_player();
        fill(&shared, (3, -57, 4), (3, -57, 4), "stone");
        fill(&shared, (4, -58, 4), (4, -58, 4), "stone");
        let id = put(&shared, Kind::Shulker, (4.5, -57.0, 4.5));
        run(&shared, 0, 10);
        assert_eq!(see(&shared, id, |m| m.view.quirk.face), 0);
        fill(&shared, (4, -58, 4), (4, -58, 4), "air");
        run(&shared, 10, 10);
        assert_ne!(see(&shared, id, |m| m.view.quirk.face), 0, "the wall beside it");
    }

    #[test]
    fn a_bear_goes_for_a_player_near_its_cub() {
        let shared = flat_with_a_player();
        shared.players.set_game_mode_for_tests(Uuid::from_u128(1), 0);
        let bear = put(&shared, Kind::PolarBear, (6.5, -60.0, 12.5));
        run(&shared, 0, 30);
        assert_eq!(see(&shared, bear, |m| m.angry), 0);
        let cub = put(&shared, Kind::PolarBear, (4.5, -60.0, 12.5));
        see(&shared, cub, |m| m.baby = GROW_TICKS);
        run(&shared, 30, 21);
        assert!(see(&shared, bear, |m| m.angry > 0));
    }

    #[test]
    fn a_killer_rabbit_is_armoured_named_and_goes_for_players() {
        let shared = flat_with_a_player();
        shared.players.set_game_mode_for_tests(Uuid::from_u128(1), 0);
        let id = put(&shared, Kind::Rabbit, (6.5, -60.0, 12.5));
        see(&shared, id, |m| {
            assert_eq!(m.armour().0, 0.0);
            m.look = KILLER;
            named(m);
            assert_eq!(m.armour().0, 8.0);
            assert_eq!(m.name.as_deref(), Some("The Killer Bunny"));
        });
        run(&shared, 0, 60);
        assert!(d2(see(&shared, id, |m| m.pos), THEM) < 9.0);
    }

    #[test]
    fn a_llama_spits_at_a_wild_wolf_and_a_traders_defends_the_trader() {
        let shared = flat_with_a_player();
        let llama = put(&shared, Kind::Llama, (4.5, -60.0, 4.5));
        let wolf = put(&shared, Kind::Wolf, (8.5, -60.0, 4.5));
        see(&shared, wolf, |m| (m.tamed, m.owner, m.sitting) = (true, Some(Uuid::from_u128(1)), true));
        run(&shared, 0, 100);
        assert!(!see(&shared, llama, |m| quirks::spits(m)), "not at a tame one");
        see(&shared, wolf, |m| (m.tamed, m.owner, m.sitting) = (false, None, false));
        assert!((100..300).any(|t| {
            run(&shared, t, 1);
            see(&shared, llama, |m| quirks::spits(m))
        }));
        shared.players.set_game_mode_for_tests(Uuid::from_u128(1), 0);
        let trader = put(&shared, Kind::WanderingTrader, (4.5, -60.0, 8.5));
        let its = put(&shared, Kind::TraderLlama, (5.5, -60.0, 8.5));
        let uuid = see(&shared, trader, |m| m.uuid);
        see(&shared, trader, |m| m.view.leaves = 5000);
        see(&shared, its, |m| m.view.lead = Some(leads::Lead::kept(leads::End::Being(uuid))));
        shared.mobs.state().list.retain(|m| m.kind != Kind::Wolf);
        strike(&shared, trader, Some((Uuid::from_u128(1), 1)), None);
        run(&shared, 300, 2);
        assert!(see(&shared, its, |m| quirks::spits(m)), "{:?}", see(&shared, its, |m| (m.view.lead.is_some(), m.view.ways.defended, m.panic)));
    }

    #[test]
    fn a_piglin_opens_a_door_in_its_way() {
        let shared = flat_with_a_player();
        // (In the open, so that it does not turn: it is not left there long enough.)
        fill(&shared, (0, -60, 0), (6, -57, 4), "stone");
        fill(&shared, (1, -60, 1), (5, -58, 3), "air");
        fill(&shared, (3, -60, 1), (3, -58, 3), "stone");
        fill(&shared, (3, -60, 2), (3, -60, 2), "oak_door[half=lower,facing=east,open=false]");
        fill(&shared, (3, -59, 2), (3, -59, 2), "oak_door[half=upper,facing=east,open=false]");
        let id = put(&shared, Kind::Piglin, (1.5, -60.0, 2.5));
        let mut opened = false;
        for t in 0..200 {
            see(&shared, id, |m| (m.target, m.wait) = (Some((5.5, 2.5)), 0));
            run(&shared, t, 1);
            let state = shared.world.block_at(3, -60, 2).unwrap();
            opened |= shared.world.blocks().property(state, "open") == Some("true");
        }
        assert!(opened);
        assert!(see(&shared, id, |m| m.pos.0) > 4.0);
    }

    #[test]
    fn a_bee_with_pollen_grows_vines_and_torchflowers() {
        let shared = flat_with_a_player();
        fill(&shared, (4, -60, 4), (4, -60, 4), "torchflower_crop[age=1]");
        fill(&shared, (4, -59, 4), (4, -59, 4), "cave_vines[berries=false]");
        let bee = put(&shared, Kind::Bee, (4.5, -58.0, 4.5));
        for t in 0..600 {
            see(&shared, bee, |m| (m.sheared, m.pos, m.view.stay_out) = (true, (4.5, -57.9, 4.5), 100));
            run(&shared, t, 1);
        }
        assert_eq!(block_here(&shared, 4, -60, 4), "torchflower");
        let vine = shared.world.block_at(4, -59, 4).unwrap();
        assert_eq!(shared.world.blocks().property(vine, "berries"), Some("true"));
    }

    #[test]
    fn experience_is_what_the_game_gives() {
        let shared = flat_with_a_player();
        let id = put(&shared, Kind::Slime, (4.5, -60.0, 4.5));
        see(&shared, id, |m| {
            let mut rng = Rng(1);
            m.size = 4;
            assert_eq!(experience(m, &mut rng), 4);
            m.kind = Kind::IronGolem;
            assert_eq!(experience(m, &mut rng), 0);
            m.kind = Kind::Blaze;
            assert_eq!(experience(m, &mut rng), 10);
            (m.kind, m.baby) = (Kind::Cow, 100);
            assert_eq!(experience(m, &mut rng), 0);
        });
    }

    #[test]
    fn a_hoglin_keeps_from_warped_fungus_and_leaves_people_alone_meanwhile() {
        let shared = flat_with_a_player();
        shared.players.set_game_mode_for_tests(Uuid::from_u128(1), 0);
        fill(&shared, (9, -61, 11), (9, -61, 11), "warped_nylium");
        fill(&shared, (9, -60, 11), (9, -60, 11), "warped_fungus");
        let id = put(&shared, Kind::Hoglin, (7.5, -60.0, 11.5));
        run(&shared, 0, 60);
        let (pacified, prey, at) = see(&shared, id, |m| (m.view.ways.pacified, m.prey, m.pos));
        assert!(pacified > 0 && prey.is_none());
        assert!(at.0 < 7.0, "{at:?}");
    }
}
